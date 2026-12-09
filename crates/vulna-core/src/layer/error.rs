use std::{
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use http::{HeaderValue, Request, Response, header};
use http_body_util::BodyExt;
use tower::{Layer, Service};

use super::BoxFuture;
use crate::{body, body::ProxyBody, capture::Exchange, engine::Decision};

/// How long a replaced upstream body is read for capture. It is read to the end
/// (beyond the capture limit, which only bounds what is kept), so the drawer
/// shows its real size and how it ended.
const CAPTURE_DRAIN: Duration = Duration::from_secs(10);

/// Replaces the upstream response with the status and body chosen by the engine.
///
/// The upstream is still called, so the original status stays visible in the
/// [`UpstreamOutcome`](crate::UpstreamOutcome) carried over in the extensions.
/// CORS headers (`access-control-*`, `vary`) are kept from the upstream response.
/// When the request is captured, the replaced upstream body is still read in the
/// background, up to the capture limit, so the drawer can show both.
#[derive(Clone, Copy, Debug, Default)]
pub struct InjectErrorLayer;

impl<S> Layer<S> for InjectErrorLayer {
    type Service = InjectError<S>;

    fn layer(&self, inner: S) -> Self::Service {
        InjectError { inner }
    }
}

#[derive(Clone, Debug)]
pub struct InjectError<S> {
    inner: S,
}

impl<S, B> Service<Request<B>> for InjectError<S>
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
        let replacement = req
            .extensions()
            .get::<Arc<Decision>>()
            .and_then(|d| d.replacement().map(|(s, b)| (s, b.clone())));
        let captured = req.extensions().get::<Arc<Exchange>>().is_some();
        let fut = self.inner.call(req);
        Box::pin(async move {
            let res = fut.await?;
            let Some((status, bytes)) = replacement else {
                return Ok(res);
            };
            let (parts, upstream_body) = res.into_parts();
            if captured {
                tokio::spawn(drain_for_capture(upstream_body));
            }
            Ok(replacement_response(
                status,
                bytes,
                &parts.headers,
                parts.extensions,
            ))
        })
    }
}

/// A response Vulna makes up in place of the upstream's, keeping the
/// upstream's extensions and CORS headers.
pub(super) fn replacement_response(
    status: http::StatusCode,
    bytes: bytes::Bytes,
    upstream_headers: &http::HeaderMap,
    extensions: http::Extensions,
) -> Response<ProxyBody> {
    let content_type = if bytes.trim_ascii_start().starts_with(b"{")
        || bytes.trim_ascii_start().starts_with(b"[")
    {
        "application/json"
    } else {
        "text/plain; charset=utf-8"
    };
    let mut replaced = Response::new(body::full(bytes));
    *replaced.status_mut() = status;
    *replaced.extensions_mut() = extensions;
    let headers = replaced.headers_mut();
    // Without the upstream's CORS headers a browser hides the injected status
    // behind a generic network error.
    for (name, value) in upstream_headers {
        if name.as_str().starts_with("access-control-") || name == header::VARY {
            headers.append(name, value.clone());
        }
    }
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    replaced
}

/// Reads a replaced upstream body that the capture layer wraps, so it records
/// what goes by.
pub(super) async fn drain_for_capture(mut body: ProxyBody) {
    let read = async { while let Some(Ok(_)) = body.frame().await {} };
    let _ = tokio::time::timeout(CAPTURE_DRAIN, read).await;
}
