#[test]
fn bundled_inventory_retains_message_fields_and_enum_aliases() {
    let manifest = c4_protobuf::manifest::schema_manifest().unwrap();
    assert_eq!(manifest["original_extraction_manifest"], false);
    assert_eq!(manifest["runtime_observed"], false);
    let files = manifest["files"].as_array().unwrap();
    let c4_files: Vec<_> = files
        .iter()
        .filter(|file| file["package"] == "c4.pb")
        .collect();
    assert_eq!(c4_files.len(), 5);
    let messages: Vec<_> = c4_files
        .iter()
        .flat_map(|file| file["messages"].as_array().unwrap())
        .collect();
    let enums: Vec<_> = c4_files
        .iter()
        .flat_map(|file| file["enums"].as_array().unwrap())
        .collect();
    assert_eq!(messages.len(), c4_protobuf::RECOVERED_MESSAGE_COUNT);
    assert_eq!(enums.len(), c4_protobuf::RECOVERED_ENUM_COUNT);
    let variable = messages
        .iter()
        .find(|message| message["name"] == "OnVariableChangedDataPBuf")
        .unwrap();
    assert!(
        variable["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|field| field["name"] == "idDevice" && field["number"] == 2)
    );
    let types = enums
        .iter()
        .find(|enumeration| enumeration["name"] == "VariableTypePEnum")
        .unwrap();
    for name in ["VT_NUMBER", "VT_INT"] {
        assert!(
            types["values"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value["name"] == name && value["number"] == 2)
        );
    }
    assert!(
        files
            .iter()
            .any(|file| file["package"] == "google.protobuf")
    );
}
