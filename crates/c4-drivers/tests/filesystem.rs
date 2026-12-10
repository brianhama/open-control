#![cfg(unix)]
use c4_drivers::{
    DriverFilesystemConfig, DriverPackage, DriverRuntime, PackageLimits, RuntimeConfig,
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "c4-driver-files-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn config(&self) -> RuntimeConfig {
        RuntimeConfig {
            device_id: 5,
            filesystem: Some(DriverFilesystemConfig {
                root_directory: self.0.clone(),
                ..DriverFilesystemConfig::default()
            }),
            ..RuntimeConfig::default()
        }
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
fn files_have_documented_append_read_seek_handles_and_durable_binary_data() {
    let scratch = Scratch::new();
    runtime(r#"
        assert(C4:FileGetOpenedHandles()==nil and C4:FileList()==nil)
        C4:FileCreateDir('SANDBOX','data');C4:FileSetDir('SANDBOX','data')
        local fh=C4:FileOpen('one.bin');assert(fh>0 and C4:FileGetName(fh)=='one.bin')
        local data=string.char(0,1,128,255)
        assert(C4:FileWrite(fh,4,data)==4 and C4:FileGetPos(fh)==4)
        assert(C4:FileGetSize(fh)==4 and C4:FileExists('one.bin'))
        assert(C4:FileGetOpenedHandles()[fh]=='one.bin')
        C4:FileSetPos(fh,0);assert(C4:FileRead(fh,4)==data)
        assert(C4:FileRead(fh,1)=='' and not C4:FileIsValid(fh))
        C4:FileSetPos(fh,0);assert(C4:FileIsValid(fh))
        assert(C4:FileWriteString(fh,'end')==3 and C4:FileGetSize(fh)==7)
        C4:FileSetPos(fh,0);assert(C4:FileRead(fh,20)==data..'end')
        C4:FileClose(fh);assert(C4:FileGetOpenedHandles()==nil)
        assert(C4:FileWriteString(fh,'invalid')==-1 and C4:FileGetName(fh)=='' and C4:FileRead(fh,1)=='')
        assert(C4:FileFreeSpace()>0 and C4:FileList()[1]=='one.bin')
    "#,scratch.config()).unwrap();
    assert_eq!(
        std::fs::read(scratch.0.join("5/data/one.bin")).unwrap(),
        vec![0, 1, 128, 255, b'e', b'n', b'd']
    );
    runtime(
        r#"
        C4:FileSetDir('SANDBOX','data');local fh=C4:FileOpen('one.bin')
        assert(C4:FileGetPos(fh)==7 and C4:FileRead(fh,1)=='')
        C4:FileClose(fh);C4:FileDelete('one.bin');assert(not C4:FileExists('one.bin'))
    "#,
        scratch.config(),
    )
    .unwrap();
    runtime(
        "assert(not C4:FileExists('one.bin'))",
        RuntimeConfig {
            device_id: 6,
            ..scratch.config()
        },
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(scratch.0.join("5"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
}

#[test]
fn files_require_opt_in_and_reject_traversal_aliases_links_and_limit_violations() {
    assert!(
        runtime("C4:FileOpen('ambient.txt')", RuntimeConfig::default())
            .err()
            .unwrap()
            .to_string()
            .contains("explicit filesystem")
    );
    let scratch = Scratch::new();
    let config = RuntimeConfig {
        filesystem: Some(DriverFilesystemConfig {
            root_directory: scratch.0.clone(),
            max_file_bytes: 8,
            max_io_bytes: 4,
            max_open_handles: 1,
        }),
        ..scratch.config()
    };
    let r = runtime(
        r#"
        function ExecuteCommand(command)
            if command=='traversal' then C4:FileOpen('../outside')
            elseif command=='absolute' then C4:FileOpen('/tmp/outside')
            elseif command=='alias' then C4:FileSetDir('MEDIA')
            elseif command=='large' then C4:FileRead(fh,5)
            elseif command=='count' then C4:FileWrite(fh,4,'x')
            elseif command=='bounds' then
                fh=C4:FileOpen('bounded');assert(fh>0 and C4:FileOpen('second')==-1)
                assert(C4:FileWriteString(fh,'1234')==4 and C4:FileWriteString(fh,'5678')==4)
                assert(C4:FileWriteString(fh,'9')==-1 and C4:FileGetSize(fh)==8)
            elseif command=='links' then
                assert(C4:FileOpen('link')==-1 and C4:FileOpen('hardlink')==-1)
                assert(not C4:FileExists('link') and not C4:FileExists('hardlink'))
            elseif command=='ancestor' then C4:FileOpen('escaped/outside') end
        end
    "#,
        config,
    )
    .unwrap();
    r.execute_command("bounds", &Default::default()).unwrap();
    for command in ["traversal", "absolute", "alias", "large", "count"] {
        assert!(
            r.execute_command(command, &Default::default()).is_err(),
            "{command}"
        );
    }
    r.execute_command(
        "LUA_COMMANDS",
        &std::collections::BTreeMap::from([("COMMANDS".into(), "C4:FileClose(fh)".into())]),
    )
    .unwrap();
    let target = scratch.0.join("outside");
    std::fs::write(&target, "original").unwrap();
    std::os::unix::fs::symlink(&target, scratch.0.join("5/link")).unwrap();
    std::fs::hard_link(&target, scratch.0.join("5/hardlink")).unwrap();
    std::os::unix::fs::symlink(&scratch.0, scratch.0.join("5/escaped")).unwrap();
    r.execute_command("links", &Default::default()).unwrap();
    assert!(r.execute_command("ancestor", &Default::default()).is_err());
    assert_eq!(std::fs::read_to_string(target).unwrap(), "original");
}
