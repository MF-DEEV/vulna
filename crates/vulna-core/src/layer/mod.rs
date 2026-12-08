//! The disturbance pipeline as a stack of tower layers.

mod decide;
mod error;
mod latency;
mod observe;

use std::{future::Future, pin::Pin, sync::Arc};

use tower::{
    ServiceBuilder,
    layer::util::{Identity, Stack},
};

pub use decide::{Decide, DecideLayer};
pub use error::{InjectError, InjectErrorLayer};
pub use latency::{Latency, LatencyLayer};
pub use observe::{Observe, ObserveLayer};

use crate::{engine::Engine, event::EventSink};

pub(crate) type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// The full layer stack, outermost first.
pub type Pipeline = ServiceBuilder<
    Stack<InjectErrorLayer, Stack<LatencyLayer, Stack<ObserveLayer, Stack<DecideLayer, Identity>>>>,
>;

/// Builds the pipeline that wraps the transport service.
///
/// Order matters: the decision is made first, the observer sees the final response
/// including injected delay, latency wraps error injection so an injected error can
/// also be slow, and error injection sits right on top of the upstream call so the
/// original status is still known.
pub fn pipeline(engine: Arc<Engine>, sink: Arc<dyn EventSink>) -> Pipeline {
    ServiceBuilder::new()
        .layer(DecideLayer::new(engine))
        .layer(ObserveLayer::new(sink))
        .layer(LatencyLayer)
        .layer(InjectErrorLayer)
}

#[cfg(test)]
mod tests;
