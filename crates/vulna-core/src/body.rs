//! The body type shared by every layer of the pipeline, and a wrapper that
//! watches a body stream go by.

use std::{
    pin::Pin,
    task::{Context, Poll, ready},
};

use bytes::Bytes;
use http_body::{Body, Frame, SizeHint};
use http_body_util::{BodyExt, Empty, Full, combinators::UnsyncBoxBody};

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Streaming request or response body. Upstream bodies are passed through
/// untouched; modules that replace a response use [`full`].
pub type ProxyBody = UnsyncBoxBody<Bytes, BoxError>;

#[must_use]
pub fn full(bytes: impl Into<Bytes>) -> ProxyBody {
    Full::new(bytes.into())
        .map_err(|never| match never {})
        .boxed_unsync()
}

#[must_use]
pub fn empty() -> ProxyBody {
    Empty::new().map_err(|never| match never {}).boxed_unsync()
}

/// Boxes any body into a [`ProxyBody`].
pub fn boxed<B>(body: B) -> ProxyBody
where
    B: Body<Data = Bytes> + Send + 'static,
    B::Error: Into<BoxError>,
{
    body.map_err(Into::into).boxed_unsync()
}

/// Bytes already read from a body, followed by the rest of it or by the error
/// that stopped it. For layers that have to look at the start of a body before
/// deciding what to do with it.
pub(crate) struct Resume {
    prefix: Option<Bytes>,
    rest: Option<ProxyBody>,
    error: Option<BoxError>,
    /// The error waits one poll after the prefix: hyper drops the connection
    /// on a body error, and the prefix must reach the client first.
    flushed: bool,
}

impl Resume {
    pub(crate) fn then(prefix: Bytes, rest: ProxyBody) -> ProxyBody {
        Self {
            prefix: (!prefix.is_empty()).then_some(prefix),
            rest: Some(rest),
            error: None,
            flushed: false,
        }
        .boxed_unsync()
    }

    pub(crate) fn then_fail(prefix: Bytes, error: BoxError) -> ProxyBody {
        let flushed = prefix.is_empty();
        Self {
            prefix: (!prefix.is_empty()).then_some(prefix),
            rest: None,
            error: Some(error),
            flushed,
        }
        .boxed_unsync()
    }
}

impl Body for Resume {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let this = self.get_mut();
        if let Some(prefix) = this.prefix.take() {
            return Poll::Ready(Some(Ok(Frame::data(prefix))));
        }
        if let Some(rest) = this.rest.as_mut() {
            return Pin::new(rest).poll_frame(cx);
        }
        if this.error.is_some() && !this.flushed {
            this.flushed = true;
            // Yielding lets the connection write out what it has buffered.
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        Poll::Ready(this.error.take().map(Err))
    }

    fn is_end_stream(&self) -> bool {
        self.prefix.is_none()
            && self.error.is_none()
            && self.rest.as_ref().is_none_or(Body::is_end_stream)
    }
}

/// `error reading a body from connection: unexpected end of file`: the error and
/// every distinct cause below it.
#[must_use]
pub fn describe_error(err: &(dyn std::error::Error + 'static)) -> String {
    let mut out = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if !out.contains(&text) {
            out.push_str(": ");
            out.push_str(&text);
        }
        source = cause.source();
    }
    out
}

/// How a watched body stream ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Complete,
    Failed(String),
    /// Dropped before the end, usually because the receiving side went away.
    Dropped,
}

/// Sees every data chunk of a body and, exactly once, how it ended.
pub(crate) trait Tap: Send + Unpin + 'static {
    fn data(&mut self, chunk: &Bytes);
    fn end(self, end: End);
}

/// Passes a body through unchanged while reporting it to a [`Tap`].
pub(crate) struct TapBody<B: Body + Unpin, T: Tap> {
    inner: B,
    tap: Option<T>,
}

impl<B: Body + Unpin, T: Tap> TapBody<B, T> {
    pub(crate) fn new(inner: B, tap: T) -> Self {
        Self {
            inner,
            tap: Some(tap),
        }
    }

    fn finish(&mut self, end: End) {
        if let Some(tap) = self.tap.take() {
            tap.end(end);
        }
    }
}

