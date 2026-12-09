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
    CapturedExchange, Module, MutationPreview, Playback, RequestEvent, RuleConfig, RuleSet,
    ScenarioConfig, mutate, scenario::presets,
};

use crate::{
    AppState,
    error::ApiError,
    events::MissingExchange,
    har,
    transfer::{self, ImportRequest},
    types::{
        ArmRequest, CaptureRequest, LoopRequest, MutatePreviewRequest, SeekRequest, ServerMessage,
        StartRequest, Status,
    },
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
        // SAFE holds a playing scenario where it is, so arming again doesn't
        // skip ahead.
        if !request.armed {
            let _ = state.player.pause();
        }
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
        .update(move |saved| {
            saved.rules.clone_from(&new_rules);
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
        .update(move |saved| {
            if saved.rules.iter().any(|r| r.id == rule.id) {
                return Err(
                    ApiError::conflict(format!("rule `{}` already exists", rule.id))
                        .at(Some("id"), None),
                );
            }
            saved.rules.push(rule.clone());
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
        .update(move |saved| {
            let index = saved
                .rules
                .iter()
                .position(|r| r.id == id)
                .ok_or_else(|| missing(&id))?;
            if rule.id != id && saved.rules.iter().any(|r| r.id == rule.id) {
                return Err(
                    ApiError::conflict(format!("rule `{}` already exists", rule.id))
                        .at(Some("id"), None),
                );
            }
            saved.rules[index] = rule.clone();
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
        .update(move |saved| {
            let index = saved
                .rules
                .iter()
                .position(|r| r.id == id)
                .ok_or_else(|| missing(&id))?;
            saved.rules.remove(index);
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn list_scenarios(State(state): State<AppState>) -> Json<Vec<ScenarioConfig>> {
    Json(state.store.scenarios().to_vec())
}

pub(crate) async fn list_presets() -> Json<&'static [ScenarioConfig]> {
    Json(presets::all())
}

/// A user scenario or a preset.
fn find_scenario(state: &AppState, id: &str) -> Result<ScenarioConfig, ApiError> {
    presets::get(id)
        .cloned()
        .or_else(|| state.store.scenarios().iter().find(|s| s.id == id).cloned())
        .ok_or_else(|| ApiError::not_found(format!("no scenario with id `{id}`")))
}

pub(crate) async fn get_scenario(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<ScenarioConfig>, ApiError> {
    find_scenario(&state, &id).map(Json)
}

pub(crate) async fn create_scenario(
    State(state): State<AppState>,
    ApiJson(scenario): ApiJson<ScenarioConfig>,
) -> Result<impl IntoResponse, ApiError> {
    let created = state
        .store
        .update(move |saved| {
            if saved.scenarios.iter().any(|s| s.id == scenario.id) {
                return Err(ApiError::conflict(format!(
                    "scenario `{}` already exists",
                    scenario.id
                ))
                .at(Some("id"), None));
            }
            saved.scenarios.push(scenario.clone());
            Ok(scenario)
        })
        .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

/// Replaces a scenario in place. The body may carry a new `id` to rename it.
pub(crate) async fn update_scenario(
    State(state): State<AppState>,
    Path(id): Path<String>,
    ApiJson(scenario): ApiJson<ScenarioConfig>,
) -> Result<Json<ScenarioConfig>, ApiError> {
    read_only(&id)?;
    let updated = state
        .store
        .update(move |saved| {
            let index = saved
                .scenarios
                .iter()
                .position(|s| s.id == id)
                .ok_or_else(|| missing_scenario(&id))?;
            if scenario.id != id && saved.scenarios.iter().any(|s| s.id == scenario.id) {
                return Err(ApiError::conflict(format!(
                    "scenario `{}` already exists",
                    scenario.id
                ))
                .at(Some("id"), None));
            }
            saved.scenarios[index] = scenario.clone();
            Ok(scenario)
        })
        .await?;
    Ok(Json(updated))
}

pub(crate) async fn delete_scenario(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    read_only(&id)?;
    state
        .store
        .update(move |saved| {
            let index = saved
                .scenarios
                .iter()
                .position(|s| s.id == id)
                .ok_or_else(|| missing_scenario(&id))?;
            saved.scenarios.remove(index);
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub(crate) struct ExportQuery {
    #[serde(default)]
    format: transfer::Format,
}

/// The scenario (a preset too) and the Rack rules it uses, as a file to download.
pub(crate) async fn export_scenario(
    State(state): State<AppState>,
    ApiPath(id): ApiPath<String>,
    ApiQuery(query): ApiQuery<ExportQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let scenario = find_scenario(&state, &id)?;
    let text = transfer::render(
        &transfer::bundle(&scenario, &state.store.rules()),
        query.format,
    )?;
    let content_type = match query.format {
        transfer::Format::Toml => "application/toml; charset=utf-8",
        transfer::Format::Json => "application/json",
    };
    let disposition = format!(
        "attachment; filename=\"{}\"",
        transfer::file_name(&id, query.format)
    );
    Ok((
        [
            (header::CONTENT_TYPE, content_type.to_owned()),
            (header::CONTENT_DISPOSITION, disposition),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        text,
    ))
}

/// Adds a scenario file and the Rack rules it uses, all or nothing.
pub(crate) async fn import_scenario(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<ImportRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let bundle = transfer::parse(&request.text)?;
    let rename = request.rename.unwrap_or(false);
    let result = state
        .store
        .update(move |saved| transfer::import(saved, bundle, rename))
        .await?;
    Ok((StatusCode::CREATED, Json(result)))
}

fn read_only(id: &str) -> Result<(), ApiError> {
    if presets::get(id).is_some() {
        return Err(ApiError::conflict(format!(
            "`{id}` is a preset and can't be changed; save a copy under another id"
        )));
    }
    Ok(())
}

fn missing_scenario(id: &str) -> ApiError {
    ApiError::not_found(format!("no scenario with id `{id}`"))
}

pub(crate) async fn playback(State(state): State<AppState>) -> Json<Playback> {
    Json(state.player.playback())
}

/// Plays a scenario. Pressing play is asking for the disturbances, so a SAFE
/// Vulna is armed.
pub(crate) async fn start(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<StartRequest>,
) -> Result<Json<Playback>, ApiError> {
    let _guard = state.switch_lock.lock().await;
    let playback = state
        .store
        .start(&request.scenario, request.at_ms, request.looping)
        .await?;
    arm_if_safe(&state);
    Ok(Json(playback))
}

pub(crate) async fn pause(State(state): State<AppState>) -> Result<Json<Playback>, ApiError> {
    let _guard = state.switch_lock.lock().await;
    state.player.pause().map(Json).map_err(ApiError::from)
}

/// Plays on from where the playhead is, arming a SAFE Vulna like `start`.
pub(crate) async fn resume(State(state): State<AppState>) -> Result<Json<Playback>, ApiError> {
    let _guard = state.switch_lock.lock().await;
    let playback = state.player.resume().map_err(ApiError::from)?;
    arm_if_safe(&state);
    Ok(Json(playback))
}

pub(crate) async fn stop(State(state): State<AppState>) -> Json<Playback> {
    Json(state.stop_scenario().await)
}

pub(crate) async fn seek(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<SeekRequest>,
) -> Result<Json<Playback>, ApiError> {
    let _guard = state.switch_lock.lock().await;
    state
        .player
        .seek(request.at_ms)
        .map(Json)
        .map_err(ApiError::from)
}

pub(crate) async fn set_loop(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<LoopRequest>,
) -> Result<Json<Playback>, ApiError> {
    let _guard = state.switch_lock.lock().await;
    state
        .player
        .set_loop(request.looping)
        .map(Json)
        .map_err(ApiError::from)
}

/// Arms Vulna if it is SAFE. The caller holds the switch lock.
pub(crate) fn arm_if_safe(state: &AppState) {
    if !state.engine.is_armed() {
        state.engine.set_armed(true);
        let _ = state.hub.send(ServerMessage::Armed { armed: true });
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReportFormat {
    #[default]
    Json,
    #[serde(alias = "md")]
    Markdown,
    #[serde(alias = "xml")]
    Junit,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ReportQuery {
    #[serde(default)]
    format: ReportFormat,
}

/// The session report so far.
pub(crate) async fn report(
    State(state): State<AppState>,
    ApiQuery(query): ApiQuery<ReportQuery>,
) -> axum::response::Response {
    let report = state.report();
    match query.format {
        ReportFormat::Json => Json(report).into_response(),
        ReportFormat::Markdown => (
            [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
            crate::report::markdown(&report),
        )
            .into_response(),
        ReportFormat::Junit => (
            [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
            crate::report::junit(&report),
        )
            .into_response(),
    }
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
    // One export at a time: each decodes captured bodies, and two at once
    // would only compete for memory.
    let permit = Arc::clone(&state.exports)
        .acquire_owned()
        .await
        .map_err(|_| ApiError::internal("HAR exports are shut down".to_owned()))?;
    let (tx, rx) = tokio::sync::mpsc::channel(8);
    let runtime = tokio::runtime::Handle::current();
    // Decoding captured bodies takes a moment; keep it off the runtime. The
    // file goes out as it is written, a request at a time. A reader that
    // stops reading is dropped, so it can't hold up the exports behind it.
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let recorded = requests.into_iter().map(|(event, exchange)| har::Recorded {
            event,
            // Gone if the capture budget let it go since the export began.
            exchange: exchange.and_then(|x| x.upgrade()).map(|x| x.snapshot()),
        });
        let written = har::write(recorded, &proxy_url, connections, |piece| {
            let send = tokio::time::timeout(PIECE_WAIT, tx.send(Bytes::from(piece)));
            matches!(runtime.block_on(send), Ok(Ok(())))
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

/// How long a HAR download may go without reading before it is dropped.
const PIECE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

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
