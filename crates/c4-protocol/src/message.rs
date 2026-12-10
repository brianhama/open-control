use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MessageError {
    #[error("message syntax is invalid: {0}")]
    Syntax(String),
    #[error("XML message exceeds {0} bytes")]
    TooLarge(usize),
    #[error("XML is invalid: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("message is not UTF-8")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("XML nesting exceeds {0}")]
    TooDeep(usize),
    #[error("invalid XML name: {0}")]
    InvalidName(String),
    #[error("XML contains a character forbidden by XML 1.0")]
    InvalidCharacter,
    #[error("namespaced envelopes are not yet supported")]
    Namespace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ValueType {
    Invalid,
    String,
    Binary,
    Xml,
    Bool,
    Int,
    Ulong,
    Double,
    Null,
    Array,
    Object,
    Int32,
    Uint32,
    Int64,
    Uint64,
    XyzColor,
}

impl ValueType {
    pub fn from_legacy(value: &str) -> Self {
        match value.to_ascii_lowercase().as_str() {
            "binary" => Self::Binary,
            "xml" => Self::Xml,
            "bool" => Self::Bool,
            "int" => Self::Int,
            "ulong" => Self::Ulong,
            "double" => Self::Double,
            "null" => Self::Null,
            "array" => Self::Array,
            "object" => Self::Object,
            "int32" => Self::Int32,
            "uint32" => Self::Uint32,
            "int64" => Self::Int64,
            "uint64" => Self::Uint64,
            "xyzcolor" => Self::XyzColor,
            _ => Self::String,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::String => "string",
            Self::Binary => "binary",
            Self::Xml => "xml",
            Self::Bool => "bool",
            Self::Int => "int",
            Self::Ulong => "ulong",
            Self::Double => "double",
            Self::Null => "null",
            Self::Array => "array",
            Self::Object => "object",
            Self::Int32 => "int32",
            Self::Uint32 => "uint32",
            Self::Int64 => "int64",
            Self::Uint64 => "uint64",
            Self::XyzColor => "xyzColor",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    pub value_type: ValueType,
    /// Text or an XML fragment. Binary/numeric coercion remains unverified.
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub message_type: String,
    /// Keys retain original spelling; lookup and duplicate resolution use ASCII case folding.
    pub metadata: BTreeMap<String, String>,
    pub parameters: Vec<Parameter>,
}

impl Message {
    pub fn parse_json(bytes: &[u8], max_bytes: usize) -> Result<Self, MessageError> {
        crate::json::parse(bytes, max_bytes)
    }
    pub fn new(method: &str) -> Self {
        Self {
            message_type: "c4soap".into(),
            metadata: BTreeMap::from([("name".into(), method.into())]),
            parameters: vec![],
        }
    }

    pub fn metadata(&self, name: &str) -> Option<&str> {
        self.metadata
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn method(&self) -> Option<&str> {
        self.metadata("name")
    }

    pub fn parameter(&self, name: &str) -> Option<&Parameter> {
        self.parameters
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    pub fn parse_xml(bytes: &[u8], max_bytes: usize) -> Result<Self, MessageError> {
        if bytes.len() > max_bytes {
            return Err(MessageError::TooLarge(max_bytes));
        }
        let xml = std::str::from_utf8(bytes)?;
        let roots = crate::legacy_xml::parse(xml)?;
        let root = roots
            .iter()
            .find_map(|n| match n {
                crate::legacy_xml::Content::Element(e) => Some(e),
                _ => None,
            })
            .ok_or_else(|| MessageError::Syntax("missing XML document element".into()))?;
        let mut result = Self {
            message_type: root.name.clone(),
            metadata: BTreeMap::new(),
            parameters: vec![],
        };
        for (name, value) in &root.attributes {
            if result.metadata(name).is_none() {
                result.metadata.insert(name.clone(), value.clone());
            }
        }
        for child in &root.children {
            let crate::legacy_xml::Content::Element(node) = child else {
                continue;
            };
            if node.name != "param" {
                continue;
            }
            let Some(name) = node.attribute("name") else {
                continue;
            };
            if result.parameter(name).is_some() {
                continue;
            }
            let value_type = ValueType::from_legacy(node.attribute("type").unwrap_or("string"));
            let value = if value_type == ValueType::Xml {
                node.inner_xml(max_bytes)?
            } else if let Some(text) = node.first_text() {
                text.into()
            } else {
                node.inner_xml(max_bytes)?
            };
            result.parameters.push(Parameter {
                name: name.into(),
                value_type,
                value,
            });
        }
        Ok(result)
    }

    pub fn int(&self, name: &str) -> i32 {
        let Some(param) = self.parameter(name) else {
            return -1;
        };
        decimal_i32(&param.value)
    }

    pub fn boolean(&self, name: &str) -> bool {
        self.parameter(name)
            .and_then(|p| p.value.as_bytes().first())
            .is_some_and(|b| matches!(b, b'1' | b't' | b'T'))
    }

    pub fn uint32(&self, name: &str) -> u32 {
        self.parameter(name)
            .and_then(|p| p.value.parse().ok())
            .unwrap_or(0)
    }

    pub fn to_xml(&self, max_bytes: usize) -> Result<String, MessageError> {
        let source_bytes = self
            .metadata
            .iter()
            .flat_map(|(k, v)| [k.len(), v.len(), 4])
            .chain(
                self.parameters
                    .iter()
                    .flat_map(|p| [p.name.len(), p.value.len(), 40]),
            )
            .try_fold(self.message_type.len().saturating_mul(2), |total, n| {
                total.checked_add(n)
            });
        if source_bytes.is_none_or(|n| n > max_bytes) {
            return Err(MessageError::TooLarge(max_bytes));
        }
        validate_name(&self.message_type)?;
        let mut out = String::new();
        out.push('<');
        out.push_str(&self.message_type);
        let mut attrs: Vec<_> = self.metadata.iter().collect();
        attrs.sort_by_cached_key(|(k, _)| k.to_ascii_lowercase());
        let mut seen = std::collections::BTreeSet::new();
        for (name, value) in attrs {
            validate_name(name)?;
            if !seen.insert(name.to_ascii_lowercase()) {
                continue;
            }
            out.push(' ');
            out.push_str(name);
            out.push_str("=\"");
            escape_into(value, &mut out, max_bytes)?;
            out.push('"');
        }
        if self.parameters.is_empty() {
            out.push_str("/>");
            if out.len() > max_bytes {
                return Err(MessageError::TooLarge(max_bytes));
            }
            return Ok(out);
        }
        out.push('>');
        let mut params: Vec<_> = self.parameters.iter().collect();
        // Stable ordering ensures the first case-insensitive duplicate wins.
        params.sort_by_cached_key(|p| p.name.to_ascii_lowercase());
        let mut seen = std::collections::BTreeSet::new();
        for param in params {
            if !seen.insert(param.name.to_ascii_lowercase()) {
                continue;
            }
            out.push_str("<param name=\"");
            escape_into(&param.name, &mut out, max_bytes)?;
            out.push_str("\" type=\"");
            out.push_str(param.value_type.as_str());
            out.push_str("\">");
            if param.value_type == ValueType::Xml {
                // Validate fragments before writing unescaped markup.
                let fragment = crate::legacy_xml::normalized_fragment(&param.value, max_bytes)?;
                if fragment.len() > max_bytes.saturating_sub(out.len()) {
                    return Err(MessageError::TooLarge(max_bytes));
                }
                out.push_str(&fragment);
            } else {
                crate::legacy_xml::escaped(&param.value, &mut out, max_bytes, false)?;
            }
            out.push_str("</param>");
            if out.len() > max_bytes {
                return Err(MessageError::TooLarge(max_bytes));
            }
        }
        out.push_str("</");
        out.push_str(&self.message_type);
        out.push('>');
        if out.len() > max_bytes {
            return Err(MessageError::TooLarge(max_bytes));
        }
        Ok(out)
    }
}

fn decimal_i32(value: &str) -> i32 {
    let trimmed = value.trim_start_matches([' ', '\t', '\r', '\n', '\u{b}', '\u{c}']);
    let bytes = trimmed.as_bytes();
    let start = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let count = bytes[start..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if count == 0 {
        return 0;
    }
    trimmed[..start + count].parse::<i32>().unwrap_or(0)
}

fn validate_name(value: &str) -> Result<(), MessageError> {
    if value.is_empty()
        || value.chars().any(|c| {
            c.is_whitespace() || matches!(c, '<' | '>' | '&' | '/' | '=' | '"' | '\'' | '\0')
        })
    {
        return Err(MessageError::InvalidName(value.into()));
    }
    Ok(())
}

pub(crate) fn escape_into(value: &str, out: &mut String, limit: usize) -> Result<(), MessageError> {
    crate::legacy_xml::escaped(value, out, limit, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_library_codec_vectors() {
        let report: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/message-codec/20261209T073735Z/report.json"
        ))
        .unwrap();
        for case in report["results"].as_array().unwrap() {
            let input = case["input"].as_str().unwrap();
            let result = if input.trim_start().starts_with(['{', '[']) {
                Message::parse_json(input.as_bytes(), 2 << 20)
            } else {
                Message::parse_xml(input.as_bytes(), 2 << 20)
            };
            if case["status"] != 0 {
                assert!(result.is_err(), "{} unexpectedly accepted", case["id"]);
                continue;
            }
            let result = result.unwrap_or_else(|error| panic!("{}: {error}", case["id"]));
            assert_eq!(
                result.to_xml(2 << 20).unwrap(),
                case["xml"].as_str().unwrap(),
                "{}",
                case["id"]
            );
            for getter in case["values"].as_array().unwrap() {
                let key = getter["name"].as_str().unwrap();
                assert_eq!(
                    result
                        .parameter(key)
                        .map(|v| v.value.as_str())
                        .unwrap_or(""),
                    getter["raw"].as_str().unwrap(),
                    "{} raw",
                    case["id"]
                );
                assert_eq!(
                    i64::from(result.int(key)),
                    getter["int"].as_i64().unwrap(),
                    "{} int",
                    case["id"]
                );
                assert_eq!(
                    u64::from(result.uint32(key)),
                    getter["uint32"].as_u64().unwrap(),
                    "{} uint32",
                    case["id"]
                );
                assert_eq!(
                    result.boolean(key),
                    getter["bool"].as_bool().unwrap(),
                    "{} bool",
                    case["id"]
                );
            }
        }
    }
    #[test]
    fn legacy_case_folding_first_duplicate_and_xml_fragment() {
        let xml = br#"<c4soap name="Ping" seq="8" NAME="Ignored"><param name="X" type="InT">42</param><param name="x">ignored</param><param name="xml" type="xml"><a x="&amp;">text</a></param><param name="other" type="new">&lt;tag&gt;</param></c4soap>"#;
        let m = Message::parse_xml(xml, 4096).unwrap();
        assert_eq!(m.method(), Some("Ping"));
        assert_eq!(m.parameter("x").unwrap().value, "42");
        assert_eq!(m.parameter("x").unwrap().value_type, ValueType::Int);
        assert_eq!(m.parameter("xml").unwrap().value, "<a x=\"&amp;\">text</a>");
        assert_eq!(m.parameter("other").unwrap().value_type, ValueType::String);
        let serialized = m.to_xml(4096).unwrap();
        let reparsed = Message::parse_xml(serialized.as_bytes(), 4096).unwrap();
        for param in &m.parameters {
            assert_eq!(reparsed.parameter(&param.name), Some(param));
        }
    }
    #[test]
    fn accepts_unresolved_dtd_and_rejects_bad_xml_and_limits() {
        assert!(Message::parse_xml(br#"<!DOCTYPE a [<!ENTITY e "x">]><a>&e;</a>"#, 1000).is_ok());
        assert!(
            Message::parse_xml(b"<a><param/></a>", 1000)
                .unwrap()
                .parameters
                .is_empty()
        );
        assert!(Message::parse_xml(b"<a/>", 3).is_err());
        assert!(Message::parse_xml(b"<a></b>", 1000).is_err());
        let mut m = Message::new("x\0");
        assert!(m.to_xml(1000).is_err());
        m.metadata.insert("name".into(), "ok".into());
        m.parameters.push(Parameter {
            name: "data".into(),
            value_type: ValueType::Xml,
            value: "</fragment><evil/>".into(),
        });
        assert!(m.to_xml(1000).is_err());
    }

    #[test]
    fn preserves_entity_whitespace_in_attributes_and_text() {
        let xml = br#"<c4soap name="Ping" seq="a&#10;b&#9;c&#13;d"><param name="value">a&#13;b&#10;c&#9;d</param></c4soap>"#;
        let m = Message::parse_xml(xml, 4096).unwrap();
        let encoded = m.to_xml(4096).unwrap();
        assert_eq!(m.metadata("seq"), Some("a\nb\tc\rd"));

        assert!(encoded.contains("seq=\"a&#10;b\tc&#13;d\""));
        assert_eq!(
            Message::parse_xml(encoded.as_bytes(), 4096)
                .unwrap()
                .metadata("seq"),
            Some("a\nb c\rd")
        );
    }

    #[test]
    fn retains_complete_xml_fragments_and_first_ordinary_text() {
        let xml = br#"<c4soap name="Ping"><param name="fragment" type="xml" other="a>b">a<![CDATA[b&<x>]]>c<!--d--><e/></param><param name="plain">a<![CDATA[b]]>c</param><param name="cdata"><![CDATA[a&b]]>c</param><param name="nested"><a>nested</a></param><param name="empty" type="xml"/></c4soap>"#;
        let m = Message::parse_xml(xml, 4096).unwrap();
        assert_eq!(
            m.parameter("fragment").unwrap().value,
            "a<![CDATA[b&<x>]]>c<e/>"
        );
        assert_eq!(m.parameter("plain").unwrap().value, "a");
        assert_eq!(m.parameter("cdata").unwrap().value, "a&b");
        assert_eq!(m.parameter("nested").unwrap().value, "<a>nested</a>");
        assert_eq!(m.parameter("empty").unwrap().value, "");
        let encoded = m.to_xml(4096).unwrap();
        let reparsed = Message::parse_xml(encoded.as_bytes(), 4096).unwrap();
        for param in &m.parameters {
            assert_eq!(reparsed.parameter(&param.name), Some(param));
        }
    }

    #[test]
    fn bounds_programmatically_constructed_output_before_copying() {
        let mut m = Message::new("Ping");
        m.metadata.insert("seq".into(), "x".repeat(1024));
        assert!(matches!(m.to_xml(100), Err(MessageError::TooLarge(100))));
        m.metadata.insert("seq".into(), "&".repeat(64));
        assert!(matches!(m.to_xml(128), Err(MessageError::TooLarge(128))));
    }
}
