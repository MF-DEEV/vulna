//! The innermost service: forwards a request to its upstream and streams the
//! response back, tunnelling protocol upgrades (WebSocket).

use std::{
    convert::Infallible,
    fmt,
    future::Future,
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Instant,
};

use http::{
    HeaderMap, HeaderName, HeaderValue, Request, Response, StatusCode, Version,
    header::{self, CONNECTION, HOST, UPGRADE},
};
use http_body_util::BodyExt;
use hyper_rustls::HttpsConnector;
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::{TokioExecutor, TokioIo},
};
use tower::Service;
use tracing::debug;
use vulna_core::{
    BoxError, ConnectionState, OfflineReset, ProxyBody, UpstreamOutcome,
    body::{self, describe_error},
    headers::upgrade_protocol,
};

use crate::server::{OfflineRule, OnReset};
use crate::upstream::Upstreams;

/// Address of the client connection, inserted into request extensions by the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientAddr(pub SocketAddr);

type HttpClient = Client<HttpsConnector<HttpConnector>, ProxyBody>;

#[derive(Clone)]
pub struct Forward {
    client: HttpClient,
    upstreams: Arc<Upstreams>,
}

impl fmt::Debug for Forward {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Forward")
            .field("upstreams", &self.upstreams)
            .finish_non_exhaustive()
    }
}

impl Forward {
    pub fn new(upstreams: Arc<Upstreams>) -> std::io::Result<Self> {
        // Upstream connections are HTTP/1.1 only: upgrades (WebSocket) need it, and
        // HTTP/2 to a local dev API buys nothing.
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_provider_and_platform_verifier(rustls::crypto::aws_lc_rs::default_provider())?
            .https_or_http()
            .enable_http1()
            .build();
        let client = Client::builder(TokioExecutor::new()).build(connector);
        Ok(Self { client, upstreams })
    }

    async fn forward(self, mut req: Request<ProxyBody>) -> Response<ProxyBody> {
        let Some(upstream) = self.upstreams.route(req.uri().path()) else {
            let message = format!("vulna: no upstream matches {}", req.uri().path());
            return bad_gateway(message.clone(), None, message);
        };
        let name = Arc::clone(upstream.name());
        let target = upstream.target(req.uri());

        let upgrade = upgrade_protocol(req.headers());
        let client_upgrade = upgrade.is_some().then(|| hyper::upgrade::on(&mut req));
        let going_offline = req.extensions().get::<GoingOffline>().cloned();

        let original_host = req.headers().get(HOST).cloned().or_else(|| {
            req.uri()
                .authority()
                .and_then(|a| HeaderValue::from_str(a.as_str()).ok())
        });
        let client_addr = req.extensions().get::<ClientAddr>().copied();

        let from_h2 = req.version() == Version::HTTP_2;
        *req.uri_mut() = target;
        *req.version_mut() = Version::HTTP_11;
        let headers = req.headers_mut();
        strip_hop_by_hop(headers);
        if from_h2 {
            join_cookies(headers);
        }
        if let Some(protocol) = upgrade {
            headers.insert(CONNECTION, HeaderValue::from_static("upgrade"));
            headers.insert(UPGRADE, protocol);
        }
        if let Ok(host) = HeaderValue::from_str(upstream.authority().as_str()) {
            headers.insert(HOST, host);
        }
        set_forwarded(headers, client_addr, original_host);

        let started = Instant::now();
        let mut res = match self.client.request(req).await {
            Ok(res) => res,
            Err(err) => {
                let reason = describe_error(&err);
                debug!(upstream = %name, error = %reason, "upstream request failed");
                return bad_gateway(
                    format!("vulna: upstream `{name}` failed: {reason}"),
                    Some(name),
                    reason,
                );
            }
        };
        let elapsed = started.elapsed();
        let status = res.status();

        let client_upgrade = client_upgrade.filter(|_| status == StatusCode::SWITCHING_PROTOCOLS);
        let upgraded = client_upgrade.is_some();
        if let Some(client_upgrade) = client_upgrade {
            let upstream_upgrade = hyper::upgrade::on(&mut res);
            tokio::spawn(tunnel(
                client_upgrade,
                upstream_upgrade,
                Arc::clone(&name),
                going_offline,
            ));
        }

        let response_upgrade = upgraded
            .then(|| res.headers().get(UPGRADE).cloned())
            .flatten();
        strip_hop_by_hop(res.headers_mut());
        if let Some(protocol) = response_upgrade {
            res.headers_mut()
                .insert(CONNECTION, HeaderValue::from_static("upgrade"));
            res.headers_mut().insert(UPGRADE, protocol);
        }

        let mut res = res.map(|b| b.map_err(BoxError::from).boxed_unsync());
        res.extensions_mut().insert(UpstreamOutcome {
            upstream: Some(name),
            status: Some(status.as_u16()),
            elapsed,
            error: None,
        });
        res
    }
}

