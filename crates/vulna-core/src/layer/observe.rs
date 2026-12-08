use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    task::{Context, Poll},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use http::{Request, Response};
use tokio::time::Instant;
use tower::{Layer, Service};

use super::BoxFuture;
use crate::{
    engine::Decision,
    event::{AppliedModule, EventSink, RequestEvent, UpstreamOutcome},
    headers::upgrade_protocol,
};

/// Records a [`RequestEvent`] for every response that leaves the pipeline.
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

impl<S, B, ResBody> Service<Request<B>> for Observe<S>
where
    S: Service<Request<B>, Response = Response<ResBody>>,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
    ResBody: Send + 'static,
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
        let event = RequestEvent {
            id: self.layer.next_id.fetch_add(1, Ordering::Relaxed),
            seq: 0,
            started_at_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
            method: req.method().to_string(),
            path: req
                .uri()
                .path_and_query()
                .map_or_else(|| req.uri().path().to_owned(), ToString::to_string),
            upstream: None,
            upstream_status: None,
            status: None,
            upstream_ms: 0.0,
            injected_ms: decision.delay().map_or(0.0, millis),
            total_ms: 0.0,
            applied: decision
                .applied()
                .iter()
                .map(|a| AppliedModule {
                    rule_id: a.rule_id.to_string(),
                    module: a.kind,
                    tag: a.tag(),
                    path: a.path.to_string(),
                    method: a.method.as_deref().map(str::to_owned),
                    probability: a.probability.get(),
                })
                .collect(),
            error: None,
            upgrade: upgrade_protocol(req.headers()).is_some(),
        };
        let mut pending = Pending {
            sink: Arc::clone(&self.layer.sink),
            started: Instant::now(),
            event: Some(event),
        };
        let fut = self.inner.call(req);

        Box::pin(async move {
            let result = fut.await;
            let mut event = pending.event.take().expect("event is taken only once");
            event.total_ms = millis(pending.started.elapsed());
            match &result {
                Ok(res) => {
                    event.status = Some(res.status().as_u16());
                    if let Some(outcome) = res.extensions().get::<UpstreamOutcome>() {
                        event.upstream = outcome.upstream.as_deref().map(str::to_owned);
                        event.upstream_status = outcome.status;
                        event.upstream_ms = millis(outcome.elapsed);
                        event.error.clone_from(&outcome.error);
                    }
                }
                Err(_) => event.error = Some("request failed inside the proxy".to_owned()),
            }
            pending.sink.record(event);
            result
        })
    }
}

/// Records the event even if the request future is dropped before completing,
/// which is what hyper does when the client disconnects (for example while an
/// injected delay is running).
struct Pending {
    sink: Arc<dyn EventSink>,
    started: Instant,
    event: Option<RequestEvent>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(mut event) = self.event.take() {
            event.total_ms = millis(self.started.elapsed());
            // Only part of a planned delay can have elapsed.
            event.injected_ms = event.injected_ms.min(event.total_ms);
            event.error = Some(if std::thread::panicking() {
                "the proxy failed while handling the request".to_owned()
            } else {
                "client closed the connection before the response".to_owned()
            });
            self.sink.record(event);
        }
    }
}
