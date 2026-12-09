use std::{
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    task::{Context, Poll},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use bytes::Bytes;
use http::{Method, Request, Response, header::CONTENT_TYPE};
use http_body::Body;
use http_body_util::BodyExt;
use tokio::time::Instant;
use tower::{Layer, Service};

use super::{BoxFuture, CutAt, TimedOut, capture::PartTap};
use crate::{
    body::{self, BoxError, End, ProxyBody, Tap, TapBody},
    capture::{Exchange, Side},
    connection::{ConnectionFate, OfflineReset},
    engine::{Applied, Decision},
    event::{AppliedModule, BodyOutcome, BodyState, EventSink, RequestEvent, UpstreamOutcome},
    headers::upgrade_protocol,
    mutate::MutationReport,
    rule::ModuleKind,
};

/// Records a [`RequestEvent`] for every response that leaves the pipeline, and
/// follows the response body to its end.
///
/// When capture is on, it also creates the request's [`Exchange`], puts it in
/// the request extensions for the layers below, and fills in the request as the
/// app sent it and the response as the app received it.
#[derive(Clone)]
pub struct ObserveLayer {
    sink: Arc<dyn EventSink>,
    next_id: Arc<AtomicU64>,
}

impl std::fmt::Debug for ObserveLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObserveLayer").finish_non_exhaustive()
    }
}

impl ObserveLayer {
    #[must_use]
    pub fn new(sink: Arc<dyn EventSink>) -> Self {
        Self {
            sink,
            next_id: Arc::new(AtomicU64::new(1)),
        }
    }
}

impl<S> Layer<S> for ObserveLayer {
    type Service = Observe<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Observe {
            layer: self.clone(),
            inner,
        }
    }
}

#[derive(Clone)]
pub struct Observe<S> {
    layer: ObserveLayer,
    inner: S,
}

impl<S> std::fmt::Debug for Observe<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Observe").finish_non_exhaustive()
    }
}

fn millis(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

// The future is a separate parameter: spelled as `S::Future`, its `Send` bound
// does not survive the trait-object lifetime inside `ProxyBody`.
impl<S, B, F> Service<Request<B>> for Observe<S>
where
    S: Service<Request<ProxyBody>, Response = Response<ProxyBody>, Future = F>,
    F: Future<Output = Result<Response<ProxyBody>, S::Error>> + Send + 'static,
    S::Error: Send + 'static,
    B: Body<Data = Bytes> + Send + Unpin + 'static,
    B::Error: Into<BoxError>,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = BoxFuture<Result<S::Response, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request<B>) -> Self::Future {
        let decision = req
            .extensions()
            .get::<Arc<Decision>>()
            .cloned()
            .unwrap_or_default();
        let reset = req.extensions().get::<OfflineReset>().cloned();
        let id = self.layer.next_id.fetch_add(1, Ordering::Relaxed);
        let event = new_event(id, &req, &decision);
        let head = req.method() == Method::HEAD;
        let exchange = decision
            .capture()
            .map(|(limit, usage)| Arc::new(Exchange::new(*limit, usage.clone(), req.headers())));
        let req = match &exchange {
            Some(exchange) => {
                let tap = PartTap::new(Arc::clone(exchange), Side::Request);
                let mut req = req.map(|b| TapBody::new(b, tap).boxed_unsync());
                req.extensions_mut().insert(Arc::clone(exchange));
                req
            }
            None => req.map(body::boxed),
        };
        let mut pending = Pending {
            sink: Arc::clone(&self.layer.sink),
            started: Instant::now(),
            event: Some(RequestEvent {
                captured: exchange.is_some(),
                ..event
            }),
            exchange: exchange.clone(),
            reset: reset.clone(),
        };
        let fut = self.inner.call(req);

        Box::pin(async move {
            let result = fut.await;
            let mut event = pending.event.take().expect("event is taken only once");
            let exchange = pending.exchange.take();
            let sink = Arc::clone(&pending.sink);
            event.total_ms = millis(pending.started.elapsed());
            let res = match result {
                Ok(res) => res,
                Err(err) => {
                    event.error = Some("request failed inside the proxy".to_owned());
                    record(&*sink, event, exchange);
                    return Err(err);
                }
            };
            if note_response(&mut event, &res) {
                // No response goes out: the server closes or holds the connection.
                record(&*sink, event, exchange);
                return Ok(res);
            }
            if let Some(exchange) = &exchange {
                exchange.respond(Side::Delivered, res.status().as_u16(), res.headers());
            }
            event.body = Some(BodyOutcome::default());
            record(&*sink, event.clone(), exchange.clone());
            // hyper never sends a body for HEAD and drops it unread. An event
            // stream has no natural end: the app closing it is how it ends.
            let ends_when_dropped = head || is_event_stream(res.headers());
            let tap = Delivered {
                sink,
                event,
                exchange,
                ends_when_dropped,
                reset,
                bytes: 0,
                since: Instant::now(),
            };
            Ok(res.map(|b| TapBody::new(b, tap).boxed_unsync()))
        })
    }
}

