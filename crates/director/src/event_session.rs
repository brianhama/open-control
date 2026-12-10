//! Finite native variable-event registration with bounded subscriber queues.

use c4_protocol::{
    Message, ValueType,
    commands::Format,
    events::{BrokerError, EventAccess, EventBroker, EventFilter, Subscription},
    response::{Element, Response, WireVersion},
    variable_notification::VariableEventNotification,
};
use std::{collections::{BTreeMap, BTreeSet}, time::{Duration, Instant}};

pub const EVENT_COMMANDS: &[&str] = &[
    "EnableEvents",
    "RegisterEventListener",
    "UnregisterEventListener",
];
const SUPPORTED_EVENTS: &[u32] = &[7, 35, 36, 37, 38];

pub struct EventSession {
    broker: EventBroker,
    subscription: Option<Subscription>,
    all_format: Option<Format>,
    listeners: BTreeMap<u32, Listener>,
    authorized: bool,
    last_alive: Instant,
}
struct Listener {
    format: Format,
    items: BTreeSet<u32>,
}

impl EventSession {
    pub fn new(broker: EventBroker, authorized: bool) -> Self {
        Self {
            broker,
            subscription: None,
            all_format: None,
            listeners: BTreeMap::new(),
            authorized,
            last_alive: Instant::now(),
        }
    }

    /// Refresh after authentication and before draining queued notifications.
    /// Password authentication retains the remote project lock; only a verified
    /// application certificate admits remote subscriptions. Revocation drops
    /// queued events and registrations so they cannot survive reauthorization.
    pub fn synchronize_authorization(&mut self, session: &c4_auth::Session) {
        self.authorized =
            session.mode() != c4_auth::SessionMode::RemoteTls || session.project_write_allowed();
        if !self.authorized {
            self.subscription = None;
            self.all_format = None;
            self.listeners.clear();
        }
    }

