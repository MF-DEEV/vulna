//! Pacing bytes to a network's rate, for the Bandwidth module.
//!
//! A [`Link`] belongs to one rule and is shared by every request the rule slows
//! down, so parallel requests split the rate the way they would on one phone
//! connection. Each direction keeps a virtual clock: a slice of bytes reserves
//! the next free stretch of time and is let through when that stretch ends.

use std::{
    fmt,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Poll, ready},
    time::Duration,
};

use bytes::Bytes;
use http_body::{Body, Frame, SizeHint};
use http_body_util::BodyExt;
use tokio::time::{Instant, Sleep};

use crate::{
    body::{BoxError, ProxyBody},
    rule::Network,
};

/// A gap shorter than this between two slices doesn't count as the link
/// going idle.
const CATCH_UP: Duration = Duration::from_millis(50);

/// One direction of a link.
struct Pacer {
    bytes_per_sec: u64,
    /// When the bytes reserved so far will have gone through.
    busy_until: Mutex<Option<Instant>>,
}

impl Pacer {
    fn new(kbps: u64) -> Self {
        Self {
            bytes_per_sec: (kbps * 1000 / 8).max(1),
            busy_until: Mutex::new(None),
        }
    }

    /// Bytes let through at a time: a fiftieth of a second's worth, so the
    /// stream stays smooth without waking up for every few bytes.
    fn slice(&self) -> usize {
        usize::try_from(self.bytes_per_sec / 50)
            .unwrap_or(usize::MAX)
            .clamp(256, 64 * 1024)
    }

    fn duration(&self, bytes: usize) -> Duration {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        Duration::from_nanos(bytes.saturating_mul(1_000_000_000) / self.bytes_per_sec)
    }

    /// Reserves the link for `bytes` and returns when they will have gone
    /// through.
    fn reserve(&self, bytes: usize) -> Instant {
        let now = Instant::now();
        let mut busy = self
            .busy_until
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // Timers fire a little late and the next slice is asked for a moment
        // after the last one went out. Counting from `now` would add that up
        // over a long body, so a link that was busy until just now carries on
        // from where it was; only a real pause starts the clock over.
        let start = busy.map_or(now, |until| {
            if now.saturating_duration_since(until) <= CATCH_UP {
                until
            } else {
                now
            }
        });
        let done = start + self.duration(bytes);
        *busy = Some(done);
        done
    }
}

/// A rule's slow network: a download and an upload direction and a round trip.
pub struct Link {
    network: Network,
    down: Pacer,
    up: Pacer,
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link")
            .field("network", &self.network)
            .finish_non_exhaustive()
    }
}

/// Links are alike when their networks are; their clocks are runtime state.
impl PartialEq for Link {
    fn eq(&self, other: &Self) -> bool {
        self.network == other.network
    }
}

impl Link {
    #[must_use]
    pub fn new(network: Network) -> Self {
        Self {
            down: Pacer::new(network.down_kbps),
            up: Pacer::new(network.up_kbps),
            network,
        }
    }

    #[must_use]
    pub fn network(&self) -> Network {
        self.network
    }
}

/// Which way the bytes go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    /// From the upstream to the app.
    Down,
    /// From the app to the upstream.
    Up,
}

/// Passes a body through at the link's rate.
pub(crate) struct Paced {
    inner: ProxyBody,
    link: Arc<Link>,
    direction: Direction,
    /// Bytes read from `inner` and not yet let through.
    pending: Bytes,
    /// A slice waiting for its stretch of time to end.
    waiting: Option<(Pin<Box<Sleep>>, Bytes)>,
}

impl Paced {
    pub(crate) fn wrap(inner: ProxyBody, link: Arc<Link>, direction: Direction) -> ProxyBody {
        Self {
            inner,
            link,
            direction,
            pending: Bytes::new(),
            waiting: None,
        }
        .boxed_unsync()
    }

    fn pacer(&self) -> &Pacer {
        match self.direction {
            Direction::Down => &self.link.down,
            Direction::Up => &self.link.up,
        }
    }
}