impl Service<Request<ProxyBody>> for Forward {
    type Response = Response<ProxyBody>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response<ProxyBody>, Infallible>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, req: Request<ProxyBody>) -> Self::Future {
        let this = self.clone();
        Box::pin(async move { Ok(this.forward(req).await) })
    }
}

/// What a connection, and a tunnel on it, need to go down with the network:
/// put in the request extensions by the server.
#[derive(Clone)]
pub(crate) struct GoingOffline {
    pub(crate) offline: OfflineRule,
    pub(crate) reset: OfflineReset,
    pub(crate) on_reset: OnReset,
}

impl fmt::Debug for GoingOffline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GoingOffline")
            .field("offline", &*self.offline.borrow())
            .field("reset", &self.reset)
            .finish_non_exhaustive()
    }
}

impl GoingOffline {
    /// Resolves once the network goes offline, after marking the connection
    /// as reset (so requests still on it see why they stopped) and reporting
    /// it. Never resolves if Vulna stops watching first.
    pub(crate) async fn wait(mut self) {
        let rule = match self.offline.wait_for(Option::is_some).await {
            Ok(rule) => rule.clone(),
            Err(_) => None,
        };
        let Some(rule) = rule else {
            return std::future::pending().await;
        };
        self.reset.set(rule.clone());
        (self.on_reset)(ConnectionState::Open, &rule);
    }
}

async fn tunnel(
    client: hyper::upgrade::OnUpgrade,
    upstream: hyper::upgrade::OnUpgrade,
    name: Arc<str>,
    going_offline: Option<GoingOffline>,
) {
    let (client, upstream) = match tokio::try_join!(client, upstream) {
        Ok(pair) => pair,
        Err(err) => {
            debug!(upstream = %name, error = %err, "upgrade failed");
            return;
        }
    };
    let mut client = TokioIo::new(client);
    let mut upstream = TokioIo::new(upstream);
    let offline = async {
        match going_offline {
            Some(going_offline) => going_offline.wait().await,
            None => std::future::pending().await,
        }
    };
    // Dropping the client side resets it once the flag is up.
    tokio::select! {
        result = tokio::io::copy_bidirectional(&mut client, &mut upstream) => {
            if let Err(err) = result {
                debug!(upstream = %name, error = %err, "upgraded connection closed with error");
            }
        }
        () = offline => debug!(upstream = %name, "upgraded connection reset, the network is offline"),
    }
}

const HOP_BY_HOP: [HeaderName; 8] = [
    CONNECTION,
    HeaderName::from_static("keep-alive"),
    HeaderName::from_static("proxy-connection"),
    header::PROXY_AUTHENTICATE,
    header::PROXY_AUTHORIZATION,
    header::TE,
    header::TRAILER,
    header::TRANSFER_ENCODING,
];

/// Removes hop-by-hop headers (RFC 9110 §7.6.1), including any listed in
/// `Connection`, plus `Upgrade`, which callers re-add when tunnelling.
fn strip_hop_by_hop(headers: &mut HeaderMap) {
    let listed: Vec<HeaderName> = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|token| HeaderName::from_bytes(token.trim().as_bytes()).ok())
        .collect();
    for name in listed {
        headers.remove(name);
    }
    for name in &HOP_BY_HOP {
        headers.remove(name);
    }
    headers.remove(UPGRADE);
}

