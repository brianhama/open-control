//! Bounded syslog datagrams. Remote packets use RFC 5424 fields; local packets
//! use a minimal Unix syslog header. This is explicit Rust transport policy,
//! not a claim of byte parity with the controller's libc syslog implementation.
use crate::{LayoutError, LogLevel, PatternLayout, Record, RecordContext};
use std::{
    io,
    net::{SocketAddr, UdpSocket},
    path::PathBuf,
    time::Duration,
};

pub const MAX_SYSLOG_BYTES: usize = 65_507;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyslogEndpoint {
    Local(PathBuf),
    Udp(SocketAddr),
}

impl Default for SyslogEndpoint {
    fn default() -> Self {
        #[cfg(target_os = "macos")]
        let path = "/var/run/syslog";
        #[cfg(not(target_os = "macos"))]
        let path = "/dev/log";
        Self::Local(path.into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyslogConfig {
    endpoint: SyslogEndpoint,
    ident: String,
    facility: u8,
}

impl SyslogConfig {
    pub fn new(endpoint: SyslogEndpoint, ident: String, facility: u8) -> io::Result<Self> {
        if !header_value(&ident, 48) || facility > 23 {
            return Err(invalid("invalid syslog ident or facility"));
        }
        match &endpoint {
            SyslogEndpoint::Local(path) if !path.is_absolute() || path.as_os_str().is_empty() => {
                return Err(invalid("syslog socket path must be absolute"));
            }
            SyslogEndpoint::Udp(address)
                if address.port() == 0
                    || address.ip().is_unspecified()
                    || address.ip().is_multicast() =>
            {
                return Err(invalid("invalid syslog UDP endpoint"));
            }
            _ => {}
        }
        Ok(Self {
            endpoint,
            ident,
            facility,
        })
    }

    pub fn endpoint(&self) -> &SyslogEndpoint {
        &self.endpoint
    }
    pub fn ident(&self) -> &str {
        &self.ident
    }
    pub fn facility(&self) -> u8 {
        self.facility
    }

    pub fn encode(
        &self,
        record: &Record<'_>,
        context: &RecordContext<'_>,
        rendered: &str,
    ) -> io::Result<Vec<u8>> {
        let priority = u16::from(self.facility) * 8 + severity(record.level);
        let prefix = match &self.endpoint {
            SyslogEndpoint::Local(_) => format!("<{priority}>{}: ", self.ident),
            SyslogEndpoint::Udp(_) => {
                let host = context
                    .hostname
                    .filter(|s| header_value(s, 255))
                    .ok_or_else(|| invalid("remote syslog requires a valid record hostname"))?;
                let process = context
                    .process_id
                    .ok_or_else(|| invalid("remote syslog requires the record process ID"))?;
                if !header_value(record.logger, 32) {
                    return Err(invalid("remote syslog category exceeds its header bounds"));
                }
                let timestamp = PatternLayout::parse("%d{%Y-%m-%dT%H:%M:%S.%qZ}")
                    .expect("static supported layout")
                    .format(record)
                    .map_err(layout_error)?;
                format!(
                    "<{priority}>1 {timestamp} {host} {} {process} {} - ",
                    self.ident, record.logger
                )
            }
        };
        if rendered.as_bytes().contains(&0)
            || prefix.len().saturating_add(rendered.len()) > MAX_SYSLOG_BYTES
        {
            return Err(invalid(
                "syslog record exceeds datagram bound or contains NUL",
            ));
        }
        let mut packet = prefix.into_bytes();
        packet.extend_from_slice(rendered.as_bytes());
        Ok(packet)
    }

    pub(crate) fn send(&self, bytes: &[u8]) -> io::Result<()> {
        let sent = match &self.endpoint {
            SyslogEndpoint::Udp(address) => {
                let socket = UdpSocket::bind(if address.is_ipv4() {
                    "0.0.0.0:0"
                } else {
                    "[::]:0"
                })?;
                socket.set_write_timeout(Some(Duration::from_millis(200)))?;
                socket.connect(address)?;
                socket.send(bytes)?
            }
            SyslogEndpoint::Local(path) => {
                #[cfg(unix)]
                {
                    let socket = std::os::unix::net::UnixDatagram::unbound()?;
                    socket.set_write_timeout(Some(Duration::from_millis(200)))?;
                    socket.connect(path)?;
                    socket.send(bytes)?
                }
                #[cfg(not(unix))]
                {
                    let _ = path;
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "local syslog requires Unix datagrams",
                    ));
                }
            }
        };
        if sent != bytes.len() {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "partial syslog datagram",
            ));
        }
        Ok(())
    }
}

fn header_value(text: &str, max: usize) -> bool {
    !text.is_empty() && text.len() <= max && text.bytes().all(|byte| (33..=126).contains(&byte))
}

fn severity(level: LogLevel) -> u16 {
    if level < LogLevel::INFO {
        7
    } else if level < LogLevel::WARN {
        6
    } else if level < LogLevel::ERROR {
        4
    } else if level < LogLevel::FATAL {
        3
    } else if level == LogLevel::FATAL {
        2
    } else {
        1
    }
}

fn layout_error(error: LayoutError) -> io::Error {
    invalid(&error.to_string())
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
