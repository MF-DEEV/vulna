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
    /// The buffer and the last sequence number handed out.
    buffer: Mutex<(VecDeque<RequestEvent>, u64)>,
    hub: broadcast::Sender<ServerMessage>,
}

impl EventLog {
    #[must_use]
    pub fn new(capacity: usize, hub: broadcast::Sender<ServerMessage>) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            buffer: Mutex::new((VecDeque::with_capacity(capacity), 0)),
            hub,
        }
    }

    /// Up to `limit` most recent events, oldest first.
    #[must_use]
    pub fn recent(&self, limit: usize) -> Vec<RequestEvent> {
        let guard = self.buffer.lock().unwrap_or_else(PoisonError::into_inner);
        let buffer = &guard.0;
        let skip = buffer.len().saturating_sub(limit);
        buffer.iter().skip(skip).cloned().collect()
    }

    /// Up to `limit` events recorded after `seq`, oldest first, for paging
    /// forward: pass the last `seq` you saw to get the next page.
    #[must_use]
    pub fn after(&self, seq: u64, limit: usize) -> Vec<RequestEvent> {
        let guard = self.buffer.lock().unwrap_or_else(PoisonError::into_inner);
        let buffer = &guard.0;
        // Sequence numbers are contiguous, so the start index can be computed.
        let first = buffer.front().map_or(0, |e| e.seq);
        let skip =
            usize::try_from(seq.saturating_add(1).saturating_sub(first)).unwrap_or(usize::MAX);
        buffer.iter().skip(skip).take(limit).cloned().collect()
    }

    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

impl EventSink for EventLog {
    fn record(&self, mut event: RequestEvent) {
        let mut guard = self.buffer.lock().unwrap_or_else(PoisonError::into_inner);
        let (buffer, last) = &mut *guard;
        *last += 1;
        event.seq = *last;
        if buffer.len() == self.capacity {
            buffer.pop_front();
        }
        buffer.push_back(event.clone());
        // Sent under the lock so subscribers see events in `seq` order; `send`
        // never blocks. No receivers just means no panel is open.
        let _ = self.hub.send(ServerMessage::Event { event });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: u64) -> RequestEvent {
        RequestEvent {
            id,
            seq: 0,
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
    }

    #[test]
    fn pages_forward_by_sequence_even_when_ids_are_out_of_order() {
        let (hub, _) = broadcast::channel(4);
        let log = EventLog::new(4, hub);
        for id in [7, 5, 8, 6, 9] {
            log.record(event(id));
        }
        // Capacity 4: the event with id 7 (seq 1) has been dropped.
        let page = |after, limit| -> Vec<(u64, u64)> {
            log.after(after, limit)
                .iter()
                .map(|e| (e.seq, e.id))
                .collect()
        };
        assert_eq!(page(0, 10), [(2, 5), (3, 8), (4, 6), (5, 9)]);
        assert_eq!(page(2, 2), [(3, 8), (4, 6)]);
        assert_eq!(page(4, 2), [(5, 9)]);
        assert_eq!(page(5, 2), []);
        assert_eq!(page(u64::MAX, 2), []);
    }

    #[test]
    fn concurrent_records_are_broadcast_in_seq_order() {
        let (hub, mut rx) = broadcast::channel(100_000);
        let log = std::sync::Arc::new(EventLog::new(100_000, hub));
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let log = std::sync::Arc::clone(&log);
                std::thread::spawn(move || {
                    for i in 0..2_000 {
                        log.record(event(t * 10_000 + i));
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let mut last = 0;
        while let Ok(ServerMessage::Event { event }) = rx.try_recv() {
            assert_eq!(event.seq, last + 1);
            last = event.seq;
        }
        assert_eq!(last, 16_000);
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
