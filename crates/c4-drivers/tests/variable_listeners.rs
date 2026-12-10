use c4_drivers::{DriverRouter, HostEffect, RuntimeConfig, WorkerError, WorkerLimits};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};

struct Driver(tempfile::TempDir, PathBuf);
impl Driver {
    fn new(source: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("listener.c4i");
        std::fs::write(
            &path,
            format!(
                "<devicedata><config><script><![CDATA[{}]]></script></config></devicedata>",
                source.replace("]]>", "]]]]><![CDATA[>")
            ),
        )
        .unwrap();
        Self(directory, path)
    }
    fn load(&self, router: &mut DriverRouter, id: u32, deadline: Duration) {
        let _keep = &self.0;
        let response = router
            .spawn(
                id,
                env!("CARGO_BIN_EXE_c4-driver-worker"),
                &self.1,
                RuntimeConfig::default(),
                WorkerLimits {
                    deadline,
                    ..WorkerLimits::default()
                },
            )
            .unwrap();
        assert!(response.ok, "{:?}", response.error);
    }
}
fn command(router: &mut DriverRouter, id: u32, name: &str, params: BTreeMap<String, String>) {
    let response = router.execute_command(id, name, params).unwrap();
    assert!(response.ok, "{:?}", response.error);
}
fn messages(router: &mut DriverRouter) -> Vec<String> {
    router
        .take_observations()
        .into_iter()
        .flat_map(|observation| observation.response.effects)
        .filter_map(|effect| match effect {
            HostEffect::DebugLog { message } | HostEffect::ErrorLog { message } => Some(message),
            _ => None,
        })
        .collect()
}

