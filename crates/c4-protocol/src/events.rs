//! Bounded, in-process event subscription and replay primitives.
//!
//! Event identifiers and variable payload schemas are defined, but the
//! native subscription commands, authorization allowlists and network envelope
//! have not. This broker deliberately has no native wire format. The host owns
//! authentication and supplies explicit grants; payloads stay opaque so that
//! unknown protobuf fields are not lost. Sequence numbers, replay retention and
//! overflow policy below are local runtime policy, not native compatibility
//! claims. A sequence cursor is valid only for this broker instance.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard},
};
use thiserror::Error;

/// Identity of an event, independently of the opaque payload encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventTopic {
    pub event_id: u32,
    pub device_id: Option<u32>,
    pub variable_id: Option<u32>,
}

/// All populated fields must match. An absent field is a wildcard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EventFilter {
    pub event_id: Option<u32>,
    pub device_id: Option<u32>,
    pub variable_id: Option<u32>,
}

impl EventFilter {
    pub const fn all() -> Self {
        Self {
            event_id: None,
            device_id: None,
            variable_id: None,
        }
    }

    pub const fn variable(device_id: u32, variable_id: u32) -> Self {
        Self {
            event_id: None,
            device_id: Some(device_id),
            variable_id: Some(variable_id),
        }
    }

    pub fn matches(self, topic: EventTopic) -> bool {
        self.event_id.is_none_or(|id| id == topic.event_id)
            && self.device_id.is_none_or(|id| Some(id) == topic.device_id)
            && self
                .variable_id
                .is_none_or(|id| Some(id) == topic.variable_id)
    }
}

/// Grants supplied by the authenticated host, separate from client filters.
/// An empty grant set denies every event. Filters can only narrow these grants.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EventAccess {
    grants: Vec<EventFilter>,
}

impl EventAccess {
    pub fn allow(grants: Vec<EventFilter>) -> Self {
        Self { grants }
    }

    pub fn deny() -> Self {
        Self::default()
    }

    /// Explicitly selected by a host that has authorized all event topics.
    pub fn all() -> Self {
        Self::allow(vec![EventFilter::all()])
    }

