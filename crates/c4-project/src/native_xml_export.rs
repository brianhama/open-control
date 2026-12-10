//! Finite native DirectorState XML export on explicitly selected stopped copies.

//!
//! Each source is opened read-only and snapshotted independently. The caller
//! must keep all writers stopped; three read transactions do not establish one
//! cross-database instant. Source files are never created, migrated or changed.

use crate::{
    Database, DatabaseSnapshot, Limits, SqlValue, TableSnapshot, bundle::ProjectBundlePaths,
    native_xml::NativeXmlLimits,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NativeXmlExport {
    pub xml: String,
    pub reference_profile: String,
    /// Exported hierarchy items; excludes the native virtual variable agent.
    pub items: usize,
}

#[derive(Debug, Error)]
pub enum NativeXmlExportError {
    #[error("native XML source operation failed: {0}")]
    Source(#[from] crate::Error),
    #[error("native XML export exceeds {0} limit")]
    Limit(&'static str),
    #[error("unsupported native XML export surface: {0}")]
    Unsupported(&'static str),
    #[error("invalid native XML source: {0}")]
    Invalid(&'static str),
}

pub type Result<T> = std::result::Result<T, NativeXmlExportError>;

const PROJECT_TABLES: &[(&str, &[&str])] = &[
    (
        "items",
        &[
            "id",
            "parent_id",
            "name",
            "type",
            "position",
            "driver_file",
            "enabled",
            "created_datetime",
            "modified_datetime",
        ],
    ),
    ("bindings", &["id", "item_id", "binding_id"]),
    (
        "bound_consumers",
        &[
            "id",
            "item_id",
            "binding_id",
            "name",
            "bound_classes",
            "parent_id",
        ],
    ),
    ("events", &["id", "item_id", "event_id"]),
    (
        "code_items",
        &[
            "id",
            "code_item_id",
            "event_id",
            "parent_id",
            "position",
            "item_id",
            "type",
            "display",
            "cmdcond",
            "creator",
            "creator_state",
            "enabled",
            "expr_rank",
        ],
    ),
    ("item_properties", &["id", "item_id", "name", "value"]),
    (
        "network_bindings",
        &[
            "id",
            "item_id",
            "binding_id",
            "address_type",
            "ssdp_type",
            "uuid",
            "address",
        ],
    ),
    ("project_settings", &["id", "name", "value"]),
    (
        "variables",
        &[
            "id",
            "item_id",
            "variable_id",
            "name",
            "value",
            "type",
            "readonly",
            "hidden",
            "description",
        ],
    ),
];
const STATE_TABLES: &[(&str, &[&str])] = &[
    ("item_state", &["id", "item_id", "name", "value"]),
    ("plugin_state", &["id", "plugin_name", "name", "value"]),
];
const SYSTEM_TABLES: &[(&str, &[&str])] = &[
    ("agents", &["id", "name", "library"]),
    ("system_properties", &["id", "name", "value"]),
];

/// Export the hierarchy/properties/binding/network/variable/state/event
/// subset. No filesystem output is created. `xml` is returned only after the
/// complete bounded document and all source records have been validated.
pub fn export_native_xml(
    paths: &ProjectBundlePaths,
    limits: NativeXmlLimits,
) -> Result<NativeXmlExport> {
    limits
        .validate()
        .map_err(|_| NativeXmlExportError::Invalid("invalid export bounds"))?;
    let mut bytes = limits.max_bytes;
    let mut rows = limits.max_nodes as usize;
    let mut load = |path: &std::path::Path| -> Result<DatabaseSnapshot> {
        let snapshot = Database::open_read_only(path)?.snapshot(Limits {
            max_rows: rows,
            max_bytes: bytes,
        })?;
        let charged = snapshot
            .tables
            .values()
            .try_fold(0usize, |sum, table| {
                table.rows.iter().try_fold(sum, |sum, row| {
                    row.iter().try_fold(sum.checked_add(32)?, |sum, value| {
                        sum.checked_add(32)?.checked_add(match value {
                            SqlValue::Text(v) | SqlValue::Blob(v) => v.len(),
                            _ => 8,
                        })
                    })
                })
            })
            .ok_or(NativeXmlExportError::Limit("source bytes"))?;
        bytes = bytes
            .checked_sub(charged)
            .ok_or(NativeXmlExportError::Limit("source bytes"))?;
        rows = rows
            .checked_sub(snapshot.tables.values().map(|table| table.rows.len()).sum())
            .ok_or(NativeXmlExportError::Limit("source rows"))?;
        Ok(snapshot)
    };
    let project = load(&paths.project)?;
    let state = load(&paths.state)?;
    let system = load(&paths.system)?;
    validate_profile(&project, 4, PROJECT_TABLES)?;
    validate_profile(&state, 0, STATE_TABLES)?;
    validate_profile(&system, 0, SYSTEM_TABLES)?;
    if !project.tables["code_items"].rows.is_empty() {
        return Err(NativeXmlExportError::Unsupported("programming code items"));
    }
    if !state.tables["plugin_state"].rows.is_empty() {
        return Err(NativeXmlExportError::Unsupported("plugin state"));
    }
    if system.tables.values().any(|table| !table.rows.is_empty()) {
        return Err(NativeXmlExportError::Unsupported("system records"));
    }
    let data = ExportData::new(&project, &state, limits.max_items, limits.max_depth)?;
    let mut output = Xml::new(limits);
    output.start("currentstate", &[])?;
    output.start("properties", &[])?;
    let current = data.settings.get("current_item_id").copied().unwrap_or("1");
    let current: u32 = current
        .parse()
        .map_err(|_| NativeXmlExportError::Invalid("current_item_id is not uint32"))?;
    output.element("iditemcurrent", &current.to_string())?;
    output.end("properties")?;
    if let Some(root) = data.root {
        output.start("systemitems", &[])?;
        data.item(root, &mut output, 0)?;
        output.end("systemitems")?;
    } else {
        output.empty("systemitems", &[])?;
    }
    data.bindings(&mut output)?;
    data.network(&mut output)?;
    data.events(&mut output)?;
    data.variables(&mut output)?;
    output.empty("plugins", &[])?;
    output.end("currentstate")?;
    Ok(NativeXmlExport {
        xml: output.text,
        reference_profile: crate::initialize::REFERENCE_PROFILE.into(),
        items: data.items.len(),
    })
}

fn validate_profile(
    snapshot: &DatabaseSnapshot,
    version: i64,
    tables: &[(&str, &[&str])],
) -> Result<()> {
    if snapshot.user_version != version || snapshot.application_id != 0 {
        return Err(NativeXmlExportError::Unsupported(
            "database version/application identity",
        ));
    }
    if snapshot.tables.len() != tables.len() {
        return Err(NativeXmlExportError::Unsupported(
            "unknown/missing database tables",
        ));
    }
    for (name, columns) in tables {
        if snapshot
            .tables
            .get(*name)
            .is_none_or(|table| table.columns != *columns)
        {
            return Err(NativeXmlExportError::Unsupported(
                "unknown/missing database columns",
            ));
        }
    }
    if snapshot
        .schema
        .iter()
        .any(|object| !matches!(object.kind.as_str(), "table" | "index" | "trigger"))
    {
        return Err(NativeXmlExportError::Unsupported(
            "non-table schema objects",
        ));
    }
    Ok(())
}

fn integer(row: &[SqlValue], column: usize) -> Result<i64> {
    match row.get(column) {
        Some(SqlValue::Integer(value)) => Ok(*value),
        _ => Err(NativeXmlExportError::Invalid("expected INTEGER storage")),
    }
}
fn unsigned(row: &[SqlValue], column: usize) -> Result<u32> {
    u32::try_from(integer(row, column)?)
        .map_err(|_| NativeXmlExportError::Invalid("integer is outside uint32"))
}
fn text(row: &[SqlValue], column: usize) -> Result<&str> {
    match row.get(column) {
        Some(SqlValue::Text(value)) => std::str::from_utf8(value).map_err(|_| {
            NativeXmlExportError::Unsupported("non-UTF8 text needs native binary encoding")
        }),
        _ => Err(NativeXmlExportError::Invalid("expected TEXT storage")),
    }
}
fn optional_text(row: &[SqlValue], column: usize) -> Result<Option<&str>> {
    if matches!(row.get(column), Some(SqlValue::Null)) {
        Ok(None)
    } else {
        text(row, column).map(Some)
    }
}
fn flag(row: &[SqlValue], column: usize) -> Result<bool> {
    match integer(row, column)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(NativeXmlExportError::Unsupported(
            "non-Boolean integer flag",
        )),
    }
}
fn ordered(table: &TableSnapshot) -> Result<Vec<&[SqlValue]>> {
    let mut rows = table
        .rows
        .iter()
        .map(|row| Ok((integer(row, 0)?, row.as_slice())))
        .collect::<Result<Vec<_>>>()?;
    rows.sort_by_key(|(id, _)| *id);
    if rows.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(NativeXmlExportError::Invalid("duplicate SQL row identity"));
    }
    Ok(rows.into_iter().map(|(_, row)| row).collect())
}

struct ExportData<'a> {
    project: &'a DatabaseSnapshot,
    settings: BTreeMap<&'a str, &'a str>,
    items: BTreeMap<u32, &'a [SqlValue]>,
    identities: BTreeSet<u32>,
    children: BTreeMap<u32, Vec<u32>>,
    properties: BTreeMap<u32, Vec<&'a [SqlValue]>>,
    states: BTreeMap<u32, Vec<&'a [SqlValue]>>,
    root: Option<u32>,
}
impl<'a> ExportData<'a> {
    fn new(
        project: &'a DatabaseSnapshot,
        state: &'a DatabaseSnapshot,
        max_items: usize,
        max_depth: usize,
    ) -> Result<Self> {
        let mut settings = BTreeMap::new();
        for row in ordered(&project.tables["project_settings"])? {
            let name = text(row, 1)?;
            let value = text(row, 2)?;
            if settings.insert(name, value).is_some() {
                return Err(NativeXmlExportError::Invalid("duplicate project setting"));
            }
        }
        const SETTINGS: &[&str] = &[
            "project_name",
            "project_info",
            "uuid",
            "project_version",
            "zipcode",
            "latitude",
            "longitude",
            "timezone",
            "city_name",
            "country_code",
            "country_name",
            "cidr_rules",
            "use_24hour_clock",
            "push_settings",
            "sslonly",
            "scale",
            "custom_colors",
            "din_rail_panel",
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
            "current_item_id",
        ];
        if settings.keys().any(|name| !SETTINGS.contains(name)) {
            return Err(NativeXmlExportError::Unsupported("unknown project setting"));
        }
        if settings
            .get("project_info")
            .is_some_and(|value| !value.is_empty())
        {
            return Err(NativeXmlExportError::Unsupported(
                "project_info XML fragments",
            ));
        }
        if settings
            .get("project_name")
            .is_some_and(|value| !value.is_empty())
        {
            return Err(NativeXmlExportError::Unsupported(
                "unrepresented project_name setting",
            ));
        }
        let mut items = BTreeMap::new();
        let mut identities = BTreeSet::new();
        let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        let mut root = None;
        for row in ordered(&project.tables["items"])? {
            let id = unsigned(row, 0)?;
            let parent = unsigned(row, 1)?;
            let kind = integer(row, 3)?;
            if id == 0 || !identities.insert(id) {
                return Err(NativeXmlExportError::Invalid("invalid item identity"));
            }
            text(row, 2)?;
            flag(row, 6)?;
            optional_text(row, 5)?;
            optional_text(row, 7)?;
            optional_text(row, 8)?;
            if id == 100001
                && parent == 0
                && kind == 9
                && text(row, 2)? == "Fake Variable Agent"
                && optional_text(row, 5)?.is_some_and(str::is_empty)
                && integer(row, 4)? == 0
                && flag(row, 6)?
            {
                continue;
            }
            if !matches!(kind, 1..=4 | 6 | 7) {
                return Err(NativeXmlExportError::Unsupported("unmeasured item type"));
            }
            if kind == 1 {
                if parent != 0 || root.replace(id).is_some() {
                    return Err(NativeXmlExportError::Invalid("ambiguous project root"));
                }
            } else if parent == 0 {
                return Err(NativeXmlExportError::Unsupported(
                    "non-project top-level items",
                ));
            }
            items.insert(id, row);
            children.entry(parent).or_default().push(id);
        }
        if items.len() >= max_items {
            return Err(NativeXmlExportError::Limit(
                "items including reserved variable agent",
            ));
        }
        for values in children.values_mut() {
            values.sort_by_key(|id| (integer(items[id], 4).unwrap_or(0), *id));
        }
        for (&id, row) in &items {
            let mut at = id;
            let mut visited = BTreeSet::new();
            loop {
                if !visited.insert(at) {
                    return Err(NativeXmlExportError::Invalid("item parent cycle"));
                }
                if visited.len() > max_depth {
                    return Err(NativeXmlExportError::Limit("item depth"));
                }
                let parent = unsigned(
                    items
                        .get(&at)
                        .ok_or(NativeXmlExportError::Invalid("orphan item"))?,
                    1,
                )?;
                if parent == 0 {
                    break;
                }
                at = parent;
            }
            integer(row, 4)?;
        }
        let mut names = BTreeSet::new();
        let mut properties: BTreeMap<u32, Vec<&'a [SqlValue]>> = BTreeMap::new();
        for row in ordered(&project.tables["item_properties"])? {
            let owner = unsigned(row, 1)?;
            let kind = items.get(&owner).map(|item| integer(item, 3)).transpose()?;
            if !matches!(kind, Some(6 | 7)) {
                return Err(NativeXmlExportError::Unsupported(
                    "properties on unmeasured item profile",
                ));
            }
            let name = text(row, 2)?;
            valid_name(name)?;
            text(row, 3)?;
            if !names.insert((owner, name)) {
                return Err(NativeXmlExportError::Invalid("duplicate item property"));
            }
            properties.entry(owner).or_default().push(row);
        }
        let mut state_names = BTreeSet::new();
        let mut states: BTreeMap<u32, Vec<&'a [SqlValue]>> = BTreeMap::new();
        for row in ordered(&state.tables["item_state"])? {
            let owner = unsigned(row, 1)?;
            let kind = items.get(&owner).map(|item| integer(item, 3)).transpose()?;
            if !matches!(kind, Some(6 | 7)) {
                return Err(NativeXmlExportError::Unsupported(
                    "state on unmeasured item profile",
                ));
            }
            if !state_names.insert((owner, text(row, 2)?)) {
                return Err(NativeXmlExportError::Invalid("duplicate item state"));
            }
            text(row, 3)?;
            states.entry(owner).or_default().push(row);
        }
        Ok(Self {
            project,
            settings,
            items,
            identities,
            children,
            properties,
            states,
            root,
        })
    }
    fn item(&self, id: u32, xml: &mut Xml, depth: usize) -> Result<()> {
        if depth >= xml.limits.max_depth {
            return Err(NativeXmlExportError::Limit("item depth"));
        }
        let row = self.items[&id];
        let kind = integer(row, 3)?;
        let attributes = if kind == 1 {
            vec![
                ("majorversion", "3"),
                ("minorversion", "3"),
                ("buildnumber", "3"),
                ("buildrevision", "660628"),
            ]
        } else {
            vec![]
        };
        xml.start("item", &attributes)?;
        xml.element("id", &id.to_string())?;
        xml.element("name", text(row, 2)?)?;
        xml.element("type", &kind.to_string())?;
        if kind == 1 {
            self.root_data(xml)?;
        } else {
            let properties = self.properties.get(&id).map(Vec::as_slice).unwrap_or(&[]);
            if properties.is_empty() {
                xml.empty("itemdata", &[])?;
            } else {
                xml.start("itemdata", &[])?;
                for property in properties {
                    xml.element(text(property, 2)?, text(property, 3)?)?;
                }
                xml.end("itemdata")?;
            }
        }
        let states = self.states.get(&id).map(Vec::as_slice).unwrap_or(&[]);
        if let Some(default) = states
            .iter()
            .find(|row| matches!(row.get(2),Some(SqlValue::Text(key)) if key==b"[:default:]"))
        {
            xml.element("state", text(default, 3)?)?;
        }
        let values = states
            .iter()
            .filter(|row| !matches!(row.get(2),Some(SqlValue::Text(key)) if key==b"[:default:]"))
            .collect::<Vec<_>>();
        if !values.is_empty() {
            xml.start("state_values", &[])?;
            for value in values {
                xml.start("value", &[("name", text(value, 2)?)])?;
                xml.characters(text(value, 3)?, false)?;
                xml.end("value")?;
            }
            xml.end("state_values")?;
        }
        if let Some(file) = optional_text(row, 5)? {
            if file.is_empty() {
                return Err(NativeXmlExportError::Unsupported(
                    "empty driver file on real item",
                ));
            }
            xml.element("c4i", file)?;
        }
        if let Some(created) = optional_text(row, 7)? {
            xml.element("created_datetime", created)?;
        }
        if !flag(row, 6)? {
            xml.element("enabled", "False")?;
        }
        if let Some(children) = self.children.get(&id) {
            xml.start("subitems", &[])?;
            for child in children {
                self.item(*child, xml, depth + 1)?;
            }
            xml.end("subitems")?;
        }
        xml.end("item")
    }
    fn root_data(&self, xml: &mut Xml) -> Result<()> {
        xml.start("itemdata", &[])?;
        for (name, key, default, kind) in [
            ("uuid", "uuid", "", 0),
            ("project_version", "project_version", "0", 1),
            ("zipcode", "zipcode", "", 0),
            ("latitude", "latitude", "", 0),
            ("longitude", "longitude", "", 0),
            ("timezone", "timezone", "", 0),
            ("city_name", "city_name", "", 0),
            ("country_code", "country_code", "", 0),
            ("country_name", "country_name", "", 0),
            ("cidr_rules", "cidr_rules", "", 0),
            ("use_24hour_clock", "use_24hour_clock", "0", 2),
            ("push_settings", "push_settings", "1", 2),
            ("sslonly", "sslonly", "0", 2),
            ("scale", "scale", "FAHRENHEIT", 0),
            ("custom_colors", "custom_colors", "", 0),
            ("din_rail_c4_panel", "din_rail_panel", "0", 2),
            ("din_rail_arc_fault", "din_rail_arc_fault", "0", 2),
            ("nominal_voltage", "nominal_voltage", "120", 1),
            ("keycap_finish", "keycap_finish", "0", 1),
            ("text_size", "text_size", "0", 1),
            ("text_alignment", "text_alignment", "0", 1),
            ("backlight", "backlight", "000000", 0),
            ("top_on", "top_on", "0000ff", 0),
            ("top_off", "top_off", "000000", 0),
            ("bottom_on", "bottom_on", "000000", 0),
            ("bottom_off", "bottom_off", "0000ff", 0),
            ("toggle_on", "toggle_on", "0000ff", 0),
            ("toggle_off", "toggle_off", "000000", 0),
        ] {
            let value = self.settings.get(key).copied().unwrap_or(default);
            match kind {
                0 => xml.element(name, value)?,
                1 => {
                    let integer: u32 = value.parse().map_err(|_| {
                        NativeXmlExportError::Unsupported("invalid integer project setting")
                    })?;
                    xml.element(name, &integer.to_string())?;
                }
                _ => xml.element(
                    name,
                    match value {
                        "0" => "False",
                        "1" => "True",
                        _ => {
                            return Err(NativeXmlExportError::Unsupported(
                                "invalid Boolean project setting",
                            ));
                        }
                    },
                )?,
            }
        }
        xml.empty("project_info", &[])?;
        xml.end("itemdata")
    }
    fn known(&self, id: u32) -> Result<()> {
        if self.identities.contains(&id) {
            Ok(())
        } else {
            Err(NativeXmlExportError::Invalid("orphan referenced item"))
        }
    }
    fn bindings(&self, xml: &mut Xml) -> Result<()> {
        let bindings = ordered(&self.project.tables["bindings"])?;
        let consumers = ordered(&self.project.tables["bound_consumers"])?;
        let ids = bindings
            .iter()
            .map(|row| integer(row, 0))
            .collect::<Result<BTreeSet<_>>>()?;
        let mut by_binding: BTreeMap<i64, Vec<&[SqlValue]>> = BTreeMap::new();
        for row in consumers {
            let parent = integer(row, 5)?;
            if !ids.contains(&parent) {
                return Err(NativeXmlExportError::Invalid("orphan bound consumer"));
            }
            by_binding.entry(parent).or_default().push(row);
        }
        if bindings.is_empty() {
            return xml.empty("bindings", &[]);
        }
        xml.start("bindings", &[])?;
        for binding in bindings {
            let owner = unsigned(binding, 1)?;
            self.known(owner)?;
            xml.start("boundbinding", &[])?;
            xml.element("deviceid", &owner.to_string())?;
            xml.element("bindingid", &unsigned(binding, 2)?.to_string())?;
            let bound = by_binding
                .get(&integer(binding, 0)?)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            if bound.is_empty() {
                xml.empty("boundconsumers", &[])?;
            } else {
                xml.start("boundconsumers", &[])?;
                for row in bound {
                    let owner = unsigned(row, 1)?;
                    self.known(owner)?;
                    xml.start("bound", &[])?;
                    xml.element("deviceid", &owner.to_string())?;
                    xml.element("bindingid", &unsigned(row, 2)?.to_string())?;
                    xml.element("name", text(row, 3)?)?;
                    let classes = text(row, 4)?;
                    if classes.is_empty() {
                        return Err(NativeXmlExportError::Unsupported("empty bound classes"));
                    }
                    xml.start("boundclasses", &[])?;
                    xml.element("boundclass", classes)?;
                    xml.end("boundclasses")?;
                    xml.end("bound")?;
                }
                xml.end("boundconsumers")?;
            }
            xml.end("boundbinding")?;
        }
        xml.end("bindings")
    }
    fn network(&self, xml: &mut Xml) -> Result<()> {
        let rows = ordered(&self.project.tables["network_bindings"])?;
        if rows.is_empty() {
            return xml.empty("networkbindings", &[]);
        }
        xml.start("networkbindings", &[])?;
        for row in rows {
            let owner = unsigned(row, 1)?;
            self.known(owner)?;
            let kind = unsigned(row, 3)?;
            if !(1..=3).contains(&kind) {
                return Err(NativeXmlExportError::Unsupported(
                    "unmeasured network address type",
                ));
            }
            xml.start("networkbinding", &[])?;
            xml.element("deviceid", &owner.to_string())?;
            xml.element("networkbindingid", &unsigned(row, 2)?.to_string())?;
            xml.element("addresstype", &kind.to_string())?;
            xml.element("addr", text(row, 6)?)?;
            xml.element("uuid", text(row, 5)?)?;
            xml.element("ssdptype", text(row, 4)?)?;
            xml.element("status", "offline")?;
            xml.end("networkbinding")?;
        }
        xml.end("networkbindings")
    }
    fn events(&self, xml: &mut Xml) -> Result<()> {
        let rows = ordered(&self.project.tables["events"])?;
        if rows.is_empty() {
            return xml.empty("event_mgr", &[]);
        }
        xml.start("event_mgr", &[])?;
        for row in rows {
            let owner = unsigned(row, 1)?;
            self.known(owner)?;
            xml.start("event", &[])?;
            xml.element("deviceid", &owner.to_string())?;
            xml.element("eventid", &unsigned(row, 2)?.to_string())?;
            xml.end("event")?;
        }
        xml.end("event_mgr")
    }
    fn variables(&self, xml: &mut Xml) -> Result<()> {
        let rows = ordered(&self.project.tables["variables"])?;
        if rows.is_empty() {
            return xml.empty("variables", &[]);
        }
        xml.start("variables", &[])?;
        for row in rows {
            let owner = unsigned(row, 1)?;
            self.known(owner)?;
            let id = unsigned(row, 2)?.to_string();
            let owner = owner.to_string();
            let kind = unsigned(row, 5)?.to_string();
            let readonly = if flag(row, 6)? { "1" } else { "0" };
            let hidden = if flag(row, 7)? { "1" } else { "0" };
            xml.start(
                "variable",
                &[
                    ("deviceid", &owner),
                    ("variableid", &id),
                    ("name", text(row, 3)?),
                    ("type", &kind),
                    ("readonly", readonly),
                    ("hidden", hidden),
                    ("description", text(row, 8)?),
                ],
            )?;
            xml.characters(text(row, 4)?, false)?;
            xml.end("variable")?;
        }
        xml.end("variables")
    }
}

fn valid_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 255 || name.contains(':') {
        return Err(NativeXmlExportError::Unsupported(
            "invalid or unsupported XML property name",
        ));
    }
    // Validate the complete unprefixed XML name using the same XML parser as
    // import. Comparing the parsed name and rejecting attributes prevents a
    // crafted string from injecting a different element shape into the wrapper.
    let wrapper = format!("<{name}/>");
    let document = roxmltree::Document::parse(&wrapper).map_err(|_| {
        NativeXmlExportError::Unsupported("invalid or unsupported XML property name")
    })?;
    let root = document.root_element();
    if root.tag_name().name() != name
        || root.tag_name().namespace().is_some()
        || root.attributes().len() != 0
        || root.namespaces().len() != 0
    {
        return Err(NativeXmlExportError::Unsupported(
            "invalid or unsupported XML property name",
        ));
    }
    Ok(())
}
struct Xml {
    text: String,
    limits: NativeXmlLimits,
    nodes: u32,
    depth: usize,
}
impl Xml {
    fn new(limits: NativeXmlLimits) -> Self {
        Self {
            text: String::new(),
            limits,
            nodes: 1,
            depth: 0,
        }
    }
    fn raw(&mut self, value: &str) -> Result<()> {
        if value.len() > self.limits.max_bytes.saturating_sub(self.text.len()) {
            return Err(NativeXmlExportError::Limit("output bytes"));
        }
        self.text.push_str(value);
        Ok(())
    }
    fn node(&mut self) -> Result<()> {
        self.nodes = self
            .nodes
            .checked_add(1)
            .filter(|count| *count <= self.limits.max_nodes)
            .ok_or(NativeXmlExportError::Limit("XML nodes"))?;
        Ok(())
    }
    fn start(&mut self, name: &str, attrs: &[(&str, &str)]) -> Result<()> {
        self.node()?;
        if self.depth >= self.limits.max_depth {
            return Err(NativeXmlExportError::Limit("XML depth"));
        }
        self.depth += 1;
        self.raw("<")?;
        self.raw(name)?;
        for (name, value) in attrs {
            self.raw(" ")?;
            self.raw(name)?;
            self.raw("=\"")?;
            self.characters(value, true)?;
            self.raw("\"")?;
        }
        self.raw(">")
    }
    fn end(&mut self, name: &str) -> Result<()> {
        self.depth -= 1;
        self.raw("</")?;
        self.raw(name)?;
        self.raw(">")
    }
    fn empty(&mut self, name: &str, attrs: &[(&str, &str)]) -> Result<()> {
        self.start(name, attrs)?;
        self.text.pop();
        self.raw("/>")?;
        self.depth -= 1;
        Ok(())
    }
    fn element(&mut self, name: &str, value: &str) -> Result<()> {
        self.start(name, &[])?;
        self.characters(value, false)?;
        self.end(name)
    }
    fn characters(&mut self, value: &str, attribute: bool) -> Result<()> {
        if !attribute && !value.is_empty() {
            self.node()?;
        }
        for character in value.chars() {
            match character {
                '&' => self.raw("&amp;")?,
                '<' => self.raw("&lt;")?,
                '>' => self.raw("&gt;")?,
                '"' if attribute => self.raw("&quot;")?,
                '\r' => self.raw("&#13;")?,
                '\n' if attribute => self.raw("&#10;")?,
                '\t' if attribute => self.raw("&#9;")?,
                value if matches!(value,'\t'|'\n'|'\u{20}'..='\u{d7ff}'|'\u{e000}'..='\u{fffd}'|'\u{10000}'..='\u{10ffff}') =>
                {
                    let mut bytes = [0; 4];
                    self.raw(value.encode_utf8(&mut bytes))?;
                }
                _ => {
                    return Err(NativeXmlExportError::Unsupported(
                        "text needs native binary XML encoding",
                    ));
                }
            }
        }
        Ok(())
    }
}
