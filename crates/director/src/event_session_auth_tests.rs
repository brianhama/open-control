//! Synthetic provider tests exercise session transitions, not cryptography.
use super::*;
use c4_auth::{
    Session, SessionMode,
    backend::{
        AuthServices, CertificateFailure, CertificateVerifier, PasswordFailure, PasswordVerifier,
        Principal,
    },
};
use c4_protocol::{Parameter, events::EventTopic, variable_notification::VariableNotification};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

struct TestIdentity(AtomicU64);

impl PasswordVerifier for TestIdentity {
    fn verify_password(
        &self,
        username: &str,
        password: &str,
    ) -> Result<Principal, PasswordFailure> {
        if username == "reader" && password == "test-password" {
            Ok(Principal {
                name: username.into(),
            })
        } else {
            Err(PasswordFailure::Rejected)
        }
    }
}

impl CertificateVerifier for TestIdentity {
    fn verify_certificate(
        &self,
        certificate: &str,
        response: &str,
        challenge: &str,
    ) -> Result<Principal, CertificateFailure> {
        if certificate == "test-certificate" && response == challenge {
            Ok(Principal {
                name: "composer".into(),
            })
        } else {
            Err(CertificateFailure::InvalidResponse)
        }
    }

    fn generation(&self) -> Result<u64, CertificateFailure> {
        Ok(self.0.load(Ordering::SeqCst))
    }

    fn verify_certificate_with_generation(
        &self,
        certificate: &str,
        response: &str,
        challenge: &str,
    ) -> Result<(Principal, u64), CertificateFailure> {
        self.verify_certificate(certificate, response, challenge)
            .map(|principal| (principal, self.0.load(Ordering::SeqCst)))
    }
}

fn request(method: &str, params: &[(&str, &str)]) -> Message {
    let mut message = Message::new(method);
    message.parameters = params
        .iter()
        .map(|(name, value)| Parameter {
            name: (*name).into(),
            value: (*value).into(),
            value_type: ValueType::String,
        })
        .collect();
    message
}

fn register(events: &mut EventSession) -> Response {
    events
        .dispatch_with_item_check(
            &request("RegisterEventListener", &[("idevent", "OnVariableChanged")]),
            &WireVersion::default(),
            |_| false,
        )
        .unwrap()
}

fn enable(events: &mut EventSession) -> Response {
    events
        .dispatch_with_item_check(
            &request("EnableEvents", &[("enable", "true")]),
            &WireVersion::default(),
            |_| false,
        )
        .unwrap()
}

fn publish(broker: &EventBroker) {
    let notification = VariableNotification {
        device_id: 100001,
        variable_id: 2,
        variable_type: 1,
        value: "changed".into(),
    };
    broker
        .publish(
            EventTopic {
                event_id: 38,
                device_id: Some(100001),
                variable_id: Some(2),
            },
            notification.encode(Format::Xml, 4096).unwrap().into_bytes(),
        )
        .unwrap();
}

fn authorize(session: &mut Session) {
    let challenge = session.challenge().unwrap().to_owned();
    assert_eq!(
        session.dispatch(&request(
            "ValidateAuthResponse",
            &[("cert", "test-certificate"), ("response", &challenge),]
        )),
        Some(Response::element(Element::new("success")))
    );
}

#[test]
fn remote_events_follow_certificate_authorization_and_drop_revoked_queues() {
    let provider = Arc::new(TestIdentity(AtomicU64::new(1)));
    let services = AuthServices::default()
        .with_password_verifier(provider.clone())
        .with_certificate_verifier(provider.clone())
        .with_certificate_session_revocation(true);
    let mut session = Session::with_services(SessionMode::RemoteTls, Arc::new(services));
    let broker = EventBroker::new(Default::default()).unwrap();
    let mut events = EventSession::new(broker.clone(), false);
    events.synchronize_authorization(&session);
    assert_eq!(register(&mut events), Response::text("Access denied"));
    assert_eq!(enable(&mut events), Response::text("Access denied"));

    assert_eq!(
        session.dispatch(&request(
            "AuthenticatePassword",
            &[("username", "reader"), ("password", "test-password"),]
        )),
        Some(Response::element(Element::new("success")))
    );
    events.synchronize_authorization(&session);
    assert_eq!(register(&mut events), Response::text("Access denied"));
    assert_eq!(enable(&mut events), Response::text("Access denied"));

    let rejected = session
        .dispatch(&request(
            "ValidateAuthResponse",
            &[("cert", "test-certificate"), ("response", "wrong-proof")],
        ))
        .unwrap();
    assert!(rejected.to_xml(None, 4096).unwrap().contains("<fail>"));
    events.synchronize_authorization(&session);
    assert_eq!(register(&mut events), Response::text("Access denied"));

    authorize(&mut session);
    events.synchronize_authorization(&session);
    assert_eq!(
        register(&mut events),
        Response::element(Element::new("success"))
    );
    publish(&broker);
    assert_eq!(events.drain(4096).unwrap().len(), 1);

    assert_eq!(
        enable(&mut events),
        Response::element(Element::new("success"))
    );
    publish(&broker);
    provider.0.store(2, Ordering::SeqCst);
    assert!(!session.certificate_authorization_is_current());
    events.synchronize_authorization(&session);
    assert!(events.drain(4096).unwrap().is_empty());
    assert_eq!(register(&mut events), Response::text("Access denied"));

    // Session dispatch resets a stale challenge before issuing the next one.
    session.dispatch(&Message::new("GetAuthChallenge"));
    authorize(&mut session);
    events.synchronize_authorization(&session);
    publish(&broker);
    assert!(events.drain(4096).unwrap().is_empty());
    assert_eq!(
        register(&mut events),
        Response::element(Element::new("success"))
    );
    publish(&broker);
    assert_eq!(events.drain(4096).unwrap().len(), 1);
}

#[test]
fn existing_local_and_plain_event_access_is_preserved() {
    for mode in [
        SessionMode::PlainTcp,
        SessionMode::LocalUnix,
        SessionMode::LocalTls,
    ] {
        let broker = EventBroker::new(Default::default()).unwrap();
        let mut events = EventSession::new(broker.clone(), false);
        events.synchronize_authorization(&Session::new(mode));
        assert_eq!(
            register(&mut events),
            Response::element(Element::new("success"))
        );
        publish(&broker);
        assert_eq!(events.drain(4096).unwrap().len(), 1);
    }
}
