//! The frontend port: a real frontend server behind `Frontend::serve`.

use std::{convert::Infallible, net::SocketAddr};

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use http::{Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Empty, Full, combinators::UnsyncBoxBody};
use hyper::body::Incoming;
use hyper_util::{
    client::legacy::Client,
    rt::{TokioExecutor, TokioIo},
};
use tokio::net::{TcpListener, TcpSocket};
use tokio_tungstenite::tungstenite::Message;
use vulna_proxy::{FRAME_SCRIPT_PATH, Frontend};

type TestBody = UnsyncBoxBody<Bytes, Infallible>;

const PAGE: &str = "<!doctype html><html><head><title>app</title></head><body>hi</body></html>";

async fn frontend_handler(req: Request<Incoming>) -> Result<Response<TestBody>, Infallible> {
    let accept_encoding = req
        .headers()
        .get(header::ACCEPT_ENCODING)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let res = match req.uri().path() {
        "/" => Response::builder()
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(header::CONTENT_LENGTH, PAGE.len())
            .header(header::X_FRAME_OPTIONS, "DENY")
            .header(
                header::CONTENT_SECURITY_POLICY,
                "default-src 'self'; frame-ancestors 'none'",
            )
            .header("x-seen-accept-encoding", accept_encoding)
            .body(Full::new(Bytes::from_static(PAGE.as_bytes())).boxed_unsync()),
        "/app.js" => Response::builder()
            .header(header::CONTENT_TYPE, "text/javascript")
            .header("x-seen-accept-encoding", accept_encoding)
            .body(Full::new(Bytes::from_static(b"console.log('<head>')")).boxed_unsync()),
        "/login" => Response::builder()
            .status(StatusCode::FOUND)
            .header(header::LOCATION, "http://localhost:1/elsewhere")
            .body(Empty::new().boxed_unsync()),
        _ => Response::builder()
            .status(StatusCode::FOUND)
            .header(
                header::LOCATION,
                format!(
                    "http://{}/login?next=%2F",
                    req.headers()[header::HOST].to_str().unwrap()
                ),
            )
            .body(Empty::new().boxed_unsync()),
    };
    Ok(res.unwrap())
}

async fn spawn_frontend() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(
                        TokioIo::new(stream),
                        hyper::service::service_fn(frontend_handler),
                    )
                    .await;
            });
        }
    });
    addr
}

async fn spawn_ws_frontend() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                while let Some(Ok(msg)) = ws.next().await {
                    if msg.is_text() {
                        ws.send(msg).await.unwrap();
                    }
                }
            });
        }
    });
    addr
}

async fn serve(url: &str) -> (SocketAddr, tokio::sync::oneshot::Sender<()>) {
    let frontend = Frontend::new(url).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        frontend
            .serve(listener, 8090, async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    (addr, stop)
}

async fn get(addr: SocketAddr, path: &str, dest: &str) -> Response<Bytes> {
    let client = Client::builder(TokioExecutor::new()).build_http::<Empty<Bytes>>();
    let req = Request::get(format!("http://{addr}{path}"))
        .header("sec-fetch-dest", dest)
        .header(header::ACCEPT_ENCODING, "gzip, br")
        .body(Empty::new())
        .unwrap();
    let res = client.request(req).await.unwrap();
    let (parts, body) = res.into_parts();
    Response::from_parts(parts, body.collect().await.unwrap().to_bytes())
}

#[tokio::test]
async fn serves_pages_ready_for_a_frame() {
    let upstream = spawn_frontend().await;
    let (addr, _stop) = serve(&format!("http://{upstream}")).await;

    let page = get(addr, "/", "iframe").await;
    assert_eq!(page.status(), StatusCode::OK);
    assert!(!page.headers().contains_key(header::X_FRAME_OPTIONS));
    let csp: Vec<_> = page
        .headers()
        .get_all(header::CONTENT_SECURITY_POLICY)
        .iter()
        .collect();
    assert_eq!(
        csp,
        ["default-src 'self'", "frame-ancestors 'self' http://*:8090"]
    );
    assert_eq!(page.headers()["x-seen-accept-encoding"], "identity");
    assert!(!page.headers().contains_key(header::CONTENT_LENGTH));
    assert_eq!(
        std::str::from_utf8(page.body()).unwrap(),
        PAGE.replace(
            "<!doctype html>",
            "<!doctype html><script src=\"/__vulna/frame.js\"></script>"
        )
    );

    // HTML the app fetches for itself stays as it is.
    let fragment = get(addr, "/", "empty").await;
    assert_eq!(std::str::from_utf8(fragment.body()).unwrap(), PAGE);
    assert_eq!(fragment.headers()["x-seen-accept-encoding"], "gzip, br");

    // Scripts keep their compression and their body.
    let script = get(addr, "/app.js", "script").await;
    assert_eq!(script.headers()["x-seen-accept-encoding"], "gzip, br");
    assert_eq!(&script.body()[..], b"console.log('<head>')");

    let frame = get(addr, FRAME_SCRIPT_PATH, "script").await;
    assert_eq!(frame.status(), StatusCode::OK);
    assert_eq!(
        frame.headers()[header::CONTENT_TYPE],
        "text/javascript; charset=utf-8"
    );
    assert!(
        std::str::from_utf8(frame.body())
            .unwrap()
            .contains("vulna:frame")
    );
}

#[tokio::test]
async fn keeps_redirects_on_the_frontend_port() {
    let upstream = spawn_frontend().await;
    let (addr, _stop) = serve(&format!("http://{upstream}")).await;

    let res = get(addr, "/account", "document").await;
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(res.headers()[header::LOCATION], "/login?next=%2F");

    let res = get(addr, "/login", "document").await;
    assert_eq!(
        res.headers()[header::LOCATION],
        "http://localhost:1/elsewhere"
    );
}

#[tokio::test]
async fn explains_an_unreachable_frontend() {
    let (_refusing, dead) = refusing_addr();
    let (addr, _stop) = serve(&format!("http://{dead}")).await;

    let page = get(addr, "/", "document").await;
    assert_eq!(page.status(), StatusCode::BAD_GATEWAY);
    assert!(
        page.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    let html = std::str::from_utf8(page.body()).unwrap();
    assert!(html.contains("could not reach your frontend"));
    assert!(html.contains(&dead.to_string()));

    let script = get(addr, "/app.js", "script").await;
    assert_eq!(script.status(), StatusCode::BAD_GATEWAY);
    assert!(
        script.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/plain")
    );
}

#[tokio::test]
async fn tunnels_hot_reload_websockets() {
    let upstream = spawn_ws_frontend().await;
    let (addr, _stop) = serve(&format!("http://{upstream}")).await;

    let (mut socket, res) = tokio_tungstenite::connect_async(format!("ws://{addr}/"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::SWITCHING_PROTOCOLS);
    socket.send(Message::text("update")).await.unwrap();
    let reply = socket.next().await.unwrap().unwrap();
    assert_eq!(reply.into_text().unwrap().as_str(), "update");
}

/// An address that refuses connections while the socket lives: bound but never
/// listening, so no other test can take the port in the meantime.
fn refusing_addr() -> (TcpSocket, SocketAddr) {
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = socket.local_addr().unwrap();
    (socket, addr)
}
