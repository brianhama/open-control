use crate::{Message, MessageError};

#[derive(Debug, Clone, PartialEq)]
pub enum Scalar {
    String(String),
    Integer(i64),
    Unsigned(u64),
    Bool(bool),
    /// XML attribute uses 0/1; JSON retains a Boolean (variable flags).
    Flag(bool),
}

impl From<&str> for Scalar {
    fn from(value: &str) -> Self {
        Self::String(value.into())
    }
}
impl From<String> for Scalar {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}
impl From<i64> for Scalar {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}
impl From<u64> for Scalar {
    fn from(value: u64) -> Self {
        Self::Unsigned(value)
    }
}
impl From<bool> for Scalar {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// JSON uses the supplied field key; XML writes the scalar directly.
    Text {
        key: String,
        value: Scalar,
    },
    Element(Element),
    /// XML array items are repeated children; JSON keeps an actual array.
    Array {
        name: String,
        items: Vec<Node>,
    },
    /// Opaque XML inside a named field; JSON exposes its inner source as `xml`.
    XmlFragment {
        name: String,
        xml: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, Scalar)>,
    pub children: Vec<Node>,

    pub json_attribute_prefix: bool,
}

impl Element {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            attributes: vec![],
            children: vec![],
            json_attribute_prefix: true,
        }
    }
    pub fn text(name: impl Into<String>, value: impl Into<Scalar>) -> Self {
        Self {
            name: name.into(),
            attributes: vec![],
            children: vec![Node::text(value)],
            json_attribute_prefix: true,
        }
    }
    pub fn attr(mut self, name: impl Into<String>, value: impl Into<Scalar>) -> Self {
        self.attributes.push((name.into(), value.into()));
        self
    }
    pub fn child(mut self, child: impl Into<Node>) -> Self {
        self.children.push(child.into());
        self
    }
    pub fn attributes_as_fields(mut self) -> Self {
        self.json_attribute_prefix = false;
        self
    }
    pub fn flag(mut self, name: impl Into<String>, value: bool) -> Self {
        self.attributes.push((name.into(), Scalar::Flag(value)));
        self
    }
}

