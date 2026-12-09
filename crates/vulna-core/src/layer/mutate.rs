use std::{
    sync::Arc,
    task::{Context, Poll},
};

use bytes::{Bytes, BytesMut};
use http::{
    HeaderMap, HeaderValue, Method, Request, Response, StatusCode,
    header::{CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, ETAG},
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
};

/// Corrupts JSON response bodies as the engine decided, and leaves a
/// [`MutationReport`] in the response extensions either way.
///
/// The body is read in full (up to [`MAX_MUTATE_BYTES`]) before anything is
/// sent. A compressed body is decoded and sent mutated without compression,
/// with a matching `content-length`.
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
    replaced: bool,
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
                replaced: d.replacement().is_some(),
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
    let Some(essence) = headers
        .get(CONTENT_TYPE)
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
    if plan.replaced {
        return skip(res, "an Error rule replaced the response");
    }
    if plan.head
        || status.is_informational()
        || status == StatusCode::NO_CONTENT
        || status == StatusCode::NOT_MODIFIED
    {
        return skip(res, "the response has no body");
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

    let (mut parts, mut body) = res.into_parts();
    let mut read = BytesMut::new();
    loop {
        match body.frame().await {
            None => break,
            Some(Ok(frame)) => {
                // Trailers can't describe a body that is about to change.
                let Ok(data) = frame.into_data() else {
                    continue;
                };
                read.extend_from_slice(&data);
                if read.len() > MAX_MUTATE_BYTES {
                    parts
                        .extensions
                        .insert(MutationReport::skipped(too_large()));
                    return Response::from_parts(parts, Resume::then(read.freeze(), body));
                }
            }
            Some(Err(error)) => {
                parts.extensions.insert(MutationReport::skipped(
                    "the body broke off before it ended",
                ));
                return Response::from_parts(parts, Resume::then_fail(read.freeze(), error));
            }
        }
    }
    let original = read.freeze();
    let pass_through = |mut parts: http::response::Parts, reason: MutationReport| {
        parts.extensions.insert(reason);
        Response::from_parts(parts, body::full(original.clone()))
    };

    let decoded = if codings.is_empty() {
        original.clone()
    } else {
        let out = codec::decode(&codings, &original, MAX_MUTATE_BYTES);
        if out.end != DecodeEnd::Complete {
            return pass_through(
                parts,
                MutationReport::skipped(format!("the `{encoding}` body did not decode")),
            );
        }
        Bytes::from(out.bytes)
    };

    let mut rng = StdRng::seed_from_u64(plan.seed);
    match mutate_json(&decoded, &plan.mutations, plan.rate, &mut rng) {
        Ok(mutated) => {
            let headers = &mut parts.headers;
            // The body is new: it is sent uncompressed, and validators for the
            // old one no longer hold.
            for name in [CONTENT_ENCODING, ETAG] {
                headers.remove(name);
            }
            headers.remove("content-md5");
            headers.remove("digest");
            headers.remove("repr-digest");
            headers.remove("content-digest");
            headers.insert(CONTENT_LENGTH, HeaderValue::from(mutated.body.len()));
            parts.extensions.insert(mutated.report);
            Response::from_parts(parts, body::full(mutated.body))
        }
        Err(report) => pass_through(parts, report),
    }
}

fn too_large() -> String {
    format!(
        "the body is larger than {} MiB",
        MAX_MUTATE_BYTES / (1024 * 1024)
    )
}
