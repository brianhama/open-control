//! Runtime state and command routing. Database handles refer only to
//! working copies or an automatically initialized empty project. Committed
//! changes reach loaded owning Lua drivers; network subscription/publication
//! remains a separate boundary.
use c4_project::{
    ControllerStore, NewUserVariable, Project, SqlValue, Variable, VariableChange, VariableEvent,
    VariableFilter, VariableKey, VariableMutation, VariableType,
};
use c4_protocol::{
    Message, commands,
    readonly::ReadOnlyState,
    response::{Element, Node, Response, WireVersion},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub const PROJECT_COMMANDS: &[&str] = &[
    "IsProjectLocked",
    "GetVariable",
    "GetVariables",
    "GetVariablesByDevice",
    "GetVariablesByType",
    "AddVariable",
    "ModifyVariable",
    "RenameVariable",
    "RemoveVariable",
    "GetItem",
    "GetItemByName",
    "GetItems",
    "GetProjectItems",
    "GetMultipleItems",
    "AddItem",
    "EditItemName",
    "EditItemData",
    "MoveItem",
    "RemoveItem",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    PlainTcp,
    LocalSocket,
    TlsLocal,
    TlsAnonymous,
    TlsAuthenticated,
    TlsAuthorized,
    TlsPinned,
}
impl Access {
    pub fn project_locked(self) -> bool {
        matches!(
            self,
            Self::PlainTcp | Self::TlsAnonymous | Self::TlsAuthenticated
        )
    }
}

pub struct Controller {
    pub readonly: ReadOnlyState,
    pub version: WireVersion,
    pub composer_public_version: bool,
    pub composer_certificate_pins: Vec<String>,
    store: Option<ControllerStore>,
    composer_items: Option<crate::composer_commands::ItemIndex>,
    pub drivers: crate::driver_manager::DriverManager,
    pub events: c4_protocol::events::EventBroker,
    programs: Option<crate::program_manager::ProgramManager>,
}
impl Controller {
    #[cfg(test)]
    pub fn new(readonly: ReadOnlyState) -> Self {
        Self {
            readonly,
            version: WireVersion::default(),
            composer_public_version: false,
            composer_certificate_pins: Vec::new(),
            store: None,
            composer_items: None,
            programs: None,
            drivers: crate::driver_manager::DriverManager::empty(),
            events: c4_protocol::events::EventBroker::new(Default::default())
                .expect("valid broker defaults"),
        }
    }
    pub fn with_working_project(path: &Path, mut readonly: ReadOnlyState) -> crate::Result<Self> {
        let project = Project::load(path)?;
        let settings = project
            .snapshot
            .tables
            .get("project_settings")
            .expect("validated project settings");
        let key = settings
            .columns
            .iter()
            .position(|v| v == "name")
            .expect("name column");
        let value = settings
            .columns
            .iter()
            .position(|v| v == "value")
            .expect("value column");
        let settings: BTreeMap<_, _> = settings
            .rows
            .iter()
            .filter_map(|row| match (&row[key], &row[value]) {
                (SqlValue::Text(key), SqlValue::Text(value)) => Some((
                    String::from_utf8_lossy(key).into_owned(),
                    String::from_utf8_lossy(value).into_owned(),
                )),
                _ => None,
            })
            .collect();
        let get = |name: &str| settings.get(name).cloned().unwrap_or_default();
        readonly.project_version = get("project_version").parse().unwrap_or(0);
        readonly.latitude = get("latitude");
        readonly.longitude = get("longitude");
        readonly.zipcode = get("zipcode");
        readonly.country_code = get("country_code");
        readonly.country_name = get("country_name");
        readonly.timezone = get("timezone");
        let store = ControllerStore::open_existing(path)?;
        let composer_items = crate::composer_commands::ItemIndex::load(&store)?;
        Ok(Self {
            readonly,
            version: WireVersion::default(),
            composer_public_version: false,
            composer_certificate_pins: Vec::new(),
            store: Some(store),
            composer_items: Some(composer_items),
            programs: None,
            drivers: crate::driver_manager::DriverManager::empty(),
            events: c4_protocol::events::EventBroker::new(Default::default())
                .expect("valid broker defaults"),
        })
    }
    pub fn load_programs(&mut self, path: &Path) -> crate::Result<()> {
        if self.store.is_none() {
            return Err("explicit programming requires a working project".into());
        }
        if self.programs.is_some() {
            return Err("programming is already configured".into());
        }
        self.programs = Some(crate::program_manager::ProgramManager::load(path)?);
        Ok(())
    }

    pub fn poll_runtime(&mut self) -> crate::Result<()> {
        let timers = self.drivers.poll_timers();
        self.flush_driver_feedback()?;
        timers?;
        let failed = if let Some(programs) = self.programs.as_mut() {
            let store = self
                .store
                .as_mut()
                .expect("programming requires working project");
            programs
                .poll(store, &mut self.drivers, &self.events)
                .is_err()
        } else {
            false
        };
        if failed {
            self.stop_programming();
        }
        self.flush_driver_feedback()
    }

    fn stop_programming(&mut self) {
        self.programs = None;
        crate::logging::warn(
            "director.programming",
            "service programming stopped after an admission, clock or checkpoint failure; committed project state is retained",
        );
    }

    fn committed_change(&mut self, receipt: VariableChange) {
        notify_committed_change(&receipt, &mut self.drivers, &self.events);
        if let Some(event) = &receipt.event {
            self.admit_program_event(event);
        }
        // Callbacks can write other variables or delete the original one.
        // Those commits follow the external write and must not echo to Lua.
        let _ = self.flush_driver_feedback();
    }

    fn admit_program_event(&mut self, event: &VariableEvent) {
        let failed = if let (Some(programs), VariableEvent::Changed { key, value, .. }) =
            (self.programs.as_mut(), event)
        {
            programs.variable_changed(*key, value).is_err()
        } else {
            false
        };
        if failed {
            self.stop_programming();
        }
    }

    pub fn flush_driver_feedback(&mut self) -> crate::Result<()> {
        for event in self.drivers.take_project_feedback() {
            publish_variable_event(&event, &self.events);
            self.admit_program_event(&event);
        }
        self.drivers.check_project_feedback()
    }

    pub fn project_variable_values(&self) -> c4_project::Result<Vec<(u32, u32, String)>> {
        let Some(store) = &self.store else {
            return Ok(Vec::new());
        };
        let mut identities = BTreeSet::new();
        store
            .variables(VariableFilter::default())?
            .into_iter()
            .map(|variable| {
                let device_id = u32::try_from(variable.key.device_id)
                    .ok()
                    .filter(|id| *id != 0)
                    .ok_or_else(|| {
                        c4_project::Error::Invalid(
                            "project variable device identity must be a positive uint32".into(),
                        )
                    })?;
                let variable_id = u32::try_from(variable.key.variable_id)
                    .ok()
                    .filter(|id| *id != 0)
                    .ok_or_else(|| {
                        c4_project::Error::Invalid(
                            "project variable identity must be a positive uint32".into(),
                        )
                    })?;
                if !identities.insert((device_id, variable_id)) {
                    return Err(c4_project::Error::AmbiguousVariable);
                }
                Ok((device_id, variable_id, variable.value))
            })
            .collect()
    }

    /// Event filters address live runtime items. A raw SQL device/agent record
    /// does not establish that its factory initialized or an instance exists.
    pub fn event_item_exists(&self, id: u32) -> c4_project::Result<bool> {
        if self.drivers.has_lua_device(id) {
            return Ok(true);
        }
        let Some(store) = &self.store else {
            return Ok(false);
        };
        Ok(store
            .items()?
            .into_iter()
            .any(|item| item.id == i64::from(id) && matches!(item.item_type, 1..=4)))
    }

    pub fn project_item_ids(&self) -> c4_project::Result<Vec<u32>> {
        self.store.as_ref().map_or_else(
            || Ok(Vec::new()),
            |store| {
                store
                    .items()?
                    .into_iter()
                    .map(|item| {
                        u32::try_from(item.id).map_err(|_| {
                            c4_project::Error::Invalid(
                                "project item identity exceeds native uint32".into(),
                            )
                        })
                    })
                    .collect()
            },
        )
    }
    pub fn dispatch(&mut self, message: &Message, access: Access) -> Response {
        if self.drivers.check_project_feedback().is_err() {
            return Response::fault("Driver project feedback is unavailable", &self.version);
        }
        if access == Access::TlsAnonymous {
            return Response::text("Access denied");
        }
        if message
            .method()
            .is_some_and(|m| m.eq_ignore_ascii_case("GetProjectC4i"))
        {
            let name = message.parameter("name").map_or("", |p| p.value.as_str());
            return self
                .drivers
                .project_c4i(name)
                .map_or_else(Response::empty, |xml| Response {
                    body: vec![Node::XmlFragment {
                        name: "xml".into(),
                        xml: xml.into(),
                    }],
                });
        }
        if message
            .method()
            .is_some_and(|m| m.eq_ignore_ascii_case("SendToDevice"))
        {
            let command = message
                .parameter("data")
                .ok_or("missing device command data")
                .and_then(|p| {
                    c4_protocol::device_command::DeviceCommand::parse(&p.value, 2 << 20)
                        .map_err(|_| "unsupported device command payload")
                });
            return match command {
                Ok(command) => {
                    let execution = self.drivers.execute(message.uint32("iddevice"), command);
                    let feedback = self.flush_driver_feedback();
                    match execution.and(feedback) {
                        Ok(()) => Response::empty(),
                        Err(_) => Response::fault(
                            "Driver instance unavailable or command execution failed",
                            &self.version,
                        ),
                    }
                }
                Err(error) => Response::fault(error, &self.version),
            };
        }
        match self.project_command(message, access) {
            Ok(Some(response)) => response,
            Ok(None) => commands::response(message, &self.readonly, &self.version),
            Err(_) => Response::fault("Project storage operation failed", &self.version),
        }
    }
    fn project_command(
        &mut self,
        message: &Message,
        access: Access,
    ) -> c4_project::Result<Option<Response>> {
        let method = message.method().unwrap_or("").to_ascii_lowercase();
        if method == "isprojectlocked" {
            return Ok(Some(Response::text(i64::from(access.project_locked()))));
        }
        if !PROJECT_COMMANDS
            .iter()
            .any(|m| m.eq_ignore_ascii_case(&method))
            && !crate::composer_commands::is_command(&method)
        {
            return Ok(None);
        }
        let mutation = crate::item_commands::is_mutation(&method)
            || crate::composer_commands::is_mutation(&method)
            || matches!(
                method.as_str(),
                "addvariable" | "modifyvariable" | "renamevariable" | "removevariable"
            );
        if mutation && access.project_locked() {
            return Ok(Some(Response::text("Project is locked")));
        }
        let Some(store) = self.store.as_mut() else {
            return Ok(Some(Response::fault(
                "No working project is loaded",
                &self.version,
            )));
        };
        if let Some(response) = self
            .composer_items
            .as_ref()
            .expect("working project index")
            .query(message)?
        {
            return Ok(Some(response));
        }
        if let Some(response) =
            crate::composer_commands::dispatch(message, store, &mut self.readonly)?
        {
            return Ok(Some(response));
        }
        if let Some(response) = crate::item_commands::dispatch(
            message,
            store,
            &mut self.readonly,
            &self.version,
            self.composer_items.as_ref().expect("working project index"),
        )? {
            if crate::item_commands::is_mutation(&method) {
                let items = store.items()?;
                self.composer_items
                    .as_mut()
                    .expect("working project index")
                    .sync(&items)?;
                if method == "moveitem" {
                    self.composer_items
                        .as_mut()
                        .expect("working project index")
                        .moved(message.uint32("iditem"), message.uint32("idbeforeitem"));
                }
                self.drivers
                    .sync_project_items(&items)
                    .map_err(|error| c4_project::Error::Invalid(error.to_string()))?;
                if method == "additem" {
                    // Only a committed numeric result denotes successful creation.
                    if let [Node::Text { value: c4_protocol::response::Scalar::Integer(id), .. }] = response.body.as_slice() {
                        if let Some(item) = items.iter().find(|item| item.id == *id) {
                            let payload = serde_json::to_vec(&[
                                item.id as u32, item.parent_id as u32, item.item_type as u32, 0,
                            ]).expect("numeric item event");
                            if self.events.publish(c4_protocol::events::EventTopic {
                                event_id: 7, device_id: Some(item.id as u32), variable_id: None,
                            }, payload).is_err() {
                                crate::logging::debug("director.events", "committed item event could not be published");
                            }
                        }
                    }
                }
            }
            return Ok(Some(response));
        }
        let key = VariableKey {
            device_id: if message.parameter("iddevice").is_none() && mutation {
                100001
            } else {
                i64::from(message.int("iddevice"))
            },
            variable_id: i64::from(message.int("idvariable")),
        };
        let raw = |name: &str| {
            message
                .parameter(name)
                .map(|p| p.value.clone())
                .unwrap_or_default()
        };
        let response = match method.as_str() {
            "getvariable" => match store.variable(key)? {
                Some(variable) => Response::element(variable_element(variable)),
                None => Response::empty(),
            },
            "getvariables" | "getvariablesbydevice" | "getvariablesbytype" => {
                let filter = VariableFilter {
                    user_only: method == "getvariables" && message.boolean("useronly"),
                    device_id: (method == "getvariablesbydevice")
                        .then_some(i64::from(message.int("iddevice"))),
                    variable_type: (method == "getvariablesbytype")
                        .then_some(VariableType(numeric_or_zero(message, "type"))),
                };
                let items = store
                    .variables(filter)?
                    .into_iter()
                    .map(|v| Node::from(variable_element(v)))
                    .collect();
                Response {
                    body: vec![Node::Array {
                        name: "variables".into(),
                        items,
                    }],
                }
            }
            "addvariable" => {
                let change = store.add_user_variable(NewUserVariable {
                    name: raw("name"),
                    value: raw("value"),
                    variable_type: VariableType(numeric_or_zero(message, "type")),
                    read_only: message.boolean("readonly"),
                    description: raw("description"),
                })?;
                let id = change
                    .after
                    .as_ref()
                    .expect("insert receipt")
                    .key
                    .variable_id;
                self.committed_change(change);
                Response::text(id)
            }
            "modifyvariable" | "renamevariable" | "removevariable" => {
                let key = if method == "removevariable" {
                    VariableKey {
                        device_id: 100001,
                        ..key
                    }
                } else {
                    key
                };
                if store.variable(key)?.is_some() {
                    let mut changes = vec![];
                    if method == "modifyvariable" {
                        let value = raw("value");
                        if !value.is_empty() {
                            changes.push(VariableMutation::SetValue {
                                key,
                                value,
                                expected: None,
                            });
                        }
                        let description = raw("description");
                        if !description.is_empty() {
                            changes.push(VariableMutation::SetDescription {
                                key,
                                description: Some(description),
                            });
                        }
                    } else if method == "renamevariable" {
                        changes.push(VariableMutation::Rename {
                            key,
                            name: raw("name"),
                        });
                    } else {
                        changes.push(VariableMutation::Remove { key });
                    }
                    let receipts = store.mutate_variables(&changes)?;
                    for receipt in receipts {
                        self.committed_change(receipt);
                    }
                }
                Response::empty()
            }
            _ => unreachable!(),
        };
        Ok(Some(response))
    }
}
fn numeric_or_zero(message: &Message, name: &str) -> i64 {
    i64::from(message.uint32(name))
}

fn variable_element(variable: Variable) -> Element {
    Element::text("variable", variable.value)
        .attr("deviceid", variable.key.device_id)
        .attr("variableid", variable.key.variable_id)
        .attr("name", variable.name)
        .attr("type", variable.variable_type.0)
        .flag("readonly", variable.read_only != 0)
        .flag("hidden", variable.hidden != 0)
        .attr("description", variable.description.unwrap_or_default())
        .attributes_as_fields()
}

/// Publish a committed receipt before its owning Lua callback. All failures are
/// diagnostic: the completed SQLite write is never rolled back or hidden.
pub(crate) fn notify_committed_change(
    receipt: &VariableChange,
    drivers: &mut crate::driver_manager::DriverManager,
    events: &c4_protocol::events::EventBroker,
) {
    let identity = |key: VariableKey| {
        Some((
            u32::try_from(key.device_id).ok()?,
            u32::try_from(key.variable_id).ok()?,
        ))
    };
    match &receipt.event {
        Some(VariableEvent::Added { variable }) => {
            if let Some((device_id, variable_id)) = identity(variable.key)
                && drivers
                    .seed_variable(device_id, variable_id, variable.value.clone())
                    .is_err()
            {
                crate::logging::warn(
                    "director.driver",
                    "committed variable could not seed the driver snapshot",
                );
            }
        }
        Some(VariableEvent::Removed { key }) => {
            if let Some((device_id, variable_id)) = identity(*key) {
                drivers.remove_variable_snapshot(device_id, variable_id);
            }
        }
        _ => {}
    }
    if let Some(event) = &receipt.event {
        publish_variable_event(event, events);
    }
    if let Some(VariableEvent::Changed { key, value, .. }) = &receipt.event
        && let Some((device_id, variable_id)) = identity(*key)
        && drivers
            .variable_changed(device_id, variable_id, value)
            .is_err()
    {
        crate::logging::warn(
            "director.driver",
            &format!("committed variable change could not notify driver {device_id}"),
        );
    }
}

/// Publish a post-commit event without altering worker snapshots or invoking
/// callbacks. Driver-originated effects have already done that synchronously.
pub(crate) fn publish_variable_event(
    event: &VariableEvent,
    events: &c4_protocol::events::EventBroker,
) {
    use c4_protocol::variable_notification::{VariableEventNotification, VariableNotification};
    let identity = |key: VariableKey| {
        Some((
            u32::try_from(key.device_id).ok()?,
            u32::try_from(key.variable_id).ok()?,
        ))
    };
    let notification = Some(event).and_then(|event| {
        Some(match event {
            VariableEvent::Added { variable } if variable.key.device_id == 100001 => {
                let (device_id, variable_id) = identity(variable.key)?;
                VariableEventNotification::UserAdded {
                    device_id,
                    variable_id,
                    name: variable.name.clone(),
                    variable_type: u32::try_from(variable.variable_type.0).unwrap_or(0),
                    value: variable.value.clone(),
                    read_only: variable.read_only != 0,
                    hidden: variable.hidden != 0,
                    description: variable.description.clone().unwrap_or_default(),
                }
            }
            VariableEvent::Removed { key } => {
                let (device_id, variable_id) = identity(*key)?;
                VariableEventNotification::Removed {
                    device_id,
                    variable_id,
                }
            }
            VariableEvent::Renamed { key, new_name } => {
                let (device_id, variable_id) = identity(*key)?;
                VariableEventNotification::Renamed {
                    device_id,
                    variable_id,
                    name: new_name.clone(),
                }
            }
            VariableEvent::Changed {
                key,
                value,
                variable_type,
            } => {
                let (device_id, variable_id) = identity(*key)?;
                VariableEventNotification::Changed(VariableNotification {
                    device_id,
                    variable_id,
                    variable_type: u32::try_from(variable_type.0).unwrap_or(0),
                    value: value.clone(),
                })
            }
            _ => return None,
        })
    });
    if let Some(notification) = notification {
        let publication = notification
            .encode(c4_protocol::commands::Format::Json, 1 << 20)
            .map_err(|error| error.to_string())
            .and_then(|payload| {
                events
                    .publish(
                        c4_protocol::events::EventTopic {
                            event_id: notification.event_id(),
                            device_id: Some(notification.device_id()),
                            variable_id: Some(notification.variable_id()),
                        },
                        payload.into_bytes(),
                    )
                    .map(|_| ())
                    .map_err(|error| error.to_string())
            });
        if publication.is_err() {
            crate::logging::warn(
                "director.events",
                "committed variable event could not be published",
            );
        }
    }
}
