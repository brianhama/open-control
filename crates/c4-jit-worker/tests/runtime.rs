use c4_drivers::{
    DriverPackage, DriverRuntime, DriverVersionInfo, HostEffect, PackageLimits, RuntimeConfig,
    SupervisedDriver, WorkerError, WorkerLimits, WorkerRequest, WorkerResponse,
};
use std::{
    collections::BTreeMap,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

const WORKER: &str = env!("CARGO_BIN_EXE_c4-driver-worker-jit");

#[test]
fn real_jit_workers_deliver_synchronous_watched_changes_with_reentrant_owner_calls() {
    let owner = Fixture::new(
        r#"
        C4:AddVariable('Shared','initial','STRING')
        function ExecuteCommand(command)
            if command=='SET' then print('owner before');C4:SetVariable('Shared','changed');print('owner after')
            elseif command=='READ' then print('owner reentered '..Variables.Shared) end
        end
    "#,
        &[],
    );
    let watcher = Fixture::new(
        r#"
        function OnWatchedVariableChanged(owner,variable,value)
            print('watched '..value)
            if value=='changed' then C4:SendToDevice(owner,'READ',{}) end
        end
        function ExecuteCommand() assert(C4:RegisterVariableListener(52,1001)==true) end
    "#,
        &[],
    );
    let mut router = c4_drivers::DriverRouter::default();
    for (id, fixture) in [(52, &owner), (53, &watcher)] {
        let response = router
            .spawn(
                id,
                WORKER,
                fixture.0.join("driver.c4z"),
                RuntimeConfig::default(),
                WorkerLimits::default(),
            )
            .unwrap();
        assert_ok(&response);
    }
    assert_ok(
        &router
            .execute_command(53, "WATCH", BTreeMap::new())
            .unwrap(),
    );
    assert_ok(&router.execute_command(52, "SET", BTreeMap::new()).unwrap());
    let messages: Vec<_> = router
        .take_observations()
        .into_iter()
        .flat_map(|observation| observation.response.effects)
        .filter_map(|effect| match effect {
            HostEffect::DebugLog { message } => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(
        messages,
        [
            "watched initial",
            "owner before",
            "watched changed",
            "owner reentered changed",
            "owner after"
        ]
    );
}

struct Fixture(PathBuf);
impl Fixture {
    fn new(source: &str, modules: &[(&str, &[u8])]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = std::env::temp_dir().join(format!(
            "c4-jit-runtime-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&directory).unwrap();
        let manifest = b"<devicedata><config><properties><property><name>Status</name><default>Idle</default></property></properties><script jit='1' file='driver.lua'/></config></devicedata>";
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in std::iter::once(("driver.xml", manifest.as_slice()))
            .chain(std::iter::once(("driver.lua", source.as_bytes())))
            .chain(modules.iter().copied())
        {
            archive
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            archive.write_all(bytes).unwrap();
        }
        std::fs::write(
            directory.join("driver.c4z"),
            archive.finish().unwrap().into_inner(),
        )
        .unwrap();
        Self(directory)
    }
    fn spawn(&self, config: RuntimeConfig) -> (SupervisedDriver, WorkerResponse) {
        self.spawn_with_limits(config, WorkerLimits::default())
    }
    fn spawn_with_limits(
        &self,
        config: RuntimeConfig,
        limits: WorkerLimits,
    ) -> (SupervisedDriver, WorkerResponse) {
        SupervisedDriver::spawn(WORKER, self.0.join("driver.c4z"), config, limits).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn assert_ok(response: &WorkerResponse) {
    assert!(response.ok, "{:?}", response.error);
    assert!(response.partial_effects_available);
    assert!(!response.effects_delivered_to_devices);
}
fn debug(message: &str) -> HostEffect {
    HostEffect::DebugLog {
        message: message.into(),
    }
}

#[test]
fn declared_jit_package_runs_actual_jit_lifecycle_and_command_in_supervised_process() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/jit-driver.c4i");
    let (mut worker, initialized) = SupervisedDriver::spawn(
        WORKER,
        package,
        RuntimeConfig::default(),
        WorkerLimits::default(),
    )
    .unwrap();
    assert_ok(&initialized);
    let response = worker.lifecycle("OnDriverInit").unwrap();
    assert_ok(&response);
    assert!(response.effects.iter().any(|effect|matches!(effect,HostEffect::PropertyUpdated{name,value} if name=="Status"&&value.starts_with("LuaJIT 2.1"))));
    let response = worker
        .execute_command(
            "SetStatus",
            BTreeMap::from([("VALUE".into(), "completed".into())]),
        )
        .unwrap();
    assert_ok(&response);
    assert_eq!(
        response.effects,
        vec![HostEffect::PropertyUpdated {
            name: "Status".into(),
            value: "completed".into()
        }]
    );
}

#[test]
fn jit_requires_supervision_and_rejects_the_other_vm_before_decryption() {
    let jit = DriverPackage::from_xml(
        "<devicedata><config><script jit='1'>return</script></config></devicedata>",
        PackageLimits::default(),
    )
    .unwrap();
    let error = DriverRuntime::new(&jit, RuntimeConfig::default())
        .err()
        .expect("LuaJIT must require a process watchdog");
    assert!(error.to_string().contains("supervised"), "{error}");
    let fixture = Fixture::new("return", &[]);
    for declaration in [
        "<script>return</script>",
        "<script encryption='1'>invalid</script>",
    ] {
        let package = fixture.0.join("puc.c4i");
        std::fs::write(
            &package,
            format!("<devicedata><config>{declaration}</config></devicedata>"),
        )
        .unwrap();
        let (_, response) = SupervisedDriver::spawn(
            WORKER,
            package,
            RuntimeConfig::default(),
            WorkerLimits::default(),
        )
        .unwrap();
        assert!(!response.ok && !response.partial_effects_available);
        assert!(response.effects.is_empty());
        assert!(response.error.unwrap().contains("Lua 5.1 worker profile"));
    }
}

#[test]
fn restores_luajit_libraries_and_native_module_semantics_with_private_globals() {
    let fixture = Fixture::new(
        r#"
        assert(type(jit.version)=='string' and type(jit.status)=='function')
        assert(bit.band(0xff,0x0f)==15 and require('bit')==bit)
        assert(io==nil and os==nil and debug==nil and ffi==nil)
        assert(package.loadlib==nil and package.cpath=='' and not pcall(require,'ffi'))
        assert(load==nil and loadstring==nil and loadfile==nil and dofile==nil)
        local a=require('lib.counter');assert(a==require('lib.counter') and a.count==1)
        assert(require('pkg').value=='init' and require('legacy').value=='legacy')
        local count=0;package.preload.uncached=function()count=count+1;return false end
        assert(require('uncached')==false and require('uncached')==false and count==2)
        local ok,err=pcall(require,'cycle_a');assert(not ok and tostring(err):find('loop or previous error'))
        assert(not pcall(require,'../outside') and not pcall(require,'binary'))
        count=0
        function ExecuteCommand(command)
            count=count+1
            local co=coroutine.create(function()return count end)
            local resumed,result=coroutine.resume(co);assert(resumed and result==count)
            assert(not xpcall(function()error('caught')end,function(e)return e end))
            C4:DebugLog(tostring(count))
            if command=='FAIL' then error('expected callback error') end
        end
    "#,
        &[
            (
                "lib/counter.lua",
                b"module_count=(module_count or 0)+1;return {count=module_count}",
            ),
            ("pkg/init.lua", b"return {value='init'}"),
            (
                "legacy.lua",
                b"module('legacy',package.seeall);value='legacy'",
            ),
            ("cycle_a.lua", b"return require('cycle_b')"),
            ("cycle_b.lua", b"return require('cycle_a')"),
            ("binary.lua", b"\x1bLJ\x02 synthetic bytecode"),
        ],
    );
    let (mut a, init) = fixture.spawn(RuntimeConfig::default());
    assert_ok(&init);
    let (mut b, init) = fixture.spawn(RuntimeConfig::default());
    assert_ok(&init);
    let failed = a.execute_command("FAIL", BTreeMap::new()).unwrap();
    assert!(!failed.ok && failed.partial_effects_available);
    assert_eq!(failed.effects, vec![debug("1")]);
    assert_eq!(
        a.execute_command("OK", BTreeMap::new()).unwrap().effects,
        vec![debug("2")]
    );
    assert_eq!(
        b.execute_command("OK", BTreeMap::new()).unwrap().effects,
        vec![debug("1")]
    );
}

#[test]
fn configured_libraries_keep_package_precedence_case_and_confinement() {
    let fixture = Fixture::new(
        r#"
        local a=require('shared');assert(a==require('shared') and a.count==1)
        package.path='?.lua;?/init.lua;vendor/?.lua'
        assert(require('choice').kind=='package' and require('nested').kind=='builtin')
        assert(not pcall(require,'SHARED') and not pcall(require,'../outside'))
        assert(not pcall(require,'binary'))
        function OnDriverInit()C4:DebugLog('libraries initialized')end
    "#,
        &[("choice.lua", b"return {kind='package'}")],
    );
    let library = fixture.0.join("lua");
    std::fs::create_dir_all(library.join("vendor")).unwrap();
    for (name, source) in [
        ("shared.lua", "count=(count or 0)+1;return {count=count}"),
        ("choice.lua", "error('package must win')"),
        ("vendor/nested.lua", "return {kind='builtin'}"),
        ("binary.lua", "\u{1b}LJ synthetic bytecode"),
    ] {
        std::fs::write(library.join(name), source).unwrap();
    }
    std::fs::write(fixture.0.join("outside.lua"), "error('escaped directory')").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(fixture.0.join("outside.lua"), library.join("escape.lua")).unwrap();
    let (mut worker, init) = fixture.spawn(RuntimeConfig {
        builtin_module_directories: vec![library],
        ..Default::default()
    });
    assert_ok(&init);
    #[cfg(unix)]
    {
        let response = worker.execute_command("LUA_COMMANDS",BTreeMap::from([("COMMANDS".into(),"local ok,err=pcall(require,'escape');assert(not ok and tostring(err):find('escapes configured directory'))".into())])).unwrap();
        assert_ok(&response);
    }
    let response = worker.lifecycle("OnDriverInit").unwrap();
    assert_ok(&response);
    assert_eq!(response.effects, vec![debug("libraries initialized")]);
    let (_, no_libraries) = fixture.spawn(RuntimeConfig::default());
    assert!(!no_libraries.ok && no_libraries.error.unwrap().contains("module 'shared'"));
}

#[test]
fn numeric_literals_cannot_autoload_a_reachable_ffi_module() {
    let fixture = Fixture::new(
        r#"
        local integer=1LL;local imaginary=1i
        assert(type(integer)=='cdata' and type(imaginary)=='cdata')
        local function check()
            assert(ffi==nil and package.loaded.ffi==nil)
            assert(not pcall(require,'ffi'))
            assert(not pcall(require,'jit.util') and not pcall(require,'jit.profile'))
        end
        check()
        assert(type(require('literal'))=='cdata');check()
        assert(type(require('builtin_literal'))=='cdata');check()
        assert(not pcall(require,'broken'));check()
        function OnDriverInit()check();C4:DebugLog('ffi remained unavailable')end
        "#,
        &[
            ("literal.lua", b"return 123LL"),
            ("broken.lua", b"local integer=1LL;this is invalid syntax"),
        ],
    );
    let library = fixture.0.join("lua");
    std::fs::create_dir(&library).unwrap();
    std::fs::write(library.join("builtin_literal.lua"), "return 2ULL").unwrap();
    let (mut worker, init) = fixture.spawn(RuntimeConfig {
        builtin_module_directories: vec![library],
        ..Default::default()
    });
    assert_ok(&init);
    let console = worker
        .execute_command(
            "LUA_COMMANDS",
            BTreeMap::from([(
                "COMMANDS".into(),
                "local integer=99LL;assert(type(integer)=='cdata');assert(ffi==nil and package.loaded.ffi==nil and not pcall(require,'ffi'))".into(),
            )]),
        )
        .unwrap();
    assert_ok(&console);
    let response = worker.lifecycle("OnDriverInit").unwrap();
    assert_ok(&response);
    assert_eq!(response.effects, vec![debug("ffi remained unavailable")]);
}

#[test]
fn native_version_and_execute_gate_keep_state_per_worker() {
    let fixture = Fixture::new(
        r#"
        local a=C4:GetVersionInfo();local b=C4:GetVersionInfo()
        assert(a~=b and a.version=='3.3.3.660628-res' and a.builddate=='Apr  6 2023')
        a.version='changed';assert(b.version=='3.3.3.660628-res')
        function ExecuteCommand(command)
            if command=='DISABLE' then assert(select('#',C4:AllowExecute(false))==0)
            elseif command=='ENABLE' then C4:AllowExecute(true)
            else error('console fell through to callback') end
        end
    "#,
        &[],
    );
    let config = RuntimeConfig {
        version_info: DriverVersionInfo::reference_profile(),
        ..Default::default()
    };
    let (mut a, init) = fixture.spawn(config.clone());
    assert_ok(&init);
    let (mut b, init) = fixture.spawn(config);
    assert_ok(&init);
    let console = BTreeMap::from([("COMMANDS".into(), "C4:DebugLog('console ran')".into())]);
    assert_eq!(
        a.execute_command("LUA_COMMANDS", console.clone())
            .unwrap()
            .effects,
        vec![debug("console ran")]
    );
    assert_ok(&a.execute_command("DISABLE", BTreeMap::new()).unwrap());
    let disabled = a.execute_command("LUA_COMMANDS", console.clone()).unwrap();
    assert_ok(&disabled);
    assert_eq!(disabled.callback_invoked, Some(false));
    assert!(disabled.effects.is_empty());
    assert_eq!(
        b.execute_command("LUA_COMMANDS", console.clone())
            .unwrap()
            .effects,
        vec![debug("console ran")]
    );
    assert_ok(&a.execute_command("ENABLE", BTreeMap::new()).unwrap());
    assert_eq!(
        a.execute_command("LUA_COMMANDS", console).unwrap().effects,
        vec![debug("console ran")]
    );
}

#[test]
fn variable_property_proxy_and_timer_callbacks_update_before_delivery() {
    let fixture = Fixture::new(
        r#"
        C4:AddVariable('External','initial','STRING')
        local timer=C4:AddTimer(10000,'MILLISECONDS',true)
        function OnVariableChanged(name)
            assert(name=='External' and C4:GetVariable(41,1001)==Variables[name])
            C4:DebugLog(Variables[name]);if Variables[name]=='fail' then error('callback failure') end
        end
        function OnPropertyChanged(name)C4:DebugLog(name..'='..Properties[name])end
        function ReceivedFromProxy(binding,command,params)C4:SendToProxy(binding,command,params,'NOTIFY')end
        function OnTimerExpired(id)assert(id==timer);C4:DebugLog('timer expired');C4:KillTimer(id)end
        function ExecuteCommand()C4:DebugLog(Variables.External)end
    "#,
        &[],
    );
    let (mut worker, init) = fixture.spawn(RuntimeConfig {
        device_id: 41,
        ..Default::default()
    });
    assert_ok(&init);
    assert_eq!(init.effects.len(), 2);
    let ignored = worker.variable_changed(42, 1001, "ignored").unwrap();
    assert_ok(&ignored);
    assert_eq!(ignored.callback_invoked, Some(false));
    let updated = worker.variable_changed(41, 1001, "updated").unwrap();
    assert_ok(&updated);
    assert_eq!(updated.effects, vec![debug("updated")]);
    let failed = worker.variable_changed(41, 1001, "fail").unwrap();
    assert!(!failed.ok && failed.partial_effects_available);
    assert_eq!(failed.effects, vec![debug("fail")]);
    assert_eq!(
        worker
            .execute_command("REPORT", BTreeMap::new())
            .unwrap()
            .effects,
        vec![debug("fail")]
    );
    let changed = worker
        .request(WorkerRequest::PropertyChanged {
            name: "Status".into(),
            value: "updated".into(),
        })
        .unwrap();
    assert_ok(&changed);
    assert_eq!(changed.effects, vec![debug("Status=updated")]);
    let routed = worker
        .request(WorkerRequest::ReceivedFromProxy {
            binding_id: 5001,
            command: "PLAY".into(),
            params: BTreeMap::from([("VALUE".into(), "requested".into())]),
        })
        .unwrap();
    assert_ok(&routed);
    assert_eq!(
        routed.effects,
        vec![HostEffect::SendToProxy {
            binding_id: 5001,
            command: "PLAY".into(),
            params: serde_json::json!({"VALUE":"requested"}),
            message_type: Some("NOTIFY".into())
        }]
    );
    let fired = worker.poll_timers_at(20_000).unwrap();
    assert_ok(&fired);
    assert_eq!(fired.timer_expirations, Some(1));
    assert_eq!(
        fired.effects,
        vec![
            debug("timer expired"),
            HostEffect::TimerCanceled { timer_id: 1 }
        ]
    );
    assert_eq!(
        worker.poll_timers_at(30_000).unwrap().timer_expirations,
        Some(0)
    );
}

#[test]
fn lua_and_host_limits_return_errors_and_leave_a_live_worker() {
    for (source, config, expected, effects) in [
        (
            "jit.off();function OnDriverInit()while true do end end",
            RuntimeConfig {
                instruction_limit: 10_000,
                ..Default::default()
            },
            "instruction limit",
            vec![],
        ),
        (
            "function OnDriverInit()local a=string.rep('x',4000000)end",
            RuntimeConfig {
                memory_limit_bytes: 1 << 20,
                ..Default::default()
            },
            "memory",
            vec![],
        ),
        (
            "function OnDriverInit()C4:DebugLog('first');C4:DebugLog('second')end",
            RuntimeConfig {
                max_effects: 1,
                ..Default::default()
            },
            "effect limit",
            vec![debug("first")],
        ),
    ] {
        let fixture = Fixture::new(source, &[]);
        let (mut worker, init) = fixture.spawn(config);
        assert_ok(&init);
        let response = worker.lifecycle("OnDriverInit").unwrap();
        assert!(!response.ok && response.partial_effects_available);
        assert!(response.error.unwrap().to_lowercase().contains(expected));
        assert_eq!(response.effects, effects);
        assert_ok(&worker.lifecycle("MissingCallback").unwrap());
    }
}

#[cfg(unix)]
fn assert_reaped(pid: u32) {
    unsafe {
        let mut status = 0;
        assert_eq!(libc::waitpid(pid as i32, &mut status, libc::WNOHANG), -1);
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ECHILD)
        );
    }
}

#[test]
fn hard_deadline_stops_native_work_and_coroutine_loops_and_reaps() {
    for source in [
        "function OnDriverInit()C4:DebugLog('pending');string.match(string.rep('a',40),string.rep('a?',40)..string.rep('a',40)..'b')end",
        "function OnDriverInit()jit.on();local co=coroutine.create(function()while true do end end);assert(coroutine.resume(co))end",
    ] {
        let fixture = Fixture::new(source, &[]);
        let (mut worker, init) = fixture.spawn_with_limits(
            RuntimeConfig {
                instruction_limit: u64::MAX,
                ..Default::default()
            },
            WorkerLimits {
                deadline: Duration::from_millis(500),
                ..Default::default()
            },
        );
        assert_ok(&init);
        let pid = worker.process_id().unwrap();
        let started = Instant::now();
        assert!(matches!(
            worker.lifecycle("OnDriverInit"),
            Err(WorkerError::Deadline { .. })
        ));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(worker.process_id().is_none());
        assert!(matches!(
            worker.lifecycle("OnDriverInit"),
            Err(WorkerError::Unavailable)
        ));
        #[cfg(unix)]
        assert_reaped(pid);
        #[cfg(not(unix))]
        let _ = pid;
    }
}

#[test]
fn drop_reaps_an_idle_jit_worker() {
    let fixture = Fixture::new("return", &[]);
    let (worker, init) = fixture.spawn(RuntimeConfig::default());
    assert_ok(&init);
    let pid = worker.process_id().unwrap();
    drop(worker);
    #[cfg(unix)]
    assert_reaped(pid);
    #[cfg(not(unix))]
    let _ = pid;
}

#[test]
fn compiled_traces_execute_and_remain_subject_to_the_process_deadline() {
    let fixture = Fixture::new(
        r#"
        jit.on();jit.opt.start('hotloop=1')
        local traces=0
        jit.attach(function(event)if event=='stop' then traces=traces+1 end end,'trace')
        local function sum(limit)
            local result=0
            for i=1,limit do result=result+i end
            return result
        end
        function ExecuteCommand(command)
            assert(jit.status())
            if command=='WARM' then
                assert(sum(100000)==5000050000 and traces>0)
                C4:DebugLog('compiled trace executed')
            else sum(math.huge) end
        end
        "#,
        &[],
    );
    let (mut worker, init) = fixture.spawn_with_limits(
        RuntimeConfig {
            instruction_limit: u64::MAX,
            ..Default::default()
        },
        WorkerLimits {
            deadline: Duration::from_millis(500),
            ..Default::default()
        },
    );
    assert_ok(&init);
    let warm = worker.execute_command("WARM", BTreeMap::new()).unwrap();
    assert_ok(&warm);
    assert_eq!(warm.effects, vec![debug("compiled trace executed")]);
    let pid = worker.process_id().unwrap();
    assert!(matches!(
        worker.execute_command("SPIN", BTreeMap::new()),
        Err(WorkerError::Deadline { .. })
    ));
    #[cfg(unix)]
    assert_reaped(pid);
    #[cfg(not(unix))]
    let _ = pid;
}

#[test]
fn modern_timers_preserve_userdata_and_coalesce_in_supervised_jit_worker() {
    let fixture = Fixture::new(
        r#"
        function OnDriverLateInit()
            assert(jit and jit.status())
            callbacks = 0
            timer = C4:SetTimer(250, function(...)
                assert(select('#', ...) == 2)
                local handle, skips = ...
                assert(rawequal(handle, timer))
                callbacks = callbacks + 1
                print('repeat:' .. skips)
                if callbacks == 2 then assert(select('#', handle:Cancel()) == 0) end
            end, true)
            C4:SetTimer(500, function(...)
                assert(select('#', ...) == 1)
                print('once')
            end)
        end
        function OnTimerExpired() error('wrong timer API callback') end
    "#,
        &[],
    );
    let (mut worker, init) = fixture.spawn(RuntimeConfig::default());
    assert_ok(&init);
    assert_ok(&worker.poll_timers_at(10_000).unwrap());
    assert_ok(&worker.lifecycle("OnDriverLateInit").unwrap());
    let fired = worker.poll_timers_at(10_600).unwrap();
    assert_ok(&fired);
    assert_eq!(fired.timer_expirations, Some(2));
    assert_eq!(fired.effects, [debug("repeat:1"), debug("once")]);
    let fired = worker.poll_timers_at(10_750).unwrap();
    assert_ok(&fired);
    assert_eq!(fired.timer_expirations, Some(1));
    assert_eq!(
        fired.effects,
        [debug("repeat:0"), HostEffect::TimerCanceled { timer_id: 1 }]
    );
    assert_eq!(
        worker.poll_timers_at(20_000).unwrap().timer_expirations,
        Some(0)
    );
}
