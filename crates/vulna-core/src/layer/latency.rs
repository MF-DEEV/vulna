use std::{
    sync::Arc,
    task::{Context, Poll},
};

use http::Request;
use tower::{Layer, Service};

use super::BoxFuture;
use crate::engine::Decision;

/// Holds the response for the delay chosen by the engine.
#[derive(Clone, Copy, Debug, Default)]
pub struct LatencyLayer;

impl<S> Layer<S> for LatencyLayer {
    type Service = Latency<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Latency { inner }
    }
}

#[derive(Clone, Debug)]
pub struct Latency<S> {
    inner: S,
}

impl<S, B> Service<Request<B>> for Latency<S>
where
    S: Service<Request<B>>,
    S::Future: Send + 'static,
    S::Response: Send + 'static,
    S::Error: Send + 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = BoxFuture<Result<S::Response, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request<B>) -> Self::Future {
        let delay = req
            .extensions()
            .get::<Arc<Decision>>()
            .and_then(|d| d.delay());
        let fut = self.inner.call(req);
        Box::pin(async move {
            let res = fut.await?;
            if let Some(delay) = delay {
                tokio::time::sleep(delay).await;
            }
            Ok(res)
        })
    }
}
