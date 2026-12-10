use crate::Message;
use crate::response::{Element, Response, WireVersion};

pub const SUPPORTED_READONLY_COMMANDS: &[&str] = &[
    "GetVersionInfo",
    "GetProjectVersion",
    "GetItemsChangedTickCount",
    "GetPrimaryControllerLimited",
    "GetSSLOnly",
    "GetLatitude",
    "GetLongitude",
    "GetZipcode",
    "GetCountry",
    "GetLocale",
    "GetDirectorInfo",
    "GetTimezone",
    "GetLocalAddress",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionInfo {
    pub name: String,
    pub version: String,
    pub build_type: String,
    pub build_date: String,
    pub build_time: String,
}

impl Default for VersionInfo {
    fn default() -> Self {
        Self {
            name: "OpenControl".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            build_type: String::new(),
            build_date: String::new(),
            build_time: String::new(),
        }
    }
}

impl VersionInfo {
    /// The legacy profile, for explicit compatibility advertisement
    /// and exact fixture regression. This does not describe the Rust build.
    pub fn reference_profile() -> Self {
        let profile = WireVersion::default();
        Self {
            name: "Director".into(),
            version: profile.version,
            build_type: profile.build_type,
            build_date: profile.build_date,
            build_time: profile.build_time,
        }
    }

    fn element(&self) -> Element {
        Element::new("version")
            .attr("name", self.name.clone())
            .attr("version", self.version.clone())
            .attr("buildtype", self.build_type.clone())
            .attr("builddate", self.build_date.clone())
            .attr("buildtime", self.build_time.clone())
    }
}

/// A consistent snapshot of the server's actual readable state.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadOnlyState {
    pub versions: Vec<VersionInfo>,
    pub project_version: u32,
    pub items_changed_tick_count: u32,
    pub primary_controller_limited: bool,
    pub ssl_only: bool,
    pub latitude: String,
    pub longitude: String,
    pub zipcode: String,
    pub country_code: String,
    pub country_name: String,
    pub locale: String,
    pub secondary_locale: String,
    pub encoding: String,
    pub timezone: String,
    pub local_address: String,
    pub director_name: String,
    pub director_uuid: String,
    pub director_device_id: i64,
}

impl Default for ReadOnlyState {
    fn default() -> Self {
        Self {
            versions: vec![VersionInfo::default()],
            project_version: 0,
            items_changed_tick_count: 0,
            primary_controller_limited: false,
            ssl_only: false,
            latitude: String::new(),
            longitude: String::new(),
            zipcode: String::new(),
            country_code: String::new(),
            country_name: String::new(),
            locale: "C".into(),
            secondary_locale: "C".into(),
            encoding: "8859-15".into(),
            timezone: String::new(),
            local_address: String::new(),
            director_name: "OpenControl".into(),
            director_uuid: "opencontrol-unconfigured".into(),
            director_device_id: 0,
        }
    }
}

impl ReadOnlyState {

    pub fn reference_profile() -> Self {
        Self {
            versions: vec![VersionInfo::reference_profile()],
            director_name: "Unknown".into(),
            director_uuid: "Unknown-reference".into(),
            ..Self::default()
        }
    }
}

/// Return a read-only command body, or `None` for another dispatcher.

