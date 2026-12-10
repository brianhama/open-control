//! Bounded import of the native `currentstate` XML projection.
//!
//! This is deliberately separate from a complete database backup. Unknown
//! sections, programming bodies, binary state, plugins and unmeasured nested
//! item data fail before any destination is created. Input never executes a
//! driver, programming, shell command or external entity. The native profile
//! and finite differential fixtures are documented in NATIVE_XML.md.
use crate::initialize::{self, NativeProfilePaths};
use roxmltree::Node;
use rusqlite::{Connection, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Cursor, Read, Write},
    path::{Component, Path, PathBuf},
};
use thiserror::Error;

pub const IMPORT_MARKER: &str = "imported.c4state";

#[derive(Clone, Copy, Debug)]
pub struct NativeXmlLimits {
    pub max_bytes: usize,
    pub max_nodes: u32,
    pub max_depth: usize,
    pub max_items: usize,
}
impl Default for NativeXmlLimits {
    fn default() -> Self {
        Self {
            max_bytes: 16 << 20,
            max_nodes: 500_000,
            max_depth: 64,
            max_items: 100_000,
        }
    }
}
impl NativeXmlLimits {
    pub(crate) fn validate(self) -> Result<()> {
        if !(1..=64 << 20).contains(&self.max_bytes)
            || !(1..=1_000_000).contains(&self.max_nodes)
            || !(1..=128).contains(&self.max_depth)
            || !(1..=100_000).contains(&self.max_items)
        {
            return Err(NativeXmlError::Invalid("invalid native XML limits"));
        }
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum NativeXmlError {
    #[error("invalid native project XML: {0}")]
    Invalid(&'static str),
    #[error("native XML behavior is not implemented: {0}")]
    Unsupported(&'static str),
    #[error("native XML limit exceeded: {0}")]
    Limit(&'static str),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Initialize(#[from] initialize::InitializationError),
    #[error(
        "native XML publication failed at {directory}; inspect its completion marker: {source}"
    )]
    Publication {
        directory: PathBuf,
        #[source]
        source: std::io::Error,
    },
}
pub type Result<T> = std::result::Result<T, NativeXmlError>;

#[derive(Clone, Debug, Serialize)]
pub struct NativeXmlSummary {
    /// Includes the reserved variable agent materialized by native import.
    pub items: usize,
    pub variables: usize,
    pub bindings: usize,
    pub consumers: usize,
    pub network_bindings: usize,
    pub events: usize,
    pub state_values: usize,
}
#[derive(Clone, Debug, Serialize)]
pub struct NativeXmlImport {
    pub reference_profile: String,
    pub directory: PathBuf,
    pub paths: NativeProfilePaths,
    pub completion_marker: PathBuf,
    pub source_sha256: String,
    pub summary: NativeXmlSummary,
}

#[derive(Clone, Debug, Serialize)]
pub struct NativeC4pImport {
    pub archive_sha256: String,
    pub archive_bytes: usize,
    pub member: String,
    /// Its source_sha256 identifies the decoded XML projection, not the ZIP.
    pub project: NativeXmlImport,
}

pub fn import_native_c4p(
    bytes: &[u8],
    directory: impl AsRef<Path>,
    limits: NativeXmlLimits,
) -> Result<NativeC4pImport> {
    limits.validate()?;
    if bytes.len() > limits.max_bytes {
        return Err(NativeXmlError::Limit("compressed archive bytes"));
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| NativeXmlError::Invalid("C4P ZIP structure"))?;
    if archive.len() != 1 {
        return Err(NativeXmlError::Unsupported(
            "C4P must contain only project.xml",
        ));
    }
    let member = archive
        .by_index(0)
        .map_err(|_| NativeXmlError::Invalid("C4P member header or encryption"))?;
    if member.name() != "project.xml"
        || member.is_dir()
        || member.is_symlink()
        || member.encrypted()
        || member.compression() != zip::CompressionMethod::Deflated
        || member
            .unix_mode()
            .is_some_and(|mode| !matches!(mode & 0o170000, 0 | 0o100000))
    {
        return Err(NativeXmlError::Unsupported(
            "C4P member name/type/compression/encryption",
        ));
    }
    let size = member.size();
    if size > limits.max_bytes as u64 {
        return Err(NativeXmlError::Limit("decoded archive member bytes"));
    }
    let mut xml = Vec::new();
    member
        .take(limits.max_bytes as u64 + 1)
        .read_to_end(&mut xml)?;
    if xml.len() > limits.max_bytes || xml.len() as u64 != size {
        return Err(NativeXmlError::Invalid("decoded C4P member size"));
    }
    let xml = std::str::from_utf8(&xml)
        .map_err(|_| NativeXmlError::Invalid("C4P project.xml must be UTF-8"))?;
    let project = import_native_xml(xml, directory, limits)?;
    Ok(NativeC4pImport {
        archive_sha256: format!("{:x}", Sha256::digest(bytes)),
        archive_bytes: bytes.len(),
        member: "project.xml".into(),
        project,
    })
}
#[derive(Debug)]
struct Item {
    id: i64,
    parent: i64,
    name: String,
    kind: i64,
    position: i64,
    driver: Option<String>,
    enabled: bool,
    created: Option<String>,
    properties: Vec<(String, String)>,
}
#[derive(Debug)]
struct Variable {
    device: i64,
    id: i64,
    name: String,
    value: String,
    kind: i64,
    readonly: bool,
    hidden: bool,
    description: String,
}
#[derive(Debug)]
struct Binding {
    device: i64,
    id: i64,
    consumers: Vec<(i64, i64, String, String)>,
}
#[derive(Debug)]
struct NetworkBinding {
    device: i64,
    id: i64,
    address_type: i64,
    ssdp: String,
    uuid: String,
    address: String,
}
#[derive(Debug)]
pub struct NativeXmlDocument {
    items: Vec<Item>,
    settings: Vec<(String, String)>,
    current_id: i64,
    variables: Vec<Variable>,
    bindings: Vec<Binding>,
    network: Vec<NetworkBinding>,
    events: Vec<(i64, i64)>,
    state: Vec<(i64, String, String)>,
    source_sha256: String,
}

fn children<'a, 'b>(node: Node<'a, 'b>) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children().filter(Node::is_element)
}
fn attributes(node: Node<'_, '_>, allowed: &[&str]) -> Result<()> {
    if node.attributes().any(|a| !allowed.contains(&a.name())) {
        return Err(NativeXmlError::Unsupported("unknown attributes"));
    }
    Ok(())
}
fn only(node: Node<'_, '_>, allowed: &[&str]) -> Result<()> {
    structural(node)?;
    if children(node).any(|n| !allowed.contains(&n.tag_name().name())) {
        return Err(NativeXmlError::Unsupported("unknown child element"));
    }
    Ok(())
}
fn structural(node: Node<'_, '_>) -> Result<()> {
    if node
        .children()
        .filter(Node::is_text)
        .any(|n| n.text().is_some_and(|value| !value.trim().is_empty()))
    {
        return Err(NativeXmlError::Unsupported(
            "text in a structural container",
        ));
    }
    Ok(())
}
fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Result<Option<Node<'a, 'b>>> {
    let mut found = children(node).filter(|n| n.tag_name().name() == name);
    let result = found.next();
    if found.next().is_some() {
        return Err(NativeXmlError::Invalid("duplicate scalar element"));
    }
    Ok(result)
}
fn required<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Result<Node<'a, 'b>> {
    child(node, name)?.ok_or(NativeXmlError::Invalid("missing required element"))
}
fn text(node: Node<'_, '_>) -> Result<String> {
    attributes(node, &[])?;
    if children(node).next().is_some() {
        return Err(NativeXmlError::Unsupported("nested scalar content"));
    }
    Ok(node
        .children()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .collect())
}
fn field(node: Node<'_, '_>, name: &str) -> Result<String> {
    text(required(node, name)?)
}
fn optional_field(node: Node<'_, '_>, name: &str) -> Result<Option<String>> {
    child(node, name)?.map(text).transpose()
}
fn number(value: &str) -> Result<i64> {
    value
        .parse::<u32>()
        .map(i64::from)
        .map_err(|_| NativeXmlError::Invalid("unsigned numeric field"))
}
fn integer(node: Node<'_, '_>, name: &str) -> Result<i64> {
    number(&field(node, name)?)
}
fn boolean(value: &str) -> Result<bool> {
    match value {
        "1" | "True" | "true" => Ok(true),
        "0" | "False" | "false" => Ok(false),
        _ => Err(NativeXmlError::Invalid("boolean field")),
    }
}
fn attr(node: Node<'_, '_>, name: &str) -> Result<String> {
    node.attribute(name)
        .map(str::to_owned)
        .ok_or(NativeXmlError::Invalid("missing required attribute"))
}

const SETTINGS: &[(&str, &str, &str)] = &[
    ("project_name", "project_name", ""),
    ("project_info", "project_info", ""),
    ("uuid", "uuid", ""),
    ("project_version", "project_version", "0"),
    ("zipcode", "zipcode", ""),
    ("latitude", "latitude", ""),
    ("longitude", "longitude", ""),
    ("timezone", "timezone", ""),
    ("country_code", "country_code", ""),
    ("country_name", "country_name", ""),
    ("city_name", "city_name", ""),
    ("use_24hour_clock", "use_24hour_clock", "0"),
    ("push_settings", "push_settings", "1"),
    ("sslonly", "sslonly", "0"),
    ("cidr_rules", "cidr_rules", ""),
    ("scale", "scale", "FAHRENHEIT"),
    ("custom_colors", "custom_colors", ""),
    ("din_rail_panel", "din_rail_c4_panel", "0"),
    ("din_rail_arc_fault", "din_rail_arc_fault", "0"),
    ("nominal_voltage", "nominal_voltage", "120"),
    ("keycap_finish", "keycap_finish", "0"),
    ("text_size", "text_size", "0"),
    ("text_alignment", "text_alignment", "0"),
    ("backlight", "backlight", "000000"),
    ("top_on", "top_on", "0000ff"),
    ("top_off", "top_off", "000000"),
    ("bottom_on", "bottom_on", "000000"),
    ("bottom_off", "bottom_off", "0000ff"),
    ("toggle_on", "toggle_on", "0000ff"),
    ("toggle_off", "toggle_off", "000000"),
];
const BOOLEAN_SETTINGS: &[&str] = &[
    "use_24hour_clock",
    "push_settings",
    "sslonly",
    "din_rail_panel",
    "din_rail_arc_fault",
];

impl NativeXmlDocument {
    pub fn parse(xml: &str, limits: NativeXmlLimits) -> Result<Self> {
        limits.validate()?;
        if xml.len() > limits.max_bytes {
            return Err(NativeXmlError::Limit("input bytes"));
        }
        let document = roxmltree::Document::parse_with_options(
            xml,
            roxmltree::ParsingOptions {
                nodes_limit: limits.max_nodes,
                ..Default::default()
            },
        )
        .map_err(|_| NativeXmlError::Invalid("XML parse failure or node limit"))?;
        for node in document.descendants().filter(Node::is_element) {
            if node.ancestors().count() > limits.max_depth + 1 {
                return Err(NativeXmlError::Limit("element depth"));
            }
            if node.tag_name().namespace().is_some()
                || node.namespaces().len() != 0
                || node.attributes().any(|a| a.namespace().is_some())
            {
                return Err(NativeXmlError::Unsupported("namespaced elements"));
            }
        }
        let root = document.root_element();
        if root.tag_name().name() != "currentstate" {
            return Err(NativeXmlError::Invalid("expected currentstate root"));
        }
        attributes(root, &[])?;
        let sections = [
            "properties",
            "systemitems",
            "bindings",
            "networkbindings",
            "event_mgr",
            "variables",
            "plugins",
        ];
        only(root, &sections)?;
        for name in sections {
            attributes(required(root, name)?, &[])?;
        }
        let properties = required(root, "properties")?;
        only(properties, &["iditemcurrent"])?;
        let current_id = integer(properties, "iditemcurrent")?;
        let mut result = Self {
            items: vec![],
            settings: vec![],
            current_id,
            variables: vec![],
            bindings: vec![],
            network: vec![],
            events: vec![],
            state: vec![],
            source_sha256: format!("{:x}", Sha256::digest(xml.as_bytes())),
        };
        let roots = required(root, "systemitems")?;
        only(roots, &["item"])?;
        if children(roots).count() > 1 {
            return Err(NativeXmlError::Unsupported("multiple top-level items"));
        }
        for node in children(roots) {
            result.parse_item(node, 0, 0, limits)?;
        }
        if result.items.len() >= limits.max_items {
            return Err(NativeXmlError::Limit(
                "items including reserved variable agent",
            ));
        }
        let mut ids = BTreeSet::from([100001]);
        for item in &result.items {
            if item.id == 0 || !ids.insert(item.id) {
                return Err(NativeXmlError::Invalid(
                    "duplicate or reserved item identity",
                ));
            }
        }
        if result.items.iter().filter(|item| item.kind == 1).count() > 1 {
            return Err(NativeXmlError::Unsupported("multiple project roots"));
        }
        let variables = required(root, "variables")?;
        only(variables, &["variable"])?;
        let mut variable_ids = BTreeSet::new();
        for node in children(variables) {
            attributes(
                node,
                &[
                    "deviceid",
                    "variableid",
                    "name",
                    "type",
                    "readonly",
                    "hidden",
                    "description",
                ],
            )?;
            if children(node).next().is_some() {
                return Err(NativeXmlError::Unsupported("nested variable value"));
            }
            let variable = Variable {
                device: number(&attr(node, "deviceid")?)?,
                id: number(&attr(node, "variableid")?)?,
                name: attr(node, "name")?,
                value: node
                    .children()
                    .filter(Node::is_text)
                    .filter_map(|n| n.text())
                    .collect(),
                kind: number(&attr(node, "type")?)?,
                readonly: boolean(&attr(node, "readonly")?)?,
                hidden: boolean(&attr(node, "hidden")?)?,
                description: attr(node, "description")?,
            };
            if !ids.contains(&variable.device)
                || !variable_ids.insert((variable.device, variable.id, variable.name.clone()))
            {
                return Err(NativeXmlError::Invalid("variable identity or owner"));
            }
            result.variables.push(variable);
        }
        let bindings = required(root, "bindings")?;
        only(bindings, &["boundbinding"])?;
        let mut binding_ids = BTreeSet::new();
        for node in children(bindings) {
            attributes(node, &[])?;
            only(node, &["deviceid", "bindingid", "boundconsumers"])?;
            let mut binding = Binding {
                device: integer(node, "deviceid")?,
                id: integer(node, "bindingid")?,
                consumers: vec![],
            };
            if !ids.contains(&binding.device) || !binding_ids.insert((binding.device, binding.id)) {
                return Err(NativeXmlError::Invalid("binding identity or owner"));
            }
            let consumers = required(node, "boundconsumers")?;
            attributes(consumers, &[])?;
            only(consumers, &["bound"])?;
            for consumer in children(consumers) {
                attributes(consumer, &[])?;
                only(consumer, &["deviceid", "bindingid", "name", "boundclasses"])?;
                let device = integer(consumer, "deviceid")?;
                if !ids.contains(&device) {
                    return Err(NativeXmlError::Invalid("consumer owner"));
                }
                let classes = required(consumer, "boundclasses")?;
                attributes(classes, &[])?;
                only(classes, &["boundclass"])?;
                let classes: Vec<_> = children(classes).map(text).collect::<Result<_>>()?;
                if classes.len() != 1 {
                    return Err(NativeXmlError::Unsupported(
                        "multiple or missing bound classes",
                    ));
                }
                binding.consumers.push((
                    device,
                    integer(consumer, "bindingid")?,
                    field(consumer, "name")?,
                    classes[0].clone(),
                ));
            }
            result.bindings.push(binding);
        }
        let network = required(root, "networkbindings")?;
        only(network, &["networkbinding"])?;
        let mut network_ids = BTreeSet::new();
        for node in children(network) {
            attributes(node, &[])?;
            only(
                node,
                &[
                    "deviceid",
                    "networkbindingid",
                    "addresstype",
                    "addr",
                    "uuid",
                    "ssdptype",
                    "status",
                ],
            )?;
            let binding = NetworkBinding {
                device: integer(node, "deviceid")?,
                id: integer(node, "networkbindingid")?,
                address_type: integer(node, "addresstype")?,
                ssdp: field(node, "ssdptype")?,
                uuid: field(node, "uuid")?,
                address: field(node, "addr")?,
            };
            if !(1..=3).contains(&binding.address_type) {
                return Err(NativeXmlError::Unsupported("network address type"));
            }
            if !ids.contains(&binding.device) || !network_ids.insert((binding.device, binding.id)) {
                return Err(NativeXmlError::Invalid("network binding identity or owner"));
            }
            if optional_field(node, "status")?.is_some_and(|v| v != "offline") {
                return Err(NativeXmlError::Unsupported("online network binding status"));
            }
            result.network.push(binding);
        }
        let events = required(root, "event_mgr")?;
        only(events, &["event"])?;
        let mut event_ids = BTreeSet::new();
        for node in children(events) {
            attributes(node, &[])?;
            only(node, &["deviceid", "eventid"])?;
            let event = (integer(node, "deviceid")?, integer(node, "eventid")?);
            if !ids.contains(&event.0) || !event_ids.insert(event) {
                return Err(NativeXmlError::Invalid("event identity or owner"));
            }
            result.events.push(event);
        }
        only(required(root, "plugins")?, &[])?;
        Ok(result)
    }

    fn parse_item(
        &mut self,
        node: Node<'_, '_>,
        parent: i64,
        position: i64,
        limits: NativeXmlLimits,
    ) -> Result<()> {
        if self.items.len() >= limits.max_items {
            return Err(NativeXmlError::Limit("items"));
        }
        attributes(
            node,
            &[
                "majorversion",
                "minorversion",
                "buildnumber",
                "buildrevision",
            ],
        )?;
        only(
            node,
            &[
                "id",
                "name",
                "type",
                "itemdata",
                "state",
                "state_values",
                "c4i",
                "enabled",
                "created_datetime",
                "subitems",
            ],
        )?;
        let kind = integer(node, "type")?;
        if ![1, 2, 3, 4, 6, 7].contains(&kind) {
            return Err(NativeXmlError::Unsupported("item type"));
        }
        if kind == 1 && parent != 0 {
            return Err(NativeXmlError::Invalid("nested project root"));
        }
        if kind != 1 && parent == 0 {
            return Err(NativeXmlError::Unsupported("non-project top-level item"));
        }
        if kind == 1 {
            for (name, value) in [
                ("majorversion", "3"),
                ("minorversion", "3"),
                ("buildnumber", "3"),
                ("buildrevision", "660628"),
            ] {
                if node.attribute(name) != Some(value) {
                    return Err(NativeXmlError::Unsupported("project version metadata"));
                }
            }
        } else if node.attributes().len() != 0 {
            return Err(NativeXmlError::Unsupported(
                "version metadata on non-project item",
            ));
        }
        let id = integer(node, "id")?;
        let data = required(node, "itemdata")?;
        attributes(data, &[])?;
        structural(data)?;
        let mut properties = vec![];
        if kind == 1 {
            let mut values = BTreeMap::new();
            for property in children(data) {
                let name = property.tag_name().name();
                if !SETTINGS.iter().any(|(_, tag, _)| *tag == name)
                    || values.insert(name, text(property)?).is_some()
                {
                    return Err(NativeXmlError::Unsupported("root item data"));
                }
            }
            for &(name, tag, default) in SETTINGS {
                let mut value = values.get(tag).cloned().unwrap_or_else(|| default.into());
                if BOOLEAN_SETTINGS.contains(&name) {
                    value = if values.contains_key(tag) {
                        i32::from(boolean(&value)?).to_string()
                    } else {
                        default.into()
                    };
                }
                if ["project_info", "project_name"].contains(&name) && !value.is_empty() {
                    return Err(NativeXmlError::Unsupported(
                        "nonempty project info/name setting",
                    ));
                }
                if [
                    "project_version",
                    "nominal_voltage",
                    "keycap_finish",
                    "text_size",
                    "text_alignment",
                ]
                .contains(&name)
                {
                    value = number(&value)?.to_string();
                }
                self.settings.push((name.into(), value));
            }
        } else if matches!(kind, 2..=4) {
            if children(data).next().is_some() {
                return Err(NativeXmlError::Unsupported("folder item data"));
            }
        } else {
            let mut names = BTreeSet::new();
            for property in children(data) {
                let name = property.tag_name().name().to_owned();
                if name.len() > 255 || name.contains(':') {
                    return Err(NativeXmlError::Unsupported("item property element name"));
                }
                if !names.insert(name.clone()) {
                    return Err(NativeXmlError::Invalid("duplicate item property"));
                }
                properties.push((name, text(property)?));
            }
        }
        let driver = optional_field(node, "c4i")?;
        if matches!(kind, 1..=4) && driver.is_some() {
            return Err(NativeXmlError::Unsupported(
                "driver reference on project/folder item",
            ));
        }
        if matches!(kind, 6 | 7) && driver.as_deref().is_none_or(str::is_empty) {
            return Err(NativeXmlError::Unsupported(
                "missing/empty driver reference",
            ));
        }
        if matches!(kind, 1..=4)
            && (child(node, "state")?.is_some() || child(node, "state_values")?.is_some())
        {
            return Err(NativeXmlError::Unsupported("state on project/folder item"));
        }
        self.items.push(Item {
            id,
            parent,
            name: field(node, "name")?,
            kind,
            position,
            driver,
            enabled: optional_field(node, "enabled")?
                .map(|v| boolean(&v))
                .transpose()?
                .unwrap_or(true),
            created: optional_field(node, "created_datetime")?,
            properties,
        });
        if let Some(state) = child(node, "state")? {
            self.state.push((id, "[:default:]".into(), text(state)?));
        }
        if let Some(states) = child(node, "state_values")? {
            attributes(states, &[])?;
            only(states, &["value"])?;
            for state in children(states) {
                attributes(state, &["name"])?;
                if children(state).next().is_some() {
                    return Err(NativeXmlError::Unsupported("nested state value"));
                }
                self.state.push((
                    id,
                    attr(state, "name")?,
                    state
                        .children()
                        .filter(Node::is_text)
                        .filter_map(|n| n.text())
                        .collect(),
                ));
            }
        }
        if let Some(subitems) = child(node, "subitems")? {
            attributes(subitems, &[])?;
            only(subitems, &["item"])?;
            for (index, item) in children(subitems).enumerate() {
                self.parse_item(item, id, index as i64 * 2 + 1, limits)?;
            }
        }
        Ok(())
    }

    pub fn summary(&self) -> NativeXmlSummary {
        NativeXmlSummary {
            items: self.items.len() + 1,
            variables: self.variables.len(),
            bindings: self.bindings.len(),
            consumers: self.bindings.iter().map(|v| v.consumers.len()).sum(),
            network_bindings: self.network.len(),
            events: self.events.len(),
            state_values: self.state.len(),
        }
    }

    fn populate(&self, paths: &NativeProfilePaths) -> Result<()> {
        let mut project = Connection::open(&paths.project)?;
        let mut state = Connection::open(&paths.state)?;
        let mut system = Connection::open(&paths.system)?;
        for connection in [&project, &state, &system] {
            connection.execute_batch(
                "PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;",
            )?;
        }
        let p = project.transaction()?;
        let s = state.transaction()?;
        let y = system.transaction()?;

        p.execute("INSERT INTO items(id,parent_id,name,type,position,driver_file,enabled,created_datetime) VALUES(100001,0,'Fake Variable Agent',9,0,'',1,strftime('%Y-%m-%dT%H:%M:%SZ','now'))",[])?;
        for item in &self.items {
            p.execute("INSERT INTO items(id,parent_id,name,type,position,driver_file,enabled,created_datetime) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",params![item.id,item.parent,item.name,item.kind,item.position,item.driver,i32::from(item.enabled),item.created])?;
            for (name, value) in &item.properties {
                p.execute(
                    "INSERT INTO item_properties(item_id,name,value) VALUES(?1,?2,?3)",
                    params![item.id, name, value],
                )?;
            }
        }
        for (name, value) in &self.settings {
            p.execute(
                "INSERT INTO project_settings(name,value) VALUES(?1,?2)",
                params![name, value],
            )?;
        }
        for binding in &self.bindings {
            p.execute(
                "INSERT INTO bindings(item_id,binding_id) VALUES(?1,?2)",
                params![binding.device, binding.id],
            )?;
            let row = p.last_insert_rowid();
            for (device, id, name, classes) in &binding.consumers {
                p.execute("INSERT INTO bound_consumers(item_id,binding_id,name,bound_classes,parent_id) VALUES(?1,?2,?3,?4,?5)",params![device,id,name,classes,row])?;
            }
        }
        for binding in &self.network {
            p.execute("INSERT INTO network_bindings(item_id,binding_id,address_type,ssdp_type,uuid,address) VALUES(?1,?2,?3,?4,?5,?6)",params![binding.device,binding.id,binding.address_type,binding.ssdp,binding.uuid,binding.address])?;
        }
        for variable in &self.variables {
            p.execute("INSERT INTO variables(item_id,variable_id,name,value,type,readonly,hidden,description) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",params![variable.device,variable.id,variable.name,variable.value,variable.kind,i32::from(variable.readonly),i32::from(variable.hidden),variable.description])?;
        }
        for (device, id) in &self.events {
            p.execute(
                "INSERT INTO events(item_id,event_id) VALUES(?1,?2)",
                params![device, id],
            )?;
        }
        let mut states = BTreeSet::new();
        for (id, name, value) in &self.state {
            if !states.insert((id, name)) {
                return Err(NativeXmlError::Invalid("duplicate state identity"));
            }
            s.execute(
                "INSERT INTO item_state(item_id,name,value) VALUES(?1,?2,?3)",
                params![id, name, value],
            )?;
        }
        p.execute(
            "INSERT INTO project_settings(name,value) VALUES('current_item_id',?1)",
            [self.current_id.to_string()],
        )?;
        p.commit()?;
        s.commit()?;
        y.commit()?;
        Ok(())
    }
}

/// Import only the supported projection into a new private directory.
/// All parsing and database population complete in staging. Existing paths are
/// never overwritten. The marker is installed last; publication failure may
/// leave an incomplete new directory. Keep the destination parent quiescent.
pub fn import_native_xml(
    xml: &str,
    directory: impl AsRef<Path>,
    limits: NativeXmlLimits,
) -> Result<NativeXmlImport> {
    let document = NativeXmlDocument::parse(xml, limits)?;
    let directory = directory.as_ref();
    if !directory.is_absolute()
        || directory.file_name().is_none()
        || directory
            .components()
            .any(|v| matches!(v, Component::ParentDir | Component::CurDir))
    {
        return Err(NativeXmlError::Invalid(
            "destination must be an absolute new directory",
        ));
    }
    let parent = directory
        .parent()
        .ok_or(NativeXmlError::Invalid("destination parent"))?;
    // Reject symlinks in every existing ancestor, as the initializer does.
    let mut current = PathBuf::new();
    for component in parent.components() {
        current.push(component.as_os_str());
        if fs::symlink_metadata(&current)?.file_type().is_symlink() {
            return Err(NativeXmlError::Invalid("symbolic-link ancestor"));
        }
    }
    if fs::symlink_metadata(directory).is_ok() {
        return Err(NativeXmlError::Invalid("destination already exists"));
    }
    let staging = tempfile::Builder::new()
        .prefix(".c4-native-xml-")
        .tempdir_in(parent)?;
    let profile = initialize::create_native_profile(staging.path().join("state"))?;
    document.populate(&profile.paths)?;
    fs::remove_file(profile.completion_marker)?;
    let result = NativeXmlImport {
        reference_profile: initialize::REFERENCE_PROFILE.into(),
        directory: directory.into(),
        paths: NativeProfilePaths {
            project: directory.join("project.db"),
            state: directory.join("state.db"),
            system: directory.join("system.db"),
        },
        completion_marker: directory.join(IMPORT_MARKER),
        source_sha256: document.source_sha256.clone(),
        summary: document.summary(),
    };
    let marker = profile.directory.join(IMPORT_MARKER);
    {
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&marker)?;
        // A completion marker is intentionally metadata-only, with no imported
        // property, variable, state or credential values.
        writeln!(
            file,
            "OpenControl native XML import\nprofile={}\nsource_sha256={}\nitems={}",
            result.reference_profile, result.source_sha256, result.summary.items
        )?;
        file.sync_all()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o600))?;
        fs::DirBuilder::new().mode(0o700).create(directory)?;
    }
    #[cfg(not(unix))]
    return Err(NativeXmlError::Unsupported(
        "private Unix publication permissions",
    ));
    let publish = (|| -> std::io::Result<()> {
        for name in ["project.db", "state.db", "system.db", IMPORT_MARKER] {
            let source = profile.directory.join(name);
            fs::File::open(&source)?.sync_all()?;
            fs::hard_link(source, directory.join(name))?;
        }
        fs::File::open(directory)?.sync_all()?;
        Ok(())
    })();
    publish.map_err(|source| NativeXmlError::Publication {
        directory: directory.into(),
        source,
    })?;
    Ok(result)
}
