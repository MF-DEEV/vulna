//! The app's frontend (usually its dev server), served on a port of its own so
//! the panel's Device view can frame it.
//!
//! Requests go straight to the frontend: no rule fires on them and none is
//! logged, since the API is what Vulna breaks. On the way back, responses lose
//! what would keep them out of the panel's frame: `X-Frame-Options` goes, and
//! the CSP `frame-ancestors` directives give way to one that allows the
//! panel's port. Redirects to the frontend's own address stay on Vulna's port,
//! and pages get a small script that tells the panel where they are.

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
/// How far into a page the end of its doctype and leading comments is looked
/// for. A page that hasn't started by then is passed on as it came.
const SEARCH_LIMIT: usize = 64 * 1024;

/// The frontend, ready to serve.
#[derive(Clone, Debug)]
pub struct Frontend {
    upstreams: Arc<Upstreams>,
}

impl Frontend {
    /// `url` is the frontend's origin, e.g. `http://localhost:5173`. A path
    /// is refused: the app's own paths pass through as they are.
    pub fn new(url: &str) -> Result<Self, UpstreamError> {
        if url
            .trim()
            .parse::<http::Uri>()
            .is_ok_and(|uri| !matches!(uri.path(), "" | "/"))
        {
            return Err(UpstreamError::Url {
                name: "frontend".to_owned(),
                url: url.to_owned(),
                reason: "give the origin only, without a path (e.g. http://localhost:5173)"
                    .to_owned(),
            });
        }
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

    /// Serves until `shutdown` resolves. Pages may be framed by pages on
    /// `panel_port`, on any host.
    pub async fn serve(
        &self,
        listener: TcpListener,
        panel_port: u16,
        shutdown: impl Future<Output = ()>,
    ) -> io::Result<()> {
        let service = FrameService {
            forward: Forward::new(Arc::clone(&self.upstreams))?,
            upstream: self.upstream().clone(),
            ancestors: frame_ancestors(panel_port),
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
    /// The policy that lets the panel frame the app.
    ancestors: HeaderValue,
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
        unframe(headers, &self.ancestors);
        if let Some(local) = headers
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|url| self.upstream.localize(url))
            && let Ok(value) = HeaderValue::from_str(&local)
        {
            headers.insert(LOCATION, value);
        }
        let whole_body = !matches!(
            res.status(),
            StatusCode::NO_CONTENT | StatusCode::PARTIAL_CONTENT | StatusCode::NOT_MODIFIED
        );
        if navigation && !head && whole_body && is_plain_html(res.headers()) {
            let tag = script_tag(script_nonce(res.headers()).as_deref());
            res.headers_mut().remove(CONTENT_LENGTH);
            res = res.map(|body| InjectScript::new(body, tag).boxed_unsync());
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

/// `frame-ancestors` allowing the frontend itself and pages on the panel's
/// port, on whatever host the panel is opened on.
fn frame_ancestors(panel_port: u16) -> HeaderValue {
    HeaderValue::try_from(format!("frame-ancestors 'self' http://*:{panel_port}"))
        .expect("the policy is ASCII")
}

/// Swaps what keeps a response out of the panel's frame for `ancestors`.
fn unframe(headers: &mut HeaderMap, ancestors: &HeaderValue) {
    headers.remove(X_FRAME_OPTIONS);
    for name in [CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY_REPORT_ONLY] {
        let policies: Vec<HeaderValue> = headers.get_all(&name).iter().cloned().collect();
        headers.remove(&name);
        for policy in policies {
            if let Some(kept) = without_frame_ancestors(policy.as_bytes())
                && let Ok(value) = HeaderValue::from_bytes(&kept)
            {
                headers.append(&name, value);
            }
        }
    }
    // A policy of its own: every policy must allow a frame, so this one
    // decides alone.
    headers.append(CONTENT_SECURITY_POLICY, ancestors.clone());
}

/// A CSP header value without its `frame-ancestors` directives; `None` when
/// nothing else is left. A header may carry several policies, comma-separated.
fn without_frame_ancestors(header: &[u8]) -> Option<Vec<u8>> {
    let policies: Vec<Vec<u8>> = header
        .split(|&b| b == b',')
        .filter_map(|policy| {
            let directives: Vec<&[u8]> = policy
                .split(|&b| b == b';')
                .map(<[u8]>::trim_ascii)
                .filter(|d| {
                    d.split(u8::is_ascii_whitespace).next().is_some_and(|name| {
                        !name.is_empty() && !name.eq_ignore_ascii_case(b"frame-ancestors")
                    })
                })
                .collect();
            (!directives.is_empty()).then(|| directives.join(&b"; "[..]))
        })
        .collect();
    (!policies.is_empty()).then(|| policies.join(&b", "[..]))
}

/// The nonce the page's policy allows scripts with, if any, so the frame
/// script runs under a nonce-based policy too. Within a policy the directive
/// that governs `<script>` elements decides: `script-src-elem`, else
/// `script-src`, else `default-src`.
fn script_nonce(headers: &HeaderMap) -> Option<String> {
    let nonce = |directive: &str| {
        directive
            .split_ascii_whitespace()
            .skip(1)
            .find_map(|source| {
                let nonce = source.strip_prefix("'nonce-")?.strip_suffix('\'')?;
                nonce
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/=_-".contains(&b))
                    .then(|| nonce.to_owned())
            })
    };
    headers
        .get_all(CONTENT_SECURITY_POLICY)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .find_map(|policy| {
            let directive = |wanted: &str| {
                policy.split(';').find(|d| {
                    d.split_ascii_whitespace()
                        .next()
                        .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
                })
            };
            ["script-src-elem", "script-src", "default-src"]
                .into_iter()
                .find_map(directive)
                .and_then(nonce)
        })
}

fn script_tag(nonce: Option<&str>) -> Bytes {
    match nonce {
        Some(nonce) => format!("<script src=\"{FRAME_SCRIPT_PATH}\" nonce=\"{nonce}\"></script>"),
        None => format!("<script src=\"{FRAME_SCRIPT_PATH}\"></script>"),
    }
    .into()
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

/// Where the script goes: past a byte order mark, whitespace, comments and
/// the doctype at the start of the page, before anything else. The parser
/// then puts it first in `<head>`, and the page keeps its standards mode.
/// `None` while more bytes are needed to tell.
fn insertion_point(html: &[u8]) -> Option<usize> {
    const BOM: &[u8] = b"\xEF\xBB\xBF";
    const COMMENT: &[u8] = b"<!--";
    const DOCTYPE: &[u8] = b"<!doctype";
    let starts = |rest: &[u8], with: &[u8]| {
        rest.len() >= with.len() && rest[..with.len()].eq_ignore_ascii_case(with)
    };
    // Could still turn out to be `with`.
    let partial = |rest: &[u8], with: &[u8]| {
        rest.len() < with.len() && rest.eq_ignore_ascii_case(&with[..rest.len()])
    };
    if partial(html, BOM) {
        return None;
    }
    let mut at = if html.starts_with(BOM) { BOM.len() } else { 0 };
    loop {
        while html.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        let rest = &html[at..];
        if rest.is_empty() || partial(rest, COMMENT) || partial(rest, DOCTYPE) {
            return None;
        }
        if starts(rest, b"<!-->") {
            at += 5;
        } else if starts(rest, b"<!--->") {
            at += 6;
        } else if starts(rest, COMMENT) {
            let end = rest[COMMENT.len()..].windows(3).position(|w| w == b"-->")?;
            at += COMMENT.len() + end + 3;
        } else if starts(rest, DOCTYPE) || starts(rest, b"<?") {
            // A doctype, or an XML declaration, which HTML reads as a comment
            // that ends at the first `>`.
            at += rest.iter().position(|&b| b == b'>')? + 1;
        } else {
            return Some(at);
        }
    }
}

enum Scan {
    /// Holding the start of the page until it is clear where the script goes.
    Searching(BytesMut),
    Passing,
    Done,
}

/// A page with the frame script added at its start.
struct InjectScript {
    inner: ProxyBody,
    tag: Bytes,
    scan: Scan,
    /// A trailers frame that arrived while the start was held.
    trailers: Option<Frame<Bytes>>,
}

impl InjectScript {
    fn new(inner: ProxyBody, tag: Bytes) -> Self {
        Self {
            inner,
            tag,
            scan: Scan::Searching(BytesMut::new()),
            trailers: None,
        }
    }
}

/// Lets go of the held start, with `tag` in it when `at` says where.
fn release(held: Bytes, at: Option<usize>, tag: &[u8]) -> Option<Result<Frame<Bytes>, BoxError>> {
    let out = match at {
        Some(at) => {
            let mut out = BytesMut::with_capacity(held.len() + tag.len());
            out.extend_from_slice(&held[..at]);
            out.extend_from_slice(tag);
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
                        let at = insertion_point(held);
                        if at.is_none() && held.len() < SEARCH_LIMIT {
                            continue;
                        }
                        let held = held.split().freeze();
                        this.scan = Scan::Passing;
                        if let Some(frame) = release(held, at, &this.tag) {
                            return Poll::Ready(Some(frame));
                        }
                    }
                    Err(trailers) => {
                        let held = held.split().freeze();
                        this.scan = Scan::Done;
                        this.trailers = Some(trailers);
                        if let Some(frame) = release(held, None, &this.tag) {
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
                    if let Some(frame) = release(held, None, &this.tag) {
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

    const TAG: &str = "<script src=\"/__vulna/frame.js\"></script>";

    fn drop_ancestors(header: &str) -> Option<String> {
        without_frame_ancestors(header.as_bytes()).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn drops_only_frame_ancestors() {
        assert_eq!(
            drop_ancestors("default-src 'self'; frame-ancestors 'none'; img-src *").as_deref(),
            Some("default-src 'self'; img-src *")
        );
        assert_eq!(drop_ancestors("Frame-Ancestors 'self'"), None);
        assert_eq!(
            drop_ancestors("frame-ancestors 'none', script-src 'self';").as_deref(),
            Some("script-src 'self'")
        );
        assert_eq!(
            drop_ancestors("frame-src x; frame-ancestorsx y").as_deref(),
            Some("frame-src x; frame-ancestorsx y")
        );
        assert_eq!(
            without_frame_ancestors(b"img-src \xff; frame-ancestors 'none'"),
            Some(b"img-src \xff".to_vec())
        );
    }

    #[test]
    fn lets_only_the_panel_frame_the_page() {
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
        unframe(&mut h, &frame_ancestors(8090));
        assert!(!h.contains_key(X_FRAME_OPTIONS));
        assert!(!h.contains_key(CONTENT_SECURITY_POLICY_REPORT_ONLY));
        let csp: Vec<_> = h.get_all(CONTENT_SECURITY_POLICY).iter().collect();
        assert_eq!(
            csp,
            ["script-src 'self'", "frame-ancestors 'self' http://*:8090"]
        );

        let mut none = HeaderMap::new();
        unframe(&mut none, &frame_ancestors(8090));
        assert_eq!(
            none[CONTENT_SECURITY_POLICY],
            "frame-ancestors 'self' http://*:8090"
        );
    }

    #[test]
    fn borrows_the_page_script_nonce() {
        let mut h = HeaderMap::new();
        h.append(
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "img-src 'nonce-nope'; script-src 'nonce-r4nd/0m+=' 'strict-dynamic'",
            ),
        );
        assert_eq!(script_nonce(&h).as_deref(), Some("r4nd/0m+="));
        assert_eq!(
            &script_tag(Some("abc"))[..],
            b"<script src=\"/__vulna/frame.js\" nonce=\"abc\"></script>"
        );
        assert_eq!(&script_tag(None)[..], TAG.as_bytes());

        let mut h = HeaderMap::new();
        h.insert(
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("script-src 'nonce-a\"b'"),
        );
        assert_eq!(script_nonce(&h), None, "only base64 characters");
        h.insert(
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'self' 'nonce-xyz'"),
        );
        assert_eq!(script_nonce(&h).as_deref(), Some("xyz"));
        h.insert(
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("script-src 'nonce-a'; script-src-elem 'nonce-b'"),
        );
        assert_eq!(
            script_nonce(&h).as_deref(),
            Some("b"),
            "the element directive wins"
        );
        assert_eq!(script_nonce(&HeaderMap::new()), None);
    }

    #[test]
    fn finds_where_the_page_starts() {
        assert_eq!(insertion_point(b"<!doctype html><html><head>"), Some(15));
        assert_eq!(
            insertion_point(b"\xEF\xBB\xBF <!DOCTYPE html>\n<html>"),
            Some(20)
        );
        assert_eq!(
            insertion_point(b"<!-- a <head> --><!doctype html>x"),
            Some(32)
        );
        assert_eq!(insertion_point(b"<html><head>"), Some(0));
        assert_eq!(
            insertion_point(b"<?xml version=\"1.0\"?>\n<!DOCTYPE html><html>"),
            Some(37)
        );
        assert_eq!(
            insertion_point(b"<!--><!doctype html><p>\"<!-- x -->\""),
            Some(20)
        );
        assert_eq!(insertion_point(b"<!---><html>"), Some(6));
        assert_eq!(insertion_point(b"plain text"), Some(0));
        assert_eq!(
            insertion_point(b"<script>var s = '<head>'</script>"),
            Some(0)
        );
        for partial in [
            &b""[..],
            b"<",
            b"<?xml",
            b"\xEF\xBB",
            b"  <!-",
            b"<!DOCT",
            b"<!doctype html",
            b"<!-- unfinished",
        ] {
            assert_eq!(insertion_point(partial), None, "{partial:?}");
        }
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

    fn injecting(frames: Vec<Result<Frame<Bytes>, BoxError>>) -> InjectScript {
        InjectScript::new(
            StreamBody::new(futures_util::stream::iter(frames)).boxed_unsync(),
            script_tag(None),
        )
    }

    async fn inject(chunks: &[&'static [u8]]) -> String {
        let frames = chunks
            .iter()
            .map(|c| Ok(Frame::data(Bytes::from_static(c))))
            .collect();
        let bytes = injecting(frames).collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    #[tokio::test]
    async fn injects_at_the_start_across_chunks() {
        assert_eq!(
            inject(&[b"<!DOC", b"TYPE html><ht", b"ml><head>"]).await,
            format!("<!DOCTYPE html>{TAG}<html><head>")
        );
        assert_eq!(
            inject(&[b"<p>no head</p>"]).await,
            format!("{TAG}<p>no head</p>")
        );
        assert_eq!(
            inject(&[b"<!-- only a comment -->"]).await,
            "<!-- only a comment -->"
        );
        assert_eq!(inject(&[]).await, "");
    }

    #[tokio::test]
    async fn sends_the_first_chunk_right_away() {
        let (mut tx, body) = http_body_util::channel::Channel::<Bytes, BoxError>::new(1);
        let mut body = InjectScript::new(body.boxed_unsync(), script_tag(None));
        tx.send_data(Bytes::from_static(b"<!doctype html><html>"))
            .await
            .unwrap();
        let first = tokio::time::timeout(std::time::Duration::from_secs(1), body.frame())
            .await
            .expect("the start is not held back")
            .unwrap()
            .unwrap()
            .into_data()
            .unwrap();
        assert_eq!(&first[..], format!("<!doctype html>{TAG}<html>").as_bytes());
    }

    #[tokio::test]
    async fn gives_up_after_the_search_limit() {
        let filler: &'static [u8] = Box::leak(
            [b"<!--".as_slice(), &vec![b' '; SEARCH_LIMIT]]
                .concat()
                .into_boxed_slice(),
        );
        let out = inject(&[filler, b"--><html>"]).await;
        assert_eq!(out.len(), SEARCH_LIMIT + 4 + 9);
        assert!(!out.contains("frame.js"));
    }

    #[tokio::test]
    async fn keeps_trailers_and_errors_while_searching() {
        let mut trailers = HeaderMap::new();
        trailers.insert("x-trailer", HeaderValue::from_static("1"));
        let mut body = injecting(vec![
            Ok(Frame::data(Bytes::from_static(b"<!-- not done"))),
            Ok(Frame::trailers(trailers.clone())),
        ]);
        assert!(!body.is_end_stream());
        let data = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(&data[..], b"<!-- not done");
        assert!(!body.is_end_stream(), "the trailers are still to come");
        let last = body
            .frame()
            .await
            .unwrap()
            .unwrap()
            .into_trailers()
            .unwrap();
        assert_eq!(last, trailers);
        assert!(body.is_end_stream());
        assert!(body.frame().await.is_none());

        let mut body = injecting(vec![
            Ok(Frame::data(Bytes::from_static(b"<!doc"))),
            Err("upstream went away".into()),
        ]);
        let err = body.frame().await.unwrap().unwrap_err();
        assert_eq!(err.to_string(), "upstream went away");
        assert!(body.is_end_stream());
        assert!(body.frame().await.is_none());
    }

    #[test]
    fn escapes_the_error_page() {
        assert_eq!(
            escape("<a href=\"x\">&'"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;"
        );
    }

    #[test]
    fn wants_an_origin() {
        assert!(Frontend::new("http://localhost:5173").is_ok());
        assert!(Frontend::new("http://localhost:5173/").is_ok());
        let err = Frontend::new("http://localhost:5173/app/").unwrap_err();
        assert!(err.to_string().contains("without a path"), "{err}");
    }
}
