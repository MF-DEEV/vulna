use std::{
    sync::Arc,
    task::{Context, Poll},
};

use bytes::{Bytes, BytesMut};
use std::time::Duration;

use http::{
    HeaderMap, HeaderValue, Method, Request, Response, StatusCode,
    header::{
        AGE, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, ETAG, EXPIRES,
        LAST_MODIFIED, TRAILER,
    },
};
use http_body::Body as _;
use http_body_util::BodyExt;
use rand::{SeedableRng, rngs::StdRng};
use tower::{Layer, Service};

use super::BoxFuture;
use crate::{
    body::{self, ProxyBody, Resume},
    codec::{self, DecodeEnd},
    engine::Decision,
    mutate::{MAX_MUTATE_BYTES, Mutation, MutationReport, mutate_json},
    rule::DropMode,
};

/// Bodies parsed at the same time. A parsed document takes many times its
/// size in memory, so a burst of large JSON responses waits its turn instead
/// of all being held at once.
const PARALLEL_TRANSFORMS: usize = 2;
static TRANSFORMS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(PARALLEL_TRANSFORMS);

/// How long the layer waits for a JSON body to end before giving up on it and
/// passing it through, so an open JSON stream is not held back.
pub const MUTATE_WAIT: Duration = Duration::from_secs(10);

/// Corrupts JSON response bodies as the engine decided, and leaves a
/// [`MutationReport`] in the response extensions either way.
///
/// The body is read in full (up to [`MAX_MUTATE_BYTES`], for at most
/// [`MUTATE_WAIT`]) before anything is sent. A compressed body is decoded and
/// sent mutated without compression, with a matching `content-length` and
/// headers that keep caches from holding on to it.
#[derive(Clone, Copy, Debug, Default)]
pub struct MutateLayer;

impl<S> Layer<S> for MutateLayer {
    type Service = Mutate<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Mutate { inner }
    }
}

#[derive(Clone, Debug)]
pub struct Mutate<S> {
    inner: S,
}

struct Plan {
    mutations: Arc<[Mutation]>,
    rate: f64,
    seed: u64,
    /// Why the app will not get the upstream's body, if it won't.
    replaced: Option<&'static str>,
    head: bool,
}

impl<S, B> Service<Request<B>> for Mutate<S>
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
        let plan = req.extensions().get::<Arc<Decision>>().and_then(|d| {
            d.mutation().map(|(mutations, rate, seed)| Plan {
                mutations: Arc::clone(mutations),
                rate,
                seed,
                replaced: if d.timeout().is_some() {
                    Some("a Timeout rule replaced the response")
                } else if d.replacement().is_some() {
                    Some("an Error rule replaced the response")
                } else if matches!(
                    d.drop_mode(),
                    Some((DropMode::BeforeHeaders | DropMode::Hang, _))
                ) {
                    Some("a Drop rule kept the response from the app")
                } else {
                    None
                },
                head: req.method() == Method::HEAD,
            })
        });
        let fut = self.inner.call(req);
        Box::pin(async move {
            let res = fut.await?;
            Ok(match plan {
                Some(plan) => mutate(res, plan).await,
                None => res,
            })
        })
    }
}

fn is_json(headers: &HeaderMap) -> bool {
    // With several, browsers go by the last one.
    let Some(essence) = headers
        .get_all(CONTENT_TYPE)
        .iter()
        .next_back()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase())
    else {
        return false;
    };
    essence == "application/json" || essence == "text/json" || essence.ends_with("+json")
}

fn skip(mut res: Response<ProxyBody>, reason: impl Into<String>) -> Response<ProxyBody> {
    res.extensions_mut().insert(MutationReport::skipped(reason));
    res
}

