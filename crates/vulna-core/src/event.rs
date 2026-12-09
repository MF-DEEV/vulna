//! Per-request records produced by the observer layer.

use crate::connection::ConnectionState;
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    capture::Exchange, mutate::MutationReport, rule::ModuleKind, scenario::ScenarioSource,
};

/// What the upstream did, attached to the response extensions by the transport.
#[derive(Clone, Debug)]
pub struct UpstreamOutcome {
    /// Name of the upstream the request was routed to, if any matched. Empty
    /// too when a Timeout rule gave up before the upstream answered.
    pub upstream: Option<Arc<str>>,
    /// Status returned by the upstream; `None` when it could not be reached or
    /// a Timeout rule stopped waiting for it.
    pub status: Option<u16>,
    /// Time until the upstream returned response headers.
    pub elapsed: Duration,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AppliedModule {
    pub rule_id: String,
    pub module: ModuleKind,
    /// Short label such as `+1200ms` or `500`.
    pub tag: String,
    /// The rule's path glob when it fired.
    pub path: String,
    /// The rule's method filter when it fired; any method when empty.
    pub method: Option<String>,
    /// The rule's probability in percent when it fired.
    pub probability: f64,
    /// The scenario block that turned the rule on; absent for the Rack's rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub scenario: Option<ScenarioSource>,
}

/// One proxied request, recorded once response headers are sent to the client,
/// or a whole connection an Offline rule reset (`connection` is set, `method`
/// is `-` and `path` says which connection).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RequestEvent {
    /// Assigned when the request starts; `0` for a connection.
    pub id: u64,
    /// Position in the event log, assigned when the event is recorded. Unlike
    /// `id` it only grows, so it is the cursor for catching up; `0` until then.
    pub seq: u64,
    /// Unix timestamp in milliseconds.
    pub started_at_ms: u64,
    pub method: String,
    /// HTTP version the client used, e.g. `HTTP/1.1` or `HTTP/2`; empty for a
    /// connection.
    #[serde(default)]
    pub version: String,
    /// Path and query as received from the client.
    pub path: String,
    /// Set when the event is a connection an Offline rule reset, not a request.
    #[serde(default)]
    pub connection: Option<ConnectionState>,
    pub upstream: Option<String>,
    pub upstream_status: Option<u16>,
    /// Status the client actually received; empty when no response was sent,
    /// because the client went away first, a Drop rule closed or held the
    /// connection, or an Offline rule reset it.
    pub status: Option<u16>,
    pub upstream_ms: f64,
    pub injected_ms: f64,
    pub total_ms: f64,
    pub applied: Vec<AppliedModule>,
    pub error: Option<String>,
    /// The request asked for a protocol upgrade (WebSocket).
    pub upgrade: bool,
    /// What happened to the response body after the headers went out; empty
    /// when no response was sent.
    pub body: Option<BodyOutcome>,
    /// Headers and bodies were captured and can be fetched by `seq`.
    pub captured: bool,
    /// What a Mutate rule changed, or why it left the response alone.
    pub mutation: Option<MutationReport>,
}

/// How far a body got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum BodyState {
    /// Still being sent.
    #[default]
    Streaming,
    /// Sent to the end.
    Complete,
    /// Broke off with an error, for example because the upstream closed the
    /// connection in the middle of the body.
    Failed,
    /// The receiving side went away before the end.
    Abandoned,
}

/// The response body as the client received it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BodyOutcome {
    pub state: BodyState,
    /// Body bytes sent to the client.
    pub bytes: u64,
    /// Time from the response headers to the end of the body.
    pub ms: f64,
    pub error: Option<String>,
}

impl RequestEvent {
    /// A connection an Offline rule reset as a whole. There is no request to
    /// describe, so `method` is `-` and `path` says which connection it was.
    #[must_use]
    pub fn reset_connection(rule: AppliedModule, state: ConnectionState) -> Self {
        let (path, error) = match state {
            ConnectionState::New => (
                "(new connection)",
                "an Offline rule reset the connection as it opened",
            ),
            ConnectionState::Open => (
                "(open connection)",
                "an Offline rule reset an open connection",
            ),
        };
        Self {
            id: 0,
            seq: 0,
            started_at_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
            method: "-".to_owned(),
            version: String::new(),
            path: path.to_owned(),
            connection: Some(state),
            upstream: None,
            upstream_status: None,
            status: None,
            upstream_ms: 0.0,
            injected_ms: 0.0,
            total_ms: 0.0,
            applied: vec![rule],
            error: Some(error.to_owned()),
            upgrade: false,
            body: None,
            captured: false,
            mutation: None,
        }
    }

    #[must_use]
    pub fn is_disturbed(&self) -> bool {
        !self.applied.is_empty()
    }
}

/// Receives every [`RequestEvent`]. Implementations must not block.
///
/// An event is recorded once its response headers are sent (or the client goes
/// away first). When the response has a body, [`EventSink::finish`] follows with
/// the same event once the body ends.
pub trait EventSink: Send + Sync + 'static {
    fn record(&self, event: RequestEvent);

    /// Records an event whose headers and bodies are captured in `exchange`.
    /// The exchange keeps filling while the body streams.
    fn record_captured(&self, event: RequestEvent, exchange: Arc<Exchange>) {
        let _ = exchange;
        self.record(event);
    }

    /// The response body of a recorded event ended; `event.body` says how.
    fn finish(&self, event: RequestEvent) {
        let _ = event;
    }
}

impl<F> EventSink for F
where
    F: Fn(RequestEvent) + Send + Sync + 'static,
{
    fn record(&self, event: RequestEvent) {
        self(event);
    }
}

/// Sends every event to several sinks, in order.
pub struct Tee(pub Vec<Arc<dyn EventSink>>);

impl std::fmt::Debug for Tee {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Tee").field(&self.0.len()).finish()
    }
}

impl Tee {
    fn each(&self, event: RequestEvent, f: impl Fn(&dyn EventSink, RequestEvent)) {
        if let Some((last, rest)) = self.0.split_last() {
            for sink in rest {
                f(&**sink, event.clone());
            }
            f(&**last, event);
        }
    }
}

impl EventSink for Tee {
    fn record(&self, event: RequestEvent) {
        self.each(event, EventSink::record);
    }

    fn record_captured(&self, event: RequestEvent, exchange: Arc<Exchange>) {
        self.each(event, |sink, event| {
            sink.record_captured(event, Arc::clone(&exchange));
        });
    }

    fn finish(&self, event: RequestEvent) {
        self.each(event, EventSink::finish);
    }
}

/// Discards all events.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopSink;

impl EventSink for NoopSink {
    fn record(&self, _: RequestEvent) {}
}
