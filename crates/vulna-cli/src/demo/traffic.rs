//! The demo's own visitors: a request through the proxy every second or so,
//! so the Monitor and the log have something to show before the page is open.

use std::{
    fmt::Write as _,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpStream,
    sync::Semaphore,
};
use tokio_util::sync::CancellationToken;

use super::catalog::ITEMS;

/// Requests in flight at once. A rule that holds requests (a hang, a long
/// delay) fills these up, and the visitors wait instead of piling on.
const IN_FLIGHT: usize = 6;
/// How long a visitor waits for an answer before it gives up.
const PATIENCE: Duration = Duration::from_secs(12);
/// The most of an answer a visitor reads.
const READ_LIMIT: u64 = 1 << 20;

/// One request a visitor makes.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Visit {
    pub(super) method: &'static str,
    pub(super) path: String,
    pub(super) body: Option<String>,
}

/// A small xorshift generator: the visitors only need variety.
#[derive(Debug)]
pub(super) struct Dice(u64);

impl Dice {
    pub(super) fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    pub(super) fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// A number in `0..n`.
    pub(super) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// The next request: mostly the list and the numbers, sometimes an item, its
/// image or an order.
pub(super) fn next_visit(dice: &mut Dice) -> Visit {
    let item = ITEMS[usize::try_from(dice.below(ITEMS.len() as u64)).unwrap_or(0)].id;
    let get = |path: String| Visit {
        method: "GET",
        path,
        body: None,
    };
    match dice.below(11) {
        0..=2 => get("/api/items".to_owned()),
        3..=5 => get("/api/stats".to_owned()),
        6 | 7 => get(format!("/api/items/{item}")),
        8 | 9 => get(format!("/api/images/{item}.svg")),
        _ => Visit {
            method: "POST",
            path: "/api/orders".to_owned(),
            body: Some(format!(r#"{{"item_id":{item},"quantity":1}}"#)),
        },
    }
}

/// Where to reach a proxy that may listen on every address.
pub(super) fn reachable(proxy: SocketAddr) -> SocketAddr {
    let ip = match proxy.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    SocketAddr::new(ip, proxy.port())
}

/// Sends visits until `shutdown` is cancelled.
pub(super) async fn run(proxy: SocketAddr, shutdown: CancellationToken) {
    let proxy = reachable(proxy);
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0x9e37_79b9, |d| d.as_secs() ^ u64::from(d.subsec_nanos()));
    let mut dice = Dice::new(seed);
    let slots = Arc::new(Semaphore::new(IN_FLIGHT));
    loop {
        let pause = Duration::from_millis(700 + dice.below(700));
        tokio::select! {
            () = shutdown.cancelled() => return,
            () = tokio::time::sleep(pause) => {}
        }
        let Ok(slot) = Arc::clone(&slots).try_acquire_owned() else {
            continue;
        };
        let visit = next_visit(&mut dice);
        let shutdown = shutdown.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = shutdown.cancelled() => {}
                _ = tokio::time::timeout(PATIENCE, send(proxy, &visit)) => {}
            }
            drop(slot);
        });
    }
}

/// One request on a connection of its own, read to the end and dropped.
async fn send(proxy: SocketAddr, visit: &Visit) -> std::io::Result<()> {
    let mut stream = TcpStream::connect(proxy).await?;
    let mut head = format!(
        "{} {} HTTP/1.1\r\nhost: {proxy}\r\nuser-agent: vulna-demo\r\naccept: application/json\r\nconnection: close\r\n",
        visit.method, visit.path
    );
    match &visit.body {
        Some(body) => {
            let _ = write!(
                head,
                "content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
        }
        None => head.push_str("\r\n"),
    }
    stream.write_all(head.as_bytes()).await?;
    let mut sink = Vec::new();
    stream.take(READ_LIMIT).read_to_end(&mut sink).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visits_cover_every_endpoint() {
        let mut dice = Dice::new(7);
        let visits: Vec<_> = (0..500).map(|_| next_visit(&mut dice)).collect();
        for path in ["/api/items", "/api/stats", "/api/orders"] {
            assert!(visits.iter().any(|v| v.path == path), "{path}");
        }
        assert!(visits.iter().any(|v| v.path.starts_with("/api/items/")));
        assert!(visits.iter().any(|v| v.path.starts_with("/api/images/")));
        assert!(
            visits
                .iter()
                .filter(|v| v.method == "POST")
                .all(|v| v.body.as_deref().is_some_and(|b| b.contains("item_id")))
        );
    }

    #[test]
    fn an_unspecified_proxy_is_reached_on_loopback() {
        assert_eq!(
            reachable("0.0.0.0:9000".parse().unwrap()),
            "127.0.0.1:9000".parse().unwrap()
        );
        assert_eq!(
            reachable("[::]:9000".parse().unwrap()),
            "[::1]:9000".parse().unwrap()
        );
        assert_eq!(
            reachable("192.168.1.4:9000".parse().unwrap()),
            "192.168.1.4:9000".parse().unwrap()
        );
    }
}
