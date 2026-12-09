use std::{
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, ready},
};

use bytes::Bytes;
use http::{Method, Request, Response, StatusCode, header::CONTENT_LENGTH};
use http_body::{Body, Frame, SizeHint};
use http_body_util::BodyExt;
use tower::{Layer, Service};

use super::BoxFuture;
use crate::{
    body::{self, BoxError, ProxyBody},
    connection::ConnectionFate,
    engine::Decision,
    rule::DropMode,
};

/// Breaks the connection as the engine decided: closes it instead of
/// answering, cuts the body partway, or holds it open forever.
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
        let fut = self.inner.call(req);
        Box::pin(async move {
            let res = fut.await?;
            Ok(match plan {
                None => res,
                Some((DropMode::BeforeHeaders, _)) => fate(res, ConnectionFate::Close),
                Some((DropMode::Hang, _)) => fate(res, ConnectionFate::Hang),
                // With no body there is nothing to cut halfway; the closest
                // failure is losing the whole response.
                Some((DropMode::MidBody, _)) if head || bodyless(res.status()) => {
                    fate(res, ConnectionFate::Close)
                }
                Some((DropMode::MidBody, after)) => cut(res, after),
            })
        })
    }
}

fn bodyless(status: StatusCode) -> bool {
    status.is_informational()
        || status == StatusCode::NO_CONTENT
        || status == StatusCode::NOT_MODIFIED
}

fn fate(res: Response<ProxyBody>, fate: ConnectionFate) -> Response<ProxyBody> {
    // The upstream's body is not needed any more.
    let mut res = res.map(|_| body::empty());
    res.extensions_mut().insert(fate);
    res
}

fn cut(res: Response<ProxyBody>, after: Option<u64>) -> Response<ProxyBody> {
    let (mut parts, inner) = res.into_parts();
    let length = parts
        .headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .or_else(|| inner.size_hint().exact());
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
    let body = Cut {
        inner,
        limit,
        sent: 0,
        stage: Stage::Passing,
    };
    Response::from_parts(parts, body.boxed_unsync())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Passing,
    /// The cut point is reached; one more poll lets the connection write out
    /// what it has, then the body fails.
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
}

impl Cut {
    fn error(&self) -> BoxError {
        format!("Vulna cut the connection after {} bytes", self.sent).into()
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
            Stage::Flushing => {
                this.stage = Stage::Failed;
                return Poll::Ready(Some(Err(this.error())));
            }
            Stage::Passing => {}
        }
        if this.limit.is_some_and(|limit| this.sent >= limit) {
            this.stage = Stage::Flushing;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        match ready!(Pin::new(&mut this.inner).poll_frame(cx)) {
            Some(Ok(frame)) => {
                // Trailers mark the end, which a cut body never reaches.
                let Ok(mut data) = frame.into_data() else {
                    this.stage = Stage::Flushing;
                    cx.waker().wake_by_ref();
                    return Poll::Pending;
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
            None => {
                this.stage = Stage::Flushing;
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        false
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::default()
    }
}
