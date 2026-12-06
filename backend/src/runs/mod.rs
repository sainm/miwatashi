pub(crate) mod engine_assets;
mod change_review;
mod dashboard;
mod evidence_context;
mod error;
mod execution;
mod execution_store;
mod findings;
pub(crate) mod plan;
pub(crate) mod readonly_mcp;
mod review;
mod review_store;
mod source_history;
mod sources;
mod sse;
mod store;
mod workflow;
pub mod workflow_store;

pub use error::ApiError;
pub use execution::spawn_worker;
pub use execution_store::SourceText;
pub use store::Store;
pub(crate) use store::WriteOutcome;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, patch, post},
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

use crate::runtime::Adapter;
use store::{EventRecord, RunRecord, SearchHit, SourceRecord};

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub adapter: Option<Adapter>,
}

#[cfg(test)]
pub(crate) static TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(super) fn timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[derive(Serialize)]
struct RunBody {
    id: i64,
    #[serde(rename = "projectId")]
    project_id: String,
    title: String,
    objective: String,
    #[serde(rename = "designDiff")]
    design_diff: Option<SourceBody>,
    #[serde(rename = "createdAt")]
    created_at: String,
}

impl From<RunRecord> for RunBody {
    fn from(record: RunRecord) -> Self {
        Self {
            id: record.id,
            project_id: record.project_id,
            title: record.title,
            objective: record.objective,
            design_diff: record.design_diff.map(SourceBody::from),
            created_at: timestamp(record.created_at),
        }
    }
}

#[derive(Serialize)]
pub struct SourceBody {
    id: i64,
    name: String,
    #[serde(rename = "importedAt")]
    imported_at: String,
}

impl From<SourceRecord> for SourceBody {
    fn from(record: SourceRecord) -> Self {
        Self {
            id: record.id,
            name: record.name,
            imported_at: timestamp(record.imported_at),
        }
    }
}

#[derive(Serialize)]
pub struct EventSourceBody {
    id: i64,
    name: String,
    line: i32,
}

#[derive(Serialize)]
pub struct EventBody {
    sequence: i32,
    kind: String,
    text: Option<String>,
    #[serde(rename = "occurredAt")]
    occurred_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<EventSourceBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    payload: Option<serde_json::Value>,
}

impl From<EventRecord> for EventBody {
    fn from(record: EventRecord) -> Self {
        Self {
            sequence: record.sequence,
            kind: record.kind,
            text: record.text,
            occurred_at: timestamp(record.occurred_at),
            source: record.source.map(|source| EventSourceBody {
                id: source.id,
                name: source.name,
                line: source.line,
            }),
            payload: record.payload,
        }
    }
}

#[derive(Serialize)]
struct SearchSourceBody {
    id: i64,
    name: String,
    line: i64,
}

#[derive(Serialize)]
struct SearchHitBody {
    source: SearchSourceBody,
    text: String,
}

#[derive(Serialize)]
struct SearchBody {
    hits: Vec<SearchHitBody>,
    truncated: bool,
}

impl From<SearchHit> for SearchHitBody {
    fn from(hit: SearchHit) -> Self {
        Self {
            source: SearchSourceBody {
                id: hit.source_id,
                name: hit.name,
                line: hit.line,
            },
            text: hit.text,
        }
    }
}

#[derive(Deserialize)]
pub(super) struct ProjectQuery {
    #[serde(rename = "projectId")]
    pub project_id: String,
}

#[derive(Deserialize)]
pub struct EventsQuery {
    #[serde(rename = "projectId")]
    project_id: String,
    after: Option<i32>,
}

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(rename = "projectId")]
    project_id: String,
    q: String,
}

#[derive(Deserialize)]
struct CreateRunRequest {
    #[serde(rename = "projectId")]
    project_id: String,
    #[serde(rename = "requestId")]
    request_id: String,
    title: String,
    objective: String,
    #[serde(rename = "designDiff", default)]
    design_diff: Option<DesignDiffRequest>,
}

#[derive(Deserialize)]
struct DesignDiffRequest {
    name: String,
    content: String,
}

#[derive(Deserialize)]
struct NoteRequest {
    #[serde(rename = "requestId")]
    request_id: String,
    text: String,
}

