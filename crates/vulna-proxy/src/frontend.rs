//! The app's frontend (usually its dev server), served on a port of its own so
//! the panel's Device view can frame it.
//!
//! Requests go straight to the frontend: no rule fires on them and none is
//! logged, since the API is what Vulna breaks. On the way back, responses lose
//! what would keep them out of a frame (`X-Frame-Options` and the CSP
//! `frame-ancestors` directive), redirects to the frontend's own address stay
//! on Vulna's port, and HTML documents get a small script that tells the panel
//! where the page is.

use std::{
    convert::Infallible,
    fmt,
    future::Future,
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, ready},
};

use bytes::{Bytes, BytesMut};
use http::{
    HeaderMap, HeaderName, HeaderValue, Method, Request, Response, StatusCode,
    header::{
        ACCEPT, ACCEPT_ENCODING, ALLOW, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH,
        CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY_REPORT_ONLY, CONTENT_TYPE, LOCATION,
        X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
    },
};
use http_body::{Body, Frame, SizeHint};
use http_body_util::BodyExt;
use hyper::body::Incoming;
use tokio::{net::TcpListener, sync::watch};
use tower::Service;
use vulna_core::{BoxError, ProxyBody, UpstreamConfig, UpstreamOutcome, body};

use crate::{
    forward::Forward,
    server::{Gate, serve},
    upstream::{Upstream, UpstreamError, Upstreams},
};

/// Where the frontend's port serves the script added to HTML documents.
pub const FRAME_SCRIPT_PATH: &str = "/__vulna/frame.js";
const FRAME_SCRIPT: &str = include_str!("frame.js");
const FRAME_SCRIPT_TAG: &[u8] = b"<script src=\"/__vulna/frame.js\"></script>";
/// How far into an HTML document `<head>` is looked for. A document without
/// one that early is passed on as it came.
const HEAD_SEARCH_LIMIT: usize = 64 * 1024;

/// The frontend, ready to serve.
#[derive(Clone, Debug)]
pub struct Frontend {
    upstreams: Arc<Upstreams>,
}

impl Frontend {
    /// `url` is the frontend's address, e.g. `http://localhost:5173`.
    pub fn new(url: &str) -> Result<Self, UpstreamError> {
        let upstreams = Upstreams::new(&[UpstreamConfig {
            name: "frontend".to_owned(),
            url: url.to_owned(),
            prefix: "/".to_owned(),
            strip_prefix: false,
        }])?;
        Ok(Self {
            upstreams: Arc::new(upstreams),
        })
    }

    #[must_use]
    pub fn upstream(&self) -> &Upstream {
        self.upstreams
            .iter()
            .next()
            .expect("a frontend has exactly one upstream")
    }

    /// Serves until `shutdown` resolves.
    pub async fn serve(
        &self,
        listener: TcpListener,
        shutdown: impl Future<Output = ()>,
    ) -> io::Result<()> {
        let service = FrameService {
            forward: Forward::new(Arc::clone(&self.upstreams))?,
            upstream: self.upstream().clone(),
        };
        // The network never goes down for the frontend.
        let (_, offline) = watch::channel(None);
        let gate = Gate {
            offline,
            on_reset: Arc::new(|_, _| {}),
        };
        serve(listener, service, gate, shutdown).await
    }
}

#[derive(Clone)]
struct FrameService {
    forward: Forward,
    upstream: Upstream,
}

impl fmt::Debug for FrameService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FrameService")
            .field("upstream", &self.upstream)
            .finish_non_exhaustive()
    }
}

impl Service<Request<Incoming>> for FrameService {
    type Response = Response<ProxyBody>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response<ProxyBody>, Infallible>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, req: Request<Incoming>) -> Self::Future {
        let this = self.clone();
        Box::pin(async move { Ok(this.handle(req).await) })
    }
}