#[test]
fn exact_native_cross_driver_listener_sequence_including_reentrant_delete_and_errors() {
    let owner = Driver::new(include_str!("../../../tools/reference/listener-owner.lua"));
    let watcher = Driver::new(include_str!(
        "../../../tools/reference/listener-watcher.lua"
    ));
    let mut router = DriverRouter::default();
    owner.load(&mut router, 52, Duration::from_secs(5));
    watcher.load(&mut router, 53, Duration::from_secs(5));
    assert!(router.lifecycle(52, "OnDriverInit").unwrap().ok);
    assert!(router.lifecycle(53, "OnDriverInit").unwrap().ok);
    let mut sources: Vec<String> = serde_json::from_str(include_str!(
        "../../../tools/reference/listener-cross-sources.json"
    ))
    .unwrap();
    sources[0] = format!(
        "{}\nlistener_owner=52;listener_variable=1001;listener_emit('watcher='..C4:GetDeviceID()..' owner='..listener_owner..' variable='..tostring(listener_variable))",
        include_str!("../../../tools/reference/listener-common.lua")
    );
    let last = sources.last_mut().unwrap();
    let start = last.find("for key,value").unwrap();
    let end = last
        .find(";listener_call('delete_callback_register'")
        .unwrap();
    last.replace_range(start..end, "listener_variable=1002");
    for source in sources {
        command(
            &mut router,
            53,
            "LUA_COMMANDS",
            BTreeMap::from([("COMMANDS".into(), source)]),
        );
    }
    let actual: Vec<_> = messages(&mut router)
        .into_iter()
        .filter_map(|message| {
            message
                .strip_prefix("C4V2_LISTENER_ORACLE ")
                .map(str::to_owned)
        })
        .collect();
    let report: serde_json::Value = serde_json::from_str(include_str!(
        "../../../docs/evidence/listener-cross-native.json"
    ))
    .unwrap();
    let expected: Vec<_> = report["markers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert_eq!(actual, expected);
}

#[test]
fn self_watches_are_stored_but_silent_and_agent_values_survive_callback_failure() {
    let driver = Driver::new(
        r#"
        C4:AddVariable('Own','one','STRING')
        calls=0
        function OnWatchedVariableChanged(owner,variable,value)
            calls=calls+1;print(owner..':'..variable..':'..value)
            if value=='error' then error('synthetic listener failure') end
        end
        function ExecuteCommand(command)
            if command=='REGISTER' then
                assert(select('#',C4:RegisterVariableListener(100001,209))==1)
                assert(C4:RegisterVariableListener(100001,209)==false)
                assert(C4:RegisterVariableListener(100001,999)==false)
                assert(C4:RegisterVariableListener(C4:GetDeviceID(),1001)==true)
                C4:SetVariable('Own','two');assert(calls==1)
            elseif command=='CLEAR' then
                assert(select('#',C4:UnregisterAllVariableListeners())==0)
                assert(C4:UnregisterVariableListener(100001,209)==false)
            end
        end
    "#,
    );
    let mut router = DriverRouter::default();
    router.seed_variable(100001, 209, "initial".into()).unwrap();
    driver.load(&mut router, 7, Duration::from_secs(5));
    command(&mut router, 7, "REGISTER", BTreeMap::new());
    router
        .publish_variable_change(100001, 209, "error")
        .unwrap();
    router
        .publish_variable_change(100001, 209, "error")
        .unwrap();
    router
        .publish_variable_change(100001, 209, "recovered")
        .unwrap();
    assert_eq!(
        messages(&mut router),
        [
            "100001:209:initial",
            "100001:209:error",
            "100001:209:recovered"
        ]
    );
    command(&mut router, 7, "CLEAR", BTreeMap::new());
    router
        .publish_variable_change(100001, 209, "silent")
        .unwrap();
    assert!(messages(&mut router).is_empty());
    assert!(router.process_id(7).is_some());
}

#[test]
fn listener_deadline_reaps_suspended_owner_and_preserves_prior_observed_effects() {
    let owner = Driver::new(
        r#"
        C4:AddVariable('Shared','initial','STRING')
        function ExecuteCommand(command)
            if command=='SET' then print('owner before');C4:SetVariable('Shared','loop');print('owner after')
            elseif command=='MARK' then print('owner reentrant mark') end
        end
    "#,
    );
    let watcher = Driver::new(
        r#"
        function OnWatchedVariableChanged(owner,variable,value)
            if value=='loop' then
                print('watcher before');C4:SendToDevice(owner,'MARK',{})
                while true do pcall(function() for i=1,10000 do local x=i*i end end) end
            end
        end
        function ExecuteCommand() assert(C4:RegisterVariableListener(52,1001)==true) end
    "#,
    );
    let mut router = DriverRouter::default();
    let deadline = Duration::from_secs(1);
    owner.load(&mut router, 52, deadline);
    watcher.load(&mut router, 53, deadline);
    command(&mut router, 53, "REGISTER", BTreeMap::new());
    messages(&mut router);
    let started = Instant::now();
    assert!(matches!(
        router.execute_command(52, "SET", BTreeMap::new()),
        Err(WorkerError::Deadline { .. })
    ));
    assert!(started.elapsed() < Duration::from_secs(4));
    assert!(router.process_id(52).is_none() && router.process_id(53).is_none());
    assert_eq!(
        messages(&mut router),
        ["owner before", "watcher before", "owner reentrant mark"]
    );
}

#[test]
fn stopped_watchers_are_unregistered_and_snapshot_capacity_is_explicit() {
    let mut router = DriverRouter::default();
    assert!(router.seed_variable(0, 1, "x".into()).is_err());
    assert!(router.seed_variable(1, 0, "x".into()).is_err());
    assert!(router.seed_variable(1, 1, "x".repeat(3 << 20)).is_err());
    router.seed_variable(100001, 1, "start".into()).unwrap();
    let driver = Driver::new(
        "function ExecuteCommand() C4:RegisterVariableListener(100001,1) end; function OnWatchedVariableChanged() print('watched') end",
    );
    driver.load(&mut router, 9, Duration::from_secs(5));
    command(&mut router, 9, "WATCH", BTreeMap::new());
    messages(&mut router);
    router.stop(9);
    router.publish_variable_change(100001, 1, "later").unwrap();
    assert!(messages(&mut router).is_empty());
}
