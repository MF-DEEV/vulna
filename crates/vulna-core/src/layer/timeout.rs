use std::{
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use bytes::Bytes;
use http::{
    HeaderMap, HeaderValue, Request, Response,
    header::{ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_ORIGIN, ORIGIN, VARY},
};
use tokio::time::Instant;
use tower::{Layer, Service};

use super::{
    BoxFuture,
    error::{drain_for_capture, replacement_response},
};
use crate::{
    body::ProxyBody, capture::Exchange, engine::Decision, event::UpstreamOutcome,
    rule::default_error_body,
};

/// Left in the response extensions when a Timeout rule answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimedOut {
    /// How long Vulna held the response beyond the upstream's answer, or the
    /// whole wait when the upstream had not answered.
    pub held: Duration,
    /// Whether the upstream answered before the limit.
    pub answered: bool,
}

/// Gives up `after` the request arrived and answers the rule's status, the way
/// a gateway in front of a slow backend would.
///
/// The request is forwarded as usual. If the upstream answers in time, its
/// response is discarded at the limit (its CORS headers are kept); if not, the
/// upstream request is abandoned. When there are no CORS headers to keep, the
/// answer allows the request's `Origin` (with credentials), so a browser app
/// sees the status and not a CORS error.
#[derive(Clone, Copy, Debug, Default)]
pub struct TimeoutLayer;

impl<S> Layer<S> for TimeoutLayer {
    type Service = GiveUp<S>;

    fn layer(&self, inner: S) -> Self::Service {
        GiveUp { inner }
    }
}

#[derive(Clone, Debug)]
pub struct GiveUp<S> {
    inner: S,
}

impl<S, B> Service<Request<B>> for GiveUp<S>
where
    S: Service<Request<B>, Response = Response<ProxyBody>>,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
{
    type Response = Response<ProxyBody>;
    type Error = S::Error;
    type Future = BoxFuture<Result<Response<ProxyBody>, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request<B>) -> Self::Future {
        let plan = req
            .extensions()
            .get::<Arc<Decision>>()
            .and_then(|d| d.timeout());
        let origin = req.headers().get(ORIGIN).cloned();
        let captured = req.extensions().get::<Arc<Exchange>>().is_some();
        let started = Instant::now();
        let fut = self.inner.call(req);
        Box::pin(async move {
            let Some((after, status)) = plan else {
                return fut.await;
            };
            let deadline = started + after;
            let body = Bytes::from(default_error_body(status));
            let Ok(answer) = tokio::time::timeout_at(deadline, fut).await else {
                // The upstream is abandoned along with the request future.
                let mut res =
                    replacement_response(status, body, &cors_for(origin), http::Extensions::new());
                res.extensions_mut().insert(UpstreamOutcome {
                    upstream: None,
                    status: None,
                    elapsed: after,
                    error: Some(format!(
                        "the upstream had not answered after {} ms",
                        after.as_millis()
                    )),
                });
                res.extensions_mut().insert(TimedOut {
                    held: after,
                    answered: false,
                });
                return Ok(res);
            };
            let (parts, upstream_body) = answer?.into_parts();
            if captured {
                tokio::spawn(drain_for_capture(upstream_body));
            }
            let answered_after = started.elapsed();
            tokio::time::sleep_until(deadline).await;
            // Vulna's own 502 (upstream down) has no CORS headers to keep.
            let cors = if parts.headers.contains_key(ACCESS_CONTROL_ALLOW_ORIGIN) {
                parts.headers
            } else {
                cors_for(origin)
            };
            let mut res = replacement_response(status, body, &cors, parts.extensions);
            res.extensions_mut().insert(TimedOut {
                held: after.saturating_sub(answered_after),
                answered: true,
            });
            Ok(res)
        })
    }
}

/// CORS headers that let the request's origin read the answer, credentials
/// included, for when the upstream sent none.
fn cors_for(origin: Option<HeaderValue>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Some(origin) = origin {
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(
            ACCESS_CONTROL_ALLOW_CREDENTIALS,
            HeaderValue::from_static("true"),
        );
        headers.insert(VARY, HeaderValue::from_static("origin"));
    }
    headers
}