pub fn dispatch_readonly(message: &Message, state: &ReadOnlyState) -> Option<Response> {
    let method = message.method()?;
    let response = match method.to_ascii_lowercase().as_str() {
        "getversioninfo" => {
            let mut versions = Element::new("versions");
            for version in &state.versions {
                versions = versions.child(version.element());
            }
            Response::element(versions)
        }
        "getprojectversion" => Response::text(u64::from(state.project_version)),
        "getitemschangedtickcount" => Response::text(u64::from(state.items_changed_tick_count)),
        "getprimarycontrollerlimited" => Response::text(state.primary_controller_limited),
        "getsslonly" => Response::element(Element::text("sslonly", state.ssl_only)),
        "getlatitude" => Response::element(Element::text("latitude", state.latitude.clone())),
        "getlongitude" => Response::element(Element::text("longitude", state.longitude.clone())),
        "getzipcode" => Response::element(Element::text("zipcode", state.zipcode.clone())),
        "getcountry" => Response::element(
            Element::new("country")
                .child(Element::text("country_code", state.country_code.clone()))
                .child(Element::text("country_name", state.country_name.clone())),
        ),
        "getlocale" => Response::element(
            Element::new("locale_info")
                .child(Element::text("locale", state.locale.clone()))
                .child(Element::text(
                    "secondary_locale",
                    state.secondary_locale.clone(),
                ))
                .child(Element::text("encoding", state.encoding.clone())),
        ),
        "getdirectorinfo" => Response::element(
            Element::new("directorinfo")
                .child(Element::text("name", state.director_name.clone()))
                .child(Element::text("uuid", state.director_uuid.clone()))
                .child(Element::text("devId", state.director_device_id)),
        ),
        "gettimezone" => Response::text(state.timezone.clone()),
        "getlocaladdress" => Response::text(state.local_address.clone()),
        _ => return None,
    };
    Some(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::response::{Node, Scalar};

    macro_rules! fixture {
        ($method:literal) => {
            (
                $method,
                include_bytes!(concat!(
                    "../../../docs/evidence/commands/20261209T071204Z-0b11b9b8/",
                    $method,
                    ".request.bin"
                ))
                .as_slice(),
                include_bytes!(concat!(
                    "../../../docs/evidence/commands/20261209T071204Z-0b11b9b8/",
                    $method,
                    ".response.bin"
                ))
                .as_slice(),
            )
        };
    }

    #[test]
    fn matches_all_thirteen_original_xml_readonly_captures() {
        let fixtures = [
            fixture!("GetVersionInfo"),
            fixture!("GetProjectVersion"),
            fixture!("GetItemsChangedTickCount"),
            fixture!("GetPrimaryControllerLimited"),
            fixture!("GetSSLOnly"),
            fixture!("GetLatitude"),
            fixture!("GetLongitude"),
            fixture!("GetZipcode"),
            fixture!("GetCountry"),
            fixture!("GetLocale"),
            fixture!("GetDirectorInfo"),
            fixture!("GetTimezone"),
            fixture!("GetLocalAddress"),
        ];
        assert_eq!(fixtures.len(), SUPPORTED_READONLY_COMMANDS.len());
        let mut state = ReadOnlyState::reference_profile();
        for (method, request, expected) in fixtures {
            if method == "GetDirectorInfo" {
                // This is an isolated container identity from the wire fixture,
                // never a private house identity or a production default.
                let xml = std::str::from_utf8(&expected[..expected.len() - 1]).unwrap();
                let document = roxmltree::Document::parse(xml).unwrap();
                state.director_uuid = document
                    .descendants()
                    .find(|node| node.has_tag_name("uuid"))
                    .unwrap()
                    .text()
                    .unwrap()
                    .into();
            }
            let request = Message::parse_xml(&request[..request.len() - 1], 4096).unwrap();
            let body = dispatch_readonly(&request, &state).unwrap();
            let xml = body.to_xml(Some(&request), 4096).unwrap();
            assert_eq!(
                crate::encode_frame(xml.as_bytes(), 4096).unwrap(),
                expected,
                "{method}"
            );
        }
    }

    #[test]
    fn exposes_real_snapshot_values_and_preserves_measured_scalar_types() {
        let state = ReadOnlyState {
            project_version: 27,
            items_changed_tick_count: u32::MAX,
            primary_controller_limited: true,
            ssl_only: true,
            latitude: "12.345".into(),
            director_device_id: 42,
            ..ReadOnlyState::default()
        };
        for (method, scalar) in [
            ("GetProjectVersion", Scalar::Unsigned(27)),
            (
                "GetItemsChangedTickCount",
                Scalar::Unsigned(u64::from(u32::MAX)),
            ),
            ("GetPrimaryControllerLimited", Scalar::Bool(true)),
        ] {
            assert_eq!(
                dispatch_readonly(&Message::new(method), &state)
                    .unwrap()
                    .body,
                vec![Node::text(scalar)]
            );
        }
        assert_eq!(
            dispatch_readonly(&Message::new("GetLatitude"), &state)
                .unwrap()
                .body,
            vec![Element::text("latitude", "12.345").into()]
        );
        assert_eq!(
            dispatch_readonly(&Message::new("GetSSLOnly"), &state)
                .unwrap()
                .body,
            vec![Element::text("sslonly", true).into()]
        );
        let xml = dispatch_readonly(&Message::new("GetDirectorInfo"), &state)
            .unwrap()
            .to_xml(None, 4096)
            .unwrap();
        assert!(xml.contains("<devId>42</devId>"));
    }

    #[test]
    fn configuration_text_is_escaped_and_not_copied_as_raw_xml() {
        let state = ReadOnlyState {
            country_code: "A&B".into(),
            country_name: "<example>".into(),
            timezone: "A<&B".into(),
            ..ReadOnlyState::default()
        };
        let xml = dispatch_readonly(&Message::new("GetCountry"), &state)
            .unwrap()
            .to_xml(None, 4096)
            .unwrap();
        assert_eq!(
            xml,
            "<c4soap result=\"1\"><country><country_code>A&amp;B</country_code><country_name>&lt;example&gt;</country_name></country></c4soap>"
        );
        assert_eq!(
            dispatch_readonly(&Message::new("GetTimezone"), &state)
                .unwrap()
                .to_xml(None, 4096)
                .unwrap(),
            "<c4soap result=\"1\">A&lt;&amp;B</c4soap>"
        );
    }

    #[test]
    fn method_lookup_follows_native_case_rules_and_unknowns_stay_unhandled() {
        let state = ReadOnlyState::default();
        let message = Message::parse_xml(br#"<other NAME="gEtCoUnTrY"/>"#, 4096).unwrap();
        assert!(dispatch_readonly(&message, &state).is_some());
        for method in [
            "GetTime",
            "GetDate",
            "GetTimeZones",
            "GetControllerDisabled",
            "GetTimers",
            "GetSSDPDevices",
            "GetDirectorMemoryUsage",
            "SetLatitude",
        ] {
            assert!(
                dispatch_readonly(&Message::new(method), &state).is_none(),
                "{method}"
            );
        }
    }

    #[test]
    fn implementation_identity_is_distinct_from_explicit_legacy_wire_profile() {
        let implementation = ReadOnlyState::default();
        let profile = ReadOnlyState::reference_profile();
        assert_eq!(implementation.versions[0].name, "OpenControl");
        assert_eq!(
            implementation.versions[0].version,
            env!("CARGO_PKG_VERSION")
        );
        assert_ne!(implementation.director_uuid, profile.director_uuid);
        assert_eq!(profile.versions[0], VersionInfo::reference_profile());
        assert_eq!(profile.versions[0].version, WireVersion::default().version);
    }
}
