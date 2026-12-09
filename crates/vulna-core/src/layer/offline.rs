use std::{
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use http::{Request, Response};
use tower::{Layer, Service};

use super::BoxFuture;
use crate::{
    body::{self, ProxyBody},
    connection::{ConnectionFate, OfflineReset},
    engine::{Applied, Decision},
    event::UpstreamOutcome,
    rule::ModuleKind,
};

/// Resets the connection of a request an Offline rule caught, without calling
/// the upstream: as far as the app can tell, the network is gone.
#[derive(Clone, Copy, Debug, Default)]
pub struct OfflineLayer;

impl<S> Layer<S> for OfflineLayer {
    type Service = Offline<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Offline { inner }
    }
}

#[derive(Clone, Debug)]
pub struct Offline<S> {
    inner: S,
}

impl<S, B> Service<Request<B>> for Offline<S>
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
        let rule = req
            .extensions()
            .get::<Arc<Decision>>()
            .and_then(|d| d.get(ModuleKind::Offline))
            .map(Applied::to_event);
        let Some(rule) = rule else {
            return Box::pin(self.inner.call(req));
        };
        // The other requests on the connection go down with it.
        if let Some(reset) = req.extensions().get::<OfflineReset>() {
            reset.set(rule);
        }
        Box::pin(async move {
            let mut res = Response::new(body::empty());
            res.extensions_mut().insert(ConnectionFate::Reset);
            res.extensions_mut().insert(UpstreamOutcome {
                upstream: None,
                status: None,
                elapsed: Duration::ZERO,
                error: None,
            });
            Ok(res)
        })
    }
}