    #[cfg(test)]
    fn dispatch(&mut self, message: &Message, version: &WireVersion) -> Option<Response> {
        self.dispatch_with_item_check(message, version, |_| false)
    }
    pub fn dispatch_with_item_check(
        &mut self,
        message: &Message,
        version: &WireVersion,
        mut item_exists: impl FnMut(u32) -> bool,
    ) -> Option<Response> {
        let method = message.method()?.to_ascii_lowercase();
        if !matches!(
            method.as_str(),
            "enableevents" | "registereventlistener" | "unregistereventlistener"
        ) {
            return None;
        }
        if !self.authorized {
            return Some(Response::text("Access denied"));
        }
        let format = if message
            .parameter("format")
            .is_some_and(|value| value.value.eq_ignore_ascii_case("json"))
        {
            Format::Json
        } else {
            Format::Xml
        };
        let fail = |text| Some(Response::element(Element::text("fail", text)));
        if method == "enableevents" {
            // The native event1/item0 registration and range unregistration
            // both replace all prior explicit listeners for this callback.
            self.listeners.clear();
            self.all_format = message.boolean("enable").then_some(format);
            self.last_alive = Instant::now();
        } else {
            let event = match message.parameter("idevent") {
                Some(parameter) if parameter.value_type == ValueType::String => {
                    match parameter.value.to_ascii_lowercase().as_str() {
                        "onitemadded" => 7,
                        "onvariableadded" => 34,
                        "onuservariableadded" => 35,
                        "onvariableremoved" => 36,
                        "onvariablerenamed" => 37,
                        "onvariablechanged" => 38,
                        _ => 0,
                    }
                }
                Some(parameter)
                    if matches!(parameter.value_type, ValueType::Int | ValueType::Ulong) =>
                {
                    message.uint32("idevent")
                }
                _ => 0,
            };
            if event == 0 || event >= 123 {
                return fail("Unknown event");
            }
            if !SUPPORTED_EVENTS.contains(&event) {
                return Some(Response::fault(
                    "Event listener is not implemented for this event",
                    version,
                ));
            }
            let item = message.uint32("iditem");
            if method == "registereventlistener" {
                // Invalid nonzero identities are rejected by the native
                // manager, but its caller still returns the success ACK.
                if item != 0 && !item_exists(item) {
                    return Some(Response::element(Element::new("success")));
                }
                let count: usize = self
                    .listeners
                    .values()
                    .map(|listener| listener.items.len())
                    .sum();
                let already = self
                    .listeners
                    .get(&event)
                    .is_some_and(|listener| listener.items.contains(&item));
                let removed = if item == 0 {
                    self.listeners
                        .get(&event)
                        .map_or(0, |listener| listener.items.len())
                } else {
                    0
                };
                let inserted = usize::from(item == 0 || !already);
                if count.saturating_sub(removed).saturating_add(inserted) > 128 {
                    return fail("Event listener limit exceeded");
                }
                // Registering a specific event/item0 first unregisters the
                // global event1 wildcard. Format is per event/callback.
                if item == 0 {
                    self.all_format = None;
                }
                let listener = self.listeners.entry(event).or_insert_with(|| Listener {
                    format,
                    items: BTreeSet::new(),
                });
                listener.format = format;
                if item == 0 {
                    listener.items.clear();
                }
                listener.items.insert(item);
            } else {
                if let Some(listener) = self.listeners.get_mut(&event) {
                    if item == 0 {
                        listener.items.clear();
                    } else {
                        listener.items.remove(&item);
                    }
                    if listener.items.is_empty() {
                        self.listeners.remove(&event);
                    }
                }
            }
        }
        if self.all_format.is_some() || !self.listeners.is_empty() {
            if self.subscription.is_none() {
                match self.broker.subscribe(
                    vec![EventFilter::all()],
                    EventAccess::allow(
                        SUPPORTED_EVENTS
                            .iter()
                            .map(|id| EventFilter {
                                event_id: Some(*id),
                                ..EventFilter::all()
                            })
                            .collect(),
                    ),
                    None,
                ) {
                    Ok(subscription) => self.subscription = Some(subscription),
                    Err(_) => return fail("Event listener unavailable"),
                }
            }
        } else {
            self.subscription = None;
        }
        Some(Response::element(Element::new("success")))
    }

