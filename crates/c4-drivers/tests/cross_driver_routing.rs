use c4_drivers::{
    DriverRouter, HostEffect, RouterLimits, RuntimeConfig, WorkerError, WorkerLimits,
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(source: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "c4-cross-route-{}-{}.c4i",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let xml = format!(
            "<devicedata><config><script><![CDATA[{}]]></script></config></devicedata>",
            source.replace("]]>", "]]]]><![CDATA[>")
        );
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        std::io::Write::write_all(&mut file, xml.as_bytes()).unwrap();
        Self(path)
    }
    fn load(&self, router: &mut DriverRouter, id: u32, config: RuntimeConfig, deadline: Duration) {
        let loaded = router
            .spawn(
                id,
                env!("CARGO_BIN_EXE_c4-driver-worker"),
                &self.0,
                config,
                WorkerLimits {
                    deadline,
                    ..WorkerLimits::default()
                },
            )
            .unwrap();
        assert!(loaded.ok, "{:?}", loaded.error);
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn logs(router: &mut DriverRouter) -> Vec<String> {
    router
        .take_observations()
        .into_iter()
        .flat_map(|observation| observation.response.effects)
        .filter_map(|effect| match effect {
            HostEffect::DebugLog { message } => Some(message),
            _ => None,
        })
        .collect()
}

#[test]
fn synchronous_cross_worker_cycle_reenters_live_vm_before_the_caller_resumes() {
    let a = Fixture::new(
        r#"
        state=0
        function ExecuteCommand(command,params)
            if command=='START' then
                print('A before')
                assert(select('#',C4:SendToDevice(2,'STEP',{VALUE=37}))==0)
                print('A after '..state)
            elseif command=='REENTER' then
                assert(type(params.VALUE)=='string')
                state=tonumber(params.VALUE)
                print('A reenter '..state)
            end
        end
    "#,
    );
    let b = Fixture::new(
        r#"
        function ExecuteCommand(command,params)
            assert(command=='STEP')
            print('B before')
            C4:SendToDevice(1,'REENTER',{VALUE=params.VALUE})
            print('B after')
        end
    "#,
    );
    let mut router = DriverRouter::default();
    a.load(
        &mut router,
        1,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    b.load(
        &mut router,
        2,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    router.take_observations();
    let response = router.execute_command(1, "START", BTreeMap::new()).unwrap();
    assert!(response.ok, "{:?}", response.error);
    assert_eq!(
        logs(&mut router),
        [
            "A before",
            "B before",
            "A reenter 37",
            "B after",
            "A after 37"
        ]
    );
    assert!(router.process_id(1).is_some() && router.process_id(2).is_some());
}

#[test]
fn missing_targets_and_receiver_errors_do_not_throw_in_the_sender() {
    let a = Fixture::new(
        r#"
        function ExecuteCommand()
            assert(select('#',C4:SendToDevice(2,'FAIL',{}))==0)
            print('after receiver error')
            assert(select('#',C4:SendToDevice(999,'ABSENT',{}))==0)
            print('after absent')
        end
    "#,
    );
    let b = Fixture::new(
        "function ExecuteCommand() print('receiver before error');error('synthetic receiver failure') end",
    );
    let mut router = DriverRouter::default();
    a.load(
        &mut router,
        1,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    b.load(
        &mut router,
        2,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    router.take_observations();
    assert!(
        router
            .execute_command(1, "START", BTreeMap::new())
            .unwrap()
            .ok
    );
    let observations = router.take_observations();
    assert!(
        observations
            .iter()
            .any(|o| o.device_id == 2 && !o.response.ok && o.response.partial_effects_available)
    );
    let effects: Vec<_> = observations
        .into_iter()
        .flat_map(|o| o.response.effects)
        .collect();
    let messages: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            HostEffect::DebugLog { message } => Some(message.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        messages,
        [
            "receiver before error",
            "after receiver error",
            "after absent"
        ]
    );
    assert!(effects.iter().any(|effect| matches!(
        effect,
        HostEffect::RemoteDeviceCommand {
            device_id: 999,
            found: false,
            ..
        }
    )));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        HostEffect::RemoteDeviceCommand {
            device_id: 2,
            found: true,
            succeeded: false,
            ..
        }
    )));
}

#[test]
fn one_absolute_deadline_reaps_all_suspended_callers_and_preserves_prior_effects() {
    let a = Fixture::new(
        "function ExecuteCommand() print('committed before call');C4:SendToDevice(2,'BLOCK',{});print('must not run') end",
    );
    let b = Fixture::new(
        "function ExecuteCommand() print('receiver started');while true do pcall(function()while true do end end) end end",
    );
    let mut router = DriverRouter::default();
    a.load(
        &mut router,
        1,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    b.load(
        &mut router,
        2,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    router.take_observations();
    let started = Instant::now();
    assert!(matches!(
        router.request_until(
            1,
            c4_drivers::WorkerRequest::ExecuteCommand {
                command: "START".into(),
                params: BTreeMap::new()
            },
            Instant::now() + Duration::from_millis(150)
        ),
        Err(WorkerError::Deadline { .. })
    ));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(router.process_id(1), None);
    assert_eq!(router.process_id(2), None);
    assert!(router.is_faulted(1) && router.is_faulted(2));
    assert_eq!(logs(&mut router), ["committed before call"]);
}

#[test]
fn finite_depth_limit_stops_a_cross_worker_cycle_without_refreshing_the_vm_budget() {
    let a = Fixture::new("function ExecuteCommand() C4:SendToDevice(2,'AGAIN',{}) end");
    let b = Fixture::new("function ExecuteCommand() C4:SendToDevice(1,'AGAIN',{}) end");
    let mut router = DriverRouter::new(RouterLimits {
        max_call_depth: 8,
        ..RouterLimits::default()
    })
    .unwrap();
    a.load(
        &mut router,
        1,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    b.load(
        &mut router,
        2,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    router.take_observations();
    assert!(
        matches!(router.execute_command(1,"LOOP",BTreeMap::new()),Err(WorkerError::Protocol(message)) if message.contains("depth"))
    );
    assert_eq!(router.process_id(1), None);
    assert_eq!(router.process_id(2), None);
}

#[test]
fn two_driver_observations_match_the_original_director_trace_exactly() {
    let a = Fixture::new(include_str!("../../../tools/reference/cross_driver_a.lua"));
    let b = Fixture::new(include_str!("../../../tools/reference/cross_driver_b.lua"));
    let mut router = DriverRouter::default();
    a.load(
        &mut router,
        52,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    b.load(
        &mut router,
        53,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    router.take_observations();
    assert!(
        router
            .execute_command(52, "START", BTreeMap::new())
            .unwrap()
            .ok
    );
    let markers: Vec<_> = router
        .take_observations()
        .into_iter()
        .flat_map(|o| o.response.effects)
        .filter_map(|effect| match effect {
            HostEffect::ErrorLog { message } => {
                message.strip_prefix("C4V2_CROSS_ROUTE ").map(str::to_owned)
            }
            _ => None,
        })
        .collect();
    let native: serde_json::Value = serde_json::from_str(include_str!(
        "../../../docs/evidence/items/cross-driver-route.json"
    ))
    .unwrap();
    let expected: Vec<_> = native["markers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_owned())
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(markers, expected);
}

#[test]
fn vm_effect_limits_remain_cumulative_when_host_calls_flush_prior_effects() {
    let a = Fixture::new(
        "function ExecuteCommand() for i=1,10 do C4:SendToDevice(2,'STEP',{}) end end",
    );
    let b = Fixture::new(
        "count=0;function ExecuteCommand() count=count+1;print('received '..count) end",
    );
    let mut router = DriverRouter::default();
    a.load(
        &mut router,
        1,
        RuntimeConfig {
            max_effects: 6,
            ..RuntimeConfig::default()
        },
        Duration::from_secs(5),
    );
    b.load(
        &mut router,
        2,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    router.take_observations();
    let response = router.execute_command(1, "START", BTreeMap::new()).unwrap();
    assert!(!response.ok && response.error.unwrap().contains("effect limit"));
    assert_eq!(
        logs(&mut router),
        ["received 1", "received 2", "received 3"]
    );
    assert!(router.process_id(1).is_some());
}

#[test]
fn a_reentrant_vm_keeps_its_existing_instruction_budget() {
    let a = Fixture::new(
        r#"
        count=0
        function ExecuteCommand(command)
            if command=='CHECK' then assert(count<5000);print('bounded')
            else
                for i=1,500 do count=count+1 end
                C4:SendToDevice(2,'AGAIN',{})
            end
        end
    "#,
    );
    let b = Fixture::new("function ExecuteCommand() C4:SendToDevice(1,'AGAIN',{}) end");
    let mut router = DriverRouter::new(RouterLimits {
        max_call_depth: 64,
        ..RouterLimits::default()
    })
    .unwrap();
    a.load(
        &mut router,
        1,
        RuntimeConfig {
            instruction_limit: 8000,
            ..RuntimeConfig::default()
        },
        Duration::from_secs(5),
    );
    b.load(
        &mut router,
        2,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    router.take_observations();
    assert!(
        router
            .execute_command(1, "START", BTreeMap::new())
            .unwrap()
            .ok
    );
    assert!(
        router
            .take_observations()
            .iter()
            .any(|o| o.device_id == 1 && !o.response.ok)
    );
    assert!(
        router
            .execute_command(1, "CHECK", BTreeMap::new())
            .unwrap()
            .ok
    );
    assert_eq!(logs(&mut router), ["bounded"]);
}

#[test]
fn real_unavailable_instances_are_distinct_from_absent_targets() {
    let a = Fixture::new(
        "function ExecuteCommand() assert(select('#',C4:SendToDevice(7,'NATIVE',{}))==0) end",
    );
    let mut router = DriverRouter::default();
    router
        .register_unavailable_target(7, "native lifecycle callbacks are unavailable".into())
        .unwrap();
    a.load(
        &mut router,
        1,
        RuntimeConfig::default(),
        Duration::from_secs(5),
    );
    router.take_observations();
    assert!(
        router
            .execute_command(1, "START", BTreeMap::new())
            .unwrap()
            .ok
    );
    assert!(router.take_observations().iter().flat_map(|o|&o.response.effects).any(|effect|matches!(effect,HostEffect::RemoteDeviceCommand{device_id:7,found:true,succeeded:false,error:Some(error),..} if error.contains("native lifecycle"))));
}
