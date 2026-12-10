use c4_project::{ControllerStore, Item, NativeProjectIndex, NativeProjectNode, ProjectSetting};
use c4_protocol::{
    Message,
    readonly::ReadOnlyState,
    response::{Element, Node, Response},
};
use std::collections::BTreeMap;

pub const COMPOSER_COMMANDS: &[&str] = &[
    "SetLatitude",
    "SetLongitude",
    "SetCountry",
    "SetZipcode",
    "SaveProject",
    "GetItemIds",
    "GetDevicesByC4i",
];

pub fn is_command(method: &str) -> bool {
    COMPOSER_COMMANDS
        .iter()
        .any(|name| name.eq_ignore_ascii_case(method))
}

pub fn is_mutation(method: &str) -> bool {
    is_command(method)
        && !matches!(
            method.to_ascii_lowercase().as_str(),
            "getitemids" | "getdevicesbyc4i"
        )
}

/// Parent and filename equal ranges retain native insertion order. SQL sort
/// order and Composer display position are not substitutes for these indices.
pub struct ItemIndex {
    hierarchy: NativeProjectIndex,
    filenames: BTreeMap<String, Vec<u32>>,
}

impl ItemIndex {
    pub fn child_ids(&self, id: u32) -> &[u32] {
        self.hierarchy.child_ids(id)
    }

    pub fn moved(&mut self, id: u32, before: u32) {
        self.hierarchy.place_child_before(id, before);
    }
    pub fn load(store: &ControllerStore) -> c4_project::Result<Self> {
        let items = store.items_in_native_load_order()?;
        let nodes = items
            .iter()
            .map(NativeProjectNode::try_from)
            .collect::<c4_project::Result<Vec<_>>>()?;
        let mut index = Self {
            hierarchy: NativeProjectIndex::from_load_order(nodes)?,
            filenames: BTreeMap::new(),
        };
        index.sync(&items)?;
        Ok(index)
    }

    pub fn sync(&mut self, items: &[Item]) -> c4_project::Result<()> {
        // All identities validate before either index changes.
        let current = items
            .iter()
            .map(|item| {
                Ok((
                    u32::try_from(item.id)
                        .map_err(|_| c4_project::Error::Invalid("item ID exceeds uint32".into()))?,
                    item.driver_file.as_deref().unwrap_or(""),
                ))
            })
            .collect::<c4_project::Result<BTreeMap<_, _>>>()?;
        self.hierarchy.sync_items(items)?;
        self.filenames.retain(|filename, ids| {
            ids.retain(|id| current.get(id) == Some(&filename.as_str()));
            !ids.is_empty()
        });
        // Preserve the caller's native load order for new equal keys.
        let retained: std::collections::BTreeSet<_> =
            self.filenames.values().flatten().copied().collect();
        for item in items {
            let id = item.id as u32;
            if !retained.contains(&id) {
                self.filenames
                    .entry(item.driver_file.clone().unwrap_or_default())
                    .or_default()
                    .push(id);
            }
        }
        Ok(())
    }

    pub fn query(&self, message: &Message) -> c4_project::Result<Option<Response>> {
        match message.method().unwrap_or("").to_ascii_lowercase().as_str() {
            "getitemids" => {
                let filter = message.uint32("filter");
                let ids = self.hierarchy.subtree_ids(message.uint32("idparent"))?;
                Ok(Some(Response {
                    body: vec![Node::Array {
                        name: "systemitems".into(),
                        items: ids
                            .into_iter()
                            .filter(|id| {
                                item_matches(
                                    self.hierarchy.node(*id).expect("indexed ID").item_type,
                                    filter,
                                )
                            })
                            .map(|id| Element::text("id", u64::from(id)).into())
                            .collect(),
                    }],
                }))
            }
            "getdevicesbyc4i" => {
                let name = message
                    .parameter("c4i_name")
                    .map_or("", |p| p.value.as_str());
                if name.is_empty() {
                    return Ok(Some(Response::empty()));
                }
                let items = self
                    .filenames
                    .get(name)
                    .into_iter()
                    .flatten()
                    .map(|id| {
                        Element::new("device")
                            .child(Element::text("id", u64::from(*id)))
                            .child(Element::text("room", u64::from(self.room(*id))))
                            .into()
                    })
                    .collect();
                Ok(Some(Response {
                    body: vec![Node::Array {
                        name: "devices".into(),
                        items,
                    }],
                }))
            }
            _ => Ok(None),
        }
    }

    fn room(&self, mut id: u32) -> u32 {
        while let Some(node) = self.hierarchy.node(id) {
            match node.item_type {
                9 => return 0,
                5 | 8 => return id,
                _ => id = node.parent_id,
            }
        }
        0
    }
}

pub fn item_matches(kind: i64, filter: u32) -> bool {
    filter & 0x3c0f == 0
        || (filter & 1 != 0 && matches!(kind, 1..=5 | 8))
        || (filter & 2 != 0 && kind == 7)
        || (filter & 4 != 0 && kind == 6)
        || (filter & 8 != 0 && kind == 9)
        || (filter & 0x400 != 0 && kind == 2)
        || (filter & 0x800 != 0 && kind == 3)
        || (filter & 0x1000 != 0 && kind == 4)
        || (filter & 0x2000 != 0 && kind == 8)
}

