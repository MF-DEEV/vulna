//! Keeps other websites out of the control API.
//!
//! The API has no authentication, so a page open in the user's browser must not be
//! able to drive it. Two checks cover that: the `Host` header has to be an IP
//! literal or `localhost` (stops DNS rebinding), and a present `Origin` has to be
//! the API itself or a loopback origin such as a local dev server (stops
//! cross-site requests and `WebSocket`s, which browsers do not restrict by CORS).

use axum::{
    extract::Request,
    http::{HeaderMap, StatusCode, Uri, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::error::ApiError;

pub(crate) async fn same_origin_only(req: Request, next: Next) -> Response {
    match check(req.headers()) {
        Ok(()) => next.run(req).await,
        Err(reason) => ApiError::new(StatusCode::FORBIDDEN, reason).into_response(),
    }
}

fn check(headers: &HeaderMap) -> Result<(), &'static str> {
    if headers.get_all(header::HOST).iter().nth(1).is_some()
        || headers.get_all(header::ORIGIN).iter().nth(1).is_some()
    {
        return Err("repeated Host or Origin header");
    }
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .ok_or("missing Host header")?;
    let host_name = hostname(host);
    if !is_local_or_ip(host_name) {
        return Err("Host must be localhost or an IP address");
    }

    let Some(origin) = headers.get(header::ORIGIN) else {
        return Ok(());
    };
    let origin = origin
        .to_str()
        .ok()
        .and_then(|o| o.parse::<Uri>().ok())
        .ok_or("invalid Origin header")?;
    let authority = origin.authority().ok_or("invalid Origin header")?;
    if authority.as_str().eq_ignore_ascii_case(host) || is_loopback(authority.host()) {
        Ok(())
    } else {
        Err("cross-origin requests are not allowed")
    }
}

/// `localhost:8090` -> `localhost`, `[::1]:8090` -> `::1`.
fn hostname(authority: &str) -> &str {
    if let Some(rest) = authority.strip_prefix('[') {
        // An unterminated bracket yields "" and is rejected by the caller.
        return match rest.split_once(']') {
            Some((host, "")) => host,
            Some((host, port)) if port.starts_with(':') => host,
            _ => "",
        };
    }
    authority.rsplit_once(':').map_or(authority, |(h, _)| h)
}

fn is_local_or_ip(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok()
}

fn is_loopback(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn headers(host: &str, origin: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_str(host).unwrap());
        if let Some(o) = origin {
            h.insert(header::ORIGIN, HeaderValue::from_str(o).unwrap());
        }
        h
    }

    #[test]
    fn allows_local_hosts_and_same_origin() {
        assert!(check(&headers("localhost:8090", None)).is_ok());
        assert!(check(&headers("127.0.0.1:8090", Some("http://127.0.0.1:8090"))).is_ok());
        assert!(check(&headers("[::1]:8090", None)).is_ok());
        assert!(
            check(&headers(
                "192.168.1.20:8090",
                Some("http://192.168.1.20:8090")
            ))
            .is_ok()
        );
        assert!(check(&headers("localhost:8090", Some("http://localhost:5173"))).is_ok());
    }

    #[test]
    fn rejects_rebinding_and_cross_site_requests() {
        assert!(check(&headers("evil.example:8090", None)).is_err());
        assert!(check(&headers("localhost:8090", Some("https://evil.example"))).is_err());
        assert!(
            check(&headers(
                "192.168.1.20:8090",
                Some("http://192.168.1.99:3000")
            ))
            .is_err()
        );
        assert!(check(&headers("localhost:8090", Some("null"))).is_err());
        assert!(check(&HeaderMap::new()).is_err());
        assert!(check(&headers("[::1:8090", None)).is_err());
        assert!(check(&headers("[127.0.0.1]evil", None)).is_err());
        let mut twice = headers("localhost:8090", None);
        twice.append(header::HOST, HeaderValue::from_static("evil.example"));
        assert!(check(&twice).is_err());
    }
}
