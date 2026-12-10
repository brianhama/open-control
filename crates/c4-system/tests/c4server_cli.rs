use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const BINARY: &str = env!("CARGO_BIN_EXE_c4server");

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(duration: &str) -> (Process, BufReader<std::process::ChildStdout>, String) {
    let mut child = Process(
        Command::new(BINARY)
            .args([
                "--listen",
                "127.0.0.1:0",
                "--version-string",
                "cli-test",
                "--run-for-ms",
                duration,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let mut output = BufReader::new(child.0.stdout.take().unwrap());
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    let event: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(event["event"], "listening");
    assert_eq!(event["adapter"], "c4server");
    assert!(event["discovery_addr"].is_null());
    assert_eq!(event["input_enabled"], false);
    let addr = event["listen"].as_str().unwrap().to_owned();
    (child, output, addr)
}

#[test]
fn configuration_files_are_bounded_and_parsed_before_binding() {
    let path = std::env::temp_dir().join(format!(
        "c4server-cli-discovery-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    for (bytes, expected) in [
        (vec![b' '; 65537], "exceeds 64 KiB"),
        (b"not-json".to_vec(), "expected ident"),
    ] {
        std::fs::write(&path, bytes).unwrap();
        for option in ["--discovery-config", "--input-config"] {
            let output = Command::new(BINARY)
                .arg(option)
                .arg(&path)
                .output()
                .unwrap();
            assert!(!output.status.success());
            assert!(output.stdout.is_empty());
            assert!(String::from_utf8_lossy(&output.stderr).contains(expected));
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn help_version_and_invalid_configuration() {
    for arg in ["--help", "--version"] {
        let output = Command::new(BINARY).arg(arg).output().unwrap();
        assert!(output.status.success());
        assert!(
            String::from_utf8(output.stdout)
                .unwrap()
                .contains("c4server")
        );
    }
    for args in [
        vec!["--unknown"],
        vec!["--listen"],
        vec!["--listen", "bad-address"],
        vec!["--run-for-ms", "0"],
        vec!["--run-for-ms", "86400001"],
        vec!["--max-clients", "0"],
        vec!["--version-string", "bad\nversion"],
    ] {
        let output = Command::new(BINARY).args(args).output().unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn serves_wire_requests_then_deadline_joins_clients() {
    let (mut child, mut output, addr) = start("1200");
    let mut socket = TcpStream::connect(addr).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut replies = BufReader::new(socket.try_clone().unwrap());
    socket
        .write_all(b"0g002a c4.bs.ping\r\n0s002b c4.tp.setloc Office\r\n")
        .unwrap();
    for expected in [
        "0r002a c4.bs.ping  \"C4Server Version: cli-test\"\r\n",
        "0t002b c4.tp.setloc Office\r\n",
        "0r002b c4.tp.setloc Office\r\n",
    ] {
        let mut line = String::new();
        replies.read_line(&mut line).unwrap();
        assert_eq!(line, expected);
    }
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    let event: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(event["event"], "stopped");
    assert_eq!(event["report"]["handled_requests"], 2);
    assert_eq!(event["report"]["active_connections"], 0);
    assert!(child.0.wait().unwrap().success());
    assert_eq!(replies.read_line(&mut String::new()).unwrap(), 0);
}

#[cfg(unix)]
#[test]
fn termination_signal_cancels_long_deadline() {
    let (mut child, mut output, addr) = start("60000");
    let _socket = TcpStream::connect(addr).unwrap();
    let began = Instant::now();
    assert!(
        Command::new("/bin/kill")
            .args(["-TERM", &child.0.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(Instant::now() < deadline, "SIGTERM failed to stop c4server");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(began.elapsed() < Duration::from_secs(5));
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&line).unwrap()["event"],
        "stopped"
    );
}
