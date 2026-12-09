use std::sync::Arc;

use axum::{
    Json,
    body::{Body, Bytes},
    extract::{FromRequest, FromRequestParts, Path, Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use serde::Deserialize;
use vulna_core::{
    CapturedExchange, Module, MutationPreview, RequestEvent, RuleConfig, RuleSet, mutate,
};

use crate::{
    AppState,
    error::ApiError,
    events::MissingExchange,
    har,
    types::{ArmRequest, CaptureRequest, MutatePreviewRequest, ServerMessage, Status},
};

/// `Json` with errors in the API's own `{"error": ...}` shape.
#[derive(FromRequest)]
#[from_request(via(Json), rejection(ApiError))]
pub(crate) struct ApiJson<T>(pub(crate) T);

#[derive(FromRequestParts)]
#[from_request(via(Query), rejection(ApiError))]
pub(crate) struct ApiQuery<T>(pub(crate) T);

#[derive(FromRequestParts)]
#[from_request(via(Path), rejection(ApiError))]
pub(crate) struct ApiPath<T>(pub(crate) T);

pub(crate) async fn status(State(state): State<AppState>) -> Json<Status> {
    Json(state.status())
}

pub(crate) async fn arm(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<ArmRequest>,
) -> Json<Status> {
    {
        let _guard = state.switch_lock.lock().await;
        state.engine.set_armed(request.armed);
        let _ = state.hub.send(ServerMessage::Armed {
            armed: request.armed,
        });
    }
    Json(state.status())
}

pub(crate) async fn capture(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<CaptureRequest>,
) -> Json<Status> {
    {
        let _guard = state.switch_lock.lock().await;
        state.engine.set_capture(request.enabled);
        let _ = state.hub.send(ServerMessage::Capture {
            capture: state.engine.capture(),
        });
    }
    Json(state.status())
}

pub(crate) async fn list_rules(State(state): State<AppState>) -> Json<Vec<RuleConfig>> {
    Json(state.store.rules())
}

/// Replaces the whole list, which is how the panel reorders rules.
pub(crate) async fn replace_rules(
    State(state): State<AppState>,
    ApiJson(new_rules): ApiJson<Vec<RuleConfig>>,
) -> Result<Json<Vec<RuleConfig>>, ApiError> {
    let saved = state
        .store
        .update(move |rules| {
            rules.clone_from(&new_rules);
            Ok(new_rules)
        })
        .await?;
    Ok(Json(saved))
}

pub(crate) async fn get_rule(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<RuleConfig>, ApiError> {
    state
        .store
        .rules()
        .into_iter()
        .find(|r| r.id == id)
        .map(Json)
        .ok_or_else(|| missing(&id))
}

pub(crate) async fn create_rule(
    State(state): State<AppState>,
    ApiJson(rule): ApiJson<RuleConfig>,
) -> Result<impl IntoResponse, ApiError> {
    let created = state
        .store
        .update(move |rules| {
            if rules.iter().any(|r| r.id == rule.id) {
                return Err(ApiError::conflict(format!(
                    "rule `{}` already exists",
                    rule.id
                )));
            }
            rules.push(rule.clone());
            Ok(rule)
        })
        .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

/// Replaces a rule in place. The body may carry a new `id` to rename it.
pub(crate) async fn update_rule(
    State(state): State<AppState>,
    Path(id): Path<String>,
    ApiJson(rule): ApiJson<RuleConfig>,
) -> Result<Json<RuleConfig>, ApiError> {
    let updated = state
        .store
        .update(move |rules| {
            let index = rules
                .iter()
                .position(|r| r.id == id)
                .ok_or_else(|| missing(&id))?;
            if rule.id != id && rules.iter().any(|r| r.id == rule.id) {
                return Err(ApiError::conflict(format!(
                    "rule `{}` already exists",
                    rule.id
                )));
            }
            rules[index] = rule.clone();
            Ok(rule)
        })
        .await?;
    Ok(Json(updated))
}

pub(crate) async fn delete_rule(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .store
        .update(move |rules| {
            let index = rules
                .iter()
                .position(|r| r.id == id)
                .ok_or_else(|| missing(&id))?;
            rules.remove(index);
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub(crate) struct EventsQuery {
    limit: Option<usize>,
    /// Page forward from this `seq` instead of returning the newest events.
    after: Option<u64>,
}

pub(crate) async fn list_events(
    State(state): State<AppState>,
    ApiQuery(query): ApiQuery<EventsQuery>,
) -> Json<Vec<RequestEvent>> {
    let limit = query.limit.unwrap_or(state.events.capacity());
    Json(match query.after {
        Some(seq) => state.events.after(seq, limit),
        None => state.events.recent(limit),
    })
}

#[derive(Debug, Deserialize)]
pub(crate) struct BodyQuery {
    /// The `run_id` the caller saw `seq` in. Sequence numbers start over when
    /// Vulna restarts, so a mismatch means the request is gone.
    run: Option<u64>,
}

pub(crate) async fn event_body(
    State(state): State<AppState>,
    ApiPath(seq): ApiPath<u64>,
    ApiQuery(query): ApiQuery<BodyQuery>,
) -> Result<Json<CapturedExchange>, ApiError> {
    if query.run.is_some_and(|run| run != state.run_id) {
        return Err(ApiError::not_found(format!(
            "request {seq} is from an earlier run of Vulna"
        )));
    }
    let exchange = state.events.exchange(seq).map_err(|missing| {
        ApiError::not_found(match missing {
            MissingExchange::UnknownRequest => format!("request {seq} is not in the log"),
            MissingExchange::NotCaptured => {
                format!("request {seq} ran while body capture was off")
            }
            MissingExchange::Evicted => format!(
                "the bodies of request {seq} were let go to keep captures under {} MiB",
                crate::CAPTURE_BUDGET_BYTES / (1024 * 1024)
            ),
        })
    })?;
    // Decoding a large compressed body takes a moment; keep it off the runtime.
    tokio::task::spawn_blocking(move || exchange.snapshot())
        .await
        .map(Json)
        .map_err(|e| ApiError::internal(format!("failed to read the captured bodies: {e}")))
}

#[derive(Debug, Deserialize)]
pub(crate) struct HarQuery {
    /// Only requests a module fired on or whose body broke off.
    #[serde(default)]
    broken: bool,
}

/// The request log as a HAR file to download.
pub(crate) async fn har(
    State(state): State<AppState>,
    ApiQuery(query): ApiQuery<HarQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (requests, connections) = state.events.requests(query.broken);
    let proxy_url = state.status().proxy_url;
    let mut left_out = Vec::new();
    if connections > 0 {
        left_out.push(format!(
            "{connections} connection(s) an Offline rule reset as a whole are not requests and are left out."
        ));
    }
    let evicted = requests
        .iter()
        .filter(|(e, x)| e.captured && x.is_none())
        .count();
    if evicted > 0 {
        left_out.push(format!(
            "{evicted} request(s) lost their captured bodies to the {} MiB capture budget.",
            crate::CAPTURE_BUDGET_BYTES / (1024 * 1024)
        ));
    }
    // One export at a time: each decodes captured bodies, and two at once
    // would only compete for memory.
    let permit = Arc::clone(&state.exports)
        .acquire_owned()
        .await
        .map_err(|_| ApiError::internal("HAR exports are shut down".to_owned()))?;
    let (tx, rx) = tokio::sync::mpsc::channel(8);
    // Decoding captured bodies takes a moment; keep it off the runtime. The
    // file goes out as it is written, a request at a time.
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let recorded = requests.into_iter().map(|(event, exchange)| har::Recorded {
            event,
            exchange: exchange.map(|x| x.snapshot()),
        });
        let written = har::write(recorded, &proxy_url, &left_out, |piece| {
            tx.blocking_send(Bytes::from(piece)).is_ok()
        });
        if let Err(err) = written {
            tracing::warn!(error = %err, "writing the HAR file failed");
        }
    });
    let body = Body::new(har::Stream::new(rx));
    let stamp: String = har::iso8601(now_ms())
        .chars()
        .take(19)
        .filter(char::is_ascii_digit)
        .collect();
    let disposition = format!(
        "attachment; filename=\"vulna-{}-{}.har\"",
        &stamp[..8],
        &stamp[8..]
    );
    Ok((
        [
            (header::CONTENT_TYPE, "application/json".to_owned()),
            (header::CONTENT_DISPOSITION, disposition),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        body,
    ))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Runs a Mutate rule's settings on a sample, so the Rack can show before and
/// after without sending traffic.
pub(crate) async fn mutate_preview(
    ApiJson(request): ApiJson<MutatePreviewRequest>,
) -> Result<Json<MutationPreview>, ApiError> {
    let rate = vulna_core::Percent::new(request.rate)
        .map_err(|_| ApiError::invalid("`rate` must be within 0..=100"))?;
    // Checked the same way as a rule, so the preview refuses what a save would.
    let probe = RuleConfig {
        id: "preview".to_owned(),
        enabled: true,
        method: None,
        path: "**".to_owned(),
        header: None,
        probability: vulna_core::Percent::ALWAYS,
        module: Module::Mutate {
            mutations: request.mutations.clone(),
            rate,
            seed: request.seed,
        },
    };
    RuleSet::new(vec![probe])
        .map_err(|e| ApiError::invalid(e.to_string().replace("rule `preview`: ", "")))?;
    tokio::task::spawn_blocking(move || {
        mutate::preview(
            &request.body,
            &request.mutations,
            rate.fraction(),
            request.seed,
        )
    })
    .await
    .map_err(|e| ApiError::internal(format!("the preview failed: {e}")))?
    .map(Json)
    .map_err(ApiError::invalid)
}

pub(crate) async fn not_found() -> ApiError {
    ApiError::not_found("no such endpoint")
}

fn missing(id: &str) -> ApiError {
    ApiError::not_found(format!("no rule with id `{id}`"))
}