#[derive(Deserialize)]
struct EvidenceRequest {
    #[serde(rename = "sourceId")]
    source_id: i64,
    line: i64,
}

#[derive(Deserialize)]
struct ImportSourceRequest {
    #[serde(rename = "projectId")]
    project_id: String,
    name: String,
    content: String,
}

pub(super) fn validate_identifier(value: &str, label: &str) -> Result<(), ApiError> {
    let valid = !value.is_empty()
        && value.len() <= 100
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if valid {
        Ok(())
    } else {
        Err(ApiError::bad_request(format!(
            "{label} は 1～100 バイトの英数字、_、- で指定してください。"
        )))
    }
}

fn validate_length(value: &str, max: usize, label: &str) -> Result<(), ApiError> {
    if value.chars().count() <= max {
        Ok(())
    } else {
        Err(ApiError::bad_request(format!("{label} は {max} 文字以内で指定してください。")))
    }
}

pub(super) fn validate_positive(value: i64, label: &str) -> Result<(), ApiError> {
    if value > 0 {
        Ok(())
    } else {
        Err(ApiError::bad_request(format!("{label} は正の整数で指定してください。")))
    }
}

async fn list_runs(
    State(state): State<AppState>,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<Vec<RunBody>>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::READ_ROLES).await?;
    let runs = state.store.list_runs(&query.project_id).await?;
    Ok(Json(runs.into_iter().map(RunBody::from).collect()))
}

async fn create_run(
    State(state): State<AppState>,
    Json(request): Json<CreateRunRequest>,
) -> Result<(StatusCode, Json<RunBody>), ApiError> {
    validate_identifier(&request.project_id, "projectId")?;
    crate::support::authorize_run(&state, &request.project_id, &crate::support::INVESTIGATOR_ROLES).await?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_length(&request.title, 160, "件名")?;
    validate_length(&request.objective, 4000, "目的")?;
    let diff = request.design_diff.as_ref().map(|diff| (diff.name.as_str(), diff.content.as_str()));
    if let Some((name, content)) = diff {
        sources::validate_design_diff(name, content).map_err(ApiError::bad_request)?;
    }
    match state
        .store
        .create_run_with_diff(&request.project_id, &request.request_id, &request.title, &request.objective, diff)
        .await?
    {
        WriteOutcome::Created(run) => Ok((StatusCode::CREATED, Json(RunBody::from(run)))),
        WriteOutcome::Existing(run) => Ok((StatusCode::OK, Json(RunBody::from(run)))),
        WriteOutcome::Conflict => Err(ApiError::conflict("同じ requestId で異なる内容が送信されました。")),
        WriteOutcome::Missing => Err(ApiError::not_found("Run が見つかりません。")),
        WriteOutcome::Rejected => Err(ApiError::bad_request("入力内容を確認してください。")),
    }
}

async fn get_run(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<RunBody>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::READ_ROLES).await?;
    validate_positive(run_id, "Run ID")?;
    match state.store.get_run(&query.project_id, run_id).await? {
        Some(run) => Ok(Json(RunBody::from(run))),
        None => Err(ApiError::not_found("Run が見つかりません。")),
    }
}

async fn add_note(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
    Json(request): Json<NoteRequest>,
) -> Result<(StatusCode, Json<EventBody>), ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::INVESTIGATOR_ROLES).await?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_positive(run_id, "Run ID")?;
    validate_length(&request.text, 4000, "メモ")?;
    match state
        .store
        .add_note(&query.project_id, run_id, &request.request_id, &request.text)
        .await?
    {
        WriteOutcome::Created(event) => Ok((StatusCode::CREATED, Json(EventBody::from(event)))),
        WriteOutcome::Existing(event) => Ok((StatusCode::OK, Json(EventBody::from(event)))),
        WriteOutcome::Conflict => Err(ApiError::conflict("同じ requestId で異なる内容が送信されました。")),
        WriteOutcome::Missing => Err(ApiError::not_found("Run が見つかりません。")),
        WriteOutcome::Rejected => Err(ApiError::bad_request("入力内容を確認してください。")),
    }
}

