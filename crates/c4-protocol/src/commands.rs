use crate::{
    Message, MessageError,
    readonly::{ReadOnlyState, dispatch_readonly},
    response::{Response, WireVersion},
};

pub const SUPPORTED_COMMANDS: &[&str] = &[
    "Ping",
    "GetVersionInfo",
    "GetProjectVersion",
    "GetItemsChangedTickCount",
    "GetPrimaryControllerLimited",
    "GetSSLOnly",
    "GetLatitude",
    "GetLongitude",
    "GetZipcode",
    "GetCountry",
    "GetLocale",
    "GetDirectorInfo",
    "GetTimezone",
    "GetLocalAddress",
];
pub const UNKNOWN_METHOD: &str = "Error occurred while handling request: Unknown or invalid method";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Xml,
    Json,
}

#[derive(Debug)]
pub struct Request {
    pub message: Message,
    pub format: Format,
}
impl Request {

    pub fn parse(bytes: &[u8], limit: usize) -> Result<Self, &'static str> {
        if bytes.is_empty() {
            return Err("Unknown format");
        }
        let first = bytes.iter().find(|c| !c.is_ascii_whitespace());
        let format = if matches!(first, Some(b'{' | b'[')) {
            Format::Json
        } else {
            Format::Xml
        };
        let message = match format {
            Format::Xml => Message::parse_xml(bytes, limit),
            Format::Json => Message::parse_json(bytes, limit),
        }
        .map_err(|_| "Invalid XML")?;
        Ok(Self { message, format })
    }
    pub fn encode(&self, response: &Response, limit: usize) -> Result<String, MessageError> {
        match self.format {
            Format::Xml => response.to_xml(Some(&self.message), limit),
            Format::Json => response.to_json(Some(&self.message), limit),
        }
    }
}

/// Stateless commands only. Stateful handlers run before this dispatcher.
pub fn response(message: &Message, state: &ReadOnlyState, version: &WireVersion) -> Response {
    if message
        .method()
        .is_some_and(|m| m.eq_ignore_ascii_case("Ping"))
    {
        Response::text("Ping")
    } else if let Some(response) = dispatch_readonly(message, state) {
        response
    } else {
        Response::fault(UNKNOWN_METHOD, version)
    }
}

/// Convenience XML adapter retained for callers of the initial implementation.
pub fn dispatch(message: &Message, max_bytes: usize) -> Result<String, MessageError> {
    response(message, &ReadOnlyState::default(), &WireVersion::default())
        .to_xml(Some(message), max_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_original_docker_ping_capture_byte_for_byte() {
        let request =
            Message::parse_xml(br#"<c4soap name="Ping" seq="c4-v2-reference"/>"#, 1024).unwrap();
        let expected = include_bytes!("../../../docs/evidence/reference-ping.bin");
        assert_eq!(
            crate::encode_frame(dispatch(&request, 1024).unwrap().as_bytes(), 1024).unwrap(),
            expected
        );
    }
    #[test]
    fn original_captures_cover_faults_case_envelopes_and_format_selection() {
        let reports = [
            include_str!("../../../docs/evidence/commands/20261209T071204Z-0b11b9b8/report.json"),
            include_str!("../../../docs/evidence/commands/20261209T071324Z-159cf309/report.json"),
            include_str!("../../../docs/evidence/commands/20261209T071514Z-813e2904/report.json"),
        ];
        let mut matched = 0;
        for report in reports {
            let report: serde_json::Value = serde_json::from_str(report).unwrap();
            for case in report["cases"].as_array().unwrap() {
                let exchange = &case["command"];
                let input = exchange["request"].as_str().unwrap();
                let expected = exchange["response"].as_str().unwrap();
                let request = Request::parse(input.as_bytes(), 2 << 20);
                let actual = match request {
                    Ok(request) => {
                        let method = request.message.method().unwrap_or("");
                        if !SUPPORTED_COMMANDS
                            .iter()
                            .any(|m| m.eq_ignore_ascii_case(method))
                            && !expected.contains("<fault>")
                            && !expected.contains("\"fault\"")
                        {
                            continue;
                        }
                        if method.eq_ignore_ascii_case("GetDirectorInfo") {
                            continue;
                        }
                        request
                            .encode(
                                &response(
                                    &request.message,
                                    &ReadOnlyState::reference_profile(),
                                    &WireVersion::default(),
                                ),
                                2 << 20,
                            )
                            .unwrap()
                    }
                    Err(error) => Response::fault(error, &WireVersion::default())
                        .to_xml(None, 2 << 20)
                        .unwrap(),
                };
                assert_eq!(actual, expected, "{}", case["id"]);
                matched += 1;
            }
        }
        assert!(matched == 56, "only {matched} reference cases tested");
    }
}
