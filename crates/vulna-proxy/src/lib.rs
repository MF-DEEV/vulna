//! HTTP reverse proxy: accepts client connections, runs every request through the
//! `vulna-core` pipeline and forwards it to the matching upstream.

mod forward;
mod server;
mod upstream;

use std::{future::Future, io, sync::Arc};

use tokio::net::TcpListener;
use vulna_core::{Engine, EventSink, pipeline};

pub use forward::{ClientAddr, Forward};
pub use server::serve;
pub use upstream::{Upstream, UpstreamError, Upstreams};

/// A configured proxy, ready to serve.
#[derive(Clone, Debug)]
pub struct Proxy {
    engine: Arc<Engine>,
    upstreams: Arc<Upstreams>,
}

impl Proxy {
    #[must_use]
    pub fn new(engine: Arc<Engine>, upstreams: Upstreams) -> Self {
        Self {
            engine,
            upstreams: Arc::new(upstreams),
        }
    }

    #[must_use]
    pub fn upstreams(&self) -> &Upstreams {
        &self.upstreams
    }

    /// Serves until `shutdown` resolves, reporting every request to `sink`.
    pub async fn serve(
        &self,
        listener: TcpListener,
        sink: Arc<dyn EventSink>,
        shutdown: impl Future<Output = ()>,
    ) -> io::Result<()> {
        let forward = Forward::new(Arc::clone(&self.upstreams))?;
        let service = pipeline(Arc::clone(&self.engine), sink).service(forward);
        serve(listener, service, shutdown).await
    }
}
