//! The web panel, built by `bun run build` in `panel/` and embedded at compile
//! time. Debug builds read the files from disk instead, so a rebuilt panel shows
//! up without recompiling.

use std::sync::Arc;

use axum::{
    Router,
    extract::State,
    http::{HeaderValue, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../panel/dist"]
#[allow_missing = true]
struct Assets;

const INDEX: &str = "index.html";

/// The panel's own policy: everything from this origin, styles inline (uPlot sets
/// element styles), no framing of the panel itself.
const CSP: &str = "default-src 'self'; connect-src 'self'; img-src 'self' data:; \
                   style-src 'self' 'unsafe-inline'; font-src 'self'; object-src 'none'; \
                   base-uri 'none'; frame-ancestors 'none'";

/// The panel's policy, plus frames from the frontend port when there is one.
/// The panel frames it on whatever host the panel was opened on, so cookies
/// the app sets stay first-party; hence any host, on that port only.
fn policy(frame_port: Option<u16>) -> HeaderValue {
    let policy = match frame_port {
        Some(port) => format!("{CSP}; frame-src http://*:{port}"),
        None => CSP.to_owned(),
    };
    HeaderValue::try_from(policy).expect("the policy is ASCII")
}

/// Serves the panel for every path the API does not handle. Unknown paths get
/// `index.html`, so client-side routes survive a reload. `frame_port` is the
/// port the frontend is served on, which the panel may frame.
pub(crate) fn router(frame_port: Option<u16>) -> Router {
    Router::new()
        .fallback(serve)
        .with_state(Arc::new(policy(frame_port)))
}

/// Whether this binary was built with the panel inside.
pub(crate) fn available() -> bool {
    Assets::get(INDEX).is_some()
}

async fn serve(State(csp): State<Arc<HeaderValue>>, method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET, HEAD")],
        )
            .into_response();
    }
    let path = uri.path().trim_start_matches('/');
    let (name, file) = match Assets::get(path).filter(|_| !path.is_empty()) {
        Some(file) => (path, file),
        // A missing asset or API path is a real 404, not the app shell: a stale
        // tab asking for an old chunk should not get HTML back.
        None if path.starts_with("assets/") || path == "api" || path.starts_with("api/") => {
            return StatusCode::NOT_FOUND.into_response();
        }
        None => match Assets::get(INDEX) {
            Some(file) => (INDEX, file),
            None => return not_built(),
        },
    };

    let mut res = file.data.into_owned().into_response();
    let headers = res.headers_mut();
    let mime = match file.metadata.mimetype() {
        "text/html" => "text/html; charset=utf-8",
        other => other,
    };
    if let Ok(mime) = HeaderValue::from_str(mime) {
        headers.insert(header::CONTENT_TYPE, mime);
    }
    // Vite fingerprints everything under assets/, so those never change.
    let cache = if name.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::CONTENT_SECURITY_POLICY, (*csp).clone());
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    res
}

fn not_built() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        "This vulna binary was built without the panel. Run `bun install && bun run build` \
         in panel/ and build vulna again. The control API is available under /api.\n",
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use tower::ServiceExt;

    use super::*;

    #[test]
    fn frames_only_the_frontend_port() {
        let with = policy(Some(8070));
        let with = with.to_str().unwrap();
        assert!(with.ends_with("; frame-src http://*:8070"), "{with}");
        assert!(with.contains("frame-ancestors 'none'"));
        assert_eq!(policy(None).to_str().unwrap(), CSP);
    }

    async fn status(method: &str, path: &str) -> StatusCode {
        router(None)
            .oneshot(
                axum::http::Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
    }

    #[tokio::test]
    async fn missing_assets_and_api_paths_are_404() {
        assert_eq!(
            status("GET", "/assets/gone-1234.js").await,
            StatusCode::NOT_FOUND
        );
        assert_eq!(status("GET", "/api/").await, StatusCode::NOT_FOUND);
        assert_eq!(status("GET", "/api/nope").await, StatusCode::NOT_FOUND);
        assert_eq!(status("POST", "/").await, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn serves_index_for_unknown_paths_or_explains_why_not() {
        let res = router(None)
            .oneshot(
                axum::http::Request::get("/monitor")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        if available() {
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(
                res.headers()[header::CONTENT_TYPE],
                "text/html; charset=utf-8"
            );
            assert_eq!(res.headers()[header::CACHE_CONTROL], "no-cache");
            assert!(res.headers().contains_key(header::CONTENT_SECURITY_POLICY));
            assert!(
                !res.headers()[header::CONTENT_SECURITY_POLICY]
                    .to_str()
                    .unwrap()
                    .contains("frame-src")
            );
        } else {
            assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        }
    }
}