async fn mutate(res: Response<ProxyBody>, plan: Plan) -> Response<ProxyBody> {
    let status = res.status();
    if let Some(reason) = plan.replaced {
        return skip(res, reason);
    }
    if plan.head
        || status.is_informational()
        || status == StatusCode::NO_CONTENT
        || status == StatusCode::NOT_MODIFIED
    {
        return skip(res, "the response has no body");
    }
    if status == StatusCode::PARTIAL_CONTENT {
        return skip(res, "a partial body (206) can't be mutated");
    }
    if !is_json(res.headers()) {
        let kind = res
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map_or_else(|| "no content-type".to_owned(), |v| format!("`{v}`"));
        return skip(res, format!("the response is not JSON ({kind})"));
    }
    let encoding = res
        .headers()
        .get_all(CONTENT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect::<Vec<_>>()
        .join(", ");
    let Some(codings) = codec::codings(&encoding) else {
        return skip(res, format!("`{encoding}` bodies can't be decoded"));
    };
    if res.body().size_hint().lower() > MAX_MUTATE_BYTES as u64 {
        return skip(res, too_large());
    }

    let (mut parts, body) = res.into_parts();
    let original = match read_whole(body).await {
        Ok(bytes) => bytes,
        Err((report, rest)) => {
            parts.extensions.insert(report);
            return Response::from_parts(parts, rest);
        }
    };
    // Decoding and parsing a few MiB is real work; keep it off the runtime.
    let input = original.clone();
    let transformed = match TRANSFORMS.acquire().await {
        // The permit goes with the work: if the client leaves and this future
        // is dropped, the parse still runs and still holds its slot.
        Ok(permit) => tokio::task::spawn_blocking(move || {
            let _permit = permit;
            transform(&input, &codings, &encoding, &plan)
        })
        .await
        .unwrap_or_else(|e| Err(MutationReport::skipped(format!("mutating failed: {e}")))),
        Err(_) => Err(MutationReport::skipped("mutating is shut down")),
    };
    match transformed {
        Ok(mutated) => {
            describe_new_body(&mut parts.headers, mutated.body.len());
            parts.extensions.insert(mutated.report);
            Response::from_parts(parts, body::full(mutated.body))
        }
        Err(report) => {
            parts.extensions.insert(report);
            Response::from_parts(parts, body::full(original))
        }
    }
}

fn transform(
    original: &Bytes,
    codings: &[codec::Coding],
    encoding: &str,
    plan: &Plan,
) -> Result<crate::mutate::Mutated, MutationReport> {
    let decoded;
    let input: &[u8] = if codings.is_empty() {
        original
    } else {
        let out = codec::decode(codings, original, MAX_MUTATE_BYTES);
        match out.end {
            DecodeEnd::Complete => {}
            DecodeEnd::Limit => {
                return Err(MutationReport::skipped(format!(
                    "the body decodes to more than {} MiB",
                    MAX_MUTATE_BYTES / (1024 * 1024)
                )));
            }
            DecodeEnd::Broken => {
                return Err(MutationReport::skipped(format!(
                    "the `{encoding}` body did not decode"
                )));
            }
        }
        decoded = out.bytes;
        &decoded
    };
    let mut rng = StdRng::seed_from_u64(plan.seed);
    mutate_json(input, &plan.mutations, plan.rate, &mut rng)
}

/// Reads a body to its end, within [`MAX_MUTATE_BYTES`] and [`MUTATE_WAIT`].
/// Otherwise hands back why it stopped and a body that sends what was read
/// followed by the rest (or by the error that ended it).
async fn read_whole(mut body: ProxyBody) -> Result<Bytes, (MutationReport, ProxyBody)> {
    let mut read = BytesMut::new();
    let deadline = tokio::time::Instant::now() + MUTATE_WAIT;
    loop {
        let Ok(next) = tokio::time::timeout_at(deadline, body.frame()).await else {
            let report = MutationReport::skipped(format!(
                "the body was still streaming after {} s",
                MUTATE_WAIT.as_secs()
            ));
            return Err((report, Resume::then(read.freeze(), body)));
        };
        match next {
            None => return Ok(read.freeze()),
            Some(Ok(frame)) => {
                // Trailers can't describe a body that is about to change.
                let Ok(data) = frame.into_data() else {
                    continue;
                };
                read.extend_from_slice(&data);
                if read.len() > MAX_MUTATE_BYTES {
                    let report = MutationReport::skipped(too_large());
                    return Err((report, Resume::then(read.freeze(), body)));
                }
            }
            Some(Err(error)) => {
                let report = MutationReport::skipped("the body broke off before it ended");
                return Err((report, Resume::then_fail(read.freeze(), error)));
            }
        }
    }
}

/// The body is new: it is sent uncompressed, validators for the old one no
/// longer hold, and no cache should keep the corrupted copy once the rule is off.
fn describe_new_body(headers: &mut HeaderMap, length: usize) {
    for name in [CONTENT_ENCODING, ETAG, LAST_MODIFIED, EXPIRES, AGE, TRAILER] {
        headers.remove(name);
    }
    for name in ["content-md5", "digest", "repr-digest", "content-digest"] {
        headers.remove(name);
    }
    headers.insert(CONTENT_LENGTH, HeaderValue::from(length));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

fn too_large() -> String {
    format!(
        "the body is larger than {} MiB",
        MAX_MUTATE_BYTES / (1024 * 1024)
    )
}
