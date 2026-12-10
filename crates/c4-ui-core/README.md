# c4-ui-core

A Rust implementation of MSP item construction. This crate builds
in-memory item models and retains their callback, icon-finder and item-data
associations. It does not establish complete compatibility with the native UI
library or implement a Navigator client.

## Item construction

`ItemProperties` retains these fields without normalization:

| Fields | Representation |
| --- | --- |
| `id`, `image`, `missing_art_icon`, `title`, `subtitle`, `misc_text` | Rust `String` |
| `is_icon`, `translate`, `is_link`, `is_header`, `has_menu`, `generates_room_favorite`, `uses_multiple_image_format` | Independent `bool` values |
| `edit_property` | `Option<EditProperty>` containing distinct `first` and `second` strings |

The edit-property fields retain two opaque strings. `Some` retains enabled metadata, including two
empty strings; `None` omits it. `set_is_edit_property(first, second)` enables it
and `clear_edit_property()` disables it.

`ItemBuilder::new()` uses empty strings, false flags, no edit metadata and absent
associations. These are **local Rust defaults**. `from_properties` permits an explicit starting
record. Setters and `properties_mut()` edit the builder. `build(&self)` produces
an independent property snapshot and clones the shared associations. Reusing or
editing the builder does not change properties of previously built items.

```rust
use std::sync::Arc;
use c4_ui_core::msp::{ItemBuilder, ItemData};

let data = ItemData::new(Arc::new(String::from("caller-owned metadata")));
let mut builder = ItemBuilder::new();
builder
    .set_id("track:42")
    .set_title("Example track")
    .set_subtitle("Example artist")
    .set_image("opaque:image-reference")
    .set_has_menu(true)
    .set_uses_multiple_image_format()
    .set_is_edit_property("first argument", "second argument")
    .set_item_data(data);

let item = builder.build();
assert_eq!(item.properties().id, "track:42");
assert!(item.properties().has_menu);
assert_eq!(
    item.item_data().unwrap().downcast_ref::<String>().unwrap(),
    "caller-owned metadata"
);

builder.set_title("A later title");
assert_eq!(item.properties().title, "Example track");
```

## Shared associations

`SelectCallback` is an `Arc<dyn Fn(&mut Item, ItemSelectType) + Send + Sync>`.
`IconFinder` is an
`Arc<dyn Fn(&str, i32, i32) -> String + Send + Sync>`. Building or cloning an item
retains these associations without executing either function. Callers can read
them through `select_callback()` and `icon_finder()`. Clearing an association on
the builder leaves existing items' shared associations intact.

`ItemSelectType::from_raw(i32)` and `raw()` retain a caller-supplied selection
value. No named native enum values or mapping to `select`, `selectMenu` or
`selectAll` are guessed. `dispatch_selection(&mut self, kind)` is an explicit
local invocation helper: it invokes the attached callback with that item and
kind, returning true when a callback exists and false when absent. It is not a
claim about native selection dispatch behavior.

`ItemData` wraps an opaque `Arc<T>` for any `Any + Send + Sync` value. It supports
`downcast_ref::<T>()` and `ptr_eq()` so callers can retain typed data and shared
identity. This is an association boundary, not a reconstruction of native
`ItemData` fields or its serialized format.

Rust ownership, callback lifetimes and `Send + Sync` bounds are local API policy.
Callbacks execute synchronously when the caller explicitly invokes them; their
work and any error handling belong to that caller.

## Remaining boundaries

Image references remain raw strings. The caller may invoke an attached icon
finder with explicit string and size arguments. The crate does not implement
native `getImage`/`getMissingArtImage` formatting, missing-art fallback, target-size
selection or multiple-image syntax. The multiple-image flag is preserved as
metadata.

Screen rendering, screen/queue navigation, Navigator sessions and networking,
Director or driver `UIRequest` routing, media-service integration and hardware
interaction remain separate work. Native item equality, native constructor
defaults, selection enum meanings and native item-data serialization also remain
unverified. The tests verify this Rust implementation's finite model behavior.

## Verification

From the repository root:

```sh
cargo test --locked -p c4-ui-core
cargo clippy --locked -p c4-ui-core --all-targets -- -D warnings
```