pub fn dispatch(
    message: &Message,
    store: &mut ControllerStore,
    state: &mut ReadOnlyState,
) -> c4_project::Result<Option<Response>> {
    let method = message.method().unwrap_or("").to_ascii_lowercase();
    let fields: &[&str] = match method.as_str() {
        "setlatitude" => &["latitude"],
        "setlongitude" => &["longitude"],
        "setcountry" => &["country_code", "country_name"],
        "setzipcode" => &["zipcode"],
        "saveproject" => {
            store.save_project()?;
            return Ok(Some(Response::empty()));
        }
        _ => return Ok(None),
    };
    let settings: Vec<_> = fields
        .iter()
        .map(|name| ProjectSetting {
            name: (*name).into(),
            value: Some(
                message
                    .parameter(name)
                    .map_or("", |p| p.value.as_str())
                    .into(),
            ),
        })
        .collect();
    store.set_project_settings(&settings)?;
    apply_settings(&settings, state);
    Ok(Some(Response::empty()))
}

pub fn apply_settings(settings: &[ProjectSetting], state: &mut ReadOnlyState) {
    for setting in settings {
        let value = setting.value.clone().unwrap_or_default();
        match setting.name.as_str() {
            "latitude" => state.latitude = value,
            "longitude" => state.longitude = value,
            "country_code" => state.country_code = value,
            "country_name" => state.country_name = value,
            "zipcode" => state.zipcode = value,
            "timezone" => state.timezone = value,
            "project_version" => state.project_version = value.parse().unwrap_or(0),
            _ => {}
        }
    }
}

pub fn root_settings(
    edit: c4_protocol::composer::ItemDataEdit,
    store: &ControllerStore,
    state: &ReadOnlyState,
) -> c4_project::Result<Vec<ProjectSetting>> {
    let panel = edit
        .fields
        .iter()
        .any(|(name, _)| name == "din_rail_c4_panel");
    let mut values: std::collections::BTreeMap<_, _> = edit.fields.into_iter().collect();
    let group = [
        "din_rail_arc_fault",
        "nominal_voltage",
        "keycap_finish",
        "text_size",
        "text_alignment",
        "backlight",
        "top_on",
        "top_off",
        "bottom_on",
        "bottom_off",
        "toggle_on",
        "toggle_off",
    ];
    // The native editor reads this entire group when din_rail_c4_panel occurs.
    for name in group {
        if panel {
            values.entry(name.into()).or_default();
        } else {
            values.remove(name);
        }
    }
    let mut settings = Vec::new();
    for (name, value) in values {
        let key = if name == "din_rail_c4_panel" {
            "din_rail_panel"
        } else {
            name.as_str()
        };
        let value = match name.as_str() {
            "uuid" | "zipcode" | "latitude" | "longitude" | "timezone" | "city_name"
            | "country_code" | "country_name" | "scale" | "custom_colors" | "backlight"
            | "top_on" | "top_off" | "bottom_on" | "bottom_off" | "toggle_on" | "toggle_off"
            | "project_info" => value,
            "project_version" => value
                .trim()
                .parse::<u32>()
                .map_err(|_| c4_project::Error::Invalid("invalid project version".into()))?
                .to_string(),
            "nominal_voltage" | "keycap_finish" | "text_size" | "text_alignment" => {
                if value.is_empty() {
                    "0".into()
                } else {
                    value
                        .trim()
                        .parse::<i32>()
                        .map_err(|_| c4_project::Error::Invalid("invalid item integer".into()))?
                        .to_string()
                }
            }
            "use_24hour_clock" | "push_settings" | "din_rail_c4_panel" | "din_rail_arc_fault" => {
                bool_text(&value)
            }
            "sslonly" => {
                // Transport configuration is owned by the service, not SQL.
                // Echoed current values in a full editor document are harmless.
                if (bool_text(&value) == "1") != state.ssl_only {
                    return Err(c4_project::Error::Invalid(
                        "SSL policy changes require service configuration".into(),
                    ));
                }
                continue;
            }
            "cidr_rules" => {
                let current = store
                    .project_setting("cidr_rules")?
                    .and_then(|v| v.value)
                    .unwrap_or_default();
                if value != current {
                    return Err(c4_project::Error::Invalid(
                        "network policy editing is unavailable".into(),
                    ));
                }
                continue;
            }
            _ => {
                return Err(c4_project::Error::Invalid(
                    "unsupported project item field".into(),
                ));
            }
        };
        settings.push(ProjectSetting {
            name: key.into(),
            value: Some(value),
        });
    }
    Ok(settings)
}

fn bool_text(value: &str) -> String {
    i32::from(
        value
            .as_bytes()
            .first()
            .is_some_and(|v| matches!(v, b'1' | b't' | b'T' | b'y' | b'Y')),
    )
    .to_string()
}
