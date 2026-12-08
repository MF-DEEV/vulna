use std::{
    sync::Arc,
    task::{Context, Poll},
};

use http::Request;
use tower::{Layer, Service};

use crate::engine::Engine;

/// Runs the rule engine and stores the resulting `Arc<Decision>` in the request
/// extensions.
#[derive(Clone, Debug)]
pub struct DecideLayer {
    engine: Arc<Engine>,
}

impl DecideLayer {
    #[must_use]
    pub fn new(engine: Arc<Engine>) -> Self {
        Self { engine }
    }
}

impl<S> Layer<S> for DecideLayer {
    type Service = Decide<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Decide {
            engine: Arc::clone(&self.engine),
            inner,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Decide<S> {
    engine: Arc<Engine>,
    inner: S,
}

impl<S, B> Service<Request<B>> for Decide<S>
where
    S: Service<Request<B>>,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = S::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut req: Request<B>) -> Self::Future {
        let decision = Arc::new(self.engine.decide(&req));
        req.extensions_mut().insert(decision);
        self.inner.call(req)
    }
}