impl FrameService {
    async fn handle(mut self, req: Request<Incoming>) -> Response<ProxyBody> {
        if req.uri().path() == FRAME_SCRIPT_PATH {
            return frame_script(req.method());
        }
        let navigation = is_navigation(req.headers());
        let head = req.method() == Method::HEAD;
        let mut req = req.map(|b| b.map_err(BoxError::from).boxed_unsync());
        if navigation {
            // Documents come back uncompressed, so the script can go in.
            req.headers_mut()
                .insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
        }
        let Ok(mut res) = self.forward.call(req).await;
        if let Some(error) = res
            .extensions()
            .get::<UpstreamOutcome>()
            .and_then(|o| o.error.as_deref())
            && navigation
        {
            return unreachable_page(&self.upstream.url(), error);
        }

        let headers = res.headers_mut();
        unframe(headers);
        if let Some(local) = headers
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|url| self.upstream.localize(url))
            && let Ok(value) = HeaderValue::from_str(&local)
        {
            headers.insert(LOCATION, value);
        }
        let status = res.status();
        if !head
            && is_plain_html(res.headers())
            && status != StatusCode::NO_CONTENT
            && status != StatusCode::NOT_MODIFIED
        {
            res.headers_mut().remove(CONTENT_LENGTH);
            res = res.map(|body| InjectScript::new(body).boxed_unsync());
        }
        res
    }
}

/// Whether the request loads a page into a window or a frame.
fn is_navigation(headers: &HeaderMap) -> bool {
    let header = |name| {
        headers
            .get(name)
            .and_then(|v: &HeaderValue| v.to_str().ok())
    };
    match header(HeaderName::from_static("sec-fetch-dest")) {
        Some(dest) => matches!(dest, "document" | "iframe" | "frame"),
        None => header(ACCEPT).is_some_and(|accept| accept.contains("text/html")),
    }
}

/// An HTML body sent without a content coding.
fn is_plain_html(headers: &HeaderMap) -> bool {
    let html = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|t| t.trim().eq_ignore_ascii_case("text/html"));
    let encoded = headers
        .get_all(CONTENT_ENCODING)
        .iter()
        .any(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"));
    html && !encoded
}

/// Removes what keeps a response out of a frame on another origin.
fn unframe(headers: &mut HeaderMap) {
    headers.remove(X_FRAME_OPTIONS);
    for name in [CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY_REPORT_ONLY] {
        let policies: Vec<HeaderValue> = headers.get_all(&name).iter().cloned().collect();
        if policies.is_empty() {
            continue;
        }
        headers.remove(&name);
        for policy in policies {
            let Ok(text) = policy.to_str() else {
                headers.append(&name, policy);
                continue;
            };
            if let Some(kept) = without_frame_ancestors(text)
                && let Ok(value) = HeaderValue::from_str(&kept)
            {
                headers.append(&name, value);
            }
        }
    }
}

/// A CSP header value without its `frame-ancestors` directives; `None` when
/// nothing else is left. A header may carry several policies, comma-separated.
fn without_frame_ancestors(header: &str) -> Option<String> {
    let policies: Vec<String> = header
        .split(',')
        .filter_map(|policy| {
            let directives: Vec<&str> = policy
                .split(';')
                .map(str::trim)
                .filter(|d| {
                    d.split_ascii_whitespace()
                        .next()
                        .is_some_and(|name| !name.eq_ignore_ascii_case("frame-ancestors"))
                })
                .collect();
            (!directives.is_empty()).then(|| directives.join("; "))
        })
        .collect();
    (!policies.is_empty()).then(|| policies.join(", "))
}

fn frame_script(method: &Method) -> Response<ProxyBody> {
    if method != Method::GET && method != Method::HEAD {
        let mut res = Response::new(body::empty());
        *res.status_mut() = StatusCode::METHOD_NOT_ALLOWED;
        res.headers_mut()
            .insert(ALLOW, HeaderValue::from_static("GET, HEAD"));
        return res;
    }
    let body = if method == Method::HEAD {
        body::empty()
    } else {
        body::full(FRAME_SCRIPT)
    };
    let mut res = Response::new(body);
    let headers = res.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/javascript; charset=utf-8"),
    );
    headers.insert(CONTENT_LENGTH, HeaderValue::from(FRAME_SCRIPT.len()));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    res
}