    /// Drain a bounded batch without holding the controller or broker lock
    /// while writing to a client. A terminal queue overflow closes this client.
    pub fn drain(&mut self, limit: usize) -> crate::Result<Vec<Vec<u8>>> {
        let mut frames = Vec::new();

        if self.authorized && self.last_alive.elapsed() >= Duration::from_secs(10) {
            if let Some(format) = self.all_format {
                let payload = match format {
                    Format::Xml => "<c4soap name=\"OnAlive\" async=\"1\" result=\"0\"><param name=\"status\" type=\"string\">Idle</param></c4soap>".to_owned(),
                    Format::Json => serde_json::json!({"c4soap": {
                        "name": "OnAlive", "async": true, "result": false,
                        "params": [{"name": "status", "type": "string", "value": "Idle"}]
                    }}).to_string(),
                };
                frames.push(c4_protocol::encode_frame(payload.as_bytes(), limit)?);
                self.last_alive = Instant::now();
            }
        }
        let Some(subscription) = &mut self.subscription else {
            return Ok(frames);
        };
        for _ in 0..64 {
            let event = match subscription.try_next() {
                Ok(Some(event)) => event,
                Ok(None) => break,
                Err(error @ BrokerError::Closed(_)) => return Err(error.into()),
                Err(error) => return Err(error.into()),
            };
            let specific_format = self
                .listeners
                .get(&event.topic.event_id)
                .filter(|listener| {
                    listener.items.contains(&0)
                        || event
                            .topic
                            .device_id
                            .is_some_and(|device| listener.items.contains(&device))
                })
                .map(|listener| listener.format);
            if specific_format.is_none() && self.all_format.is_none() {
                continue;
            }
            if event.topic.event_id == 7 {
                let values: [u32; 4] = serde_json::from_slice(&event.payload)?;
                if event.topic.device_id != Some(values[0]) || event.topic.variable_id.is_some() {
                    return Err("item event topic differs from its payload".into());
                }
                let names = ["iditem", "idparent", "itemtype", "idroom"];
                for format in [specific_format, self.all_format].into_iter().flatten() {
                    let payload = match format {
                        Format::Xml => {
                            let mut message = Message::new("OnItemAdded");
                            message.metadata.insert("async".into(), "1".into());
                            message.metadata.insert("result".into(), "0".into());
                            message.parameters = names.iter().zip(values).map(|(name, value)| c4_protocol::Parameter {
                                name: (*name).into(), value_type: ValueType::Ulong, value: value.to_string(),
                            }).collect();
                            message.to_xml(limit)?
                        }
                        Format::Json => serde_json::json!({"c4soap": {
                            "name": "OnItemAdded", "async": true, "result": false,
                            "params": names.iter().zip(values).map(|(name, value)| serde_json::json!({
                                "name": name, "type": "ulong", "value": value
                            })).collect::<Vec<_>>()
                        }}).to_string(),
                    };
                    frames.push(c4_protocol::encode_frame(payload.as_bytes(), limit)?);
                }
                continue;
            }
            let notification = VariableEventNotification::decode(&event.payload, limit)?;
            if notification.event_id() != event.topic.event_id
                || Some(notification.device_id()) != event.topic.device_id
                || Some(notification.variable_id()) != event.topic.variable_id
            {
                return Err("event topic differs from its typed payload".into());
            }

            for format in [specific_format, self.all_format].into_iter().flatten() {
                frames.push(c4_protocol::encode_frame(
                    notification.encode(format, limit)?.as_bytes(),
                    limit,
                )?);
            }
        }
        Ok(frames)
    }
}

