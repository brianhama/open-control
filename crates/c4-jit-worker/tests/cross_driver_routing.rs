use c4_drivers::{
    DriverRouter, HostEffect, RuntimeConfig, WorkerError, WorkerLimits, WorkerRequest,
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
const JIT_WORKER: &str = env!("CARGO_BIN_EXE_c4-driver-worker-jit");
struct Fixture(PathBuf);
impl Fixture {
    fn new(source: &str, jit: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "c4-jit-route-{}-{}.c4i",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let attribute = if jit { " jit='1'" } else { "" };
        let assertion = if jit {
            "assert(jit and jit.version)"
        } else {
            "assert(jit==nil and _VERSION=='Lua 5.1')"
        };
        let xml = format!(
            "<devicedata><config><script{attribute}><![CDATA[{assertion}\n{}]]></script></config></devicedata>",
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
    fn load(&self, router: &mut DriverRouter, id: u32, worker: &str) {
        let response = router
            .spawn(
                id,
                worker,
                &self.0,
                RuntimeConfig::default(),
                WorkerLimits::default(),
            )
            .unwrap();
        assert!(response.ok, "{:?}", response.error);
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn replay(a_jit: bool, b_jit: bool, lua51: &str) {
    let a = Fixture::new(
        include_str!("../../../tools/reference/cross_driver_a.lua"),
        a_jit,
    );
    let b = Fixture::new(
        include_str!("../../../tools/reference/cross_driver_b.lua"),
        b_jit,
    );
    let mut router = DriverRouter::default();
    a.load(&mut router, 52, if a_jit { JIT_WORKER } else { lua51 });
    b.load(&mut router, 53, if b_jit { JIT_WORKER } else { lua51 });
    router.take_observations();
    assert!(
        router
            .execute_command(52, "START", BTreeMap::new())
            .unwrap()
            .ok
    );
    let actual: Vec<_> = router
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
    assert_eq!(actual, expected);
}

#[test]
fn jit_instances_reenter_and_match_the_original_native_trace() {
    replay(true, true, "")
}

#[test]
fn a_compiled_receiver_still_uses_the_root_absolute_process_deadline() {
    let a = Fixture::new(
        "function ExecuteCommand() print('before call');C4:SendToDevice(2,'BLOCK',{}) end",
        true,
    );
    let b = Fixture::new(
        "function ExecuteCommand()while true do pcall(function()while true do end end) end end",
        true,
    );
    let mut router = DriverRouter::default();
    a.load(&mut router, 1, JIT_WORKER);
    b.load(&mut router, 2, JIT_WORKER);
    router.take_observations();
    let before = Instant::now();
    assert!(matches!(
        router.request_until(
            1,
            WorkerRequest::ExecuteCommand {
                command: "START".into(),
                params: BTreeMap::new()
            },
            Instant::now() + Duration::from_millis(150)
        ),
        Err(WorkerError::Deadline { .. })
    ));
    assert!(before.elapsed() < Duration::from_secs(2));
    assert_eq!(router.process_id(1), None);
    assert_eq!(router.process_id(2), None);
}

#[test]
#[ignore = "requires C4_LUA51_WORKER pointing to a separately built current Lua 5.1 worker"]
fn lua51_and_jit_workers_route_and_reenter_in_both_directions() {
    let lua51 = std::env::var("C4_LUA51_WORKER").expect("explicit Lua 5.1 worker path");
    replay(false, true, &lua51);
    replay(true, false, &lua51);
}
