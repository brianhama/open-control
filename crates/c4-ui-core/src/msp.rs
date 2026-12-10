//! Strings and flags are preserved independently. Translation, image selection,
//! menu behavior and favorite generation are metadata here; construction does not
//! perform those operations. Native constructor defaults and enum discriminants
//! were not implemented. Empty/false defaults are explicit local policy.

use std::any::Any;
use std::fmt;
use std::sync::Arc;

/// Two strings accepted by the native edit-property setter.
///
/// Their semantic meanings are unresolved, so neither string is interpreted.
/// `Some(EditProperty { .. })` enables the metadata even when both are empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditProperty {
    pub first: String,
    pub second: String,
}

/// Owned item values, separate from executable hooks and opaque shared data.
///
/// Default values and Rust structural equality are local conveniences, not
/// claims about the native constructors or `Item::operator==`. No text is
/// trimmed, translated, parsed as a URL or interpreted as an image format.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemProperties {
    pub id: String,
    pub image: String,
    pub is_icon: bool,
    pub missing_art_icon: String,
    pub title: String,
    pub subtitle: String,
    pub misc_text: String,
    pub translate: bool,
    pub is_link: bool,
    pub is_header: bool,
    pub has_menu: bool,
    pub generates_room_favorite: bool,
    pub uses_multiple_image_format: bool,
    pub edit_property: Option<EditProperty>,
}

/// Opaque selection discriminator supplied by the caller.
///
/// The native `ItemSelectType` values and the mappings used by `select`,
/// `selectMenu` and `selectAll` are unresolved. This type assigns no names or
/// invented values to them and is not a wire codec.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ItemSelectType(i32);

impl ItemSelectType {
    pub const fn from_raw(value: i32) -> Self {
        Self(value)
    }

    pub const fn raw(self) -> i32 {
        self.0
    }
}

/// Shared caller callback associated with an item.
///
/// A mutable Rust reference replaces the native `Item*`. Shared ownership,
/// `Send + Sync` and Rust lifetimes are local host policy, not an ABI bridge.
pub type SelectCallback = Arc<dyn Fn(&mut Item, ItemSelectType) + Send + Sync>;

/// Shared caller icon lookup, preserving the native string/int/int call shape.
///
/// Merely associating this hook does not resolve or alter an item's images.
pub type IconFinder = Arc<dyn Fn(&str, i32, i32) -> String + Send + Sync>;

/// Opaque shared item data; native `ItemData` parsing is not implemented.
///
/// A host can retain its own typed value without converting it into a guessed
/// property map or wire representation. Cloning this wrapper retains identity.
#[derive(Clone)]
pub struct ItemData(Arc<dyn Any + Send + Sync>);

impl ItemData {
    pub fn new<T: Any + Send + Sync>(value: Arc<T>) -> Self {
        Self(value)
    }

    pub fn downcast_ref<T: Any>(&self) -> Option<&T> {
        self.0.downcast_ref()
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for ItemData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ItemData").finish_non_exhaustive()
    }
}

/// An owned item snapshot with shared callback, icon-finder and data associations.
///
/// No native item equality or serialization contract is assumed. Clones copy
/// owned properties and share the existing associations.
#[derive(Clone)]
pub struct Item {
    properties: ItemProperties,
    select_callback: Option<SelectCallback>,
    icon_finder: Option<IconFinder>,
    item_data: Option<ItemData>,
}

impl Item {
    pub fn properties(&self) -> &ItemProperties {
        &self.properties
    }

    pub fn select_callback(&self) -> Option<&SelectCallback> {
        self.select_callback.as_ref()
    }

    pub fn icon_finder(&self) -> Option<&IconFinder> {
        self.icon_finder.as_ref()
    }

    pub fn item_data(&self) -> Option<&ItemData> {
        self.item_data.as_ref()
    }

    /// Explicit local dispatch of a caller-supplied selection discriminator.
    ///
    /// Returns false when no callback is attached. The callback receives this
    /// item, retaining its shared data and properties. This does not implement
    /// native select/menu/all mappings or dispatch any Director/driver request.
    /// Caller callback panics propagate normally; no runtime is hidden here.
    pub fn dispatch_selection(&mut self, kind: ItemSelectType) -> bool {
        let Some(callback) = self.select_callback.clone() else {
            return false;
        };
        callback(self, kind);
        true
    }
}

impl fmt::Debug for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Item")
            .field("properties", &self.properties)
            .field("has_select_callback", &self.select_callback.is_some())
            .field("has_icon_finder", &self.icon_finder.is_some())
            .field("has_item_data", &self.item_data.is_some())
            .finish()
    }
}

