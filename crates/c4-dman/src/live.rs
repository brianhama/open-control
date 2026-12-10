//! Bounded synchronous requests to the Director Unix socket.

use serde_json::{Value, json};
use std::{error::Error, io, path::Path, time::Duration};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Issue one read/diagnostic RPC and return its complete XML reply.
/// This deliberately does not claim that a successful transport supplies every
/// device's data, or that the local Rust Director implements all these methods.
pub fn request(socket: &Path, method: &str, parameters: &[(&str, &str)]) -> Result<Value> {
    let wire = encode_request(method, parameters)?;
    let response = exchange(socket, &wire, TIMEOUT, MAX_BYTES)?;
    validate_response(method, response)
}

fn encode_request(method: &str, parameters: &[(&str, &str)]) -> Result<Vec<u8>> {
    if !matches!(
        method,
        "GetNetworkConnections"
            | "GetNetworkServers"
            | "GetTimers"
            | "GetDeviceMemoryUsage"
            | "GetDirectorMemoryUsage"
            | "ValidateDB"
            | "GetVariable"
            | "GetVariablesByDevice"
            | "GetVariables"
    ) {
        return Err("unsupported dman live request".into());
    }
    let mut xml = format!("<c4soap name=\"{method}\" async=\"0\" seq=\"1\">");
    let mut names = std::collections::BTreeSet::new();
    for &(name, value) in parameters {
        if !names.insert(name) {
            return Err("duplicate live request parameter".into());
        }
        let kind = match name {
            "iddevice" | "idvariable" => {
                value
                    .parse::<u32>()
                    .map_err(|_| "live identifiers must be unsigned 32-bit integers")?;
                "ulong"
            }
            "useronly" => {
                if !matches!(value, "0" | "1" | "true" | "false") {
                    return Err("useronly must be a Boolean".into());
                }
                "boolean"
            }
            _ => return Err("unrecovered live request parameter".into()),
        };
        // Names/types and validated numeric/Boolean values contain no XML syntax.
        xml.push_str(&format!(
            "<param name=\"{name}\" type=\"{kind}\">{value}</param>"
        ));
    }
    xml.push_str("</c4soap>");
    if xml.len() > 64 * 1024 {
        return Err("live request exceeds 64 KiB".into());
    }
    let mut wire = xml.into_bytes();
    wire.push(0);
    Ok(wire)
}

#[cfg(unix)]
fn exchange(
    socket_path: &Path,
    wire: &[u8],
    timeout: Duration,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    use nix::poll::PollFlags;
    use socket2::{Domain, SockAddr, Socket, Type};
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
        time::Instant,
    };
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or("invalid Director request timeout")?;
    let address = SockAddr::unix(socket_path)?;
    let socket = Socket::new(Domain::UNIX, Type::STREAM, None)?;
    socket.connect_timeout(&address, remaining(deadline)?)?;
    socket.set_nonblocking(true)?;
    let descriptor: std::os::fd::OwnedFd = socket.into();
    let mut stream = UnixStream::from(descriptor);
    let mut sent = 0;
    while sent < wire.len() {
        remaining(deadline)?;
        match stream.write(&wire[sent..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "Director socket closed while writing",
                )
                .into());
            }
            Ok(n) => sent += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                wait_ready(&stream, PollFlags::POLLOUT, deadline)?;
            }
            Err(e) => return Err(e.into()),
        }
    }
    let mut response = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        remaining(deadline)?;
        let size = match stream.read(&mut chunk) {
            Ok(0) => return Err("Director closed the socket before the response terminator".into()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                wait_ready(&stream, PollFlags::POLLIN, deadline)?;
                continue;
            }
            Err(e) => {
                return Err(format!(
                    "Director response read failed before the response terminator: {e}"
                )
                .into());
            }
        };
        let end = chunk[..size].iter().position(|b| *b == 0);
        let payload = &chunk[..end.unwrap_or(size)];
        if response.len().saturating_add(payload.len()) > max_bytes {
            return Err("Director response exceeds configured byte limit".into());
        }
        response.extend_from_slice(payload);
        if end.is_some() {
            return Ok(response);
        }
    }
}

#[cfg(unix)]
fn remaining(deadline: std::time::Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(std::time::Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "Director response deadline exceeded",
            )
        })
}

/// Poll only after a nonblocking operation would block. In particular, a peer's
/// hangup must not discard already buffered response bytes. Do not repeatedly
/// set SO_RCVTIMEO: macOS can reject that setsockopt after a peer closes.
#[cfg(unix)]
fn wait_ready(
    stream: &std::os::unix::net::UnixStream,
    events: nix::poll::PollFlags,
    deadline: std::time::Instant,
) -> io::Result<()> {
    use nix::{
        errno::Errno,
        poll::{PollFd, PollFlags, PollTimeout, poll},
    };
    use std::os::fd::AsFd;
    loop {
        let duration = remaining(deadline)?;
        // Round up sub-millisecond remainders so waiting never becomes a spin loop.
        let milliseconds = duration
            .as_millis()
            .saturating_add(u128::from(duration.subsec_nanos() % 1_000_000 != 0));
        let timeout = PollTimeout::try_from(milliseconds).unwrap_or(PollTimeout::MAX);
        let mut descriptors = [PollFd::new(stream.as_fd(), events)];
        match poll(&mut descriptors, timeout) {
            Ok(0) => continue,
            Ok(_) => {
                let observed = descriptors[0]
                    .revents()
                    .ok_or_else(|| io::Error::other("unknown Director socket poll event"))?;
                if observed.contains(PollFlags::POLLNVAL) {
                    return Err(io::Error::other("invalid Director socket descriptor"));
                }
                if observed.intersects(events | PollFlags::POLLHUP | PollFlags::POLLERR) {
                    return Ok(());
                }
            }
            Err(Errno::EINTR) => continue,
            Err(error) => return Err(io::Error::from_raw_os_error(error as i32)),
        }
    }
}

