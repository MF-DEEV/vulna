use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use tokio::sync::broadcast;
use vulna_core::{BodyState, EventSink, Exchange, RequestEvent};

use crate::{report::Recorder, types::ServerMessage};

/// Captured bytes kept across all requests before the oldest captures are let go.
pub const CAPTURE_BUDGET_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug)]
struct Entry {
    event: RequestEvent,
    exchange: Option<Arc<Exchange>>,
}

#[derive(Debug, Default)]
struct Inner {
    entries: VecDeque<Entry>,
    /// The last sequence number handed out.
    last: u64,
    /// No entry below this `seq` holds an exchange.
    captured_from: u64,
}

impl Inner {
    fn index_of(&self, seq: u64) -> Option<usize> {
        // Sequence numbers are contiguous, so the index can be computed.
        let first = self.entries.front()?.event.seq;
        let index = usize::try_from(seq.checked_sub(first)?).ok()?;
        (index < self.entries.len()).then_some(index)
    }
}

/// Why the bodies of a request can't be served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingExchange {
    /// The request is no longer (or not yet) in the log.
    UnknownRequest,
    /// Capture was off when the request ran.
    NotCaptured,
    /// The bodies were let go to stay within [`CAPTURE_BUDGET_BYTES`].
    Evicted,
}

/// Keeps the most recent events in a fixed-size ring buffer, with their captured
/// headers and bodies, and pushes every new event to connected panels.
#[derive(Debug)]
pub struct EventLog {
    capacity: usize,
    budget: usize,
    inner: Mutex<Inner>,
    hub: broadcast::Sender<ServerMessage>,
    /// Tallies every event for the session report, past what the log keeps.
    recorder: Arc<Recorder>,
}

impl EventLog {
    #[must_use]
    pub fn new(capacity: usize, hub: broadcast::Sender<ServerMessage>) -> Self {
        Self::with_budget(capacity, CAPTURE_BUDGET_BYTES, hub)
    }