fn version_name(version: http::Version) -> &'static str {
    match version {
        http::Version::HTTP_09 => "HTTP/0.9",
        http::Version::HTTP_10 => "HTTP/1.0",
        http::Version::HTTP_2 => "HTTP/2",
        http::Version::HTTP_3 => "HTTP/3",
        _ => "HTTP/1.1",
    }
}

/// Fills in what the response tells about the request: the upstream's part,
/// what each module actually did, and the tags for it. Returns whether the
/// server will close or hold the connection instead of sending the response.
fn note_response(event: &mut RequestEvent, res: &Response<ProxyBody>) -> bool {
    let set_drop_tag = |event: &mut RequestEvent, tag: String| {
        if let Some(drop) = event
            .applied
            .iter_mut()
            .find(|a| a.module == ModuleKind::Drop)
        {
            drop.tag = tag;
        }
    };
    event.status = Some(res.status().as_u16());
    if let Some(outcome) = res.extensions().get::<UpstreamOutcome>() {
        event.upstream = outcome.upstream.as_deref().map(str::to_owned);
        event.upstream_status = outcome.status;
        event.upstream_ms = millis(outcome.elapsed);
        event.error.clone_from(&outcome.error);
    }
    if let Some(timed_out) = res.extensions().get::<TimedOut>() {
        // Its answer replaced whatever an Error rule would have sent.
        event.applied.retain(|a| a.module != ModuleKind::Error);
        event.injected_ms += millis(timed_out.held);
        if !timed_out.answered {
            // The wait is all Vulna's; the upstream's time is unknown.
            event.upstream_ms = 0.0;
        }
    }
    if let Some(fate) = res.extensions().get::<ConnectionFate>() {
        event.status = None;
        if *fate == ConnectionFate::Reset {
            // Nothing else happened: the request never left.
            event.error = Some(OFFLINE_RESET.to_owned());
            event.applied.retain(|a| a.module == ModuleKind::Offline);
            event.injected_ms = 0.0;
            return true;
        }
        let (error, tag) = if *fate == ConnectionFate::Hang {
            (
                "Vulna is holding the connection open and will not answer",
                "hung",
            )
        } else {
            ("Vulna closed the connection without a response", "dropped")
        };
        event.error = Some(error.to_owned());
        // Only the waits and the drop itself reached the app.
        event.applied.retain(|a| {
            matches!(
                a.module,
                ModuleKind::Latency
                    | ModuleKind::Bandwidth
                    | ModuleKind::Timeout
                    | ModuleKind::Drop
            )
        });
        set_drop_tag(event, tag.to_owned());
        return true;
    }
    match res.extensions().get::<MutationReport>() {
        Some(report) => note_mutation(event, report.clone()),
        // Nothing reached the Mutate layer's verdict, so nothing changed.
        None => event.applied.retain(|a| a.module != ModuleKind::Mutate),
    }
    if let Some(at) = res.extensions().get::<CutAt>() {
        let tag = match at {
            CutAt::Exactly(n) => format!("cut after {n} B"),
            CutAt::AtMost(n) => format!("cut by {n} B"),
            CutAt::BeforeTheEnd => "cut before the end".to_owned(),
        };
        set_drop_tag(event, tag);
    }
    false
}

/// The event as known when the request starts.
fn new_event<B>(id: u64, req: &Request<B>, decision: &Decision) -> RequestEvent {
    RequestEvent {
        id,
        seq: 0,
        started_at_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
        method: req.method().to_string(),
        version: version_name(req.version()).to_owned(),
        path: req
            .uri()
            .path_and_query()
            .map_or_else(|| req.uri().path().to_owned(), ToString::to_string),
        connection: None,
        upstream: None,
        upstream_status: None,
        status: None,
        upstream_ms: 0.0,
        injected_ms: millis(decision.added_latency()),
        total_ms: 0.0,
        applied: decision.applied().iter().map(Applied::to_event).collect(),
        error: None,
        upgrade: upgrade_protocol(req.headers()).is_some(),
        body: None,
        captured: false,
        mutation: None,
    }
}

