use std::{
    collections::VecDeque,
    sync::{Mutex, PoisonError},
};

use tokio::sync::broadcast;
use vulna_core::{EventSink, RequestEvent};

use crate::types::ServerMessage;

/// Keeps the most recent events in a fixed-size ring buffer and pushes every new
/// one to connected panels.
#[derive(Debug)]
pub struct EventLog {
    capacity: usize,
    buffer: Mutex<VecDeque<RequestEvent>>,
    hub: broadcast::Sender<ServerMessage>,
}

impl EventLog {
    #[must_use]
    pub fn new(capacity: usize, hub: broadcast::Sender<ServerMessage>) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            buffer: Mutex::new(VecDeque::with_capacity(capacity)),
            hub,
        }
    }

    /// Up to `limit` most recent events, oldest first.
    #[must_use]
    pub fn recent(&self, limit: usize) -> Vec<RequestEvent> {
        self.recent_after(0, limit)
    }

    /// Up to `limit` most recent events with an id above `after`, in the order
    /// they were recorded. Ids are handed out when a request starts and events are
    /// recorded when it ends, so ids are not sorted; the filter checks every entry.
    #[must_use]
    pub fn recent_after(&self, after: u64, limit: usize) -> Vec<RequestEvent> {
        let buffer = self.buffer.lock().unwrap_or_else(PoisonError::into_inner);
        let mut newer: Vec<RequestEvent> = buffer
            .iter()
            .rev()
            .filter(|e| e.id > after)
            .take(limit)
            .cloned()
            .collect();
        newer.reverse();
        newer
    }

    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

impl EventSink for EventLog {
    fn record(&self, event: RequestEvent) {
        {
            let mut buffer = self.buffer.lock().unwrap_or_else(PoisonError::into_inner);
            if buffer.len() == self.capacity {
                buffer.pop_front();
            }
            buffer.push_back(event.clone());
        }
        // No receivers just means no panel is open.
        let _ = self.hub.send(ServerMessage::Event { event });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: u64) -> RequestEvent {
        RequestEvent {
            id,
            started_at_ms: 0,
            method: "GET".into(),
            path: "/".into(),
            upstream: None,
            upstream_status: None,
            status: Some(200),
            upstream_ms: 0.0,
            injected_ms: 0.0,
            total_ms: 0.0,
            applied: vec![],
            error: None,
            upgrade: false,
        }
    }

    #[test]
    fn keeps_only_the_newest_events() {
        let (hub, _) = broadcast::channel(4);
        let log = EventLog::new(3, hub);
        for id in 1..=5 {
            log.record(event(id));
        }
        let ids: Vec<u64> = log.recent(10).iter().map(|e| e.id).collect();
        assert_eq!(ids, [3, 4, 5]);
        let ids: Vec<u64> = log.recent(2).iter().map(|e| e.id).collect();
        assert_eq!(ids, [4, 5]);
        assert_eq!(log.recent(0), Vec::new());
        let ids: Vec<u64> = log.recent_after(3, 10).iter().map(|e| e.id).collect();
        assert_eq!(ids, [4, 5]);
        let ids: Vec<u64> = log.recent_after(3, 1).iter().map(|e| e.id).collect();
        assert_eq!(ids, [5]);
        assert_eq!(log.recent_after(5, 10), Vec::new());
    }

    #[test]
    fn cursor_handles_out_of_order_ids() {
        let (hub, _) = broadcast::channel(4);
        let log = EventLog::new(10, hub);
        for id in [7, 5, 8] {
            log.record(event(id));
        }
        let ids: Vec<u64> = log.recent_after(6, 10).iter().map(|e| e.id).collect();
        assert_eq!(ids, [7, 8]);
    }

    #[test]
    fn broadcasts_each_event() {
        let (hub, mut rx) = broadcast::channel(4);
        let log = EventLog::new(3, hub);
        log.record(event(7));
        match rx.try_recv().unwrap() {
            ServerMessage::Event { event } => assert_eq!(event.id, 7),
            other => panic!("unexpected {other:?}"),
        }
    }
}
