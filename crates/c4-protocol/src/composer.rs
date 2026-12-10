//! Bounded Composer XML parameter projections for the 3.3.3 command profile.
//! These use the same native-shaped tokenizer as the command envelope.
use crate::{Message, MessageError, ValueType, legacy_xml};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDataEdit {
    /// Only supplied fields occur here. The owner decides persistence/policy.
    pub fields: Vec<(String, String)>,
}

pub fn multiple_item_ids(
    message: &Message,
    limit: usize,
) -> Result<Option<Vec<u32>>, MessageError> {
    let Some(parameter) = message
        .parameter("items")
        .filter(|p| p.value_type == ValueType::Xml)
    else {
        return Ok(None);
    };
    let root = root(&parameter.value, limit)?;
    let mut ids = Vec::new();
    for child in root.children {
        if let legacy_xml::Content::Element(child) = child {
            if ids.len() == 10_000 {
                return Err(MessageError::Syntax("item query exceeds 10000 IDs".into()));
            }
            // Native xml_text::as_uint reads the child text, not an attribute.
            let mut scalar = Message::new("value");
            scalar.parameters.push(crate::Parameter {
                name: "id".into(),
                value_type: ValueType::String,
                value: child.first_text().unwrap_or("").into(),
            });
            ids.push(scalar.uint32("id"));
        }
    }
    Ok(Some(ids))
}

pub fn item_data_edit(
    message: &Message,
    limit: usize,
) -> Result<Option<ItemDataEdit>, MessageError> {
    item_data(message, limit, false)
}

/// AddItem accepts either a bare itemdata or an item wrapper.
pub fn item_data_create(
    message: &Message,
    limit: usize,
) -> Result<Option<ItemDataEdit>, MessageError> {
    item_data(message, limit, true)
}

fn item_data(
    message: &Message,
    limit: usize,
    creating: bool,
) -> Result<Option<ItemDataEdit>, MessageError> {
    let Some(parameter) = message
        .parameter("data")
        // Windows Composer supplies AddItem's XML document as a string.
        // Parse that document with the same bounds as an XML-typed parameter.
        .filter(|p| p.value_type == ValueType::Xml || (creating && p.value_type == ValueType::String))
    else {
        return Ok(None);
    };
    let root = root(&parameter.value, limit)?;
    let mut fields = Vec::new();
    // EditItemData consumes an item document; root settings are in its child
    // itemdata. A bare itemdata document does not stand in for that wrapper.
    let data = if creating && root.name == "itemdata" {
        Some(&root)
    } else {
        root.children.iter().find_map(|child| match child {
            legacy_xml::Content::Element(element) if element.name == "itemdata" => Some(element),
            _ => None,
        })
    };
    if creating && data.is_none() {
        return Err(MessageError::Syntax("AddItem requires itemdata".into()));
    }
    if let Some(data) = data {
        for child in &data.children {
            let legacy_xml::Content::Element(child) = child else {
                continue;
            };
            // Runtime geolocation is output-only in the root editor.
            if child.name == "geo" {
                continue;
            }
            if fields.iter().any(|(name, _)| name == &child.name) {
                continue;
            }
            if fields.len() == 128 {
                return Err(MessageError::Syntax("item data exceeds 128 fields".into()));
            }
            let value = if child.name == "project_info" {
                child.inner_xml(limit)?
            } else if child
                .children
                .iter()
                .any(|c| matches!(c, legacy_xml::Content::Element(_)))
            {
                return Err(MessageError::Syntax("unsupported nested item data".into()));
            } else {
                child.first_text().unwrap_or("").to_owned()
            };
            fields.push((child.name.clone(), value));
        }
    }
    Ok(Some(ItemDataEdit { fields }))
}

fn root(xml: &str, limit: usize) -> Result<legacy_xml::Element, MessageError> {
    if xml.len() > limit {
        return Err(MessageError::TooLarge(limit));
    }
    legacy_xml::parse(xml)?
        .into_iter()
        .find_map(|node| match node {
            legacy_xml::Content::Element(element) => Some(element),
            _ => None,
        })
        .ok_or_else(|| MessageError::Syntax("missing XML document element".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parameter(name: &str, value: String) -> Message {
        let mut message = Message::new("test");
        message.parameters.push(crate::Parameter {
            name: name.into(),
            value_type: ValueType::Xml,
            value,
        });
        message
    }

    #[test]
    fn item_document_and_first_field_semantics_preserve_opaque_project_info() {
        let message = parameter("data", "<item><itemdata><latitude>one</latitude><latitude>two</latitude><project_info><owner>A &amp; B</owner></project_info><geo><nested/></geo></itemdata></item>".into());
        let edit = item_data_edit(&message, 4096).unwrap().unwrap();
        assert_eq!(edit.fields.len(), 2);
        assert_eq!(edit.fields[0], ("latitude".into(), "one".into()));
        assert!(edit.fields[1].1.contains("A &amp; B"));
        // The root-specific editor checks child itemdata, even though the
        // native base-item deserializer also accepts a bare itemdata node.
        let bare = parameter(
            "data",
            "<itemdata><latitude>ignored</latitude></itemdata>".into(),
        );
        assert!(
            item_data_edit(&bare, 4096)
                .unwrap()
                .unwrap()
                .fields
                .is_empty()
        );
    }

    #[test]
    fn opaque_xml_types_and_nested_scalars_are_not_confused() {
        let mut message = parameter(
            "data",
            "<item><itemdata><latitude><nested/></latitude></itemdata></item>".into(),
        );
        assert!(item_data_edit(&message, 4096).is_err());
        message.parameters[0].value_type = ValueType::String;
        assert_eq!(item_data_edit(&message, 4096).unwrap(), None);
        message.parameters[0].value_type = ValueType::Xml;
        assert!(item_data_edit(&message, 3).is_err());
    }

    #[test]
    fn selection_is_bounded_and_preserves_order_and_duplicates() {
        let message = parameter(
            "items",
            "<items><id>4</id><id value='7'/><id>2</id><id>4</id></items>".into(),
        );
        assert_eq!(
            multiple_item_ids(&message, 4096).unwrap().unwrap(),
            [4, 0, 2, 4]
        );
        let excessive = parameter(
            "items",
            format!("<items>{}</items>", "<id>1</id>".repeat(10_001)),
        );
        assert!(multiple_item_ids(&excessive, 2 << 20).is_err());
        let fields = (0..129)
            .map(|i| format!("<field{i}>value</field{i}>"))
            .collect::<String>();
        let excessive = parameter(
            "data",
            format!("<item><itemdata>{fields}</itemdata></item>"),
        );
        assert!(item_data_edit(&excessive, 2 << 20).is_err());
    }
}