    fn permits(&self, topic: EventTopic) -> bool {
        self.grants.iter().any(|grant| grant.matches(topic))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BrokerLimits {
    pub max_event_bytes: usize,
    pub max_subscribers: usize,
    pub max_filters: usize,
    pub max_queue_events: usize,
    pub max_queue_bytes: usize,
    /// Either history limit may be zero to disable retention.
    pub max_history_events: usize,
    pub max_history_bytes: usize,
}

impl Default for BrokerLimits {
    fn default() -> Self {
        Self {
            max_event_bytes: 1024 * 1024,
            max_subscribers: 128,
            max_filters: 128,
            max_queue_events: 256,
            max_queue_bytes: 4 * 1024 * 1024,
            max_history_events: 1024,
            max_history_bytes: 16 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum BrokerError {
    #[error("event broker limits must be nonzero except history retention")]
    InvalidLimits,
    #[error("subscription needs between 1 and {0} filters")]
    InvalidFilters(usize),
    #[error("event access exceeds {0} grants")]
    TooManyGrants(usize),
    #[error("event exceeds {0} payload bytes")]
    EventTooLarge(usize),
    #[error("event broker has reached its {0} subscriber limit")]
    SubscriberLimit(usize),
    #[error("event cursor {requested} is ahead of latest sequence {latest}")]
    FutureCursor { requested: u64, latest: u64 },
    #[error(
        "event cursor {requested} has expired; oldest retained sequence is {oldest_available:?}"
    )]
    ExpiredCursor {
        requested: u64,
        oldest_available: Option<u64>,
    },
    #[error("replayed events exceed the subscription queue limits")]
    ReplayTooLarge,
    #[error("event broker is shut down")]
    Shutdown,
    #[error("event broker sequence space exhausted")]
    SequenceExhausted,
    #[error("event subscription is closed: {0:?}")]
    Closed(CloseReason),
    #[error("event broker state lock is poisoned")]
    Poisoned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    Unsubscribed,
    /// No partial queue is delivered after an overflow. Reconnect and resync.
    Overflow,
    BrokerShutdown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub sequence: u64,
    pub topic: EventTopic,
    pub payload: Arc<[u8]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublishReceipt {
    pub sequence: u64,
    pub delivered: usize,
    pub disconnected: usize,
}

struct Subscriber {
    filters: Vec<EventFilter>,
    access: EventAccess,
    queue: VecDeque<Event>,
    queue_bytes: usize,
    closed: Option<CloseReason>,
}

impl Subscriber {
    fn accepts(&self, topic: EventTopic) -> bool {
        self.access.permits(topic) && self.filters.iter().any(|filter| filter.matches(topic))
    }

    fn close(&mut self, reason: CloseReason) {
        self.queue.clear();
        self.queue_bytes = 0;
        self.closed = Some(reason);
    }
}

struct State {
    limits: BrokerLimits,
    sequence: u64,
    next_subscriber: u64,
    subscribers: BTreeMap<u64, Subscriber>,
    history: VecDeque<Event>,
    history_bytes: usize,
    shutdown: bool,
}

/// Clones share the same broker, ordering lock and replay history.
#[derive(Clone)]
pub struct EventBroker(Arc<Mutex<State>>);

impl EventBroker {
    pub fn new(limits: BrokerLimits) -> Result<Self, BrokerError> {
        if limits.max_event_bytes == 0
            || limits.max_subscribers == 0
            || limits.max_filters == 0
            || limits.max_queue_events == 0
            || limits.max_queue_bytes == 0
        {
            return Err(BrokerError::InvalidLimits);
        }
        Ok(Self(Arc::new(Mutex::new(State {
            limits,
            sequence: 0,
            next_subscriber: 1,
            subscribers: BTreeMap::new(),
            history: VecDeque::new(),
            history_bytes: 0,
            shutdown: false,
        }))))
    }

    fn state(&self) -> Result<MutexGuard<'_, State>, BrokerError> {
        self.0.lock().map_err(|_| BrokerError::Poisoned)
    }

    /// Subscribe to future events, or atomically replay everything after a
    /// cursor and then receive future events. Cursor validation is conservative:
    /// any global history gap requires resync even if filters might exclude it.
    /// No registration remains when replay admission fails.
    pub fn subscribe(
        &self,
        filters: Vec<EventFilter>,
        access: EventAccess,
        after_sequence: Option<u64>,
    ) -> Result<Subscription, BrokerError> {
        let mut state = self.state()?;
        let limits = state.limits;
        if state.shutdown {
            return Err(BrokerError::Shutdown);
        }
        if filters.is_empty() || filters.len() > limits.max_filters {
            return Err(BrokerError::InvalidFilters(limits.max_filters));
        }
        if access.grants.len() > limits.max_filters {
            return Err(BrokerError::TooManyGrants(limits.max_filters));
        }
        if state.subscribers.len() >= limits.max_subscribers {
            return Err(BrokerError::SubscriberLimit(limits.max_subscribers));
        }
        let mut subscriber = Subscriber {
            filters,
            access,
            queue: VecDeque::new(),
            queue_bytes: 0,
            closed: None,
        };
        if let Some(cursor) = after_sequence {
            if cursor > state.sequence {
                return Err(BrokerError::FutureCursor {
                    requested: cursor,
                    latest: state.sequence,
                });
            }
            if cursor < state.sequence
                && state
                    .history
                    .front()
                    .is_none_or(|event| event.sequence > cursor + 1)
            {
                return Err(BrokerError::ExpiredCursor {
                    requested: cursor,
                    oldest_available: state.history.front().map(|event| event.sequence),
                });
            }
            for event in &state.history {
                if event.sequence <= cursor || !subscriber.accepts(event.topic) {
                    continue;
                }
                if subscriber.queue.len() >= limits.max_queue_events
                    || event.payload.len() > limits.max_queue_bytes - subscriber.queue_bytes
                {
                    return Err(BrokerError::ReplayTooLarge);
                }
                subscriber.queue_bytes += event.payload.len();
                subscriber.queue.push_back(event.clone());
            }
        }
        let id = state.next_subscriber;
        state.next_subscriber = id.checked_add(1).ok_or(BrokerError::SequenceExhausted)?;
        state.subscribers.insert(id, subscriber);
        Ok(Subscription {
            broker: self.clone(),
            id,
        })
    }

    /// The caller publishes only committed events. Publication and queue
    /// insertion share one lock so concurrent producers have one total order.
    /// Slow consumers terminate on overflow; other subscribers keep receiving.
    pub fn publish(
        &self,
        topic: EventTopic,
        payload: Vec<u8>,
    ) -> Result<PublishReceipt, BrokerError> {
        let mut state = self.state()?;
        if state.shutdown {
            return Err(BrokerError::Shutdown);
        }
        let limits = state.limits;
        if payload.len() > limits.max_event_bytes {
            return Err(BrokerError::EventTooLarge(limits.max_event_bytes));
        }
        let sequence = state
            .sequence
            .checked_add(1)
            .ok_or(BrokerError::SequenceExhausted)?;
        state.sequence = sequence;
        let event = Event {
            sequence,
            topic,
            payload: payload.into(),
        };
        let mut receipt = PublishReceipt {
            sequence,
            delivered: 0,
            disconnected: 0,
        };
        for subscriber in state.subscribers.values_mut() {
            if subscriber.closed.is_some() || !subscriber.accepts(topic) {
                continue;
            }
            if subscriber.queue.len() >= limits.max_queue_events
                || event.payload.len() > limits.max_queue_bytes - subscriber.queue_bytes
            {
                subscriber.close(CloseReason::Overflow);
                receipt.disconnected += 1;
            } else {
                subscriber.queue_bytes += event.payload.len();
                subscriber.queue.push_back(event.clone());
                receipt.delivered += 1;
            }
        }
        if limits.max_history_events > 0
            && event.payload.len() <= limits.max_history_bytes
            && limits.max_history_bytes > 0
        {
            while state.history.len() >= limits.max_history_events
                || event.payload.len() > limits.max_history_bytes - state.history_bytes
            {
                if let Some(oldest) = state.history.pop_front() {
                    state.history_bytes -= oldest.payload.len();
                }
            }
            state.history_bytes += event.payload.len();
            state.history.push_back(event);
        } else {
            // A non-retainable event creates a gap. Older history cannot support
            // contiguous replay across it, so invalidate it immediately.
            state.history.clear();
            state.history_bytes = 0;
        }
        Ok(receipt)
    }

    pub fn latest_sequence(&self) -> Result<u64, BrokerError> {
        Ok(self.state()?.sequence)
    }

    /// Close listeners, discard all pending payloads and reject new work.
    pub fn shutdown(&self) -> Result<(), BrokerError> {
        let mut state = self.state()?;
        state.shutdown = true;
        state.history.clear();
        state.history_bytes = 0;
        for subscriber in state.subscribers.values_mut() {
            if subscriber.closed.is_none() {
                subscriber.close(CloseReason::BrokerShutdown);
            }
        }
        Ok(())
    }
}

/// Connection-owned subscription. Dropping it immediately frees its slot and
/// pending payloads. Each handle has one consumer; it is intentionally not Clone.
pub struct Subscription {
    broker: EventBroker,
    id: u64,
}

impl Subscription {
    pub fn try_next(&mut self) -> Result<Option<Event>, BrokerError> {
        let mut state = self.broker.state()?;
        let subscriber = state
            .subscribers
            .get_mut(&self.id)
            .ok_or(BrokerError::Closed(CloseReason::Unsubscribed))?;
        if let Some(reason) = subscriber.closed {
            return Err(BrokerError::Closed(reason));
        }
        let event = subscriber.queue.pop_front();
        if let Some(event) = &event {
            subscriber.queue_bytes -= event.payload.len();
        }
        Ok(event)
    }

    /// Recheck queued data when a host changes/revokes grants. Revocation can
    /// never leave a formerly authorized payload waiting for later delivery.
    /// Expanding grants does not replay events already filtered out.
    pub fn set_access(&mut self, access: EventAccess) -> Result<(), BrokerError> {
        let mut state = self.broker.state()?;
        if access.grants.len() > state.limits.max_filters {
            return Err(BrokerError::TooManyGrants(state.limits.max_filters));
        }
        let subscriber = state
            .subscribers
            .get_mut(&self.id)
            .ok_or(BrokerError::Closed(CloseReason::Unsubscribed))?;
        if let Some(reason) = subscriber.closed {
            return Err(BrokerError::Closed(reason));
        }
        subscriber.access = access;
        subscriber
            .queue
            .retain(|event| subscriber.access.permits(event.topic));
        subscriber.queue_bytes = subscriber
            .queue
            .iter()
            .map(|event| event.payload.len())
            .sum();
        Ok(())
    }

    pub fn close(&mut self) -> Result<(), BrokerError> {
        let mut state = self.broker.state()?;
        state.subscribers.remove(&self.id);
        Ok(())
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        // Recover only for cleanup: no event is delivered after lock poison.
        let mut state = self
            .broker
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.subscribers.remove(&self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    fn variable(device: u32, variable: u32) -> EventTopic {
        EventTopic {
            event_id: 38,
            device_id: Some(device),
            variable_id: Some(variable),
        }
    }

    fn broker() -> EventBroker {
        EventBroker::new(BrokerLimits::default()).unwrap()
    }

    fn all(broker: &EventBroker) -> Subscription {
        broker
            .subscribe(vec![EventFilter::all()], EventAccess::all(), None)
            .unwrap()
    }

    #[test]
    fn subscriptions_intersect_client_filters_with_explicit_host_grants() {
        let broker = broker();
        let mut selected = broker
            .subscribe(
                vec![EventFilter::all()],
                EventAccess::allow(vec![EventFilter::variable(42, 7)]),
                None,
            )
            .unwrap();
        let mut denied = broker
            .subscribe(vec![EventFilter::all()], EventAccess::deny(), None)
            .unwrap();
        let mut wrong_event = broker
            .subscribe(
                vec![EventFilter {
                    event_id: Some(34),
                    ..EventFilter::all()
                }],
                EventAccess::all(),
                None,
            )
            .unwrap();
        for topic in [variable(41, 7), variable(42, 8), variable(42, 7)] {
            broker.publish(topic, vec![0, 0xff, 1]).unwrap();
        }
        let event = selected.try_next().unwrap().unwrap();
        assert_eq!(event.sequence, 3);
        assert_eq!(&*event.payload, &[0, 0xff, 1]);
        assert_eq!(selected.try_next().unwrap(), None);
        assert_eq!(denied.try_next().unwrap(), None);
        assert_eq!(wrong_event.try_next().unwrap(), None);
    }

    #[test]
    fn revocation_removes_queued_secrets_and_expansion_does_not_replay() {
        let broker = broker();
        let mut subscription = all(&broker);
        broker.publish(variable(42, 1), b"one".to_vec()).unwrap();
        broker.publish(variable(42, 2), b"two".to_vec()).unwrap();
        subscription
            .set_access(EventAccess::allow(vec![EventFilter::variable(42, 2)]))
            .unwrap();
        assert_eq!(&*subscription.try_next().unwrap().unwrap().payload, b"two");
        subscription.set_access(EventAccess::deny()).unwrap();
        broker.publish(variable(42, 2), b"secret".to_vec()).unwrap();
        subscription.set_access(EventAccess::all()).unwrap();
        assert_eq!(subscription.try_next().unwrap(), None);
        broker.publish(variable(42, 2), b"new".to_vec()).unwrap();
        subscription.set_access(EventAccess::deny()).unwrap();
        assert_eq!(subscription.try_next().unwrap(), None);
    }

    #[test]
    fn concurrent_publishers_deliver_one_identical_total_order_to_all_subscribers() {
        let broker = broker();
        let mut first = all(&broker);
        let mut second = all(&broker);
        let mut producers = Vec::new();
        for device in 0..4 {
            let broker = broker.clone();
            producers.push(thread::spawn(move || {
                for variable in 0..50 {
                    broker
                        .publish(
                            super::tests::variable(device, variable),
                            vec![device as u8, variable as u8],
                        )
                        .unwrap();
                }
            }));
        }
        for producer in producers {
            producer.join().unwrap();
        }
        for expected in 1..=200 {
            let a = first.try_next().unwrap().unwrap();
            let b = second.try_next().unwrap().unwrap();
            assert_eq!(a.sequence, expected);
            assert_eq!(a, b);
        }
        assert_eq!(first.try_next().unwrap(), None);
        assert_eq!(broker.latest_sequence().unwrap(), 200);
    }

    #[test]
    fn queue_overflow_is_terminal_and_does_not_disrupt_a_fast_consumer() {
        let broker = EventBroker::new(BrokerLimits {
            max_queue_events: 2,
            max_queue_bytes: 4,
            ..BrokerLimits::default()
        })
        .unwrap();
        let mut slow = all(&broker);
        let mut fast = all(&broker);
        for sequence in 1..=2 {
            let receipt = broker.publish(variable(1, 1), vec![1, 2]).unwrap();
            assert_eq!(receipt.delivered, 2);
            assert_eq!(fast.try_next().unwrap().unwrap().sequence, sequence);
        }
        let receipt = broker.publish(variable(1, 1), vec![3]).unwrap();
        assert_eq!(receipt.delivered, 1);
        assert_eq!(receipt.disconnected, 1);
        assert_eq!(
            slow.try_next(),
            Err(BrokerError::Closed(CloseReason::Overflow))
        );
        assert_eq!(fast.try_next().unwrap().unwrap().sequence, 3);
        assert_eq!(
            broker.publish(variable(1, 1), vec![]).unwrap().disconnected,
            0
        );
        assert_eq!(fast.try_next().unwrap().unwrap().sequence, 4);
    }

    #[test]
    fn payload_byte_budget_overflows_before_event_count_and_clears_everything() {
        let broker = EventBroker::new(BrokerLimits {
            max_queue_events: 20,
            max_queue_bytes: 3,
            ..BrokerLimits::default()
        })
        .unwrap();
        let mut subscriber = all(&broker);
        broker.publish(variable(1, 1), vec![0; 3]).unwrap();
        assert_eq!(
            broker
                .publish(variable(1, 1), vec![0])
                .unwrap()
                .disconnected,
            1
        );
        assert_eq!(
            subscriber.try_next(),
            Err(BrokerError::Closed(CloseReason::Overflow))
        );
    }

    #[test]
    fn reconnect_replays_after_cursor_in_order_and_applies_current_grants() {
        let broker = broker();
        for variable_id in 1..=4 {
            broker.publish(variable(1, variable_id), vec![]).unwrap();
        }
        let mut subscriber = broker
            .subscribe(
                vec![EventFilter::all()],
                EventAccess::allow(vec![EventFilter::variable(1, 3)]),
                Some(1),
            )
            .unwrap();
        assert_eq!(subscriber.try_next().unwrap().unwrap().sequence, 3);
        assert_eq!(subscriber.try_next().unwrap(), None);
        broker.publish(variable(1, 3), vec![]).unwrap();
        assert_eq!(subscriber.try_next().unwrap().unwrap().sequence, 5);
        assert!(matches!(
            broker.subscribe(vec![EventFilter::all()], EventAccess::all(), Some(6)),
            Err(BrokerError::FutureCursor {
                requested: 6,
                latest: 5
            })
        ));
    }

    #[test]
    fn history_eviction_reports_expired_cursors_without_partial_registration() {
        let broker = EventBroker::new(BrokerLimits {
            max_history_events: 2,
            max_subscribers: 1,
            ..BrokerLimits::default()
        })
        .unwrap();
        for _ in 0..3 {
            broker.publish(variable(1, 1), vec![0]).unwrap();
        }
        assert!(matches!(
            broker.subscribe(vec![EventFilter::all()], EventAccess::all(), Some(0)),
            Err(BrokerError::ExpiredCursor {
                requested: 0,
                oldest_available: Some(2)
            })
        ));
        let mut valid = broker
            .subscribe(vec![EventFilter::all()], EventAccess::all(), Some(1))
            .unwrap();
        assert_eq!(valid.try_next().unwrap().unwrap().sequence, 2);
        assert_eq!(valid.try_next().unwrap().unwrap().sequence, 3);
    }

    #[test]
    fn nonretained_large_event_invalidates_contiguous_history() {
        let broker = EventBroker::new(BrokerLimits {
            max_history_bytes: 2,
            ..BrokerLimits::default()
        })
        .unwrap();
        broker.publish(variable(1, 1), vec![0]).unwrap();
        broker.publish(variable(1, 1), vec![0; 3]).unwrap();
        broker.publish(variable(1, 1), vec![0]).unwrap();
        assert!(matches!(
            broker.subscribe(vec![EventFilter::all()], EventAccess::all(), Some(1)),
            Err(BrokerError::ExpiredCursor {
                oldest_available: Some(3),
                ..
            })
        ));
        let mut current = broker
            .subscribe(vec![EventFilter::all()], EventAccess::all(), Some(2))
            .unwrap();
        assert_eq!(current.try_next().unwrap().unwrap().sequence, 3);
    }

    #[test]
    fn failed_replay_admission_and_dropped_or_closed_handles_free_slots() {
        let broker = EventBroker::new(BrokerLimits {
            max_subscribers: 1,
            max_queue_events: 1,
            ..BrokerLimits::default()
        })
        .unwrap();
        broker.publish(variable(1, 1), vec![]).unwrap();
        broker.publish(variable(1, 1), vec![]).unwrap();
        assert!(matches!(
            broker.subscribe(vec![EventFilter::all()], EventAccess::all(), Some(0)),
            Err(BrokerError::ReplayTooLarge)
        ));
        {
            let _subscriber = all(&broker);
            assert!(matches!(
                broker.subscribe(vec![EventFilter::all()], EventAccess::all(), None),
                Err(BrokerError::SubscriberLimit(1))
            ));
        }
        let mut subscriber = all(&broker);
        subscriber.close().unwrap();
        subscriber.close().unwrap();
        assert_eq!(
            subscriber.try_next(),
            Err(BrokerError::Closed(CloseReason::Unsubscribed))
        );
        let _replacement = all(&broker);
    }

    #[test]
    fn shutdown_closes_pending_delivery_and_prevents_new_publication_or_subscribe() {
        let broker = broker();
        let mut subscriber = all(&broker);
        broker.publish(variable(1, 1), vec![0]).unwrap();
        broker.shutdown().unwrap();
        broker.shutdown().unwrap();
        assert_eq!(
            subscriber.try_next(),
            Err(BrokerError::Closed(CloseReason::BrokerShutdown))
        );
        assert_eq!(
            broker.publish(variable(1, 1), vec![]),
            Err(BrokerError::Shutdown)
        );
        assert!(matches!(
            broker.subscribe(vec![EventFilter::all()], EventAccess::all(), None),
            Err(BrokerError::Shutdown)
        ));
    }

    #[test]
    fn event_and_filter_bounds_fail_before_any_state_mutation() {
        assert!(matches!(
            EventBroker::new(BrokerLimits {
                max_subscribers: 0,
                ..BrokerLimits::default()
            }),
            Err(BrokerError::InvalidLimits)
        ));
        let broker = EventBroker::new(BrokerLimits {
            max_event_bytes: 2,
            max_filters: 1,
            ..BrokerLimits::default()
        })
        .unwrap();
        assert_eq!(
            broker.publish(variable(1, 1), vec![0; 3]),
            Err(BrokerError::EventTooLarge(2))
        );
        assert_eq!(broker.latest_sequence().unwrap(), 0);
        assert!(matches!(
            broker.subscribe(vec![], EventAccess::all(), None),
            Err(BrokerError::InvalidFilters(1))
        ));
        let excessive = EventAccess::allow(vec![EventFilter::all(); 2]);
        assert!(matches!(
            broker.subscribe(vec![EventFilter::all()], excessive.clone(), None),
            Err(BrokerError::TooManyGrants(1))
        ));
        let mut subscriber = all(&broker);
        broker.publish(variable(1, 1), vec![1]).unwrap();
        assert_eq!(
            subscriber.set_access(excessive),
            Err(BrokerError::TooManyGrants(1))
        );
        assert_eq!(subscriber.try_next().unwrap().unwrap().sequence, 1);
    }
}
