#![cfg(unix)]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        // Keep the path short enough for macOS Unix sockets.
        let path = Path::new("/tmp").join(format!(
            "c4-start-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_director"));
        command
            .current_dir(&self.0)
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        command
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(scratch: &Scratch, args: &[&str], socket_name: &str) -> (Server, BufReader<UnixStream>) {
    let mut command = scratch.command();
    command.args(args);
    let mut server = Server(command.spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(
            server.0.try_wait().unwrap().is_none(),
            "Director exited during startup"
        );
        if let Ok(stream) = UnixStream::connect(scratch.0.join(socket_name)) {
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            return (server, BufReader::new(stream));
        }
        assert!(
            Instant::now() < deadline,
            "Director did not open its socket"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn exchange(stream: &mut BufReader<UnixStream>, body: &str) -> String {
    stream.get_mut().write_all(body.as_bytes()).unwrap();
    stream.get_mut().write_all(b"\0").unwrap();
    let mut response = vec![];
    stream.read_until(0, &mut response).unwrap();
    let response = String::from_utf8(response).unwrap();
    assert!(!response.contains("<fault>"), "{response}");
    response
}

#[test]
fn composer_profile_initializes_root_and_preserves_edits_on_restart() {
    let scratch = Scratch::new();
    fs::write(
        scratch.0.join("composer.json"),
        r#"{"name":"Composer & Test","uuid":"composer-test"}"#,
    )
    .unwrap();
    let args = [
        "serve",
        "--listen",
        "127.0.0.1:0",
        "--unix-socket",
        "./composer.sock",
        "--composer-config",
        "composer.json",
    ];
    let (server, mut stream) = start(&scratch, &args, "composer.sock");
    let version = exchange(&mut stream, r#"<c4soap name="GetVersionInfo" seq="1"/>"#);
    assert!(version.contains("name=\"Director\""), "{version}");
    let tree = exchange(&mut stream, r#"<c4soap name="GetProjectItems" seq="2"/>"#);
    assert!(tree.contains("Composer &amp; Test"), "{tree}");
    assert!(tree.contains("composer-test"), "{tree}");
    let site = exchange(
        &mut stream,
        r#"<c4soap name="AddItem" seq="3"><param name="idparent">1</param><param name="type">2</param><param name="name">Site</param><param name="data" type="string">&lt;item&gt;&lt;itemdata&gt;&lt;large_image&gt;locations_lg\site3.gif&lt;/large_image&gt;&lt;small_image&gt;locations_sm\site3.gif&lt;/small_image&gt;&lt;tag&gt;desktop-test-tag&lt;/tag&gt;&lt;/itemdata&gt;&lt;/item&gt;</param></c4soap>"#,
    );
    assert!(site.contains(">201</c4soap>"), "{site}");
    exchange(
        &mut stream,
        r#"<c4soap name="EditItemName" seq="4"><param name="iditem">1</param><param name="name">Renamed Project</param></c4soap>"#,
    );
    exchange(&mut stream, r#"<c4soap name="SaveProject" seq="5"/>"#);
    drop(stream);
    drop(server);
    // The killed child cannot clean its socket. Use a distinct one on restart.
    let (_server, mut stream) = start(
        &scratch,
        &[
            "serve",
            "--listen",
            "127.0.0.1:0",
            "--unix-socket",
            "./reopened.sock",
            "--composer-config",
            "composer.json",
        ],
        "reopened.sock",
    );
    let tree = exchange(&mut stream, r#"<c4soap name="GetProjectItems" seq="6"/>"#);
    assert!(tree.contains("Renamed Project"), "{tree}");
    assert!(tree.contains("Site"), "{tree}");
    assert!(tree.contains(r#"<large_image>locations_lg\site3.gif</large_image>"#), "{tree}");
    assert!(tree.contains(r#"<small_image>locations_sm\site3.gif</small_image>"#), "{tree}");
    assert!(tree.contains("<tag>desktop-test-tag</tag>"), "{tree}");
    assert!(!tree.contains("Composer &amp; Test"), "{tree}");
}

#[test]
fn composer_can_create_a_project_root_then_add_folders() {
    let scratch = Scratch::new();
    let (_server, mut stream) = start(
        &scratch,
        &[
            "serve",
            "--listen",
            "127.0.0.1:0",
            "--unix-socket",
            "./create.sock",
        ],
        "create.sock",
    );
    let created = exchange(
        &mut stream,
        r#"<c4soap name="AddItem" seq="1"><param name="idparent">0</param><param name="type">1</param><param name="name">Created Project</param><param name="data" type="xml"><itemdata><uuid>created-uuid</uuid><project_version>12</project_version></itemdata></param></c4soap>"#,
    );
    assert!(created.contains(">1<"), "{created}");
    let version = exchange(&mut stream, r#"<c4soap name="GetProjectVersion" seq="2"/>"#);
    assert!(version.contains(">12<"), "{version}");
    let site = exchange(
        &mut stream,
        r#"<c4soap name="AddItem" seq="3"><param name="idparent">1</param><param name="type">2</param><param name="name">Site</param><param name="data" type="xml"><item><itemdata/></item></param></c4soap>"#,
    );
    assert!(site.contains("201"), "{site}");
    let tree = exchange(&mut stream, r#"<c4soap name="GetProjectItems" seq="4"/>"#);
    assert!(
        tree.contains("Created Project") && tree.contains("Site") && tree.contains("created-uuid"),
        "{tree}"
    );
}

#[test]
fn default_project_is_created_usable_and_preserved_on_restart() {
    let scratch = Scratch::new();
    let (server, mut stream) = start(
        &scratch,
        &[
            "serve",
            "--listen",
            "127.0.0.1:0",
            "--unix-socket",
            "./first.sock",
        ],
        "first.sock",
    );
    let path = scratch.0.join("project.db");
    assert!(c4_project::Project::load(&path).unwrap().items.is_empty());
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    exchange(&mut stream, "<c4soap name=\"GetVariables\" seq=\"1\"/>");
    exchange(
        &mut stream,
        "<c4soap name=\"SetZipcode\" seq=\"2\"><param name=\"zipcode\">94301</param></c4soap>",
    );
    drop(stream);
    drop(server);

    let (_server, mut stream) = start(
        &scratch,
        &[
            "serve",
            "--listen",
            "127.0.0.1:0",
            "--unix-socket",
            "./second.sock",
        ],
        "second.sock",
    );
    let response = exchange(&mut stream, "<c4soap name=\"GetZipcode\" seq=\"3\"/>");
    assert!(response.contains("94301"), "{response}");
}

#[test]
fn configured_missing_project_is_created_at_the_selected_path() {
    let scratch = Scratch::new();
    fs::create_dir(scratch.0.join("config")).unwrap();
    fs::write(scratch.0.join("config/service.json"),
        r#"{"schema_version":1,"listen":"127.0.0.1:0","working_project":"selected.db","unix_socket":"../configured.sock"}"#).unwrap();
    assert!(
        scratch
            .command()
            .args(["check-config", "config/service.json"])
            .status()
            .unwrap()
            .success()
    );
    assert!(!scratch.0.join("config/selected.db").exists());
    let (_server, mut stream) = start(
        &scratch,
        &["serve-config", "config/service.json"],
        "configured.sock",
    );
    assert!(
        c4_project::Project::load(scratch.0.join("config/selected.db"))
            .unwrap()
            .items
            .is_empty()
    );
    assert!(!scratch.0.join("project.db").exists());
    exchange(&mut stream, "<c4soap name=\"SaveProject\" seq=\"1\"/>");
}

#[test]
fn service_without_project_path_uses_the_working_directory() {
    let scratch = Scratch::new();
    fs::create_dir(scratch.0.join("config")).unwrap();
    fs::write(
        scratch.0.join("config/service.json"),
        r#"{"schema_version":1,"listen":"127.0.0.1:0","unix_socket":"../default.sock"}"#,
    )
    .unwrap();
    assert!(
        scratch
            .command()
            .args(["check-config", "config/service.json"])
            .status()
            .unwrap()
            .success()
    );
    assert!(!scratch.0.join("project.db").exists());
    let (_server, _) = start(
        &scratch,
        &["serve-config", "config/service.json"],
        "default.sock",
    );
    assert!(
        c4_project::Project::load(scratch.0.join("project.db"))
            .unwrap()
            .items
            .is_empty()
    );
    assert!(!scratch.0.join("config/project.db").exists());
}

#[test]
fn explicit_cli_path_is_initialized() {
    let scratch = Scratch::new();
    let (_server, _) = start(
        &scratch,
        &[
            "serve",
            "--listen",
            "127.0.0.1:0",
            "--unix-socket",
            "./custom.sock",
            "--working-project",
            "custom.db",
        ],
        "custom.sock",
    );
    assert!(
        c4_project::Project::load(scratch.0.join("custom.db"))
            .unwrap()
            .items
            .is_empty()
    );
    assert!(!scratch.0.join("project.db").exists());
}

#[test]
fn invalid_existing_projects_and_dangling_symlinks_are_not_replaced() {
    let scratch = Scratch::new();
    let path = scratch.0.join("project.db");
    fs::write(&path, b"invalid project to retain").unwrap();
    let args = ["serve", "--listen", "127.0.0.1:0"];
    assert!(!scratch.command().args(args).status().unwrap().success());
    assert_eq!(fs::read(&path).unwrap(), b"invalid project to retain");
    fs::remove_file(&path).unwrap();
    let target = scratch.0.join("missing.db");
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(!scratch.command().args(args).status().unwrap().success());
    assert!(
        fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(!target.exists());
}
