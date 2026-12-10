//! Explicit local Composer identity and discovery configuration.
//! Transport trust and application authorization remain owned by the service.
use crate::Result;
use c4_protocol::readonly::ReadOnlyState;
use c4_system::director_discovery::DirectorDiscoveryConfig;
use serde::Deserialize;
use std::{net::SocketAddr, path::Path};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComposerConfig {
    pub name: String,
    pub uuid: String,
    #[serde(default)]
    pub device_id: u32,
    /// Opt-in verified TLS leaf identities for Composer clients that do not
    /// perform the application challenge. Trust-chain validation still applies.
    #[serde(default)]
    pub tls_client_certificate_sha256: Vec<String>,
    /// Optional SSDP advertising on an explicitly selected IPv4 interface.
    pub discovery: Option<DirectorDiscoveryConfig>,
}

impl ComposerConfig {
    /// An explicitly selected Composer profile makes an empty database usable
    /// as a project. Existing roots, settings and imported devices are retained.
    pub fn prepare_project(&self, path: &Path) -> Result<()> {
        let mut store = c4_project::ControllerStore::open_existing(path)?;
        if store.items()?.is_empty() {
            let mut settings = Vec::new();
            if store.project_setting("uuid")?.is_none() {
                settings.push(c4_project::ProjectSetting {
                    name: "uuid".into(),
                    value: Some(self.uuid.clone()),
                });
            }
            store.create_project_root(&self.name, &settings)?;
        }
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let config: Self =
            serde_json::from_slice(&crate::read_bounded(&path.to_path_buf(), 64 * 1024)?)?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        if self.tls_client_certificate_sha256.len() > 32 || self.tls_client_certificate_sha256.iter().any(|pin|
            pin.len() != 64 || !pin.bytes().all(|byte| byte.is_ascii_hexdigit())) {
            return Err("Composer TLS pins must be at most 32 SHA-256 hex fingerprints (64 characters each)".into());
        }
        for (field, value) in [("name", &self.name), ("uuid", &self.uuid)] {
            if value.is_empty() || value.len() > 255 || value.chars().any(char::is_control) {
                return Err(format!(
                    "Composer {field} must contain 1..255 bytes without control characters"
                )
                .into());
            }
        }
        if let Some(discovery) = &self.discovery {
            discovery.validate()?;
        }
        Ok(())
    }

    pub fn validate_listeners(&self, plain: SocketAddr, tls: Option<SocketAddr>) -> Result<()> {
        if let Some(discovery) = &self.discovery {
            // The SSDP announcement has no configurable command-port
            // field. Advertising a controller on experimental ports is misleading.
            if !matches!(plain, SocketAddr::V4(address) if address.port() == 5020 && (address.ip().is_unspecified() || address.ip() == &discovery.interface))
            {
                return Err("Composer discovery requires the plain listener on its interface (or 0.0.0.0), port 5020".into());
            }
            if !matches!(tls, Some(SocketAddr::V4(address)) if address.port() == 5021 && (address.ip().is_unspecified() || address.ip() == &discovery.interface))
            {
                return Err("Composer discovery requires a configured TLS listener on its interface (or 0.0.0.0), port 5021".into());
            }
        }
        Ok(())
    }

    pub fn apply_identity(&self, state: &mut ReadOnlyState) {
        state.director_name.clone_from(&self.name);
        state.director_uuid.clone_from(&self.uuid);
        state.director_device_id = i64::from(self.device_id);
        if let Some(discovery) = &self.discovery {
            state.local_address = discovery.interface.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> ComposerConfig {
        serde_json::from_str(
            r#"{
          "name":"Composer Test", "uuid":"test-only", "device_id":17,
          "discovery":{"interface":"127.0.0.1","usn":"c4:director:test-only"}
        }"#,
        )
        .unwrap()
    }

    #[test]
    fn identity_overrides_only_controller_identity() {
        let mut state = ReadOnlyState::reference_profile();
        let original_versions = state.versions.clone();
        config().apply_identity(&mut state);
        assert_eq!(state.director_name, "Composer Test");
        assert_eq!(state.director_uuid, "test-only");
        assert_eq!(state.director_device_id, 17);
        assert_eq!(state.local_address, "127.0.0.1");
        assert_eq!(state.versions, original_versions);
    }

    #[test]
    fn rejects_header_injection_and_misleading_listener_advertisement() {
        let mut config = config();
        config.validate().unwrap();
        config
            .validate_listeners(
                "127.0.0.1:5020".parse().unwrap(),
                Some("127.0.0.1:5021".parse().unwrap()),
            )
            .unwrap();
        for (plain, tls) in [
            ("127.0.0.1:15020", Some("127.0.0.1:5021")),
            ("127.0.0.1:5020", None),
            ("127.0.0.1:5020", Some("127.0.0.2:5021")),
            ("[::1]:5020", Some("127.0.0.1:5021")),
        ] {
            assert!(
                config
                    .validate_listeners(plain.parse().unwrap(), tls.map(|s| s.parse().unwrap()))
                    .is_err()
            );
        }
        config.name = "test\nInjected".into();
        assert!(config.validate().is_err());
        config.name = "test".into();
        config.uuid.clear();
        assert!(config.validate().is_err());
    }

    #[test]
    fn manual_connection_identity_does_not_require_discovery() {
        let config: ComposerConfig =
            serde_json::from_str(r#"{"name":"Manual Test","uuid":"manual"}"#).unwrap();
        config.validate().unwrap();
        config
            .validate_listeners("127.0.0.1:0".parse().unwrap(), None)
            .unwrap();
        assert!(
            serde_json::from_str::<ComposerConfig>(r#"{"name":"x","uuid":"y","discovry":{}}"#)
                .is_err()
        );
    }
}
