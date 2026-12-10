//! Control4 UI model construction, independent of rendering and transport.

#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

pub mod msp;

pub use msp::{
    EditProperty, IconFinder, Item, ItemBuilder, ItemData, ItemProperties, ItemSelectType,
    SelectCallback,
};