#[cfg(test)]
#[path = "event_session_auth_tests.rs"]
mod auth_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use c4_protocol::{Parameter, events::EventTopic, variable_notification::VariableNotification};

    fn command(name: &str, params: &[(&str, ValueType, &str)]) -> Message {
        let mut message = Message::new(name);
        message.parameters = params
            .iter()
            .map(|(name, value_type, value)| Parameter {
                name: (*name).into(),
                value_type: *value_type,
                value: (*value).into(),
            })
            .collect();
        message
    }

    fn publish(broker: &EventBroker, value: &str) {
        let event = VariableNotification {
            device_id: 100001,
            variable_id: 2,
            variable_type: 1,
            value: value.into(),
        };
        broker
            .publish(
                EventTopic {
                    event_id: 38,
                    device_id: Some(100001),
                    variable_id: Some(2),
                },
                event.encode(Format::Xml, 4096).unwrap().into_bytes(),
            )
            .unwrap();
    }

    #[test]
    fn global_disable_clears_explicit_listener_and_later_registration_works() {
        let broker = EventBroker::new(Default::default()).unwrap();
        let mut state = EventSession::new(broker.clone(), true);
        let register = command(
            "RegisterEventListener",
            &[
                ("idevent", ValueType::String, "OnVariableChanged"),
                ("iditem", ValueType::Ulong, "0"),
                ("format", ValueType::String, "json"),
            ],
        );
        assert_eq!(
            state.dispatch(&register, &WireVersion::default()),
            Some(Response::element(Element::new("success")))
        );
        state
            .dispatch(
                &command("EnableEvents", &[("enable", ValueType::Bool, "false")]),
                &WireVersion::default(),
            )
            .unwrap();
        publish(&broker, "committed");
        assert!(state.drain(4096).unwrap().is_empty());
        state.dispatch(&register, &WireVersion::default()).unwrap();
        publish(&broker, "registered after disable");
        let frames = state.drain(4096).unwrap();
        assert_eq!(frames.len(), 1);
        assert!(frames[0].starts_with(b"{\"c4soap\":{\"async\":true"));
        let unregister = command(
            "UnregisterEventListener",
            &[("idevent", ValueType::Int, "38")],
        );
        state
            .dispatch(&unregister, &WireVersion::default())
            .unwrap();
        publish(&broker, "later");
        assert!(state.drain(4096).unwrap().is_empty());
    }

    #[test]
    fn native_enable_replacement_and_latest_event_format_sequences_replay() {
        let report: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/transport/native-event-filter-scope.json"
        ))
        .unwrap();
        for case in report["state_cases"].as_array().unwrap() {
            let broker = EventBroker::new(Default::default()).unwrap();
            let mut state = EventSession::new(broker.clone(), true);
            for operation in case["commands"].as_array().unwrap() {
                let params = operation["params"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| Parameter {
                        name: p[0].as_str().unwrap().into(),
                        value_type: ValueType::from_legacy(p[1].as_str().unwrap()),
                        value: p[2]
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| p[2].to_string()),
                    })
                    .collect();
                let mut message = Message::new(operation["method"].as_str().unwrap());
                message.parameters = params;
                state.dispatch(&message, &WireVersion::default()).unwrap();
            }
            for kind in ["change", "rename"] {
                let expected = case["events"][kind].as_array().unwrap();
                let notification = if let Some(frame) = expected.first() {
                    VariableEventNotification::decode(frame.as_str().unwrap().as_bytes(), 4096)
                        .unwrap()
                } else if kind == "change" {
                    VariableEventNotification::Changed(VariableNotification {
                        device_id: 100001,
                        variable_id: 2,
                        variable_type: 1,
                        value: "new".into(),
                    })
                } else {
                    VariableEventNotification::Renamed {
                        device_id: 100001,
                        variable_id: 2,
                        name: "State renamed".into(),
                    }
                };
                broker
                    .publish(
                        EventTopic {
                            event_id: notification.event_id(),
                            device_id: Some(notification.device_id()),
                            variable_id: Some(notification.variable_id()),
                        },
                        notification
                            .encode(Format::Json, 4096)
                            .unwrap()
                            .into_bytes(),
                    )
                    .unwrap();
                let actual = state
                    .drain(4096)
                    .unwrap()
                    .into_iter()
                    .map(|mut frame| {
                        assert_eq!(frame.pop(), Some(0));
                        String::from_utf8(frame).unwrap()
                    })
                    .collect::<Vec<_>>();
                assert_eq!(
                    actual,
                    expected
                        .iter()
                        .map(|v| v.as_str().unwrap().to_owned())
                        .collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    fn enabled_global_listener_matches_native_variable_event_bytes() {
        let broker = EventBroker::new(Default::default()).unwrap();
        let mut state = EventSession::new(broker.clone(), true);
        state
            .dispatch(
                &command("EnableEvents", &[("enable", ValueType::Bool, "true")]),
                &WireVersion::default(),
            )
            .unwrap();
        publish(&broker, "xml0");
        let frames = state.drain(4096).unwrap();
        let report: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/transport/native-negotiation.json"
        ))
        .unwrap();
        assert_eq!(
            frames[0],
            report["subscription_cases"][0]["event"]
                .as_str()
                .unwrap()
                .as_bytes()
        );
        state
            .dispatch(&command("EnableEvents", &[]), &WireVersion::default())
            .unwrap();
        publish(&broker, "disabled");
        assert!(state.drain(4096).unwrap().is_empty());
    }

    #[test]
    fn remote_unknown_and_unimplemented_filters_never_subscribe() {
        let broker = EventBroker::new(Default::default()).unwrap();
        let mut remote = EventSession::new(broker.clone(), false);
        let register = command(
            "RegisterEventListener",
            &[("idevent", ValueType::Int, "38")],
        );
        assert_eq!(
            remote.dispatch(&register, &WireVersion::default()),
            Some(Response::text("Access denied"))
        );
        let mut local = EventSession::new(broker.clone(), true);
        let invalid = command(
            "RegisterEventListener",
            &[("idevent", ValueType::Int, "123")],
        );
        assert_eq!(
            local.dispatch(&invalid, &WireVersion::default()),
            Some(Response::element(Element::text("fail", "Unknown event")))
        );
        let response = local
            .dispatch(
                &command(
                    "RegisterEventListener",
                    &[("idevent", ValueType::Int, "39")],
                ),
                &WireVersion::default(),
            )
            .unwrap();
        assert!(response.to_xml(None, 4096).unwrap().contains("<fault>"));
        assert_eq!(
            local.dispatch(
                &command(
                    "RegisterEventListener",
                    &[
                        ("idevent", ValueType::Int, "38"),
                        ("iditem", ValueType::Ulong, "100001")
                    ]
                ),
                &WireVersion::default()
            ),
            Some(Response::element(Element::new("success")))
        );
        publish(&broker, "unobserved");
        assert!(local.drain(4096).unwrap().is_empty());
        assert!(remote.drain(4096).unwrap().is_empty());
    }

    #[test]
    fn native_item_filter_and_global_specific_duplication_cases_replay() {
        let report: serde_json::Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/transport/native-itemfilter-device.json"
        ))
        .unwrap();
        let mut cases = report["filter_state_cases"].as_array().unwrap().clone();
        let filtered = report["operations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|operation| {
                operation["params"].as_array().unwrap().last().unwrap()[2] == "filtered"
            })
            .unwrap();
        for case in report["filter_cases"].as_array().unwrap() {
            cases.push(serde_json::json!({"commands":[{"method":"RegisterEventListener","params":[["idevent","int",38],["iditem","ulong",case["item"]]]}],
                "events":filtered["events"][case["item"].to_string()]}));
        }
        for case in cases {
            let broker = EventBroker::new(Default::default()).unwrap();
            let mut session = EventSession::new(broker.clone(), true);
            for operation in case["commands"].as_array().unwrap() {
                let mut message = Message::new(operation["method"].as_str().unwrap());
                message.parameters = operation["params"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|parameter| Parameter {
                        name: parameter[0].as_str().unwrap().into(),
                        value_type: ValueType::from_legacy(parameter[1].as_str().unwrap()),
                        value: parameter[2]
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| parameter[2].to_string()),
                    })
                    .collect();
                assert_eq!(
                    session.dispatch_with_item_check(
                        &message,
                        &WireVersion::default(),
                        |id| matches!(id, 1 | 200)
                    ),
                    Some(Response::element(Element::new("success")))
                );
            }
            let expected = case["events"].as_array().unwrap();
            let notification = expected
                .first()
                .map(|frame| {
                    VariableEventNotification::decode(frame.as_str().unwrap().as_bytes(), 4096)
                        .unwrap()
                })
                .unwrap_or_else(|| {
                    VariableEventNotification::Changed(VariableNotification {
                        device_id: 200,
                        variable_id: 9,
                        variable_type: 1,
                        value: "filtered".into(),
                    })
                });
            broker
                .publish(
                    EventTopic {
                        event_id: notification.event_id(),
                        device_id: Some(notification.device_id()),
                        variable_id: Some(notification.variable_id()),
                    },
                    notification
                        .encode(Format::Json, 4096)
                        .unwrap()
                        .into_bytes(),
                )
                .unwrap();
            let frames = session
                .drain(4096)
                .unwrap()
                .into_iter()
                .map(|mut frame| {
                    assert_eq!(frame.pop(), Some(0));
                    String::from_utf8(frame).unwrap()
                })
                .collect::<Vec<_>>();
            assert_eq!(
                frames,
                expected
                    .iter()
                    .map(|frame| frame.as_str().unwrap().to_owned())
                    .collect::<Vec<_>>()
            );
        }
    }
}