impl From<Element> for Node {
    fn from(value: Element) -> Self {
        Self::Element(value)
    }
}
impl Node {
    pub fn text(value: impl Into<Scalar>) -> Self {
        Self::Text {
            key: "data".into(),
            value: value.into(),
        }
    }
    pub fn named_text(key: impl Into<String>, value: impl Into<Scalar>) -> Self {
        Self::Text {
            key: key.into(),
            value: value.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireVersion {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub revision: u32,
    pub version: String,
    pub build_type: String,
    pub build_date: String,
    pub build_time: String,
}

impl Default for WireVersion {
    fn default() -> Self {
        Self {
            major: 3,
            minor: 3,
            build: 3,
            revision: 660628,
            version: "3.3.3.660628-res".into(),
            build_type: String::new(),
            build_date: "Apr  6 2023".into(),
            build_time: "18:12:31".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Response {
    pub body: Vec<Node>,
}

impl Response {
    pub fn empty() -> Self {
        Self::default()
    }
    pub fn text(value: impl Into<Scalar>) -> Self {
        Self {
            body: vec![Node::text(value)],
        }
    }
    pub fn element(element: Element) -> Self {
        Self {
            body: vec![element.into()],
        }
    }
    pub fn fault(error: impl Into<String>, version: &WireVersion) -> Self {
        Self::element(
            Element::new("fault")
                .child(Element::text("error", error.into()))
                .child(Element::text("majorversion", u64::from(version.major)))
                .child(Element::text("minornumber", u64::from(version.minor)))
                .child(Element::text("buildnumber", u64::from(version.build)))
                .child(Element::text("buildrevision", u64::from(version.revision))),
        )
    }

    pub fn to_xml(&self, request: Option<&Message>, limit: usize) -> Result<String, MessageError> {
        let mut writer = XmlWriter {
            out: String::new(),
            limit,
        };
        writer.push("<c4soap")?;
        if let Some(method) = request.and_then(Message::method).filter(|m| !m.is_empty()) {
            writer.attribute("name", &Scalar::from(method))?;
        }
        writer.attribute("result", &Scalar::Unsigned(1))?;
        if let Some(seq) = request
            .and_then(|m| m.metadata("seq"))
            .filter(|s| !s.is_empty())
        {
            writer.attribute("seq", &Scalar::from(seq))?;
        }
        if self.body.is_empty() {
            writer.push("/>")?;
        } else {
            writer.push(">")?;
            for node in &self.body {
                writer.node(node, 0)?;
            }
            writer.push("</c4soap>")?;
        }
        Ok(writer.out)
    }

    pub fn to_json(&self, request: Option<&Message>, limit: usize) -> Result<String, MessageError> {
        // Bound tree cloning before constructing the JSON value graph.
        let mut remaining = limit;
        for node in &self.body {
            check_budget(node, 0, &mut remaining, limit)?;
        }
        let mut object = serde_json::Map::new();
        object.insert("@result".into(), true.into());
        if let Some(name) = request.and_then(Message::method).filter(|v| !v.is_empty()) {
            object.insert("name".into(), name.into());
        }
        if let Some(seq) = request
            .and_then(|m| m.metadata("seq"))
            .filter(|v| !v.is_empty())
        {
            object.insert("seq".into(), seq.into());
        }
        for node in &self.body {
            insert_json_node(&mut object, node, 0)?;
        }
        let root = serde_json::Value::Object(serde_json::Map::from_iter([(
            "c4soap".into(),
            serde_json::Value::Object(object),
        )]));
        encode_ascii_json(&root, limit)
    }
}

pub(crate) fn encode_ascii_json<T: serde::Serialize>(
    value: &T,
    limit: usize,
) -> Result<String, MessageError> {
    let mut output = LimitedJson {
        bytes: Vec::new(),
        limit,
    };
    let mut serializer = serde_json::Serializer::with_formatter(&mut output, AsciiFormatter);
    serde::Serialize::serialize(value, &mut serializer).map_err(|e| {
        if output.bytes.len() >= limit || e.is_io() {
            MessageError::TooLarge(limit)
        } else {
            MessageError::Syntax(e.to_string())
        }
    })?;
    String::from_utf8(output.bytes).map_err(|e| MessageError::Syntax(e.to_string()))
}

fn check_budget(
    node: &Node,
    depth: usize,
    remaining: &mut usize,
    limit: usize,
) -> Result<(), MessageError> {
    if depth > 64 {
        return Err(MessageError::TooDeep(64));
    }
    let mut charge = |bytes: usize| -> Result<(), MessageError> {
        *remaining = remaining
            .checked_sub(bytes)
            .ok_or(MessageError::TooLarge(limit))?;
        Ok(())
    };
    match node {
        Node::Text { key, value } => {
            charge(key.len() + 1)?;
            if let Scalar::String(v) = value {
                charge(v.len())?;
            }
        }
        Node::Element(e) => {
            charge(e.name.len() + 1)?;
            for (key, value) in &e.attributes {
                charge(key.len() + 1)?;
                if let Scalar::String(v) = value {
                    charge(v.len())?;
                }
            }
            for child in &e.children {
                check_budget(child, depth + 1, remaining, limit)?;
            }
        }
        Node::Array { name, items } => {
            charge(name.len() + 1)?;
            for item in items {
                check_budget(item, depth + 1, remaining, limit)?;
            }
        }
        Node::XmlFragment { name, xml } => {
            charge(name.len() + xml.len() + 1)?;
        }
    }
    Ok(())
}
struct LimitedJson {
    bytes: Vec<u8>,
    limit: usize,
}
impl std::io::Write for LimitedJson {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(std::io::Error::other("JSON response limit exceeded"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
struct AsciiFormatter;
impl serde_json::ser::Formatter for AsciiFormatter {
    fn write_string_fragment<W: std::io::Write + ?Sized>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> std::io::Result<()> {
        for c in fragment.chars() {
            if c.is_ascii() {
                writer.write_all(&[c as u8])?;
            } else {
                let mut units = [0; 2];
                for unit in c.encode_utf16(&mut units) {
                    write!(writer, "\\u{unit:04x}")?;
                }
            }
        }
        Ok(())
    }
}

fn scalar_json(value: &Scalar) -> serde_json::Value {
    match value {
        Scalar::String(v) => v.clone().into(),
        Scalar::Integer(v) => (*v).into(),
        Scalar::Unsigned(v) => (*v).into(),
        Scalar::Bool(v) | Scalar::Flag(v) => (*v).into(),
    }
}

fn element_json(element: &Element, depth: usize) -> Result<serde_json::Value, MessageError> {
    if depth > 64 {
        return Err(MessageError::TooDeep(64));
    }
    if element.attributes.is_empty()
        && element.children.len() == 1
        && let Node::Text { value, .. } = &element.children[0]
    {
        return Ok(scalar_json(value));
    }
    let mut object = serde_json::Map::new();
    for (key, value) in &element.attributes {
        object.insert(
            if element.json_attribute_prefix {
                format!("@{key}")
            } else {
                key.clone()
            },
            scalar_json(value),
        );
    }
    for child in &element.children {
        insert_json_node(&mut object, child, depth + 1)?;
    }
    Ok(object.into())
}

fn node_json(node: &Node, depth: usize) -> Result<serde_json::Value, MessageError> {
    if depth > 64 {
        return Err(MessageError::TooDeep(64));
    }
    match node {
        Node::Text { value, .. } => Ok(scalar_json(value)),
        Node::Element(element) => element_json(element, depth),
        Node::Array { items, .. } => Ok(serde_json::Value::Array(
            items
                .iter()
                .map(|n| node_json(n, depth + 1))
                .collect::<Result<_, _>>()?,
        )),
        Node::XmlFragment { xml, .. } => Ok(serde_json::json!({"xml":xml})),
    }
}

fn insert_json_node(
    object: &mut serde_json::Map<String, serde_json::Value>,
    node: &Node,
    depth: usize,
) -> Result<(), MessageError> {
    let name = match node {
        Node::Text { key, .. } => key,
        Node::Element(e) => &e.name,
        Node::Array { name, .. } => name,
        Node::XmlFragment { name, .. } => name,
    };
    object.insert(name.clone(), node_json(node, depth)?);
    Ok(())
}

struct XmlWriter {
    out: String,
    limit: usize,
}
impl XmlWriter {
    fn push(&mut self, value: &str) -> Result<(), MessageError> {
        if value.len() > self.limit.saturating_sub(self.out.len()) {
            return Err(MessageError::TooLarge(self.limit));
        }
        self.out.push_str(value);
        Ok(())
    }
    fn escaped(&mut self, value: &str, attribute: bool) -> Result<(), MessageError> {
        for c in value.chars() {
            let mut encoded = [0; 4];
            let fragment = match c {
                '&' => "&amp;",
                '<' => "&lt;",
                '>' => "&gt;",
                '"' if attribute => "&quot;",
                '\n' if attribute => "&#10;",
                '\r' if attribute => "&#13;",
                '\t' | '\n' | '\r' => c.encode_utf8(&mut encoded),
                c if c >= ' ' && c != '\u{fffe}' && c != '\u{ffff}' => c.encode_utf8(&mut encoded),
                _ => return Err(MessageError::InvalidCharacter),
            };
            self.push(fragment)?;
        }
        Ok(())
    }
    fn scalar(&mut self, value: &Scalar, attribute: bool) -> Result<(), MessageError> {
        match value {
            Scalar::String(value) => self.escaped(value, attribute),
            Scalar::Integer(value) => self.push(&value.to_string()),
            Scalar::Unsigned(value) => self.push(&value.to_string()),
            Scalar::Bool(value) => self.push(if *value { "True" } else { "False" }),
            Scalar::Flag(value) => self.push(if *value { "1" } else { "0" }),
        }
    }
    fn name(&mut self, value: &str) -> Result<(), MessageError> {
        let mut chars = value.chars();
        if !matches!(chars.next(), Some('a'..='z' | 'A'..='Z' | '_'))
            || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        {
            return Err(MessageError::InvalidName(value.into()));
        }
        self.push(value)
    }
    fn attribute(&mut self, name: &str, value: &Scalar) -> Result<(), MessageError> {
        self.push(" ")?;
        self.name(name)?;
        self.push("=\"")?;
        self.scalar(value, true)?;
        self.push("\"")
    }
    fn node(&mut self, node: &Node, depth: usize) -> Result<(), MessageError> {
        if depth > 64 {
            return Err(MessageError::TooDeep(64));
        }
        match node {
            Node::Text { value, .. } => self.scalar(value, false),
            Node::Element(element) => {
                self.push("<")?;
                self.name(&element.name)?;
                for (name, value) in &element.attributes {
                    self.attribute(name, value)?;
                }
                if element.children.is_empty() {
                    self.push("/>")?;
                } else {
                    self.push(">")?;
                    for child in &element.children {
                        self.node(child, depth + 1)?;
                    }
                    self.push("</")?;
                    self.name(&element.name)?;
                    self.push(">")?;
                }
                Ok(())
            }
            Node::Array { name, items } => {
                self.push("<")?;
                self.name(name)?;
                if items.is_empty() {
                    self.push("/>")?;
                } else {
                    self.push(">")?;
                    for item in items {
                        self.node(item, depth + 1)?;
                    }
                    self.push("</")?;
                    self.name(name)?;
                    self.push(">")?;
                }
                Ok(())
            }
            Node::XmlFragment { name, xml } => {
                self.push("<")?;
                self.name(name)?;
                self.push(">")?;
                let normalized = crate::legacy_xml::normalized_fragment(
                    xml,
                    self.limit.saturating_sub(self.out.len()),
                )?;
                self.push(&normalized)?;
                self.push("</")?;
                self.name(name)?;
                self.push(">")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_absent_body_from_explicit_empty_text() {
        let request = Message::new("Example");
        assert_eq!(
            Response::empty().to_xml(Some(&request), 1024).unwrap(),
            "<c4soap name=\"Example\" result=\"1\"/>"
        );
        assert_eq!(
            Response::text("").to_xml(Some(&request), 1024).unwrap(),
            "<c4soap name=\"Example\" result=\"1\"></c4soap>"
        );
    }
    #[test]
    fn fault_matches_original_capture() {
        let request = Message::parse_xml(
            include_bytes!(
                "../../../docs/evidence/commands/20261209T070523Z-af7438c2/unknown.request.bin"
            ),
            4096,
        );
        // Wire fixtures include the transport terminator, absent from XML parsing.
        assert!(request.is_err());
        let raw = include_bytes!(
            "../../../docs/evidence/commands/20261209T070523Z-af7438c2/unknown.request.bin"
        );
        let request = Message::parse_xml(&raw[..raw.len() - 1], 4096).unwrap();
        let response = Response::fault(
            "Error occurred while handling request: Unknown or invalid method",
            &WireVersion::default(),
        )
        .to_xml(Some(&request), 4096)
        .unwrap();
        let expected = include_bytes!(
            "../../../docs/evidence/commands/20261209T070523Z-af7438c2/unknown.response.bin"
        );
        assert_eq!(
            crate::encode_frame(response.as_bytes(), 4096).unwrap(),
            expected
        );
    }
}