impl Body for Paced {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let this = self.get_mut();
        loop {
            if let Some((sleep, _)) = this.waiting.as_mut() {
                ready!(sleep.as_mut().poll(cx));
                let (_, slice) = this.waiting.take().expect("checked above");
                return Poll::Ready(Some(Ok(Frame::data(slice))));
            }
            if !this.pending.is_empty() {
                let take = this.pacer().slice().min(this.pending.len());
                let slice = this.pending.split_to(take);
                let due = this.pacer().reserve(slice.len());
                if due <= Instant::now() {
                    return Poll::Ready(Some(Ok(Frame::data(slice))));
                }
                this.waiting = Some((Box::pin(tokio::time::sleep_until(due)), slice));
                continue;
            }
            match ready!(Pin::new(&mut this.inner).poll_frame(cx)) {
                Some(Ok(frame)) => match frame.into_data() {
                    Ok(data) => this.pending = data,
                    Err(frame) => return Poll::Ready(Some(Ok(frame))),
                },
                other => return Poll::Ready(other),
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.waiting.is_none() && self.pending.is_empty() && self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        let inner = self.inner.size_hint();
        let held = self.pending.len() + self.waiting.as_ref().map_or(0, |(_, s)| s.len());
        let held = u64::try_from(held).unwrap_or(u64::MAX);
        // Upper first: raising the lower bound past the old upper one panics.
        let mut hint = SizeHint::new();
        if let Some(upper) = inner.upper() {
            hint.set_upper(upper.saturating_add(held));
        }
        hint.set_lower(inner.lower().saturating_add(held));
        hint
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body;

    fn link(down_kbps: u64) -> Arc<Link> {
        Arc::new(Link::new(Network {
            down_kbps,
            up_kbps: down_kbps,
            latency: Duration::ZERO,
        }))
    }

    async fn read_all(mut body: ProxyBody) -> (usize, Duration) {
        let started = Instant::now();
        let mut total = 0;
        while let Some(frame) = body.frame().await {
            total += frame.unwrap().into_data().map_or(0, |d| d.len());
        }
        (total, started.elapsed())
    }

    #[tokio::test(start_paused = true)]
    async fn paces_a_body_to_the_rate() {
        // 800 kbps is 100 000 bytes a second.
        let body = Paced::wrap(body::full(vec![0u8; 250_000]), link(800), Direction::Down);
        let (total, took) = read_all(body).await;
        assert_eq!(total, 250_000);
        assert_eq!(took, Duration::from_millis(2500));
    }

    #[tokio::test(start_paused = true)]
    async fn parallel_bodies_share_the_link() {
        let link = link(800);
        let a = Paced::wrap(
            body::full(vec![0u8; 100_000]),
            Arc::clone(&link),
            Direction::Down,
        );
        let b = Paced::wrap(
            body::full(vec![0u8; 100_000]),
            Arc::clone(&link),
            Direction::Down,
        );
        let (ra, rb) = tokio::join!(read_all(a), read_all(b));
        assert_eq!(ra.0 + rb.0, 200_000);
        // Together they need two seconds; each finishes close to the end.
        assert!(ra.1.max(rb.1) == Duration::from_secs(2), "{ra:?} {rb:?}");
        assert!(
            ra.1.min(rb.1) > Duration::from_millis(1900),
            "{ra:?} {rb:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn directions_are_independent() {
        let link = link(800);
        let down = Paced::wrap(
            body::full(vec![0u8; 100_000]),
            Arc::clone(&link),
            Direction::Down,
        );
        let up = Paced::wrap(
            body::full(vec![0u8; 100_000]),
            Arc::clone(&link),
            Direction::Up,
        );
        let (d, u) = tokio::join!(read_all(down), read_all(up));
        assert_eq!(d.1, Duration::from_secs(1));
        assert_eq!(u.1, Duration::from_secs(1));
    }

    struct Frames(std::collections::VecDeque<Bytes>);

    impl Body for Frames {
        type Data = Bytes;
        type Error = BoxError;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
            Poll::Ready(self.0.pop_front().map(|b| Ok(Frame::data(b))))
        }
    }

    fn chunks(sizes: &[usize]) -> (ProxyBody, Vec<u8>) {
        let mut all = Vec::new();
        let frames = sizes
            .iter()
            .enumerate()
            .map(|(i, &n)| {
                #[allow(clippy::cast_possible_truncation, reason = "a marker byte")]
                let chunk = vec![i as u8; n];
                all.extend_from_slice(&chunk);
                Bytes::from(chunk)
            })
            .collect();
        (Frames(frames).boxed_unsync(), all)
    }

    proptest::proptest! {
        #[test]
        fn any_body_arrives_whole_at_the_rate(
            sizes in proptest::collection::vec(0usize..40_000, 0..12),
            kbps in 8u64..100_000,
        ) {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .start_paused(true)
                .build()
                .unwrap();
            let (body, expected) = chunks(&sizes);
            let link = link(kbps);
            let pacer = Pacer::new(kbps);
            let (got, took) = rt.block_on(async move {
                let mut body = Paced::wrap(body, link, Direction::Down);
                let started = Instant::now();
                let mut got = Vec::new();
                while let Some(frame) = body.frame().await {
                    got.extend_from_slice(&frame.unwrap().into_data().unwrap());
                }
                (got, started.elapsed())
            });
            proptest::prop_assert_eq!(&got, &expected);
            let ideal = pacer.duration(expected.len());
            // Each slice rounds its own time down to the nanosecond, and the
            // timer fires on the next millisecond. Neither adds up.
            let slices = expected.len().div_ceil(pacer.slice()) + sizes.len();
            let slack = Duration::from_nanos(u64::try_from(slices).unwrap());
            proptest::prop_assert!(
                took + slack >= ideal && took <= ideal + Duration::from_millis(1),
                "{:?} vs {:?}",
                took,
                ideal
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn size_hint_counts_bytes_held_back() {
        let mut body = Paced::wrap(body::full(vec![0u8; 10_000]), link(8), Direction::Down);
        assert_eq!(body.size_hint().exact(), Some(10_000));
        let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(body.size_hint().exact(), Some(10_000 - first.len() as u64));
    }

    #[test]
    fn slices_stay_within_bounds() {
        assert_eq!(Pacer::new(8).slice(), 256);
        assert_eq!(Pacer::new(800).slice(), 2000);
        assert_eq!(Pacer::new(10_000_000).slice(), 64 * 1024);
    }
}
