//! hierarchy operations. Full native item data requires driver serializers;
//! the project-only room representation uses its persisted package identity.
use c4_project::{ControllerStore, FolderKind, ItemDataField, ItemDataValue, ItemView};
use c4_protocol::{
    Message,
    readonly::ReadOnlyState,
    response::{Element, Node, Response, WireVersion},
};
use std::collections::{BTreeMap, BTreeSet};

pub const ITEM_COMMANDS: &[&str] = &[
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
pub fn is_mutation(method: &str) -> bool {
    matches!(
        method.to_ascii_lowercase().as_str(),
        "additem" | "edititemname" | "edititemdata" | "moveitem" | "removeitem"
    )
}
pub fn dispatch(
    message: &Message,
    store: &mut ControllerStore,
    state: &mut ReadOnlyState,
    version: &WireVersion,
    index: &crate::composer_commands::ItemIndex,
) -> c4_project::Result<Option<Response>> {
    let method = message.method().unwrap_or("").to_ascii_lowercase();
    if !ITEM_COMMANDS
        .iter()
        .any(|m| m.eq_ignore_ascii_case(&method))
    {
        return Ok(None);
    }
    let id = i64::from(message.uint32("iditem"));
    let raw = |key: &str| {
        message
            .parameter(key)
            .map(|p| p.value.as_str())
            .unwrap_or("")
    };
    let response = match method.as_str() {
        "additem" => {
            let edit = match c4_protocol::composer::item_data_create(message, 2 << 20) {
                Ok(Some(edit)) => edit,
                _ => return Ok(Some(Response::fault("Unsupported item data", version))),
            };
            if message.uint32("type") == 1 {
                if message.uint32("idparent") != 0 {
                    return Ok(Some(Response::fault(
                        "Project root cannot have a parent",
                        version,
                    )));
                }
                let settings = crate::composer_commands::root_settings(edit, store, state)?;
                let id = store.create_project_root(raw("name"), &settings)?;
                crate::composer_commands::apply_settings(&settings, state);
                state.items_changed_tick_count = state.items_changed_tick_count.wrapping_add(1);
                return Ok(Some(Response::text(id)));
            }
            if edit.fields.iter().any(|(name, _)| !matches!(name.as_str(), "large_image" | "small_image" | "tag")) {
                return Ok(Some(Response::fault(
                    "AddItem data fields require further compatibility implementation",
                    version,
                )));
            }
            let kind = match message.uint32("type") {
                2 => FolderKind::Site,
                3 => FolderKind::Building,
                4 => FolderKind::Floor,
                _ => {
                    return Ok(Some(Response::fault(
                        "Native-backed item creation requires driver lifecycle support",
                        version,
                    )));
                }
            };
            let receipt = store.add_folder_with_properties(
                i64::from(message.uint32("idparent")), raw("name"), kind, &edit.fields,
            )?;
            state.items_changed_tick_count = state.items_changed_tick_count.wrapping_add(1);
            Response::text(receipt.after[0].id)
        }
        "edititemname" => {
            if store.item(id)?.is_some_and(|item| item.item_type == 1) {
                store.edit_project_item(id, Some(raw("name")), &[])?;
            } else {
                store.rename_folder(id, raw("name"))?;
            }
            Response::empty()
        }
        "edititemdata" => {
            let edit = match c4_protocol::composer::item_data_edit(message, 2 << 20) {
                Ok(Some(edit)) => edit,
                Ok(None) => return Ok(Some(Response::empty())),
                Err(_) => return Ok(Some(Response::fault("Unsupported item data", version))),
            };
            if let Some(item) = store.item(id)? {
                if !(1..=4).contains(&item.item_type) {
                    return Ok(Some(Response::fault(
                        "Item editing requires its runtime driver",
                        version,
                    )));
                }
                let settings = if item.item_type == 1 {
                    crate::composer_commands::root_settings(edit, store, state)?
                } else {
                    if !edit.fields.is_empty() {
                        return Ok(Some(Response::fault(
                            "Unsupported folder item data",
                            version,
                        )));
                    }
                    vec![]
                };
                store.edit_project_item(id, Some(raw("newname")), &settings)?;
                crate::composer_commands::apply_settings(&settings, state);
            }
            Response::empty()
        }
        "moveitem" => {
            store.move_folder(
                id,
                i64::from(message.uint32("idparent")),
                Some(i64::from(message.uint32("idbeforeitem"))),
            )?;
            Response::empty()
        }
        "removeitem" => {
            store.remove_folder_tree(id)?;
            state.items_changed_tick_count = state.items_changed_tick_count.wrapping_add(1);
            Response::empty()
        }
        _ => {
            // GetProjectItems ignores request filter and uses native flags 0x30.
            let filter = if method == "getprojectitems" {
                0x30
            } else {
                message.uint32("filter")
            };
            // Composer ItemFilter metadata names 0x4000 DEVICEDATA_BY_REF
            // and 0x200 NO_STATE_DATA (Windows sends their union, 0x4200).
            // These are not item-type selection bits. Folder/root serialization needs no runtime data;
            // native-backed items still require their serializer below.
            if filter & !(0x3c0f | 0x3f0 | 0x4000) != 0 {
                return Ok(Some(Response::fault(
                    "Item filter requires further compatibility implementation",
                    version,
                )));
            }
            let mut tree = store.project_tree()?;
            for item in &mut tree.items {
                item.children = index
                    .child_ids(item.item.id as u32)
                    .iter()
                    .map(|id| i64::from(*id))
                    .collect();
            }
            let by_id: BTreeMap<_, _> = tree.items.iter().map(|v| (v.item.id, v)).collect();
            let selection = Selection {
                recursive: false,
                project_only: filter & 0x30 == 0x30 && filter & 0x80 == 0,
                filter,
            };
            if method == "getmultipleitems" {
                let ids = match c4_protocol::composer::multiple_item_ids(message, 2 << 20) {
                    Ok(Some(ids)) => ids,
                    Ok(None) => return Ok(Some(Response::empty())),
                    Err(_) => {
                        return Ok(Some(Response::fault("Unsupported item selection", version)));
                    }
                };
                let mut items = Vec::new();
                for id in ids {
                    if let Some(item) = by_id.get(&i64::from(id)) {
                        items.extend(item_nodes(
                            item,
                            &by_id,
                            selection,
                            version,
                            &mut BTreeSet::new(),
                            0,
                        )?);
                    }
                }
                return Ok(Some(Response {
                    body: vec![Node::Array {
                        name: "items".into(),
                        items,
                    }],
                }));
            }
            let requested = if method == "getitembyname" {
                tree.items
                    .iter()
                    .find(|v| v.item.name == raw("itemname"))
                    .map(|v| v.item.id)
            } else {
                Some(id)
            };
            if method == "getitem" || method == "getitembyname" {
                if let Some(item) = requested.and_then(|id| by_id.get(&id)) {
                    Response {
                        body: item_nodes(
                            item,
                            &by_id,
                            selection,
                            version,
                            &mut BTreeSet::new(),
                            0,
                        )?,
                    }
                } else {
                    Response::empty()
                }
            } else {
                let mut items = vec![];
                for id in tree.root_ids {
                    if let Some(item) = by_id.get(&id) {
                        items.extend(item_nodes(
                            item,
                            &by_id,
                            Selection {
                                recursive: true,
                                project_only: selection.project_only,
                                filter,
                            },
                            version,
                            &mut BTreeSet::new(),
                            0,
                        )?);
                    }
                }
                Response {
                    body: vec![Node::Array {
                        name: "systemitems".into(),
                        items,
                    }],
                }
            }
        }
    };
    Ok(Some(response))
}
#[derive(Clone, Copy)]
struct Selection {
    recursive: bool,
    project_only: bool,
    filter: u32,
}

fn item_nodes(
    item: &ItemView,
    by_id: &BTreeMap<i64, &ItemView>,
    selection: Selection,
    version: &WireVersion,
    ancestors: &mut BTreeSet<i64>,
    depth: usize,
) -> c4_project::Result<Vec<Node>> {
    if crate::composer_commands::item_matches(item.item.item_type, selection.filter) {
        return Ok(vec![
            item_element(item, by_id, selection, version, ancestors, depth)?.into(),
        ]);
    }
    if depth > 24 || !ancestors.insert(item.item.id) {
        return Err(c4_project::Error::Invalid(
            "item tree cycle/depth limit".into(),
        ));
    }
    let mut nodes = vec![];
    if selection.recursive {
        // Nonmatching ancestors do not hide matching descendants or contribute
        // a subitems wrapper (native Project slot 76).
        for id in &item.children {
            let child = by_id
                .get(id)
                .ok_or_else(|| c4_project::Error::Invalid("missing item child".into()))?;
            nodes.extend(item_nodes(
                child,
                by_id,
                selection,
                version,
                ancestors,
                depth + 1,
            )?);
        }
    }
    ancestors.remove(&item.item.id);
    Ok(nodes)
}

fn item_element(
    item: &ItemView,
    by_id: &BTreeMap<i64, &ItemView>,
    selection: Selection,
    version: &WireVersion,
    ancestors: &mut BTreeSet<i64>,
    depth: usize,
) -> c4_project::Result<Element> {
    if depth > 24 || !ancestors.insert(item.item.id) {
        return Err(c4_project::Error::Invalid(
            "item tree cycle/depth limit".into(),
        ));
    }

    let project_package = if selection.project_only {
        match (item.item.item_type, item.item.driver_file.as_deref()) {
            (5..=9, package) => Some(package.unwrap_or_default()),
            _ => None,
        }
    } else {
        None
    };
    if item.native_data_required && project_package.is_none() {
        return Err(c4_project::Error::Invalid(
            "native item data requires driver serialization".into(),
        ));
    }
    let mut element = Element::new("item").attributes_as_fields();
    if item.item.item_type == 1 {
        element = element
            .attr("majorversion", u64::from(version.major))
            .attr("minorversion", u64::from(version.minor))
            .attr("buildnumber", u64::from(version.build))
            .attr("buildrevision", u64::from(version.revision));
    }
    element = element
        .child(Element::text("id", item.item.id))
        .child(Element::text("name", item.item.name.clone()))
        .child(Element::text("type", item.item.item_type));
    if item.item.enabled == Some(0) {
        element = element.child(Element::text("enabled", 0i64));
    }
    if let Some(date) = item
        .item
        .created_datetime
        .as_ref()
        .filter(|s| !s.is_empty())
    {
        element = element.child(Element::text("created_datetime", date.clone()));
    }
    let mut data = Element::new("itemdata");
    for field in &item.itemdata {
        data.children.push(data_node(field));
    }
    element = element.child(data);
    if let Some(package) = project_package {
        element = element.child(Element::text("c4i", package));
    }
    if selection.recursive && !item.children.is_empty() {
        let mut items = vec![];
        for child in &item.children {
            let child = by_id
                .get(child)
                .ok_or_else(|| c4_project::Error::Invalid("missing item child".into()))?;
            items.extend(item_nodes(
                child,
                by_id,
                selection,
                version,
                ancestors,
                depth + 1,
            )?);
        }
        element = element.child(Node::Array {
            name: "subitems".into(),
            items,
        });
    }
    ancestors.remove(&item.item.id);
    Ok(element)
}
fn data_node(field: &ItemDataField) -> Node {
    match &field.value {
        ItemDataValue::Text(value) => Element::text(&field.name, value.clone()).into(),
        ItemDataValue::Integer(value) => Element::text(&field.name, *value).into(),
        ItemDataValue::Boolean(value) => Element::text(&field.name, *value).into(),
        ItemDataValue::Object(fields) => {
            let mut element = Element::new(&field.name);
            for field in fields {
                element.children.push(data_node(field));
            }
            element.into()
        }
        ItemDataValue::XmlFragment(xml) => Node::XmlFragment {
            name: field.name.clone(),
            xml: xml.clone(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room() -> ItemView {
        ItemView {
            item: c4_project::Item {
                id: 205,
                parent_id: 4,
                name: "roomdevice.c4i".into(),
                item_type: 8,
                position: 1,
                driver_file: Some("roomdevice.c4i".into()),
                enabled: Some(1),
                created_datetime: Some("2026-12-09T07:38:22Z".into()),
                modified_datetime: Some("2026-12-09T07:38:22Z".into()),
            },
            itemdata: vec![],
            children: vec![],
            native_data_required: true,
        }
    }

    #[test]
    fn project_room_matches_original_xml_and_json_capture() {

        let room = room();
        let index = BTreeMap::from([(205, &room)]);
        let response = Response::element(
            item_element(
                &room,
                &index,
                Selection {
                    recursive: true,
                    project_only: true,
                    filter: 0x30,
                },
                &WireVersion::default(),
                &mut BTreeSet::new(),
                0,
            )
            .unwrap(),
        );
        assert_eq!(
            response.to_xml(None, 4096).unwrap(),
            "<c4soap result=\"1\"><item><id>205</id><name>roomdevice.c4i</name><type>8</type><created_datetime>2026-12-09T07:38:22Z</created_datetime><itemdata/><c4i>roomdevice.c4i</c4i></item></c4soap>"
        );
        let json: serde_json::Value =
            serde_json::from_str(&response.to_json(None, 4096).unwrap()).unwrap();
        assert_eq!(
            json["c4soap"]["item"],
            serde_json::json!({"id":205,"name":"roomdevice.c4i","type":8,
                "created_datetime":"2026-12-09T07:38:22Z","itemdata":{},
                "c4i":"roomdevice.c4i"})
        );
    }

    #[test]
    fn full_native_data_and_unknown_item_tags_remain_explicit() {
        let mut room = room();
        for (project_only, kind, package) in [
            (false, 8, "roomdevice.c4i"),
            (false, 6, "other.c4i"),
            (true, 42, "other.c4i"),
        ] {
            room.item.item_type = kind;
            room.item.driver_file = Some(package.into());
            let index = BTreeMap::from([(205, &room)]);
            assert!(
                item_element(
                    &room,
                    &index,
                    Selection {
                        recursive: true,
                        project_only,
                        filter: 0x30
                    },
                    &WireVersion::default(),
                    &mut BTreeSet::new(),
                    0,
                )
                .is_err()
            );
        }
    }

    #[test]
    fn project_room_recurses_into_measured_inline_lua_instances() {
        let mut room = room();
        room.children.push(209);
        let mut lua = room.clone();
        lua.item.id = 209;
        lua.item.parent_id = 205;
        lua.item.item_type = 6;
        lua.item.name = "property-probe.c4i".into();
        lua.item.driver_file = Some(String::new());
        lua.item.created_datetime = Some("2026-12-09T07:45:02Z".into());
        lua.children.clear();
        let index = BTreeMap::from([(205, &room), (209, &lua)]);
        let response = Response::element(
            item_element(
                &room,
                &index,
                Selection {
                    recursive: true,
                    project_only: true,
                    filter: 0x30,
                },
                &WireVersion::default(),
                &mut BTreeSet::new(),
                0,
            )
            .unwrap(),
        );
        assert!(response.to_xml(None, 4096).unwrap().contains(
            "<subitems><item><id>209</id><name>property-probe.c4i</name><type>6</type><created_datetime>2026-12-09T07:45:02Z</created_datetime><itemdata/><c4i></c4i></item></subitems>"
        ));
        let json: serde_json::Value =
            serde_json::from_str(&response.to_json(None, 4096).unwrap()).unwrap();
        assert_eq!(json["c4soap"]["item"]["subitems"][0]["c4i"], "");
    }
}
