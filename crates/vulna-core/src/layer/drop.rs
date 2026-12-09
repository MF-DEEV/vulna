use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, ready},
    time::Duration,
};

use bytes::Bytes;
use http::{Method, Request, Response, StatusCode, Version, header::CONTENT_LENGTH};
use http_body::{Body, Frame, SizeHint};
use http_body_util::BodyExt;
use tower::{Layer, Service};

use super::{BoxFuture, error::drain_for_capture};
use crate::{
    body::{self, BoxError, ProxyBody},
    capture::Exchange,
    connection::ConnectionFate,
    engine::Decision,
    rule::DropMode,
};

/// Breaks the connection as the engine decided: closes it instead of
/// answering, cuts the body partway, or holds it open without answering.
///
/// The request still reaches the upstream first, so a dropped response looks
/// like one that got lost on its way back. Closing and holding are left to the
/// server through [`ConnectionFate`]; a cut happens in the body, which then
/// fails, and the server drops the connection.
#[derive(Clone, Copy, Debug, Default)]
pub struct DropLayer;

impl<S> Layer<S> for DropLayer {
    type Service = DropConnection<S>;

    fn layer(&self, inner: S) -> Self::Service {
        DropConnection { inner }
    }
}

#[derive(Clone, Debug)]
pub struct DropConnection<S> {
    inner: S,
}

impl<S, B> Service<Request<B>> for DropConnection<S>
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
        let plan = req
            .extensions()
            .get::<Arc<Decision>>()
            .and_then(|d| d.drop_mode());
        let head = req.method() == Method::HEAD;
        // HTTP/1.0 has no chunked encoding: a body of unknown length ends when
        // the connection closes, so a cut would look like a clean end.
        let framed = req.version() != Version::HTTP_10;
        let captured = req.extensions().get::<Arc<Exchange>>().is_some();
        let fut = self.inner.call(req);
        Box::pin(async move {
            let res = fut.await?;
            Ok(match plan {
                None => res,
                Some((DropMode::BeforeHeaders, _)) => fate(res, ConnectionFate::Close, captured),
                Some((DropMode::Hang, _)) => fate(res, ConnectionFate::Hang, captured),
                // With no body there is nothing to cut halfway; the closest
                // failure is losing the whole response.
                Some((DropMode::MidBody, _)) if head || bodyless(res.status()) => {
                    fate(res, ConnectionFate::Close, captured)
                }
                Some((DropMode::MidBody, after)) => match cut(res, after, framed) {
                    Ok(res) => res,
                    Err(res) => fate(res, ConnectionFate::Close, captured),
                },
            })
        })
    }
}

fn bodyless(status: StatusCode) -> bool {
    status.is_informational()
        || status == StatusCode::NO_CONTENT
        || status == StatusCode::NOT_MODIFIED
}

fn fate(res: Response<ProxyBody>, fate: ConnectionFate, captured: bool) -> Response<ProxyBody> {
    let (mut parts, upstream_body) = res.into_parts();
    // The app never sees the body, but a capture should still show it.
    if captured {
        tokio::spawn(drain_for_capture(upstream_body));
    }
    parts.extensions.insert(fate);
    Response::from_parts(parts, body::empty())
}

/// Where a `mid_body` cut is set to happen, left in the response extensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutAt {
    /// After exactly this many bytes (the body's length is known).
    Exactly(u64),
    /// After this many bytes, or before the end if the body is shorter.
    AtMost(u64),
    /// Just before the end.
    BeforeTheEnd,
}

/// How long a cut waits after its last byte before failing the body, so the
/// connection can write out what it still holds. A client that reads more
/// slowly than this may get fewer bytes.
const CUT_GRACE: Duration = Duration::from_secs(1);

/// The response with its body set to stop partway, or back unchanged when the
/// cut could not be seen by the client.
fn cut(
    res: Response<ProxyBody>,
    after: Option<u64>,
    framed: bool,
) -> Result<Response<ProxyBody>, Response<ProxyBody>> {
    let (mut parts, inner) = res.into_parts();
    let length = parts
        .headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .or_else(|| inner.size_hint().exact());
    if !framed && length.is_none_or(|len| len == 0) {
        return Err(Response::from_parts(parts, inner));
    }
    let limit = match (length, after) {
        // An empty body can only be cut if the client can't tell how long it
        // is, so it goes out chunked.
        (Some(0), _) => {
            parts.headers.remove(CONTENT_LENGTH);
            Some(0)
        }
        // At least one byte is held back, or the client would see a whole body.
        (Some(len), Some(n)) => Some(n.min(len - 1)),
        (Some(len), None) => Some(len / 2),
        (None, n) => n,
    };
    parts.extensions.insert(match (limit, length) {
        (Some(n), Some(_)) => CutAt::Exactly(n),
        (Some(n), None) => CutAt::AtMost(n),
        (None, _) => CutAt::BeforeTheEnd,
    });
    let body = Cut {
        inner,
        limit,
        sent: 0,
        stage: Stage::Passing,
        grace: None,
    };
    Ok(Response::from_parts(parts, body.boxed_unsync()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Passing,
    /// The cut point is reached; for [`CUT_GRACE`] the connection writes out
    /// what it still holds, then the body fails.
    Flushing,
    Failed,
}

/// Passes `limit` bytes through (or everything but the end, without a limit)
/// and then fails, so the server drops the connection mid-body.
struct Cut {
    inner: ProxyBody,
    limit: Option<u64>,
    sent: u64,
    stage: Stage,
    grace: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl Cut {
    fn error(&self) -> BoxError {
        format!("Vulna cut the connection after sending {} bytes", self.sent).into()
    }

    fn start_flushing(
        &mut self,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        self.stage = Stage::Flushing;
        self.poll_grace(cx)
    }

    fn poll_grace(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let grace = self
            .grace
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(CUT_GRACE)));
        ready!(grace.as_mut().poll(cx));
        self.stage = Stage::Failed;
        Poll::Ready(Some(Err(self.error())))
    }
}

impl Body for Cut {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let this = self.get_mut();
        match this.stage {
            Stage::Failed => return Poll::Ready(None),
            Stage::Flushing => return this.poll_grace(cx),
            Stage::Passing => {}
        }
        if this.limit.is_some_and(|limit| this.sent >= limit) {
            return this.start_flushing(cx);
        }
        match ready!(Pin::new(&mut this.inner).poll_frame(cx)) {
            Some(Ok(frame)) => {
                // Trailers mark the end, which a cut body never reaches.
                let Ok(mut data) = frame.into_data() else {
                    return this.start_flushing(cx);
                };
                if let Some(limit) = this.limit {
                    let room = usize::try_from(limit - this.sent).unwrap_or(usize::MAX);
                    data.truncate(room);
                }
                this.sent += data.len() as u64;
                Poll::Ready(Some(Ok(Frame::data(data))))
            }
            Some(Err(error)) => {
                this.stage = Stage::Failed;
                Poll::Ready(Some(Err(error)))
            }
            None => this.start_flushing(cx),
        }
    }

    fn is_end_stream(&self) -> bool {
        false
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::default()
    }
}
