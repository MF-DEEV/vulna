use axum::{
    Json,
    extract::{FromRequest, FromRequestParts, Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
};
use serde::Deserialize;
use vulna_core::{RequestEvent, RuleConfig};

use crate::{
    AppState,
    error::ApiError,
    types::{ArmRequest, ServerMessage, Status},
};

/// `Json` with errors in the API's own `{"error": ...}` shape.
#[derive(FromRequest)]
#[from_request(via(Json), rejection(ApiError))]
pub(crate) struct ApiJson<T>(pub(crate) T);

#[derive(FromRequestParts)]
#[from_request(via(Query), rejection(ApiError))]
pub(crate) struct ApiQuery<T>(pub(crate) T);

pub(crate) async fn status(State(state): State<AppState>) -> Json<Status> {
    Json(state.status())
}

pub(crate) async fn arm(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<ArmRequest>,
) -> Json<Status> {
    {
        // Keeps the broadcast order equal to the order the switch was flipped in.
        let _guard = state.arm_lock.lock().await;
        state.engine.set_armed(request.armed);
        let _ = state.hub.send(ServerMessage::Armed {
            armed: request.armed,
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

pub(crate) async fn not_found() -> ApiError {
    ApiError::not_found("no such endpoint")
}

fn missing(id: &str) -> ApiError {
    ApiError::not_found(format!("no rule with id `{id}`"))
}
