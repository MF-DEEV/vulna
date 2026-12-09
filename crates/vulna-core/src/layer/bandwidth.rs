use std::{
    future::Future,
    sync::Arc,
    task::{Context, Poll},
};

use http::{Request, Response};
use tower::{Layer, Service};

use super::BoxFuture;
use crate::{
    bandwidth::{Direction, Paced},
    body::ProxyBody,
    engine::Decision,
};

/// Slows a request down to a Bandwidth rule's network: the request body goes
/// up at the upload rate, the response waits for the round trip, and its body
/// comes down at the download rate.
#[derive(Clone, Copy, Debug, Default)]
pub struct BandwidthLayer;

impl<S> Layer<S> for BandwidthLayer {
    type Service = Throttle<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Throttle { inner }
    }
}

#[derive(Clone, Debug)]
pub struct Throttle<S> {
    inner: S,
}

// The future is a separate parameter: spelled as `S::Future`, its `Send` bound
// does not survive the trait-object lifetime inside `ProxyBody`.
impl<S, F> Service<Request<ProxyBody>> for Throttle<S>
where
    S: Service<Request<ProxyBody>, Response = Response<ProxyBody>, Future = F>,
    F: Future<Output = Result<Response<ProxyBody>, S::Error>> + Send + 'static,
    S::Error: Send + 'static,
{
    type Response = Response<ProxyBody>;
    type Error = S::Error;
    type Future = BoxFuture<Result<Response<ProxyBody>, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request<ProxyBody>) -> Self::Future {
        let link = req
            .extensions()
            .get::<Arc<Decision>>()
            .and_then(|d| d.bandwidth().cloned());
        let Some(link) = link else {
            return Box::pin(self.inner.call(req));
        };
        let up = Arc::clone(&link);
        let req = req.map(|b| Paced::wrap(b, up, Direction::Up));
        let fut = self.inner.call(req);
        Box::pin(async move {
            let res = fut.await?;
            tokio::time::sleep(link.network().latency).await;
            Ok(res.map(|b| Paced::wrap(b, link, Direction::Down)))
        })
    }
}
