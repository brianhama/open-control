use c4_ui_core::msp::{
    EditProperty, IconFinder, Item, ItemBuilder, ItemData, ItemProperties, ItemSelectType,
    SelectCallback,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[test]
fn build_preserves_all_recovered_text_and_flags_without_normalization() {
    let mut builder = ItemBuilder::new();
    builder
        .set_id("item/\0雪")
        .set_image("image://cover?a=1&b=2")
        .set_missing_art_image("fallback~art")
        .set_title("<Title> 🎵")
        .set_subtitle("")
        .set_misc_text("line one\nline two")
        .set_is_icon(true)
        .set_translate(true)
        .set_is_link(true)
        .set_is_header(true)
        .set_has_menu(true)
        .set_generates_room_favorite(true)
        .set_uses_multiple_image_format()
        .set_is_edit_property("first argument", "second argument");

    let expected = ItemProperties {
        id: "item/\0雪".into(),
        image: "image://cover?a=1&b=2".into(),
        missing_art_icon: "fallback~art".into(),
        title: "<Title> 🎵".into(),
        subtitle: String::new(),
        misc_text: "line one\nline two".into(),
        is_icon: true,
        translate: true,
        is_link: true,
        is_header: true,
        has_menu: true,
        generates_room_favorite: true,
        uses_multiple_image_format: true,
        edit_property: Some(EditProperty {
            first: "first argument".into(),
            second: "second argument".into(),
        }),
    };
    assert_eq!(builder.properties(), &expected);
    assert_eq!(builder.build().properties(), &expected);
}

#[test]
fn flags_are_independent_and_can_be_disabled_after_being_enabled() {
    let mut builder = ItemBuilder::new();
    builder
        .set_is_icon(true)
        .set_translate(true)
        .set_is_link(true)
        .set_is_header(true)
        .set_has_menu(true)
        .set_generates_room_favorite(true)
        .set_uses_multiple_image_format();
    builder
        .set_is_icon(false)
        .set_is_header(false)
        .set_generates_room_favorite(false)
        .clear_multiple_image_format();

    let item = builder.build();
    let properties = item.properties();
    assert!(!properties.is_icon);
    assert!(properties.translate);
    assert!(properties.is_link);
    assert!(!properties.is_header);
    assert!(properties.has_menu);
    assert!(!properties.generates_room_favorite);
    assert!(!properties.uses_multiple_image_format);
}

#[test]
fn edit_metadata_preserves_both_arguments_and_distinguishes_empty_from_disabled() {
    let mut builder = ItemBuilder::new();
    assert!(builder.build().properties().edit_property.is_none());

    builder.set_is_edit_property("", "");
    let enabled_with_empty_arguments = builder.build();
    assert_eq!(
        enabled_with_empty_arguments.properties().edit_property,
        Some(EditProperty {
            first: String::new(),
            second: String::new(),
        })
    );

    builder.set_is_edit_property("雪", "value\0with\nbytes");
    let populated = builder.build();
    assert_eq!(
        populated.properties().edit_property,
        Some(EditProperty {
            first: "雪".into(),
            second: "value\0with\nbytes".into(),
        })
    );

    builder.clear_edit_property();
    assert!(builder.build().properties().edit_property.is_none());
    assert!(
        enabled_with_empty_arguments
            .properties()
            .edit_property
            .is_some()
    );
    assert!(populated.properties().edit_property.is_some());
}

#[test]
fn repeated_builds_copy_properties_and_leave_previous_items_unchanged() {
    let initial = ItemProperties {
        id: "first".into(),
        title: "Initial title".into(),
        ..ItemProperties::default()
    };
    let mut builder = ItemBuilder::from_properties(initial.clone());
    let first = builder.build();
    let first_clone = first.clone();

    builder.properties_mut().title = "Changed title".into();
    builder.set_id("second").set_is_edit_property("a", "b");
    let second = builder.build();
    builder.properties_mut().title.clear();

    assert_eq!(first.properties(), &initial);
    assert_eq!(first_clone.properties(), &initial);
    assert_eq!(second.properties().id, "second");
    assert_eq!(second.properties().title, "Changed title");
    assert_eq!(builder.properties().title, "");
}

#[test]
fn building_and_cloning_associate_hooks_without_executing_them() {
    let selections = Arc::new(AtomicUsize::new(0));
    let icon_lookups = Arc::new(AtomicUsize::new(0));
    let callback_counter = Arc::clone(&selections);
    let callback: SelectCallback = Arc::new(move |_, _| {
        callback_counter.fetch_add(1, Ordering::SeqCst);
    });
    let icon_counter = Arc::clone(&icon_lookups);
    let finder: IconFinder = Arc::new(move |image, _, _| {
        icon_counter.fetch_add(1, Ordering::SeqCst);
        image.to_owned()
    });
    let mut builder = ItemBuilder::new();
    builder
        .set_select_callback(Arc::clone(&callback))
        .set_icon_finder(Arc::clone(&finder));

    let first = builder.build();
    let second = builder.build();
    let copied = first.clone();
    for item in [&first, &second, &copied] {
        assert!(Arc::ptr_eq(item.select_callback().unwrap(), &callback));
        assert!(Arc::ptr_eq(item.icon_finder().unwrap(), &finder));
        let _ = item.properties();
    }
    assert_eq!(selections.load(Ordering::SeqCst), 0);
    assert_eq!(icon_lookups.load(Ordering::SeqCst), 0);
}

#[test]
fn explicit_selection_dispatch_passes_the_item_and_opaque_raw_kind() {
    let received = Arc::new(Mutex::new(Vec::new()));
    let callback_received = Arc::clone(&received);
    let callback: SelectCallback = Arc::new(move |item: &mut Item, kind| {
        callback_received
            .lock()
            .unwrap()
            .push((item.properties().id.clone(), kind.raw()));
    });
    let mut builder = ItemBuilder::new();
    builder
        .set_id("selected item")
        .set_select_callback(callback);
    let mut item = builder.build();
    let raw_kinds = [i32::MIN, -5, 0, 1, i32::MAX];
    for raw in raw_kinds {
        let kind = ItemSelectType::from_raw(raw);
        assert_eq!(kind.raw(), raw);
        assert!(item.dispatch_selection(kind));
    }
    let expected: Vec<_> = raw_kinds
        .into_iter()
        .map(|raw| ("selected item".to_owned(), raw))
        .collect();
    assert_eq!(*received.lock().unwrap(), expected);

    let mut without_callback = ItemBuilder::new().build();
    assert!(!without_callback.dispatch_selection(ItemSelectType::from_raw(0)));
}

#[test]
fn icon_finder_retains_the_callers_function_and_its_exact_arguments() {
    let received = Arc::new(Mutex::new(Vec::new()));
    let finder_received = Arc::clone(&received);
    let finder: IconFinder = Arc::new(move |image, width, height| {
        finder_received
            .lock()
            .unwrap()
            .push((image.to_owned(), width, height));
        "caller supplied result".into()
    });
    let mut builder = ItemBuilder::new();
    builder.set_icon_finder(finder);
    let item = builder.build();

    let result = item.icon_finder().unwrap()("raw~image\0雪", -1, i32::MAX);
    assert_eq!(result, "caller supplied result");
    assert_eq!(
        *received.lock().unwrap(),
        vec![("raw~image\0雪".into(), -1, i32::MAX)]
    );
}

#[test]
fn opaque_item_data_keeps_shared_identity_and_can_be_downcast_by_its_owner() {
    let payload = Arc::new(Mutex::new(vec!["initial".to_owned()]));
    let data = ItemData::new(Arc::clone(&payload));
    let distinct = ItemData::new(Arc::new(Mutex::new(vec!["initial".to_owned()])));
    assert!(!data.ptr_eq(&distinct));
    assert!(data.downcast_ref::<String>().is_none());
    let mut builder = ItemBuilder::new();
    builder.set_item_data(data.clone());
    let first = builder.build();
    let second = builder.build();
    let copied = first.clone();

    payload.lock().unwrap().push("updated".into());
    for item in [&first, &second, &copied] {
        let attached = item.item_data().unwrap();
        assert!(attached.ptr_eq(&data));
        assert_eq!(
            *attached
                .downcast_ref::<Mutex<Vec<String>>>()
                .unwrap()
                .lock()
                .unwrap(),
            vec!["initial", "updated"]
        );
    }
}

#[test]
fn clearing_builder_associations_does_not_change_previously_built_items() {
    let callback: SelectCallback = Arc::new(|_, _| {});
    let finder: IconFinder = Arc::new(|image, _, _| image.to_owned());
    let data = ItemData::new(Arc::new("opaque".to_owned()));
    let mut builder = ItemBuilder::new();
    builder
        .set_select_callback(Arc::clone(&callback))
        .set_icon_finder(Arc::clone(&finder))
        .set_item_data(data.clone());
    let original = builder.build();

    builder
        .clear_select_callback()
        .clear_icon_finder()
        .clear_item_data();
    let cleared = builder.build();
    assert!(cleared.select_callback().is_none());
    assert!(cleared.icon_finder().is_none());
    assert!(cleared.item_data().is_none());
    assert!(Arc::ptr_eq(original.select_callback().unwrap(), &callback));
    assert!(Arc::ptr_eq(original.icon_finder().unwrap(), &finder));
    assert!(original.item_data().unwrap().ptr_eq(&data));
}