impl<B, T> Body for TapBody<B, T>
where
    B: Body<Data = Bytes> + Unpin,
    B::Error: Into<BoxError>,
    T: Tap,
{
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let this = self.get_mut();
        match ready!(Pin::new(&mut this.inner).poll_frame(cx)) {
            Some(Ok(frame)) => {
                if let (Some(data), Some(tap)) = (frame.data_ref(), this.tap.as_mut()) {
                    tap.data(data);
                }
                // hyper stops polling once the body says it is done, and after
                // trailers, which always come last.
                if frame.is_trailers() || this.inner.is_end_stream() {
                    this.finish(End::Complete);
                }
                Poll::Ready(Some(Ok(frame)))
            }
            Some(Err(err)) => {
                let err: BoxError = err.into();
                this.finish(End::Failed(describe_error(&*err)));
                Poll::Ready(Some(Err(err)))
            }
            None => {
                this.finish(End::Complete);
                Poll::Ready(None)
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

impl<B: Body + Unpin, T: Tap> Drop for TapBody<B, T> {
    fn drop(&mut self) {
        // An empty body (204, HEAD, 101) is often dropped without being polled.
        let end = if self.inner.is_end_stream() {
            End::Complete
        } else {
            End::Dropped
        };
        self.finish(end);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        convert::Infallible,
        sync::{Arc, Mutex},
    };

    use http_body_util::BodyExt;

    use super::*;

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<(Vec<u8>, Vec<End>)>>);

    impl Tap for Log {
        fn data(&mut self, chunk: &Bytes) {
            self.0.lock().unwrap().0.extend_from_slice(chunk);
        }

        fn end(self, end: End) {
            self.0.lock().unwrap().1.push(end);
        }
    }

    /// Yields `items` one frame at a time.
    struct Script(std::collections::VecDeque<Result<&'static str, &'static str>>);

    impl Body for Script {
        type Data = Bytes;
        type Error = BoxError;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
            Poll::Ready(self.0.pop_front().map(|item| {
                item.map(|s| Frame::data(Bytes::from_static(s.as_bytes())))
                    .map_err(BoxError::from)
            }))
        }
    }

    fn stream(items: Vec<Result<&'static str, &'static str>>) -> Script {
        Script(items.into())
    }

    #[tokio::test]
    async fn reports_data_and_a_clean_end_once() {
        let log = Log::default();
        let body = TapBody::new(stream(vec![Ok("ab"), Ok("cd")]), log.clone());
        let bytes = body.collect().await.unwrap().to_bytes();
        assert_eq!(&bytes[..], b"abcd");
        let (data, ends) = log.0.lock().unwrap().clone();
        assert_eq!(data, b"abcd");
        assert_eq!(ends, [End::Complete]);
    }

    #[tokio::test]
    async fn reports_errors_and_early_drops() {
        let log = Log::default();
        let body = TapBody::new(stream(vec![Ok("ab"), Err("boom")]), log.clone());
        assert!(body.collect().await.is_err());
        assert_eq!(log.0.lock().unwrap().1, [End::Failed("boom".into())]);

        let log = Log::default();
        let mut body = TapBody::new(stream(vec![Ok("ab"), Ok("cd")]), log.clone());
        body.frame().await.unwrap().unwrap();
        drop(body);
        assert_eq!(log.0.lock().unwrap().1, [End::Dropped]);
    }

    #[tokio::test]
    async fn trailers_end_the_body() {
        struct WithTrailers(u8);

        impl Body for WithTrailers {
            type Data = Bytes;
            type Error = BoxError;

            fn poll_frame(
                mut self: Pin<&mut Self>,
                _: &mut Context<'_>,
            ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
                self.0 += 1;
                Poll::Ready(match self.0 {
                    1 => Some(Ok(Frame::data(Bytes::from_static(b"ab")))),
                    2 => {
                        let mut trailers = http::HeaderMap::new();
                        trailers.insert("x-check", http::HeaderValue::from_static("1"));
                        Some(Ok(Frame::trailers(trailers)))
                    }
                    _ => None,
                })
            }
        }

        let log = Log::default();
        let mut body = TapBody::new(WithTrailers(0), log.clone());
        assert!(body.frame().await.unwrap().unwrap().is_data());
        assert!(body.frame().await.unwrap().unwrap().is_trailers());
        // hyper drops the body once the trailers are written.
        drop(body);
        assert_eq!(log.0.lock().unwrap().1, [End::Complete]);
    }

    #[test]
    fn an_empty_body_dropped_unpolled_is_complete() {
        let log = Log::default();
        drop(TapBody::new(
            Empty::<Bytes>::new().map_err(|never: Infallible| match never {}),
            log.clone(),
        ));
        assert_eq!(log.0.lock().unwrap().1, [End::Complete]);
    }
}
