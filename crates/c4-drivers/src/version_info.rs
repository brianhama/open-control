use serde::{Deserialize, Serialize};

/// The four strings returned by native `C4:GetVersionInfo`. This profile
/// describes the selected controller compatibility interface, not hardware.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriverVersionInfo {
    pub version: String,
    pub buildtype: String,
    pub builddate: String,
    pub buildtime: String,
}
impl Default for DriverVersionInfo {
    fn default() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").into(),
            buildtype: String::new(),
            builddate: String::new(),
            buildtime: String::new(),
        }
    }
}
impl DriverVersionInfo {
    /// Explicit Director 3.3.3 interface profile. Selecting it does
    /// not assert that every host API or physical device feature is complete.
    pub fn reference_profile() -> Self {
        Self {
            version: "3.3.3.660628-res".into(),
            buildtype: String::new(),
            builddate: "Apr  6 2023".into(),
            buildtime: "18:12:31".into(),
        }
    }
}