/// A mutation that changed nothing is not a disturbance: the rule's entry goes,
/// and the report keeps the reason. Otherwise the tag counts the changes.
fn note_mutation(event: &mut RequestEvent, report: MutationReport) {
    if report.skipped.is_some() {
        event.applied.retain(|a| a.module != ModuleKind::Mutate);
    } else if let Some(applied) = event
        .applied
        .iter_mut()
        .find(|a| a.module == ModuleKind::Mutate)
    {
        applied.tag = format!("mutated {}", report.total);
    }
    event.mutation = Some(report);
}

fn is_event_stream(headers: &http::HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.trim_start()
                .to_ascii_lowercase()
                .starts_with("text/event-stream")
        })
}

fn record(sink: &dyn EventSink, event: RequestEvent, exchange: Option<Arc<Exchange>>) {
    match exchange {
        Some(exchange) => sink.record_captured(event, exchange),
        None => sink.record(event),
    }
}

/// Follows the response body the app receives and reports how it ended.
struct Delivered {
    sink: Arc<dyn EventSink>,
    event: RequestEvent,
    exchange: Option<Arc<Exchange>>,
    /// Dropping the body before its end is still a complete response.
    ends_when_dropped: bool,
    reset: Option<OfflineReset>,
    bytes: u64,
    since: Instant,
}

impl Tap for Delivered {
    fn data(&mut self, chunk: &Bytes) {
        self.bytes += chunk.len() as u64;
        if let Some(exchange) = &self.exchange {
            exchange.append(Side::Delivered, chunk);
        }
    }

    fn end(mut self, end: End) {
        let reset_by = match end {
            End::Dropped => self.reset.as_ref().and_then(OfflineReset::rule).cloned(),
            _ => None,
        };
        if let Some(rule) = &reset_by {
            blame(&mut self.event, rule);
        }
        let (state, error) = match end {
            End::Complete => (BodyState::Complete, None),
            End::Failed(error) => (BodyState::Failed, Some(error)),
            End::Dropped if reset_by.is_some() => {
                (BodyState::Failed, Some(OFFLINE_RESET.to_owned()))
            }
            End::Dropped if self.ends_when_dropped => (BodyState::Complete, None),
            End::Dropped => (
                BodyState::Abandoned,
                Some("client closed the connection before the body ended".to_owned()),
            ),
        };
        if let Some(exchange) = &self.exchange {
            exchange.end(Side::Delivered, state, error.clone());
        }
        self.event.body = Some(BodyOutcome {
            state,
            bytes: self.bytes,
            ms: millis(self.since.elapsed()),
            error,
        });
        self.sink.finish(self.event);
    }
}

/// Records the event even if the request future is dropped before completing,
/// which is what hyper does when the client disconnects (for example while an
/// injected delay is running).
struct Pending {
    sink: Arc<dyn EventSink>,
    started: Instant,
    event: Option<RequestEvent>,
    exchange: Option<Arc<Exchange>>,
    reset: Option<OfflineReset>,
}

/// Why a request or body stopped when an Offline rule reset its connection.
const OFFLINE_RESET: &str = "an Offline rule reset the connection";

/// Lists the Offline rule that reset the connection under a request: it may
/// have fired on another request, or for the whole network.
fn blame(event: &mut RequestEvent, rule: &AppliedModule) {
    if !event
        .applied
        .iter()
        .any(|a| a.module == ModuleKind::Offline)
    {
        event.applied.push(rule.clone());
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(mut event) = self.event.take() {
            event.total_ms = millis(self.started.elapsed());
            // Only part of a planned delay can have elapsed, and no body was
            // mutated, since no response went out.
            event.injected_ms = event.injected_ms.min(event.total_ms);
            event
                .applied
                .retain(|a| matches!(a.module, ModuleKind::Latency | ModuleKind::Bandwidth));
            event.error = Some(if std::thread::panicking() {
                "the proxy failed while handling the request".to_owned()
            } else if let Some(rule) = self.reset.as_ref().and_then(OfflineReset::rule) {
                blame(&mut event, rule);
                OFFLINE_RESET.to_owned()
            } else {
                "client closed the connection before the response".to_owned()
            });
            record(&*self.sink, event, self.exchange.take());
        }
    }
}
