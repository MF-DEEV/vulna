//! The disturbance pipeline as a stack of tower layers.

mod bandwidth;
mod capture;
mod decide;
mod drop;
mod error;
mod latency;
mod mutate;
mod observe;
mod offline;
mod timeout;

use std::{future::Future, pin::Pin, sync::Arc};

use tower::{
    ServiceBuilder,
    layer::util::{Identity, Stack},
};

pub use bandwidth::{BandwidthLayer, Throttle};
pub use capture::{CaptureUpstream, CaptureUpstreamLayer};
pub use decide::{Decide, DecideLayer};
pub use drop::{CutAt, DropConnection, DropLayer};
pub use error::{InjectError, InjectErrorLayer};
pub use latency::{Latency, LatencyLayer};
pub use mutate::{MUTATE_WAIT, Mutate, MutateLayer};
pub use observe::{Observe, ObserveLayer};
pub use offline::{Offline, OfflineLayer};
pub use timeout::{GiveUp, TimedOut, TimeoutLayer};

use crate::{engine::Engine, event::EventSink};

pub(crate) type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// The full layer stack, outermost first.
pub type Pipeline = ServiceBuilder<
    Stack<
        CaptureUpstreamLayer,
        Stack<
            MutateLayer,
            Stack<
                InjectErrorLayer,
                Stack<
                    TimeoutLayer,
                    Stack<
                        DropLayer,
                        Stack<
                            LatencyLayer,
                            Stack<
                                BandwidthLayer,
                                Stack<
                                    OfflineLayer,
                                    Stack<ObserveLayer, Stack<DecideLayer, Identity>>,
                                >,
                            >,
                        >,
                    >,
                >,
            >,
        >,
    >,
>;

/// Builds the pipeline that wraps the transport service.
///
/// Order matters: the decision is made first; the observer sees the final
/// response including injected delay; an offline request stops right there,
/// before anything reaches the upstream; a slow network paces whatever the app
/// sends and gets, last of all; latency wraps everything below so any
/// outcome can also be slow; a drop breaks whatever response comes up from
/// below; a timeout gives up on everything below it, error injection included;
/// error injection sits on top of the upstream call so the original status is
/// still known; mutation works on the upstream's body (and steps aside when an
/// error replaces it); and capture of what the upstream sent comes before
/// anything else touches the response.
///
/// Request bodies reach the transport as [`ProxyBody`](crate::ProxyBody).
pub fn pipeline(engine: Arc<Engine>, sink: Arc<dyn EventSink>) -> Pipeline {
    ServiceBuilder::new()
        .layer(DecideLayer::new(engine))
        .layer(ObserveLayer::new(sink))
        .layer(OfflineLayer)
        .layer(BandwidthLayer)
        .layer(LatencyLayer)
        .layer(DropLayer)
        .layer(TimeoutLayer)
        .layer(InjectErrorLayer)
        .layer(MutateLayer)
        .layer(CaptureUpstreamLayer)
}

#[cfg(test)]
mod tests;