#[cfg(not(unix))]
fn exchange(
    _socket: &Path,
    _wire: &[u8],
    _timeout: Duration,
    _max_bytes: usize,
) -> Result<Vec<u8>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "dman live requests require Unix sockets",
    )
    .into())
}

fn validate_response(method: &str, bytes: Vec<u8>) -> Result<Value> {
    let xml = String::from_utf8(bytes)?;
    let document = roxmltree::Document::parse_with_options(
        &xml,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 500_000,
            ..Default::default()
        },
    )?;
    let root = document.root_element();
    if root.tag_name().name() != "c4soap" || root.tag_name().namespace().is_some() {
        return Err("Director response has an invalid envelope".into());
    }
    if root.attribute("name").is_some_and(|name| name != method)
        || root.attribute("seq").is_some_and(|seq| seq != "1")
    {
        return Err("Director response does not match the request".into());
    }
    if !matches!(root.attribute("result"), Some("1" | "true")) {
        return Err("Director rejected the request or omitted its success result".into());
    }
    if root
        .children()
        .any(|n| n.is_element() && matches!(n.tag_name().name(), "error" | "fault"))
    {
        return Err("Director returned an error response".into());
    }
    Ok(json!({"scope": "live_director", "method": method, "response_xml": xml}))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        os::unix::net::UnixListener,
        thread,
    };

    fn mock(response: Vec<u8>, callback: impl FnOnce(&Path)) {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("director.socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut wire = Vec::new();
            loop {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                if byte[0] == 0 {
                    break;
                }
                wire.push(byte[0]);
            }
            let xml = std::str::from_utf8(&wire).unwrap();
            let doc = roxmltree::Document::parse(xml).unwrap();
            assert_eq!(doc.root_element().attribute("async"), Some("0"));
            assert_eq!(doc.root_element().attribute("seq"), Some("1"));
            for bytes in response.chunks(7) {
                if stream.write_all(bytes).is_err() {
                    break;
                }
            }
        });
        callback(&socket);
        server.join().unwrap();
    }

    #[test]
    fn fragmented_live_response_and_recovered_parameter_types() {
        mock(
            b"<c4soap name=\"GetVariables\" seq=\"1\" result=\"1\"><variables/></c4soap>\0"
                .to_vec(),
            |socket| {
                let value = request(socket, "GetVariables", &[("useronly", "false")]).unwrap();
                assert_eq!(value["scope"], "live_director");
                assert!(
                    value["response_xml"]
                        .as_str()
                        .unwrap()
                        .contains("<variables/>")
                );
            },
        );
        let wire =
            encode_request("GetVariable", &[("iddevice", "7"), ("idvariable", "11")]).unwrap();
        assert!(
            String::from_utf8_lossy(&wire)
                .contains("<param name=\"iddevice\" type=\"ulong\">7</param>")
        );
        let wire = encode_request("GetVariables", &[("useronly", "false")]).unwrap();
        assert!(String::from_utf8_lossy(&wire).contains("type=\"boolean\""));
    }

    #[test]
    fn complete_large_reply_survives_immediate_peer_close() {
        let body = "x".repeat(48 * 1024);
        let xml = format!(
            "<c4soap name=\"GetTimers\" seq=\"1\" result=\"1\"><timers>{body}</timers></c4soap>"
        );
        let mut reply = xml.as_bytes().to_vec();
        reply.push(0);
        mock(reply, |socket| {
            let value = request(socket, "GetTimers", &[]).unwrap();
            assert_eq!(value["response_xml"], xml);
        });
    }

    #[test]
    fn errors_missing_results_wrong_envelopes_and_dtds_fail() {
        for reply in [
            "<c4soap result=\"0\"/>",
            "<c4soap/>",
            "<other result=\"1\"/>",
            "<c4soap name=\"Other\" result=\"1\"/>",
            "<c4soap seq=\"2\" result=\"1\"/>",
            "<c4soap result=\"true\"><error>bad</error></c4soap>",
            "<!DOCTYPE c4soap [<!ENTITY x 'bad'>]><c4soap result=\"1\">&x;</c4soap>",
        ] {
            assert!(
                validate_response("GetTimers", reply.as_bytes().to_vec()).is_err(),
                "{reply}"
            );
        }
    }

    #[test]
    fn truncated_and_oversized_responses_fail() {
        mock(b"<c4soap result=\"1\"/>".to_vec(), |socket| {
            let error = request(socket, "GetTimers", &[]).unwrap_err().to_string();
            assert!(error.contains("terminator"), "{error}");
        });
        mock(vec![b'x'; 128], |socket| {
            let wire = encode_request("GetTimers", &[]).unwrap();
            assert!(
                exchange(socket, &wire, TIMEOUT, 32)
                    .unwrap_err()
                    .to_string()
                    .contains("byte limit")
            );
        });
    }

    #[test]
    fn invalid_and_unrecovered_requests_fail_before_connecting() {
        for parameters in [
            vec![("iddevice", "1</param>")],
            vec![("iddevice", "4294967296")],
            vec![("useronly", "yes")],
            vec![("new", "1")],
            vec![("iddevice", "1"), ("iddevice", "2")],
        ] {
            assert!(encode_request("GetVariables", &parameters).is_err());
        }
        assert!(encode_request("DeleteItem", &[]).is_err());
    }

    #[test]
    fn idle_response_deadline_expires() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("director.socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_millis(100));
        });
        let wire = encode_request("GetTimers", &[]).unwrap();
        assert!(exchange(&socket, &wire, Duration::from_millis(20), MAX_BYTES).is_err());
        server.join().unwrap();
    }
}
