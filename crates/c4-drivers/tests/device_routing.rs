use c4_drivers::{
    DriverPackage, DriverRuntime, HostEffect, PackageLimits, RuntimeConfig, SupervisedDriver,
    WorkerLimits,
};
use std::collections::BTreeMap;

fn package(source: &str) -> DriverPackage {
    DriverPackage::from_xml(
        &format!(
            "<devicedata><config><script><![CDATA[{}]]></script></config></devicedata>",
            source.replace("]]>", "]]]]><![CDATA[>")
        ),
        PackageLimits::default(),
    )
    .unwrap()
}

#[test]
fn same_driver_delivery_matches_original_conversion_ordering_and_receiver_errors() {
    let package = package(include_str!(
        "../../../tools/reference/driver_route_probe.lua"
    ));
    let path = std::env::temp_dir().join(format!(
        "c4-route-{}-{}.c4i",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    std::io::Write::write_all(&mut file, package.manifest_xml.as_bytes()).unwrap();
    drop(file);
    let result = SupervisedDriver::spawn(
        env!("CARGO_BIN_EXE_c4-driver-worker"),
        &path,
        RuntimeConfig::default(),
        WorkerLimits::default(),
    );
    std::fs::remove_file(path).unwrap();
    let (_worker, response) = result.unwrap();
    assert!(response.ok, "{:?}", response.error);
    let effects = response.effects;
    let actual: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            HostEffect::ErrorLog { message } => message
                .strip_prefix("C4V2_ROUTE_ORACLE ")
                .map(str::to_owned),
            _ => None,
        })
        .collect();
    let original: serde_json::Value = serde_json::from_str(include_str!(
        "../../../docs/evidence/items/driver-route.json"
    ))
    .unwrap();
    let expected: Vec<_> = original["markers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(actual, expected);
    assert!(effects.iter().any(|effect|matches!(effect,HostEffect::LocalDeviceCommand{command,succeeded:false,..} if command=="receiver_error")));
    assert!(effects.iter().any(|effect|matches!(effect,HostEffect::LocalDeviceCommand{command,callback_invoked:Some(true),succeeded:true,..} if command=="strings")));
}

#[test]
fn recursive_delivery_is_bounded_and_does_not_refresh_the_outer_instruction_budget() {
    let runtime = DriverRuntime::new(
        &package(
            r#"
        count=0
        function ExecuteCommand(command,params)
            if command=='loop' then
                for i=1,500 do count=count+1 end
                C4:SendToDevice(C4:GetDeviceID(),'loop',{})
            elseif command=='check' then assert(count<10000) end
        end
    "#,
        ),
        RuntimeConfig {
            instruction_limit: 8000,
            ..RuntimeConfig::default()
        },
    )
    .unwrap();

    runtime.execute_command("loop", &BTreeMap::new()).unwrap();
    runtime.execute_command("check", &BTreeMap::new()).unwrap();
    assert!(runtime.drain_effects().iter().any(|effect| matches!(
        effect,
        HostEffect::LocalDeviceCommand {
            succeeded: false,
            ..
        }
    )));
}

#[test]
fn self_lua_commands_use_the_same_gate_and_return_zero_values() {
    let runtime=DriverRuntime::new(&package(r#"
        C4:AllowExecute(false)
        assert(select('#',C4:SendToDevice(C4:GetDeviceID(),'LUA_COMMANDS',{COMMANDS='assert(false)'}))==0)
        C4:AllowExecute(true)
        C4:SendToDevice(C4:GetDeviceID(),'LUA_COMMANDS',{COMMANDS='routed_value=37'})
        assert(routed_value==37)
    "#),RuntimeConfig::default()).unwrap();
    let effects = runtime.drain_effects();
    assert_eq!(
        effects
            .iter()
            .filter(|effect| matches!(
                effect,
                HostEffect::LocalDeviceCommand {
                    succeeded: true,
                    ..
                }
            ))
            .count(),
        2
    );
}