async fn add_evidence(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
    Json(request): Json<EvidenceRequest>,
) -> Result<(StatusCode, Json<EventBody>), ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_positive(run_id, "Run ID")?;
    validate_positive(request.source_id, "資料 ID")?;
    validate_positive(request.line, "行番号")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::INVESTIGATOR_ROLES).await?;
    match state
        .store
        .add_evidence(&query.project_id, run_id, request.source_id, request.line)
        .await?
    {
        WriteOutcome::Created(event) => Ok((StatusCode::CREATED, Json(EventBody::from(event)))),
        WriteOutcome::Existing(event) => Ok((StatusCode::OK, Json(EventBody::from(event)))),
        WriteOutcome::Conflict => Err(ApiError::conflict("同じ requestId で異なる内容が送信されました。")),
        WriteOutcome::Missing => Err(ApiError::not_found("Run または資料が見つかりません。")),
        WriteOutcome::Rejected => Err(ApiError::bad_request("指定された行番号は資料に存在しません。")),
    }
}

async fn list_sources(
    State(state): State<AppState>,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<Vec<SourceBody>>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::READ_ROLES).await?;
    let sources = state.store.list_sources(&query.project_id).await?;
    Ok(Json(sources.into_iter().map(SourceBody::from).collect()))
}

async fn import_source(
    State(state): State<AppState>,
    Json(request): Json<ImportSourceRequest>,
) -> Result<(StatusCode, Json<SourceBody>), ApiError> {
    validate_identifier(&request.project_id, "projectId")?;
    crate::support::authorize_run(&state, &request.project_id, &crate::support::INVESTIGATOR_ROLES).await?;
    sources::validate(&request.name, &request.content).map_err(ApiError::bad_request)?;
    match state
        .store
        .import_source(&request.project_id, &request.name, &request.content)
        .await?
    {
        WriteOutcome::Created(source) => Ok((StatusCode::CREATED, Json(SourceBody::from(source)))),
        WriteOutcome::Existing(source) => Ok((StatusCode::OK, Json(SourceBody::from(source)))),
        _ => Err(ApiError::internal("保存処理に失敗しました。")),
    }
}

async fn search_sources(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<SearchBody>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::READ_ROLES).await?;
    if query.q.is_empty() || query.q.chars().count() > 120 {
        return Err(ApiError::bad_request("検索語は 1～120 文字で指定してください。"));
    }
    let (hits, truncated) = state.store.search_sources(&query.project_id, &query.q).await?;
    Ok(Json(SearchBody {
        hits: hits.into_iter().map(SearchHitBody::from).collect(),
        truncated,
    }))
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/runs", get(list_runs).post(create_run))
        .route("/api/runs/{id}", get(get_run))
        .route("/api/runs/{id}/notes", post(add_note))
        .route("/api/runs/{id}/events", get(sse::run_events))
        .route("/api/runs/{id}/evidence", post(add_evidence))
        .route("/api/runs/{id}/evidence/{sequence}/context", get(evidence_context::get_context))
        .route(
            "/api/runs/{id}/executions",
            get(execution::list_executions).post(execution::create_execution),
        )
        .route("/api/runs/{id}/executions/{execution_id}", get(execution::get_execution))
        .route(
            "/api/runs/{id}/executions/{execution_id}/cancel",
            post(execution::cancel_execution),
        )
        .route("/api/runs/{id}/findings/{finding_id}", patch(findings::patch_finding))
        .route(
            "/api/runs/{id}/findings/{finding_id}/confirm",
            post(findings::confirm_finding),
        )
        .route("/api/projects/{projectId}/investigation-dashboard", get(dashboard::get_dashboard))
        .route("/api/runs/{id}/plan", get(plan::get_plan))
        .route("/api/local-sources", get(list_sources).post(import_source))
        .route("/api/local-sources/search", get(search_sources))
        .route("/api/local-sources/versions", get(source_history::versions))
        .route("/api/local-sources/diff", get(source_history::compare))
        .merge(workflow::routes())
        .merge(review::routes())
        .merge(change_review::routes())
        .with_state(state)
}

pub(crate) use workflow::ExternalEvidenceBody;
