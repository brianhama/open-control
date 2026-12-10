//! A portable schema inventory derived from the checked-in compiler output.

use prost::Message;
use prost_types::{DescriptorProto, EnumDescriptorProto, FieldDescriptorProto, FileDescriptorSet};
use serde_json::{Value, json};

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("invalid bundled protobuf descriptors: {0}")]
    Descriptors(#[from] prost::DecodeError),
    #[error("invalid bundled protobuf provenance: {0}")]
    Provenance(#[from] serde_json::Error),
}

pub fn schema_manifest() -> Result<Value, ManifestError> {
    let descriptors = FileDescriptorSet::decode(crate::FILE_DESCRIPTOR_SET)?;
    let provenance: Value = serde_json::from_str(include_str!("generated/provenance.json"))?;
    let files: Vec<_> = descriptors
        .file
        .iter()
        .map(|file| {
            json!({
                "name": file.name,
                "package": file.package,
                "syntax": file.syntax,
                "dependencies": file.dependency,
                "messages": file.message_type.iter().map(message).collect::<Vec<_>>(),
                "enums": file.enum_type.iter().map(enumeration).collect::<Vec<_>>(),
                "extensions": file.extension.iter().map(field).collect::<Vec<_>>(),
                "services": file.service.iter().map(|service| json!({
                    "name": service.name,
                    "methods": service.method.iter().map(|method| json!({
                        "name": method.name,
                        "input_type": method.input_type,
                        "output_type": method.output_type,
                        "client_streaming": method.client_streaming,
                        "server_streaming": method.server_streaming,
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({
        "source": "bundled protoc-generated descriptor_set.bin",
        "original_extraction_manifest": false,
        "runtime_observed": false,
        "provenance": provenance,
        "files": files,
    }))
}

fn message(value: &DescriptorProto) -> Value {
    json!({
        "name": value.name,
        "fields": value.field.iter().map(field).collect::<Vec<_>>(),
        "nested_messages": value.nested_type.iter().map(message).collect::<Vec<_>>(),
        "enums": value.enum_type.iter().map(enumeration).collect::<Vec<_>>(),
        "extensions": value.extension.iter().map(field).collect::<Vec<_>>(),
        "oneofs": value.oneof_decl.iter().map(|oneof| &oneof.name).collect::<Vec<_>>(),
        "map_entry": value.options.as_ref().and_then(|options| options.map_entry),
    })
}

fn field(value: &FieldDescriptorProto) -> Value {
    json!({
        "name": value.name,
        "number": value.number,
        "label": value.label,
        "type": value.r#type,
        "type_name": value.type_name,
        "extendee": value.extendee,
        "default_value": value.default_value,
        "json_name": value.json_name,
        "oneof_index": value.oneof_index,
        "proto3_optional": value.proto3_optional,
    })
}

fn enumeration(value: &EnumDescriptorProto) -> Value {
    json!({
        "name": value.name,
        "allow_alias": value.options.as_ref().and_then(|options| options.allow_alias),
        "values": value.value.iter().map(|value| json!({
            "name": value.name,
            "number": value.number,
        })).collect::<Vec<_>>(),
    })
}
