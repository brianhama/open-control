use c4_drivers::{DriverPackage, DriverRuntime, PackageLimits, RuntimeConfig};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "c4-driver-persistence-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn database(&self) -> PathBuf {
        self.0.join("persist.db")
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn runtime(source: &str, config: RuntimeConfig) -> Result<DriverRuntime, c4_drivers::RuntimeError> {
    let source = source.replace("]]>", "]]]]><![CDATA[>");
    let package = DriverPackage::from_xml(
        &format!("<devicedata><config><script><![CDATA[{source}]]></script></config></devicedata>"),
        PackageLimits::default(),
    )
    .unwrap();
    DriverRuntime::new(&package, config)
}

#[test]
fn durable_values_preserve_types_table_keys_binary_strings_and_device_isolation() {
    let scratch = Scratch::new();
    let config = RuntimeConfig {
        persistence_path: Some(scratch.database()),
        device_id: 5,
        ..RuntimeConfig::default()
    };
    let writer = runtime(r#"
        C4:PersistSetValue('value', { name='value', [1]='one', ['1']='string one', [false]='false key', nested={flag=false,n=1.25}, bytes=string.char(0,128,255) })
        C4:PersistSetValue('empty','')
        C4:PersistSetValue('false',false)
        assert(select('#', C4:PersistSetValue('n',42))==0)
        local first=C4:PersistGetValue('value'); first.nested.n=999
        assert(C4:PersistGetValue('value').nested.n==1.25)
    "#, config.clone()).unwrap();
    drop(writer);
    runtime(
        r#"
        local v=C4:PersistGetValue('value')
        assert(v.name=='value' and v[1]=='one' and v['1']=='string one' and v[false]=='false key')
        assert(v.nested.flag==false and v.nested.n==1.25 and v.bytes==string.char(0,128,255))
        assert(C4:PersistGetValue('false')==false and C4:PersistGetValue('empty')=='')
        assert(C4:PersistGetValue('n')==42)
        assert(select('#', C4:PersistGetValue('missing'))==1 and C4:PersistGetValue('missing')==nil)
    "#,
        config.clone(),
    )
    .unwrap();
    runtime(r#"assert(C4:PersistGetValue('value')==nil); C4:PersistSetValue('value','device6'); C4:PersistDeleteAll()"#, RuntimeConfig { device_id: 6, ..config.clone() }).unwrap();
    runtime(
        r#"
        assert(C4:PersistGetValue('value').name=='value')
        assert(select('#', C4:PersistDeleteValue('n'))==0 and C4:PersistGetValue('n')==nil)
        C4:PersistDeleteAll(); assert(C4:PersistGetValue('value')==nil)
    "#,
        config,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(scratch.database())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[test]
fn explicit_configuration_is_required_and_foreign_databases_are_unchanged() {
    let error = runtime("C4:PersistGetValue('x')", RuntimeConfig::default())
        .err()
        .unwrap();
    assert!(error.to_string().contains("explicit persistence_path"));
    let scratch = Scratch::new();
    let db = rusqlite::Connection::open(scratch.database()).unwrap();
    db.execute_batch(
        "CREATE TABLE untouched(value TEXT); INSERT INTO untouched VALUES('original')",
    )
    .unwrap();
    drop(db);
    let before = std::fs::read(scratch.database()).unwrap();
    let error = runtime(
        "",
        RuntimeConfig {
            persistence_path: Some(scratch.database()),
            ..RuntimeConfig::default()
        },
    )
    .err()
    .unwrap();
    assert!(error.to_string().contains("not a supported OpenControl"));
    assert_eq!(before, std::fs::read(scratch.database()).unwrap());
}

#[test]
fn unsupported_values_fail_without_replacing_committed_values() {
    let scratch = Scratch::new();
    let config = RuntimeConfig {
        persistence_path: Some(scratch.database()),
        ..RuntimeConfig::default()
    };
    let r = runtime(
        r#"
        C4:PersistSetValue('keep','committed')
        function ExecuteCommand(command)
            if command=='function' then C4:PersistSetValue('keep',{f=function() end})
            elseif command=='cycle' then local t={};t.t=t;C4:PersistSetValue('keep',t)
            elseif command=='large' then C4:PersistSetValue('keep',string.rep('x',1048576))
            elseif command=='encrypted' then C4:PersistSetValue('keep','secret',true)
            elseif command=='nil' then C4:PersistSetValue('keep',nil)
            elseif command=='read' then assert(C4:PersistGetValue('keep')=='committed') end
        end
    "#,
        config,
    )
    .unwrap();
    for command in ["function", "cycle", "large", "encrypted", "nil"] {
        assert!(r.execute_command(command, &Default::default()).is_err());
        r.execute_command("read", &Default::default()).unwrap();
    }
}

#[test]
fn symlink_persistence_path_is_rejected() {
    #[cfg(unix)]
    {
        let scratch = Scratch::new();
        std::fs::write(scratch.0.join("target"), "unchanged").unwrap();
        std::os::unix::fs::symlink(scratch.0.join("target"), scratch.database()).unwrap();
        assert!(
            runtime(
                "",
                RuntimeConfig {
                    persistence_path: Some(scratch.database()),
                    ..RuntimeConfig::default()
                }
            )
            .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(scratch.0.join("target")).unwrap(),
            "unchanged"
        );
    }
}

#[test]
fn worker_restart_recovers_values_committed_before_a_lua_failure() {
    use c4_drivers::{HostEffect, SupervisedDriver, WorkerLimits};
    let scratch = Scratch::new();
    let package = scratch.0.join("driver.c4i");
    std::fs::write(&package,r#"<devicedata><config><script><![CDATA[
        function ExecuteCommand(command)
            if command=='write' then C4:PersistSetValue('committed',{value='survives'});error('after commit')
            elseif command=='read' then C4:DebugLog(C4:PersistGetValue('committed').value) end
        end
    ]]></script></config></devicedata>"#).unwrap();
    let config = RuntimeConfig {
        persistence_path: Some(scratch.database()),
        device_id: 42,
        ..RuntimeConfig::default()
    };
    let (mut first, initialized) = SupervisedDriver::spawn(
        env!("CARGO_BIN_EXE_c4-driver-worker"),
        &package,
        config.clone(),
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(initialized.ok);
    let failed = first.execute_command("write", Default::default()).unwrap();
    assert!(!failed.ok && failed.error.unwrap().contains("after commit"));
    drop(first);
    let (mut second, initialized) = SupervisedDriver::spawn(
        env!("CARGO_BIN_EXE_c4-driver-worker"),
        &package,
        config,
        WorkerLimits::default(),
    )
    .unwrap();
    assert!(initialized.ok);
    let result = second.execute_command("read", Default::default()).unwrap();
    assert!(result.ok);
    assert!(
        matches!(result.effects.as_slice(),[HostEffect::DebugLog{message}] if message=="survives")
    );
}
