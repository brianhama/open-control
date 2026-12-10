use c4_auth::two_phase::{
    Client, ClientState, CommonName, Error, FailurePolicy, NativeProofProvider, ProofContext,
    Server, ServerState,
};
use serde_json::Value;

fn cases(operation: &str) -> Vec<Value> {
    let report: Value = serde_json::from_str(include_str!(
        "../../../docs/evidence/authentication/two-phase/native-oracle/report.json"
    ))
    .unwrap();
    let cases: Vec<_> = report["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| case["operation"] == operation)
        .cloned()
        .collect();
    assert!(!cases.is_empty(), "native fixture is missing {operation}");
    cases
}

fn text<'a>(case: &'a Value, key: &str) -> &'a str {
    case[key].as_str().unwrap()
}

fn name(case: &Value, key: &str) -> CommonName {
    CommonName::new(text(case, key)).unwrap()
}

#[test]
fn complete_exchanges_match_native_proofs_wire_bytes_and_states() {
    for case in cases("handshake") {
        let server_name = name(&case, "server");
        let client_name = name(&case, "client");
        assert_eq!(
            NativeProofProvider::proof(ProofContext {
                server: &server_name,
                client: &client_name,
            }),
            text(&case, "proof"),
            "{}",
            case["id"]
        );
        let mut server = Server::new(server_name.clone(), Some(client_name.clone()));
        let mut client = Client::new(client_name, Some(server_name));
        let mut provider = NativeProofProvider;
        let challenge = server.start().unwrap();
        assert_eq!(challenge, text(&case, "challenge"));
        let response = client.respond(&challenge, &mut provider).unwrap();
        assert_eq!(response, text(&case, "response"));
        let acknowledgement = server.receive_response(&response, &mut provider).unwrap();
        assert_eq!(acknowledgement, text(&case, "acknowledgement"));
        client.finish(&acknowledgement).unwrap();
        assert_eq!(server.is_authenticated(), case["server_authenticated"]);
        assert_eq!(client.is_complete(), case["client_authenticated"]);
    }
}

#[test]
fn common_name_acceptance_matches_native_including_non_ascii_tabs_and_nul() {
    for case in cases("validate") {
        assert_eq!(
            CommonName::new(text(&case, "input")).is_ok(),
            case["valid_common_name"],
            "{}",
            case["id"]
        );
    }
}

#[test]
fn first_messages_and_exact_acknowledgements_match_native_acceptance() {
    for case in cases("client") {
        let mut client = Client::new(name(&case, "client"), None);
        let response = client.respond(text(&case, "input"), &mut NativeProofProvider);
        if text(&case, "client_error") == "success" {
            assert_eq!(response.unwrap(), text(&case, "response"));
        } else {
            assert!(response.is_err(), "{}", case["id"]);
        }
        assert!(!client.is_complete());
    }
    for case in cases("server") {
        let mut server = Server::new(name(&case, "server"), None);
        assert_eq!(server.start().unwrap(), text(&case, "challenge"));
        let reply = server.receive_response(text(&case, "input"), &mut NativeProofProvider);
        let accepted = case["server_authenticated"].as_bool().unwrap();
        if accepted {
            assert_eq!(reply.unwrap(), text(&case, "acknowledgement"));
        } else {
            assert!(reply.is_err(), "{}", case["id"]);
        }
        assert_eq!(server.is_authenticated(), accepted);
    }
    for case in cases("early-server") {
        let mut server = Server::new(name(&case, "server"), None);
        assert_eq!(
            server.receive_response(text(&case, "input"), &mut NativeProofProvider),
            Err(Error::InvalidState)
        );
        assert!(!server.is_authenticated());
    }
    for case in cases("bad-ack") {
        let mut client = Client::new(name(&case, "client"), None);
        let response = client
            .respond(text(&case, "challenge"), &mut NativeProofProvider)
            .unwrap();
        assert_eq!(response, text(&case, "response"));
        assert!(client.finish(text(&case, "input")).is_err());
        assert_eq!(client.is_complete(), case["client_authenticated"]);
    }
}

#[test]
fn terminal_failure_policy_is_explicitly_stricter_than_native_retries() {
    // Retry mode allows recovery on a subsequent
    // correct message. The Rust API deliberately requires a fresh instance.
    for case in cases("retry-server") {
        assert_eq!(case["server_authenticated"], true);
        let mut server = Server::new(name(&case, "server"), None);
        server.start().unwrap();
        assert_eq!(
            server.receive_response(text(&case, "input"), &mut NativeProofProvider),
            Err(Error::ProofRejected)
        );
        assert_eq!(
            server.receive_response(text(&case, "response"), &mut NativeProofProvider),
            Err(Error::InvalidState)
        );
        assert!(!server.is_authenticated());
        assert_eq!(server.peer(), None);
    }
    for case in cases("retry-client") {
        assert_eq!(case["client_authenticated"], true);
        let mut client = Client::new(name(&case, "client"), None);
        assert!(
            client
                .respond(text(&case, "input"), &mut NativeProofProvider)
                .is_err()
        );
        assert_eq!(
            client.respond(text(&case, "challenge"), &mut NativeProofProvider),
            Err(Error::InvalidState)
        );
        assert!(!client.is_complete());
        assert_eq!(client.peer(), None);
    }
}

#[test]
fn retry_policy_matches_native_corrections_without_accepting_failed_messages() {
    for case in cases("retry-server") {
        let mut server =
            Server::new(name(&case, "server"), None).with_failure_policy(FailurePolicy::Retry);
        assert_eq!(server.start().unwrap(), text(&case, "challenge"));
        assert_eq!(
            server.receive_response(text(&case, "input"), &mut NativeProofProvider),
            Err(Error::ProofRejected)
        );
        assert_eq!(server.state(), ServerState::AwaitingResponse);
        assert!(!server.is_authenticated());
        assert_eq!(server.peer(), None);
        assert_eq!(
            server
                .receive_response(text(&case, "response"), &mut NativeProofProvider)
                .unwrap(),
            text(&case, "acknowledgement")
        );
        assert_eq!(server.is_authenticated(), case["server_authenticated"]);
        assert_eq!(
            server.receive_response(text(&case, "response"), &mut NativeProofProvider),
            Err(Error::InvalidState)
        );
        assert!(!server.is_authenticated());
    }
    for case in cases("retry-client") {
        let mut client =
            Client::new(name(&case, "client"), None).with_failure_policy(FailurePolicy::Retry);
        assert!(
            client
                .respond(text(&case, "input"), &mut NativeProofProvider)
                .is_err()
        );
        assert_eq!(client.state(), ClientState::AwaitingChallenge);
        assert!(!client.is_complete());
        assert_eq!(client.peer(), None);
        assert_eq!(
            client
                .respond(text(&case, "challenge"), &mut NativeProofProvider)
                .unwrap(),
            text(&case, "response")
        );
        client.finish(text(&case, "acknowledgement")).unwrap();
        assert_eq!(client.is_complete(), case["client_authenticated"]);
    }
    for case in cases("retry-ack") {
        let mut client =
            Client::new(name(&case, "client"), None).with_failure_policy(FailurePolicy::Retry);
        client
            .respond(text(&case, "challenge"), &mut NativeProofProvider)
            .unwrap();
        assert!(client.finish(text(&case, "input")).is_err());
        assert_eq!(client.state(), ClientState::AwaitingAcknowledgement);
        assert!(!client.is_complete());
        client.finish("authenticated").unwrap();
        assert_eq!(client.is_complete(), case["client_authenticated"]);
    }
}
