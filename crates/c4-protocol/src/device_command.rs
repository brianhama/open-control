//! static device-command payloads used by SendToDevice.
//! Variable references/expressions require the programming variable manager.
use crate::{
    MessageError,
    legacy_xml::{self, Content, Element},
};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCommand {
    pub command: String,
    pub params: BTreeMap<String, String>,
}
fn child<'a>(element: &'a Element, name: &str) -> Option<&'a Element> {
    element.children.iter().find_map(|node| match node {
        Content::Element(child) if child.name == name => Some(child),
        _ => None,
    })
}
impl DeviceCommand {
    pub fn parse(xml: &str, limit: usize) -> Result<Self, MessageError> {
        if xml.len() > limit {
            return Err(MessageError::TooLarge(limit));
        }
        let roots = legacy_xml::parse(xml)?;
        let root = roots
            .iter()
            .find_map(|node| match node {
                Content::Element(element) if element.name == "devicecommand" => Some(element),
                _ => None,
            })
            .ok_or_else(|| MessageError::Syntax("missing devicecommand element".into()))?;
        let command = child(root, "command")
            .and_then(Element::first_text)
            .ok_or_else(|| MessageError::Syntax("missing device command name".into()))?
            .to_owned();
        let mut params = BTreeMap::new();
        if let Some(parameters) = child(root, "params") {
            for node in &parameters.children {
                let Content::Element(parameter) = node else {
                    continue;
                };
                if parameter.name != "param" {
                    return Err(MessageError::Syntax(
                        "unsupported device parameter representation".into(),
                    ));
                }
                let name = child(parameter, "name")
                    .and_then(Element::first_text)
                    .ok_or_else(|| MessageError::Syntax("missing device parameter name".into()))?;
                let value = child(parameter, "value")
                    .and_then(|value| child(value, "static"))
                    .ok_or_else(|| {
                        MessageError::Syntax(
                            "dynamic device parameters require the variable manager".into(),
                        )
                    })?;
                if value
                    .children
                    .iter()
                    .any(|v| matches!(v, Content::Element(_)))
                {
                    return Err(MessageError::Syntax(
                        "structured device parameters require further conformance".into(),
                    ));
                }
                params
                    .entry(name.into())
                    .or_insert_with(|| value.first_text().unwrap_or("").into());
            }
        }
        Ok(Self { command, params })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_device_command_observed_from_original_lua_instance() {
        let report: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/items/lua-helper-runtime.json"
        ))
        .unwrap();
        let case = &report["commands"][0];
        let message =
            crate::Message::parse_xml(case["request"].as_str().unwrap().as_bytes(), 2 << 20)
                .unwrap();
        let parsed =
            DeviceCommand::parse(&message.parameter("data").unwrap().value, 2 << 20).unwrap();
        assert_eq!(parsed.command, "PROBE");
        assert!(parsed.params.is_empty());
        let source = "return 'a&b'";
        let parsed=DeviceCommand::parse("<devicecommand><command>LUA_COMMANDS</command><params><param><name>COMMANDS</name><value type=\"STRING\"><static>return 'a&amp;b'</static></value></param></params></devicecommand>",4096).unwrap();
        assert_eq!(parsed.params["COMMANDS"], source);
        assert!(DeviceCommand::parse("<devicecommand><command>TEST</command><params><param><name>x</name><value><variable>42</variable></value></param></params></devicecommand>",4096).is_err());
    }
}
