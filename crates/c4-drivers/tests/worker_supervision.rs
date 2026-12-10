use c4_drivers::{HostEffect, RuntimeConfig, SupervisedDriver, WorkerError, WorkerLimits};
use std::{
    collections::BTreeMap,
    io::{Cursor, Write},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

static NEXT: AtomicU64 = AtomicU64::new(1);
struct Fixture(PathBuf);
impl Fixture {
    fn new(source: &str, modules: &[(&str, &str)]) -> Self {
        let name = format!(
            "c4-worker-test-{}-{}.c4z",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in std::iter::once((
            "driver.xml",
            "<devicedata><config><script file='driver.lua'/></config></devicedata>",
        ))
        .chain(std::iter::once(("driver.lua", source)))
        .chain(modules.iter().copied())
        {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes.as_bytes()).unwrap();
        }
        std::fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
        Self(path)
    }
    fn spawn(&self, deadline: Duration) -> (SupervisedDriver, c4_drivers::WorkerResponse) {
        SupervisedDriver::spawn(
            env!("CARGO_BIN_EXE_c4-driver-worker"),
            &self.0,
            RuntimeConfig::default(),
            WorkerLimits {
                deadline,
                ..WorkerLimits::default()
            },
        )
        .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn unsolicited_output_cannot_hold_the_bounded_reader_during_teardown() {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::temp_dir().join(format!(
        "c4-flood-worker-{}-{}.sh",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let response = c4_drivers::WorkerResponse {
        ok: true,
        callback_invoked: None,
        timer_expirations: None,
        effects: Vec::new(),
        error: None,
        partial_effects_available: true,
        effects_delivered_to_devices: false,
        jit_setup_failure: None,
        jit_fallback: None,
    };
    let bytes = serde_json::to_vec(&response).unwrap();
    let mut frame = (bytes.len() as u32).to_le_bytes().to_vec();
    frame.extend(bytes);
    let escaped: String = frame
        .into_iter()
        .map(|byte| format!("\\{byte:03o}"))
        .collect();
    std::fs::write(
        &path,
        format!("#!/bin/sh\nset -e\nwhile :; do printf '{escaped}'; done\n"),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let (mut worker, response) = SupervisedDriver::spawn(
        &path,
        "unused.c4i",
        RuntimeConfig::default(),
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(response.ok);
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        worker.stop();
        let _ = sent.send(());
    });
    let result = received.recv_timeout(Duration::from_secs(2));
    std::fs::remove_file(path).unwrap();
    result.expect("bounded reader channel prevented worker teardown");
}

#[test]
fn external_variable_changes_filter_identity_update_before_callback_and_preserve_commits() {
    let fixture = Fixture::new(
        r#"
        C4:AddVariable('External','initial','STRING')
        local calls=0
        function OnVariableChanged(name)
            assert(name=='External')
            calls=calls+1
            assert(C4:GetVariable(1,1001)==Variables[name])
            C4:DebugLog(name..'='..Variables[name])
            if Variables[name]=='fail' then error('callback failure') end
        end
        function ExecuteCommand(command)
            if command=='SELF' then C4:SetVariable('External','self')
            else C4:DebugLog(Variables.External..':'..calls) end
        end
        "#,
        &[],
    );
    let (mut worker, initialized) = fixture.spawn(Duration::from_secs(5));
    assert!(initialized.ok);
    for (device, variable) in [(2, 1001), (1, 9999)] {
        let ignored = worker
            .variable_changed(device, variable, "ignored")
            .unwrap();
        assert!(ignored.ok);
        assert_eq!(ignored.callback_invoked, Some(false));
        assert!(ignored.effects.is_empty());
    }
    let changed = worker.variable_changed(1, 1001, "updated").unwrap();
    assert!(changed.ok);
    assert_eq!(changed.callback_invoked, Some(true));
    assert_eq!(
        changed.effects,
        vec![HostEffect::DebugLog {
            message: "External=updated".into()
        }]
    );
    let self_write = worker.execute_command("SELF", BTreeMap::new()).unwrap();
    assert!(self_write.ok);
    assert_eq!(self_write.effects.len(), 1);
    assert!(
        matches!(&self_write.effects[0], HostEffect::VariableChanged { value, .. } if value=="self")
    );
    let failed = worker.variable_changed(1, 1001, "fail").unwrap();
    assert!(!failed.ok && failed.partial_effects_available);
    assert_eq!(
        failed.effects,
        vec![HostEffect::DebugLog {
            message: "External=fail".into()
        }]
    );
    let retained = worker.execute_command("REPORT", BTreeMap::new()).unwrap();
    assert!(retained.ok);
    assert_eq!(
        retained.effects,
        vec![HostEffect::DebugLog {
            message: "fail:2".into()
        }]
    );
}

#[test]
fn invalid_external_variable_values_leave_the_variable_unchanged() {
    let fixture = Fixture::new(
        "C4:AddVariable('Flag','0','BOOL'); function OnVariableChanged() error('must not call') end; function ExecuteCommand() C4:DebugLog(Variables.Flag) end",
        &[],
    );
    let (mut worker, initialized) = fixture.spawn(Duration::from_secs(5));
    assert!(initialized.ok);
    let rejected = worker.variable_changed(1, 1001, "not-a-bool").unwrap();
    assert!(!rejected.ok && rejected.effects.is_empty());
    let retained = worker.execute_command("REPORT", BTreeMap::new()).unwrap();
    assert_eq!(
        retained.effects,
        vec![HostEffect::DebugLog {
            message: "0".into()
        }]
    );
}

#[test]
fn restores_protected_calls_coroutines_and_native_require_semantics() {
    let source = r#"
        assert(type(pcall)=='function' and type(xpcall)=='function' and type(coroutine)=='table')
        assert(io==nil and os==nil and debug==nil and package.loadlib==nil and package.cpath=='')
        local first=require('lib.counter'); local second=require('lib.counter'); assert(first==second and first.count==1)
        assert(require('pkg').value=='init')
        assert(require('legacy').value=='legacy')
        local count=0; package.preload.uncached=function() count=count+1; return false end
        assert(require('uncached')==false and require('uncached')==false and count==2)
        local ok,err=pcall(require,'cycle_a'); assert(not ok and tostring(err):find('loop or previous error'))
        assert(not pcall(require, '../etc/passwd'))
        function OnDriverInit()
            assert(not pcall(function() error('caught') end))
            local co=coroutine.create(function() C4:DebugLog('coroutine ran') end)
            assert(coroutine.resume(co)); C4:DebugLog('initialized')
        end
    "#;
    let fixture = Fixture::new(
        source,
        &[
            (
                "lib/counter.lua",
                "module_count=(module_count or 0)+1; return {count=module_count}",
            ),
            ("pkg/init.lua", "return {value='init'}"),
            (
                "legacy.lua",
                "module('legacy',package.seeall); value='legacy'",
            ),
            ("cycle_a.lua", "return require('cycle_b')"),
            ("cycle_b.lua", "return require('cycle_a')"),
        ],
    );
    let (mut worker, response) = fixture.spawn(Duration::from_secs(5));
    assert!(response.ok, "{:?}", response.error);
    let response = worker.lifecycle("OnDriverInit").unwrap();
    assert!(response.ok, "{:?}", response.error);
    assert_eq!(response.effects.len(), 2);
    assert!(!response.effects_delivered_to_devices);
}

#[test]
fn retains_partial_effects_and_private_state_after_callback_errors() {
    let fixture = Fixture::new(
        "count=0; function ExecuteCommand(command, params) count=count+1; C4:DebugLog(tostring(count)); if command=='FAIL' then error('expected') end end",
        &[],
    );
    let (mut a, init) = fixture.spawn(Duration::from_secs(5));
    assert!(init.ok);
    let (mut b, init) = fixture.spawn(Duration::from_secs(5));
    assert!(init.ok);
    let failed = a.execute_command("FAIL", BTreeMap::new()).unwrap();
    assert!(!failed.ok && failed.partial_effects_available);
    assert_eq!(
        failed.effects,
        vec![HostEffect::DebugLog {
            message: "1".into()
        }]
    );
    let continued = a.execute_command("OK", BTreeMap::new()).unwrap();
    assert!(continued.ok);
    assert_eq!(
        continued.effects,
        vec![HostEffect::DebugLog {
            message: "2".into()
        }]
    );
    assert_eq!(
        b.execute_command("OK", BTreeMap::new()).unwrap().effects,
        vec![HostEffect::DebugLog {
            message: "1".into()
        }]
    );
}

#[test]
fn hard_deadline_stops_native_pattern_work_and_reaps_worker() {
    let fixture = Fixture::new(
        "function OnDriverInit() C4:DebugLog('pending'); string.match(string.rep('a',40),string.rep('a?',40)..string.rep('a',40)..'b') end",
        &[],
    );
    let (mut worker, init) = fixture.spawn(Duration::from_millis(400));
    assert!(init.ok);
    let pid = worker.process_id().unwrap();
    let start = Instant::now();
    assert!(matches!(
        worker.lifecycle("OnDriverInit"),
        Err(WorkerError::Deadline { .. })
    ));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(worker.process_id().is_none());
    #[cfg(unix)]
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
fn drop_kills_and_reaps_idle_worker() {
    let fixture = Fixture::new("function OnDriverInit() end", &[]);
    let (worker, init) = fixture.spawn(Duration::from_secs(5));
    assert!(init.ok);
    let pid = worker.process_id().unwrap();
    drop(worker);
    #[cfg(unix)]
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
fn configured_builtin_libraries_keep_package_precedence_and_path_bounds() {
    struct Directory(PathBuf);
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let directory = Directory(std::env::temp_dir().join(format!(
        "c4-lua-libraries-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )));
    let library = directory.0.join("lua");
    std::fs::create_dir_all(library.join("vendor")).unwrap();
    std::fs::write(
        library.join("shared.lua"),
        "builtin_count=(builtin_count or 0)+1;return {count=builtin_count}",
    )
    .unwrap();
    std::fs::write(
        library.join("choice.lua"),
        "error('package module must take precedence')",
    )
    .unwrap();
    std::fs::write(library.join("vendor/nested.lua"), "return {kind='nested'}").unwrap();
    std::fs::write(
        library.join("binary.lua"),
        b"\x1bLua synthetic binary chunk",
    )
    .unwrap();
    std::fs::File::create(library.join("huge.lua"))
        .unwrap()
        .set_len((16 << 20) + 1)
        .unwrap();
    std::fs::write(
        directory.0.join("outside.lua"),
        "error('outside source must never execute')",
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(directory.0.join("outside.lua"), library.join("escape.lua"))
        .unwrap();
    let fixture = Fixture::new(
        r#"
        local a=require('shared');assert(a==require('shared')and a.count==1)
        assert(require('choice').kind=='package')
        assert(require('vendor.nested').kind=='nested')
        assert(not pcall(require,'SHARED'))
        assert(not pcall(require,'../outside'))
        assert(not pcall(require,'binary'))
        local ok,err=pcall(require,'huge');assert(not ok and tostring(err):find('byte limit'))
        function OnDriverInit() C4:DebugLog('libraries initialized') end
    "#,
        &[("choice.lua", "return {kind='package'}")],
    );
    let (mut worker, loaded) = SupervisedDriver::spawn(
        env!("CARGO_BIN_EXE_c4-driver-worker"),
        &fixture.0,
        RuntimeConfig {
            builtin_module_directories: vec![library],
            ..Default::default()
        },
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(loaded.ok, "{:?}", loaded.error);
    #[cfg(unix)]
    {
        let result=worker.execute_command("LUA_COMMANDS",BTreeMap::from([("COMMANDS".into(),"local ok,err=pcall(require,'escape');assert(not ok and tostring(err):find('escapes configured directory'))".into())])).unwrap();
        assert!(result.ok, "{:?}", result.error);
    }
    let initialized = worker.lifecycle("OnDriverInit").unwrap();
    assert!(initialized.ok);
    assert_eq!(
        initialized.effects,
        vec![HostEffect::DebugLog {
            message: "libraries initialized".into()
        }]
    );
    let (_, unconfigured) = fixture.spawn(Duration::from_secs(5));
    assert!(!unconfigured.ok && unconfigured.error.unwrap().contains("module 'shared'"));
}
