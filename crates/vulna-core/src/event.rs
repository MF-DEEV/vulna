//! Per-request records produced by the observer layer.

use std::{sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};

use crate::rule::ModuleKind;

/// What the upstream did, attached to the response extensions by the transport.
#[derive(Clone, Debug)]
pub struct UpstreamOutcome {
    /// Name of the upstream the request was routed to, if any matched.
    pub upstream: Option<Arc<str>>,
    /// Status returned by the upstream, `None` when it could not be reached.
    pub status: Option<u16>,
    /// Time until the upstream returned response headers.
    pub elapsed: Duration,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedModule {
    pub rule_id: String,
    pub module: ModuleKind,
    /// Short label such as `+1200ms` or `500`.
    pub tag: String,
}

/// One proxied request, recorded once response headers are sent to the client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RequestEvent {
    pub id: u64,
    /// Unix timestamp in milliseconds.
    pub started_at_ms: u64,
    pub method: String,
    /// Path and query as received from the client.
    pub path: String,
    pub upstream: Option<String>,
    pub upstream_status: Option<u16>,
    /// Status the client actually received; `None` when the client went away
    /// before a response was sent.
    pub status: Option<u16>,
    pub upstream_ms: f64,
    pub injected_ms: f64,
    pub total_ms: f64,
    pub applied: Vec<AppliedModule>,
    pub error: Option<String>,
    /// The request asked for a protocol upgrade (WebSocket).
    pub upgrade: bool,
}

impl RequestEvent {
    #[must_use]
    pub fn is_disturbed(&self) -> bool {
        !self.applied.is_empty()
    }
}

/// Receives every [`RequestEvent`]. Implementations must not block.
pub trait EventSink: Send + Sync + 'static {
    fn record(&self, event: RequestEvent);
}

impl<F> EventSink for F
where
    F: Fn(RequestEvent) + Send + Sync + 'static,
{
    fn record(&self, event: RequestEvent) {
        self(event);
    }
}

/// Discards all events.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopSink;

impl EventSink for NoopSink {
    fn record(&self, _: RequestEvent) {}
}
