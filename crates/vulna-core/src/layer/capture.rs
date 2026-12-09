use std::{
    sync::Arc,
    task::{Context, Poll},
};

use bytes::Bytes;
use http::{Request, Response};
use http_body_util::BodyExt;
use tower::{Layer, Service};

use super::BoxFuture;
use crate::{
    body::{End, ProxyBody, Tap, TapBody},
    capture::{Exchange, Side},
    event::{BodyState, UpstreamOutcome},
};

/// Copies one side of an exchange into the [`Exchange`] as it streams.
pub(crate) struct PartTap {
    exchange: Arc<Exchange>,
    side: Side,
}

impl PartTap {
    pub(crate) fn new(exchange: Arc<Exchange>, side: Side) -> Self {
        Self { exchange, side }
    }
}

impl Tap for PartTap {
    fn data(&mut self, chunk: &Bytes) {
        self.exchange.append(self.side, chunk);
    }

    fn end(self, end: End) {
        let (state, error) = match end {
            End::Complete => (BodyState::Complete, None),
            End::Failed(error) => (BodyState::Failed, Some(error)),
            End::Dropped => (BodyState::Abandoned, None),
        };
        self.exchange.end(self.side, state, error);
    }
}

/// Records the response exactly as the upstream sent it, before any module
/// touches it. Only acts on requests that carry an [`Exchange`].
#[derive(Clone, Copy, Debug, Default)]
pub struct CaptureUpstreamLayer;

impl<S> Layer<S> for CaptureUpstreamLayer {
    type Service = CaptureUpstream<S>;

    fn layer(&self, inner: S) -> Self::Service {
        CaptureUpstream { inner }
    }
}

#[derive(Clone, Debug)]
pub struct CaptureUpstream<S> {
    inner: S,
}

impl<S, B> Service<Request<B>> for CaptureUpstream<S>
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
        let exchange = req.extensions().get::<Arc<Exchange>>().cloned();
        let fut = self.inner.call(req);
        Box::pin(async move {
            let res = fut.await?;
            let Some(exchange) = exchange else {
                return Ok(res);
            };
            // A response Vulna made up because no upstream answered is not
            // something the upstream sent.
            let answered = res
                .extensions()
                .get::<UpstreamOutcome>()
                .is_none_or(|outcome| outcome.status.is_some());
            if !answered {
                return Ok(res);
            }
            exchange.respond(Side::Upstream, res.status().as_u16(), res.headers());
            let tap = PartTap::new(exchange, Side::Upstream);
            Ok(res.map(|b| TapBody::new(b, tap).boxed_unsync()))
        })
    }
}
