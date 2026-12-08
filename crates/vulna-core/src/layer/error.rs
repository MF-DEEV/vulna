use std::{
    sync::Arc,
    task::{Context, Poll},
};

use http::{HeaderValue, Request, Response, header};
use tower::{Layer, Service};

use super::BoxFuture;
use crate::{body, body::ProxyBody, engine::Decision};

/// Replaces the upstream response with the status and body chosen by the engine.
///
/// The upstream is still called, so the original status stays visible in the
/// [`UpstreamOutcome`](crate::UpstreamOutcome) carried over in the extensions.
/// CORS headers (`access-control-*`, `vary`) are kept from the upstream response.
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
        let fut = self.inner.call(req);
        Box::pin(async move {
            let res = fut.await?;
            let Some((status, bytes)) = replacement else {
                return Ok(res);
            };
            let (parts, _upstream_body) = res.into_parts();
            let content_type = if bytes.trim_ascii_start().starts_with(b"{")
                || bytes.trim_ascii_start().starts_with(b"[")
            {
                "application/json"
            } else {
                "text/plain; charset=utf-8"
            };
            let mut replaced = Response::new(body::full(bytes));
            *replaced.status_mut() = status;
            *replaced.extensions_mut() = parts.extensions;
            let headers = replaced.headers_mut();
            // Without the upstream's CORS headers a browser hides the injected status
            // behind a generic network error.
            for (name, value) in &parts.headers {
                if name.as_str().starts_with("access-control-") || name == header::VARY {
                    headers.append(name, value.clone());
                }
            }
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            Ok(replaced)
        })
    }
}
