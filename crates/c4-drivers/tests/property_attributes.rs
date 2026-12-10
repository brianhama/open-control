use c4_drivers::{DriverPackage, DriverRuntime, HostEffect, PackageLimits, RuntimeConfig};

fn package(source: &str) -> DriverPackage {
    DriverPackage::from_xml(&format!("<devicedata><config><properties><property><name>Known</name><type>STRING</type><default>seed</default></property></properties><script><![CDATA[{source}]]></script></config></devicedata>"), PackageLimits::default()).unwrap()
}

#[test]
fn declared_attribute_changes_preserve_values_and_filter_repeated_unknown_updates() {
    let package = package(
        r#"
        function OnPropertyChanged() error('self attribute update must not invoke property-value callback') end
        function OnDriverLateInit()
            assert(select('#', C4:SetPropertyAttribs('Known', 1)) == 0)
            assert(select('#', C4:SetPropertyAttribs('Known', 1)) == 0)
            assert(select('#', C4:SetPropertyAttribs('Missing', 3)) == 0)
            assert(select('#', C4:SetPropertyAttribs('Known', 1.5)) == 0)
            assert(select('#', C4:SetPropertyAttribs('Known', -1)) == 0)
            assert(select('#', C4:SetPropertyAttribs('Known'..string.char(0)..'ignored', 0)) == 0)
            assert(Properties.Known == 'seed' and Properties.Missing == nil)
        end
    "#,
    );
    let runtime = DriverRuntime::new(&package, RuntimeConfig::default()).unwrap();
    assert!(runtime.lifecycle("OnDriverLateInit").unwrap());
    assert_eq!(runtime.property_attributes("Known"), Some(0));
    assert_eq!(runtime.property_attributes("Missing"), None);
    assert_eq!(
        runtime.drain_effects(),
        vec![
            HostEffect::PropertyAttributesChanged {
                name: "Known".into(),
                attributes: 1
            },
            HostEffect::PropertyAttributesChanged {
                name: "Known".into(),
                attributes: u32::MAX
            },
            HostEffect::PropertyAttributesChanged {
                name: "Known".into(),
                attributes: 0
            },
        ]
    );
}

#[test]
fn an_exhausted_notification_budget_keeps_the_previous_attribute_state() {
    let package = package(
        r#"
        function OnDriverLateInit()
            C4:SetPropertyAttribs('Known', 1)
            C4:SetPropertyAttribs('Known', 2)
        end
    "#,
    );
    let runtime = DriverRuntime::new(
        &package,
        RuntimeConfig {
            max_effects: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(runtime.lifecycle("OnDriverLateInit").is_err());
    assert_eq!(runtime.property_attributes("Known"), Some(1));
    assert_eq!(runtime.property("Known").unwrap().as_deref(), Some("seed"));
    assert_eq!(
        runtime.drain_effects(),
        vec![HostEffect::PropertyAttributesChanged {
            name: "Known".into(),
            attributes: 1
        }]
    );
}