/// What a page load gets when the frontend can't be reached, instead of
/// Vulna's plain-text 502.
fn unreachable_page(url: &str, error: &str) -> Response<ProxyBody> {
    let html = format!(
        "<!doctype html>\n<meta charset=\"utf-8\">\n<title>Frontend unreachable</title>\n\
         <style>body{{font:14px/1.6 ui-monospace,monospace;margin:2rem;\
         color:#ededed;background:#0a0a0a}}</style>\n\
         <h1>Vulna could not reach your frontend</h1>\n<p>{}: {}</p>\n\
         <p>Start it, then reload.</p>\n",
        escape(url),
        escape(error)
    );
    let mut res = Response::new(body::full(html));
    *res.status_mut() = StatusCode::BAD_GATEWAY;
    let headers = res.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Where the script goes: right after the `<head>` start tag.
fn after_head(html: &[u8]) -> Option<usize> {
    const TAG: &[u8] = b"<head";
    let mut from = 0;
    while let Some(found) = html[from..]
        .windows(TAG.len())
        .position(|w| w.eq_ignore_ascii_case(TAG))
    {
        let after = from + found + TAG.len();
        match *html.get(after)? {
            b'>' => return Some(after + 1),
            c if c.is_ascii_whitespace() || c == b'/' => {
                return html[after..]
                    .iter()
                    .position(|&b| b == b'>')
                    .map(|end| after + end + 1);
            }
            // `<header`, `<heading`.
            _ => from = after,
        }
    }
    None
}

enum Scan {
    /// Holding the start of the document until `<head>` turns up.
    Searching(BytesMut),
    Passing,
    Done,
}

/// An HTML body with the frame script added after `<head>`.
struct InjectScript {
    inner: ProxyBody,
    scan: Scan,
    /// A trailers frame that arrived while the start was held.
    trailers: Option<Frame<Bytes>>,
}

impl InjectScript {
    fn new(inner: ProxyBody) -> Self {
        Self {
            inner,
            scan: Scan::Searching(BytesMut::new()),
            trailers: None,
        }
    }
}

/// Lets go of the held start, with the script in it when `at` says where.
fn release(held: Bytes, at: Option<usize>) -> Option<Result<Frame<Bytes>, BoxError>> {
    let out = match at {
        Some(at) => {
            let mut out = BytesMut::with_capacity(held.len() + FRAME_SCRIPT_TAG.len());
            out.extend_from_slice(&held[..at]);
            out.extend_from_slice(FRAME_SCRIPT_TAG);
            out.extend_from_slice(&held[at..]);
            out.freeze()
        }
        None => held,
    };
    (!out.is_empty()).then(|| Ok(Frame::data(out)))
}

impl Body for InjectScript {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let this = &mut *self;
        loop {
            let held = match &mut this.scan {
                Scan::Done => return Poll::Ready(this.trailers.take().map(Ok)),
                Scan::Passing => {
                    if let Some(trailers) = this.trailers.take() {
                        return Poll::Ready(Some(Ok(trailers)));
                    }
                    return Pin::new(&mut this.inner).poll_frame(cx);
                }
                Scan::Searching(held) => held,
            };
            match ready!(Pin::new(&mut this.inner).poll_frame(cx)) {
                Some(Ok(frame)) => match frame.into_data() {
                    Ok(data) => {
                        held.extend_from_slice(&data);
                        let at = after_head(held);
                        if at.is_none() && held.len() < HEAD_SEARCH_LIMIT {
                            continue;
                        }
                        let held = held.split().freeze();
                        this.scan = Scan::Passing;
                        if let Some(frame) = release(held, at) {
                            return Poll::Ready(Some(frame));
                        }
                    }
                    Err(trailers) => {
                        let held = held.split().freeze();
                        this.scan = Scan::Done;
                        this.trailers = Some(trailers);
                        if let Some(frame) = release(held, None) {
                            return Poll::Ready(Some(frame));
                        }
                    }
                },
                Some(Err(err)) => {
                    this.scan = Scan::Done;
                    return Poll::Ready(Some(Err(err)));
                }
                None => {
                    let held = held.split().freeze();
                    this.scan = Scan::Done;
                    if let Some(frame) = release(held, None) {
                        return Poll::Ready(Some(frame));
                    }
                }
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        match self.scan {
            Scan::Done => self.trailers.is_none(),
            Scan::Passing => self.trailers.is_none() && self.inner.is_end_stream(),
            Scan::Searching(_) => false,
        }
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::default()
    }
}

#[cfg(test)]
mod tests {
    use http_body_util::{BodyExt, StreamBody};

    use super::*;

    #[test]
    fn drops_only_frame_ancestors() {
        assert_eq!(
            without_frame_ancestors("default-src 'self'; frame-ancestors 'none'; img-src *")
                .as_deref(),
            Some("default-src 'self'; img-src *")
        );
        assert_eq!(without_frame_ancestors("Frame-Ancestors 'self'"), None);
        assert_eq!(
            without_frame_ancestors("frame-ancestors 'none', script-src 'self';").as_deref(),
            Some("script-src 'self'")
        );
        assert_eq!(
            without_frame_ancestors("frame-src x; frame-ancestorsx y").as_deref(),
            Some("frame-src x; frame-ancestorsx y")
        );
    }

    #[test]
    fn unframes_headers() {
        let mut h = HeaderMap::new();
        h.insert(X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
        h.append(
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("frame-ancestors 'self'"),
        );
        h.append(
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("script-src 'self'; frame-ancestors 'none'"),
        );
        h.insert(
            CONTENT_SECURITY_POLICY_REPORT_ONLY,
            HeaderValue::from_static("frame-ancestors 'none'"),
        );
        unframe(&mut h);
        assert!(!h.contains_key(X_FRAME_OPTIONS));
        assert!(!h.contains_key(CONTENT_SECURITY_POLICY_REPORT_ONLY));
        let csp: Vec<_> = h.get_all(CONTENT_SECURITY_POLICY).iter().collect();
        assert_eq!(csp, ["script-src 'self'"]);
    }

    #[test]
    fn finds_the_end_of_the_head_tag() {
        assert_eq!(after_head(b"<!doctype html><html><head><title>"), Some(27));
        assert_eq!(after_head(b"<HEAD lang=\"en\">x"), Some(16));
        assert_eq!(after_head(b"<header><head>"), Some(14));
        assert_eq!(after_head(b"<html><body>"), None);
        assert_eq!(after_head(b"<head"), None);
        assert_eq!(after_head(b"<head class=\"a"), None);
    }

    #[test]
    fn spots_navigations_and_plain_html() {
        let mut h = HeaderMap::new();
        h.insert("sec-fetch-dest", HeaderValue::from_static("iframe"));
        assert!(is_navigation(&h));
        h.insert("sec-fetch-dest", HeaderValue::from_static("script"));
        h.insert(ACCEPT, HeaderValue::from_static("text/html"));
        assert!(!is_navigation(&h));
        h.remove("sec-fetch-dest");
        assert!(is_navigation(&h));

        let mut h = HeaderMap::new();
        h.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("Text/HTML; charset=utf-8"),
        );
        assert!(is_plain_html(&h));
        h.insert(CONTENT_ENCODING, HeaderValue::from_static("identity"));
        assert!(is_plain_html(&h));
        h.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        assert!(!is_plain_html(&h));
        h.insert(CONTENT_TYPE, HeaderValue::from_static("text/htmlx"));
        h.remove(CONTENT_ENCODING);
        assert!(!is_plain_html(&h));
    }

    async fn inject(chunks: &[&'static [u8]]) -> String {
        let stream = futures_util::stream::iter(
            chunks
                .iter()
                .map(|c| Ok::<_, BoxError>(Frame::data(Bytes::from_static(c))))
                .collect::<Vec<_>>(),
        );
        let body = InjectScript::new(StreamBody::new(stream).boxed_unsync());
        let bytes = body.collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    #[tokio::test]
    async fn injects_after_head_across_chunks() {
        assert_eq!(
            inject(&[
                b"<!doctype html><ht",
                b"ml><he",
                b"ad>",
                b"<title>x</title>"
            ])
            .await,
            "<!doctype html><html><head><script src=\"/__vulna/frame.js\"></script><title>x</title>"
        );
        assert_eq!(inject(&[b"<p>no head</p>"]).await, "<p>no head</p>");
        assert_eq!(inject(&[]).await, "");
    }

    #[tokio::test]
    async fn gives_up_after_the_search_limit() {
        let filler: &'static [u8] = Box::leak(vec![b' '; HEAD_SEARCH_LIMIT].into_boxed_slice());
        let out = inject(&[filler, b"<head>"]).await;
        assert_eq!(out.len(), HEAD_SEARCH_LIMIT + 6);
        assert!(!out.contains("frame.js"));
    }

    #[test]
    fn escapes_the_error_page() {
        assert_eq!(
            escape("<a href=\"x\">&'"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;"
        );
    }
}