    /// Like [`EventLog::new`], keeping captured bodies up to `budget` bytes.
    #[must_use]
    pub fn with_budget(
        capacity: usize,
        budget: usize,
        hub: broadcast::Sender<ServerMessage>,
    ) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            budget,
            inner: Mutex::new(Inner {
                entries: VecDeque::with_capacity(capacity),
                ..Inner::default()
            }),
            hub,
            recorder: Arc::new(Recorder::new()),
        }
    }

    /// The tally behind the session report.
    #[must_use]
    pub fn recorder(&self) -> &Arc<Recorder> {
        &self.recorder
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Up to `limit` most recent events, oldest first.
    #[must_use]
    pub fn recent(&self, limit: usize) -> Vec<RequestEvent> {
        let inner = self.lock();
        let skip = inner.entries.len().saturating_sub(limit);
        inner
            .entries
            .iter()
            .skip(skip)
            .map(|e| e.event.clone())
            .collect()
    }

    /// Up to `limit` events recorded after `seq`, oldest first, for paging
    /// forward: pass the last `seq` you saw to get the next page.
    #[must_use]
    pub fn after(&self, seq: u64, limit: usize) -> Vec<RequestEvent> {
        let inner = self.lock();
        let first = inner.entries.front().map_or(0, |e| e.event.seq);
        let skip =
            usize::try_from(seq.saturating_add(1).saturating_sub(first)).unwrap_or(usize::MAX);
        inner
            .entries
            .iter()
            .skip(skip)
            .take(limit)
            .map(|e| e.event.clone())
            .collect()
    }

    /// Every request in the log, oldest first, with its exchange while it is
    /// kept, and how many connection events were left out. With
    /// `faulty_only`, only requests a module fired on or whose body broke off.
    #[must_use]
    pub(crate) fn requests(&self, faulty_only: bool) -> (Vec<LoggedRequest>, usize) {
        let inner = self.lock();
        let mut connections = 0;
        let requests = inner
            .entries
            .iter()
            .filter(|e| {
                let connection = e.event.connection.is_some();
                connections += usize::from(connection);
                !connection && (!faulty_only || is_faulty(&e.event))
            })
            .map(|e| (e.event.clone(), e.exchange.as_ref().map(Arc::downgrade)))
            .collect();
        (requests, connections)
    }

    /// The captured headers and bodies of request `seq`.
    pub fn exchange(&self, seq: u64) -> Result<Arc<Exchange>, MissingExchange> {
        let inner = self.lock();
        let entry = inner
            .index_of(seq)
            .and_then(|i| inner.entries.get(i))
            .ok_or(MissingExchange::UnknownRequest)?;
        match &entry.exchange {
            Some(exchange) => Ok(Arc::clone(exchange)),
            None if entry.event.captured => Err(MissingExchange::Evicted),
            None => Err(MissingExchange::NotCaptured),
        }
    }

    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    fn push(&self, mut event: RequestEvent, exchange: Option<Arc<Exchange>>) {
        let mut inner = self.lock();
        inner.last += 1;
        event.seq = inner.last;
        if inner.entries.len() == self.capacity {
            inner.entries.pop_front();
        }
        let over_budget = exchange.as_ref().is_some_and(|e| e.usage() > self.budget);
        inner.entries.push_back(Entry {
            event: event.clone(),
            exchange,
        });
        if over_budget {
            self.evict(&mut inner);
        }
        self.recorder.record(&event);
        // Sent under the lock so subscribers see events in `seq` order; `send`
        // never blocks. No receivers just means no panel is open.
        let _ = self.hub.send(ServerMessage::Event { event });
    }

    /// Lets go of the oldest captures until the total fits the budget again.
    /// The newest one is kept, so the request just recorded can be inspected.
    /// The total is checked as requests are recorded. Captures of requests that
    /// are still streaming are kept, so they can take the total past the budget
    /// by at most their own limits until they end.
    fn evict(&self, inner: &mut Inner) {
        let Some((newest, probe)) = inner
            .entries
            .back()
            .and_then(|e| Some((e.event.seq, Arc::clone(e.exchange.as_ref()?))))
        else {
            return;
        };
        let first = inner.entries.front().map_or(newest, |e| e.event.seq);
        let mut seq = inner.captured_from.max(first);
        let mut first_kept = None;
        while seq < newest && probe.usage() > self.budget {
            if let Some(i) = inner.index_of(seq)
                && let Some(exchange) = &inner.entries[i].exchange
            {
                // A request still streaming holds on to its exchange, so letting
                // go of it here would free nothing and only hide its bodies.
                if Arc::strong_count(exchange) == 1 {
                    inner.entries[i].exchange = None;
                } else {
                    first_kept.get_or_insert(seq);
                }
            }
            seq += 1;
        }
        inner.captured_from = first_kept.unwrap_or(seq);
    }
}

/// A request from the log, with its exchange while it is kept.
/// Held weakly, so an export in progress doesn't keep captures the budget
/// would let go.
pub(crate) type LoggedRequest = (RequestEvent, Option<Weak<Exchange>>);

/// A module fired on the request, or its body broke off: what the panel's
/// "Broken only" filter shows.
fn is_faulty(event: &RequestEvent) -> bool {
    !event.applied.is_empty()
        || event
            .body
            .as_ref()
            .is_some_and(|b| b.state == BodyState::Failed)
}

impl EventSink for EventLog {
    fn record(&self, event: RequestEvent) {
        self.push(event, None);
    }

    fn record_captured(&self, event: RequestEvent, exchange: Arc<Exchange>) {
        self.push(event, Some(exchange));
    }

