use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    task::{Context, Poll},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use http::{Request, Response, header};
use tokio::time::Instant;
use tower::{Layer, Service};

use super::BoxFuture;
use crate::{
    engine::Decision,
    event::{AppliedModule, EventSink, RequestEvent, UpstreamOutcome},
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
        let id = self.layer.next_id.fetch_add(1, Ordering::Relaxed);
        let started = Instant::now();
        let started_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        let method = req.method().to_string();
        let path = req
            .uri()
            .path_and_query()
            .map_or_else(|| req.uri().path().to_owned(), ToString::to_string);
        let upgrade = req.headers().contains_key(header::UPGRADE);
        let decision = req
            .extensions()
            .get::<Arc<Decision>>()
            .cloned()
            .unwrap_or_default();
        let sink = Arc::clone(&self.layer.sink);
        let fut = self.inner.call(req);

        Box::pin(async move {
            let res = fut.await?;
            let outcome = res.extensions().get::<UpstreamOutcome>();
            let event = RequestEvent {
                id,
                started_at_ms,
                method,
                path,
                upstream: outcome.and_then(|o| o.upstream.as_deref().map(str::to_owned)),
                upstream_status: outcome.and_then(|o| o.status),
                status: res.status().as_u16(),
                upstream_ms: outcome.map_or(0.0, |o| millis(o.elapsed)),
                injected_ms: decision.delay().map_or(0.0, millis),
                total_ms: millis(started.elapsed()),
                applied: decision
                    .applied()
                    .iter()
                    .map(|a| AppliedModule {
                        rule_id: a.rule_id.to_string(),
                        module: a.kind,
                        tag: a.tag(),
                    })
                    .collect(),
                error: outcome.and_then(|o| o.error.clone()),
                upgrade,
            };
            sink.record(event);
            Ok(res)
        })
    }
}