/// Reusable builder for the observed MSP item fields and shared associations.
///
/// Each build creates an independent property snapshot. Hooks are associated
/// without being called. An optional pair represents the native edit-property
/// gate: `None` skips it, while `Some` retains both supplied strings.
#[derive(Clone, Default)]
pub struct ItemBuilder {
    properties: ItemProperties,
    select_callback: Option<SelectCallback>,
    icon_finder: Option<IconFinder>,
    item_data: Option<ItemData>,
}

impl ItemBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_properties(properties: ItemProperties) -> Self {
        Self {
            properties,
            ..Self::default()
        }
    }

    pub fn properties(&self) -> &ItemProperties {
        &self.properties
    }

    pub fn properties_mut(&mut self) -> &mut ItemProperties {
        &mut self.properties
    }

    pub fn set_id(&mut self, id: impl Into<String>) -> &mut Self {
        self.properties.id = id.into();
        self
    }

    pub fn set_image(&mut self, image: impl Into<String>) -> &mut Self {
        self.properties.image = image.into();
        self
    }

    pub fn set_is_icon(&mut self, is_icon: bool) -> &mut Self {
        self.properties.is_icon = is_icon;
        self
    }

    pub fn set_missing_art_image(&mut self, image: impl Into<String>) -> &mut Self {
        self.properties.missing_art_icon = image.into();
        self
    }

    pub fn set_title(&mut self, title: impl Into<String>) -> &mut Self {
        self.properties.title = title.into();
        self
    }

    pub fn set_subtitle(&mut self, subtitle: impl Into<String>) -> &mut Self {
        self.properties.subtitle = subtitle.into();
        self
    }

    pub fn set_misc_text(&mut self, text: impl Into<String>) -> &mut Self {
        self.properties.misc_text = text.into();
        self
    }

    pub fn set_translate(&mut self, translate: bool) -> &mut Self {
        self.properties.translate = translate;
        self
    }

    pub fn set_is_link(&mut self, is_link: bool) -> &mut Self {
        self.properties.is_link = is_link;
        self
    }

    pub fn set_is_header(&mut self, is_header: bool) -> &mut Self {
        self.properties.is_header = is_header;
        self
    }

    pub fn set_has_menu(&mut self, has_menu: bool) -> &mut Self {
        self.properties.has_menu = has_menu;
        self
    }

    pub fn set_generates_room_favorite(&mut self, generates: bool) -> &mut Self {
        self.properties.generates_room_favorite = generates;
        self
    }

    pub fn set_uses_multiple_image_format(&mut self) -> &mut Self {
        self.properties.uses_multiple_image_format = true;
        self
    }

    pub fn clear_multiple_image_format(&mut self) -> &mut Self {
        self.properties.uses_multiple_image_format = false;
        self
    }

    pub fn set_is_edit_property(
        &mut self,
        first: impl Into<String>,
        second: impl Into<String>,
    ) -> &mut Self {
        self.properties.edit_property = Some(EditProperty {
            first: first.into(),
            second: second.into(),
        });
        self
    }

    pub fn clear_edit_property(&mut self) -> &mut Self {
        self.properties.edit_property = None;
        self
    }

    pub fn set_select_callback(&mut self, callback: SelectCallback) -> &mut Self {
        self.select_callback = Some(callback);
        self
    }

    pub fn clear_select_callback(&mut self) -> &mut Self {
        self.select_callback = None;
        self
    }

    pub fn set_icon_finder(&mut self, finder: IconFinder) -> &mut Self {
        self.icon_finder = Some(finder);
        self
    }

    pub fn clear_icon_finder(&mut self) -> &mut Self {
        self.icon_finder = None;
        self
    }

    pub fn set_item_data(&mut self, data: ItemData) -> &mut Self {
        self.item_data = Some(data);
        self
    }

    pub fn clear_item_data(&mut self) -> &mut Self {
        self.item_data = None;
        self
    }

    pub fn build(&self) -> Item {
        Item {
            properties: self.properties.clone(),
            select_callback: self.select_callback.clone(),
            icon_finder: self.icon_finder.clone(),
            item_data: self.item_data.clone(),
        }
    }
}

impl fmt::Debug for ItemBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ItemBuilder")
            .field("properties", &self.properties)
            .field("has_select_callback", &self.select_callback.is_some())
            .field("has_icon_finder", &self.icon_finder.is_some())
            .field("has_item_data", &self.item_data.is_some())
            .finish()
    }
}