    fn finish(&self, event: RequestEvent) {
        self.recorder.finish(&event);
        let Some(body) = event.body.clone() else {
            return;
        };
        let mut inner = self.lock();
        // Bodies usually end right after their headers, so search from the back.
        let Some(entry) = inner
            .entries
            .iter_mut()
            .rev()
            .find(|e| e.event.id == event.id)
        else {
            return;
        };
        let seq = entry.event.seq;
        entry.event.body = Some(body.clone());
        entry.event.applied.clone_from(&event.applied);
        // Panels only act on a body that broke off, or on a captured one whose
        // bodies they may show; the rest would double the feed for nothing.
        // Snapshots and `/api/events` always carry the final state.
        if entry.event.captured || body.state != BodyState::Complete {
            let _ = self.hub.send(ServerMessage::Body {
                seq,
                body,
                applied: event.applied,
            });
        }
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
            version: "HTTP/1.1".into(),
            path: "/".into(),
            connection: None,
            upstream: None,
            upstream_status: None,
            status: Some(200),
            upstream_ms: 0.0,
            injected_ms: 0.0,
            total_ms: 0.0,
            applied: vec![],
            error: None,
            upgrade: false,
            body: None,
            captured: false,
            mutation: None,
        }
    }

    #[test]
    fn lists_requests_for_export() {
        let (hub, _) = broadcast::channel(8);
        let log = EventLog::new(10, hub);
        log.record(event(1));
        log.record(RequestEvent {
            body: Some(vulna_core::BodyOutcome {
                state: BodyState::Failed,
                bytes: 3,
                ms: 1.0,
                error: None,
            }),
            ..event(2)
        });
        log.record(RequestEvent {
            connection: Some(vulna_core::ConnectionState::New),
            ..event(0)
        });
        let (all, connections) = log.requests(false);
        assert_eq!(all.iter().map(|(e, _)| e.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(connections, 1);
        let (broken, _) = log.requests(true);
        assert_eq!(broken.iter().map(|(e, _)| e.id).collect::<Vec<_>>(), [2]);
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
    fn finish_updates_the_event_in_place_and_broadcasts_its_body() {
        use vulna_core::BodyOutcome;

        let (hub, mut rx) = broadcast::channel(8);
        let log = EventLog::new(2, hub);
        log.record(event(7));
        log.record(event(8));
        let cut = BodyOutcome {
            state: BodyState::Failed,
            bytes: 3,
            ms: 1.0,
            error: Some("cut".into()),
        };
        // An Offline rule that reset the connection joins the fired rules.
        let offline = vulna_core::AppliedModule {
            rule_id: "net-down".into(),
            module: vulna_core::ModuleKind::Offline,
            tag: "offline".into(),
            path: "**".into(),
            method: None,
            probability: 100.0,
            scenario: None,
        };
        log.finish(RequestEvent {
            body: Some(cut.clone()),
            applied: vec![offline.clone()],
            ..event(7)
        });
        let stored = log.recent(10);
        assert_eq!(stored[0].seq, 1);
        assert_eq!(stored[0].body.as_ref(), Some(&cut));
        assert_eq!(stored[0].applied, std::slice::from_ref(&offline));
        assert_eq!(stored[1].body, None);

        let messages: Vec<ServerMessage> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(matches!(
            &messages[2],
            ServerMessage::Body { seq: 1, body, applied } if *body == cut && *applied == [offline]
        ));

        // A clean end of an uncaptured body is stored but not broadcast.
        log.finish(RequestEvent {
            body: Some(BodyOutcome {
                state: BodyState::Complete,
                ..BodyOutcome::default()
            }),
            ..event(8)
        });
        assert_eq!(
            log.recent(10)[1].body.as_ref().map(|b| b.state),
            Some(BodyState::Complete)
        );
        assert!(rx.try_recv().is_err());

        // An event that already left the buffer is ignored.
        log.record(event(9));
        log.finish(RequestEvent {
            body: Some(cut),
            ..event(7)
        });
        let ids: Vec<(u64, bool)> = log
            .recent(10)
            .iter()
            .map(|e| (e.id, e.body.is_some()))
            .collect();
        assert_eq!(ids, [(8, true), (9, false)]);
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