/// HTTP/2 allows one `cookie` field per pair; HTTP/1.1 needs a single header
/// (RFC 9113 §8.2.3).
fn join_cookies(headers: &mut HeaderMap) {
    if headers.get_all(header::COOKIE).iter().nth(1).is_none() {
        return;
    }
    let joined = headers
        .get_all(header::COOKIE)
        .iter()
        .map(HeaderValue::as_bytes)
        .collect::<Vec<_>>()
        .join(&b"; "[..]);
    if let Ok(value) = HeaderValue::from_bytes(&joined) {
        headers.insert(header::COOKIE, value);
    }
}

fn set_forwarded(headers: &mut HeaderMap, client: Option<ClientAddr>, host: Option<HeaderValue>) {
    static X_FORWARDED_FOR: HeaderName = HeaderName::from_static("x-forwarded-for");
    static X_FORWARDED_HOST: HeaderName = HeaderName::from_static("x-forwarded-host");
    static X_FORWARDED_PROTO: HeaderName = HeaderName::from_static("x-forwarded-proto");

    if let Some(ClientAddr(addr)) = client {
        let mut chain: Vec<String> = headers
            .get_all(&X_FORWARDED_FOR)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .map(str::to_owned)
            .collect();
        chain.push(addr.ip().to_string());
        if let Ok(value) = HeaderValue::from_str(&chain.join(", ")) {
            headers.insert(&X_FORWARDED_FOR, value);
        }
    }
    if let Some(host) = host {
        headers.insert(&X_FORWARDED_HOST, host);
    }
    headers.insert(&X_FORWARDED_PROTO, HeaderValue::from_static("http"));
}

fn bad_gateway(message: String, upstream: Option<Arc<str>>, error: String) -> Response<ProxyBody> {
    let mut res = Response::new(body::full(message));
    *res.status_mut() = StatusCode::BAD_GATEWAY;
    res.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    res.extensions_mut().insert(UpstreamOutcome {
        upstream,
        status: None,
        elapsed: std::time::Duration::ZERO,
        error: Some(error),
    });
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_hop_by_hop_and_connection_listed_headers() {
        let mut h = HeaderMap::new();
        h.insert(CONNECTION, HeaderValue::from_static("keep-alive, x-secret"));
        h.insert("keep-alive", HeaderValue::from_static("timeout=5"));
        h.insert("x-secret", HeaderValue::from_static("1"));
        h.insert(
            header::TRANSFER_ENCODING,
            HeaderValue::from_static("chunked"),
        );
        h.insert(UPGRADE, HeaderValue::from_static("websocket"));
        h.insert("x-kept", HeaderValue::from_static("1"));
        strip_hop_by_hop(&mut h);
        assert_eq!(h.len(), 1);
        assert!(h.contains_key("x-kept"));
    }

    #[test]
    fn joins_h2_cookie_fields() {
        let mut h = HeaderMap::new();
        h.append(header::COOKIE, HeaderValue::from_static("a=1"));
        h.append(header::COOKIE, HeaderValue::from_static("b=2"));
        join_cookies(&mut h);
        assert_eq!(h.get_all(header::COOKIE).iter().count(), 1);
        assert_eq!(h[header::COOKIE], "a=1; b=2");
    }

    #[test]
    fn appends_to_x_forwarded_for() {
        let mut h = HeaderMap::new();
        h.append("x-forwarded-for", HeaderValue::from_static("10.0.0.1"));
        h.append("x-forwarded-for", HeaderValue::from_static("10.0.0.2"));
        set_forwarded(
            &mut h,
            Some(ClientAddr("127.0.0.1:5000".parse().unwrap())),
            Some(HeaderValue::from_static("localhost:8080")),
        );
        assert_eq!(h["x-forwarded-for"], "10.0.0.1, 10.0.0.2, 127.0.0.1");
        assert_eq!(h["x-forwarded-host"], "localhost:8080");
        assert_eq!(h["x-forwarded-proto"], "http");
    }
}
