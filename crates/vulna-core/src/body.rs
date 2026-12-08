//! The response body type shared by every layer of the pipeline.

use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Full, combinators::UnsyncBoxBody};

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Streaming response body. Upstream bodies are passed through untouched; modules
/// that replace a response use [`full`].
pub type ProxyBody = UnsyncBoxBody<Bytes, BoxError>;

#[must_use]
pub fn full(bytes: impl Into<Bytes>) -> ProxyBody {
    Full::new(bytes.into())
        .map_err(|never| match never {})
        .boxed_unsync()
}

#[must_use]
pub fn empty() -> ProxyBody {
    Empty::new().map_err(|never| match never {}).boxed_unsync()
}
