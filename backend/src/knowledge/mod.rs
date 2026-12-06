mod error;
mod graph;
mod models;
pub(crate) mod run_snapshot;
pub(crate) mod search;
mod store;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::runs::{AppState, ProjectQuery};
use crate::support;
use error::KnowledgeError;
use models::{
    AddEvidenceRequest, ConnectionBody, CreateConnectionRequest, CreateSnapshotRequest, CreateSubmissionRequest,
    DecideSubmissionRequest, EvidenceLookup, EvidenceBody, SnapshotBody, SubmissionBody,
};
use store::{ConnectionOutcome, DecisionOutcome, EvidenceOutcome, SnapshotOutcome, SubmissionOutcome};

const CONNECTION_KINDS: [&str; 2] = ["external_kb", "snapshot_import"];
const SUBMISSION_STATES: [&str; 3] = ["submitted", "approved", "returned"];
const DECISIONS: [&str; 2] = ["approved", "returned"];

#[derive(Deserialize)]
struct SubmissionQuery {
    state: Option<String>,
}

async fn authorize(state: &AppState, project_id: &str, accepted: &[&str]) -> Result<(), KnowledgeError> {
    let Some(roles) = store::member_roles(state.store.pool(), &crate::identity::subject(), project_id).await? else {
        return Err(support::not_found("プロジェクトが見つかりません。").into());
    };
    if support::permitted(&roles, accepted) {
        Ok(())
    } else {
        Err(KnowledgeError::forbidden("この操作を行う権限がありません。"))
    }
}

async fn list_connections(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<ConnectionBody>>, KnowledgeError> {
    support::validate_identifier(&project_id, "projectId")?;
    authorize(&state, &project_id, &support::READ_ROLES).await?;
    let connections = store::list_connections(state.store.pool(), &project_id).await?;
    Ok(Json(connections.into_iter().map(ConnectionBody::from).collect()))
}

async fn create_connection(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    support::JsonBody(request): support::JsonBody<CreateConnectionRequest>,
) -> Result<(StatusCode, Json<ConnectionBody>), KnowledgeError> {
    support::validate_identifier(&project_id, "projectId")?;
    support::validate_identifier(&request.request_id, "requestId")?;
    support::validate_choice(&request.kind, &CONNECTION_KINDS, "kind")?;
    support::validate_required_text(&request.ref_key, 200, "refKey")?;
    support::validate_required_text(&request.display_name, 160, "displayName")?;
    authorize(&state, &project_id, &support::ADMIN_ROLES).await?;
    let payload = support::canonical(&json!({
        "kind": request.kind,
        "refKey": request.ref_key,
        "displayName": request.display_name,
    }));
    match store::create_connection(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        &request.request_id,
        &payload,
        &request.kind,
        &request.ref_key,
        &request.display_name,
    )
    .await?
    {
        ConnectionOutcome::Created(record) => Ok((StatusCode::CREATED, Json(ConnectionBody::from(record)))),
        ConnectionOutcome::Existing(record) => Ok((StatusCode::OK, Json(ConnectionBody::from(record)))),
        ConnectionOutcome::Conflict => Err(support::request_conflict(
            "同じ refKey の接続が既に存在するか、同じ requestId で異なる内容が送信されました。",
        )
        .into()),
        ConnectionOutcome::Missing => Err(support::not_found("プロジェクトが見つかりません。").into()),
    }
}

async fn list_snapshots(
    State(state): State<AppState>,
    Path((project_id, connection_id)): Path<(String, String)>,
) -> Result<Json<Vec<SnapshotBody>>, KnowledgeError> {
    support::validate_identifier(&project_id, "projectId")?;
    let connection_id = support::parse_id(&connection_id, "connectionId")?;
    authorize(&state, &project_id, &support::READ_ROLES).await?;
    let Some(snapshots) = store::list_snapshots(state.store.pool(), &project_id, connection_id).await? else {
        return Err(support::not_found("接続が見つかりません。").into());
    };
    Ok(Json(snapshots.into_iter().map(SnapshotBody::from).collect()))
}

async fn create_snapshot(
    State(state): State<AppState>,
    Path((project_id, connection_id)): Path<(String, String)>,
    support::JsonBody(request): support::JsonBody<CreateSnapshotRequest>,
) -> Result<(StatusCode, Json<SnapshotBody>), KnowledgeError> {
    support::validate_identifier(&project_id, "projectId")?;
    support::validate_identifier(&request.request_id, "requestId")?;
    let connection_id = support::parse_id(&connection_id, "connectionId")?;
    support::validate_required_text(&request.snapshot_key, 200, "snapshotKey")?;
    authorize(&state, &project_id, &support::ADMIN_ROLES).await?;
    let payload = support::canonical(&json!({ "snapshotKey": request.snapshot_key }));
    match store::create_snapshot(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        connection_id,
        &request.request_id,
        &payload,
        &request.snapshot_key,
    )
    .await?
    {
        SnapshotOutcome::Created(record) => Ok((StatusCode::CREATED, Json(SnapshotBody::from(record)))),
        SnapshotOutcome::Existing(record) => Ok((StatusCode::OK, Json(SnapshotBody::from(record)))),
        SnapshotOutcome::Conflict => {
            Err(support::request_conflict("同じ requestId で異なる内容が送信されました。").into())
        }
        SnapshotOutcome::Missing => Err(support::not_found("接続が見つかりません。").into()),
    }
}

#[derive(Deserialize)]
struct SearchRequest {
    query: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchBody {
    snapshot_id: i64,
    snapshot_key: String,
    state: &'static str,
    unavailable_reason: Option<&'static str>,
    hits: Vec<search::Hit>,
}

async fn search_snapshot(
    State(state): State<AppState>,
    Path((project_id, connection_id, snapshot_id)): Path<(String, String, String)>,
    support::JsonBody(request): support::JsonBody<SearchRequest>,
) -> Result<impl axum::response::IntoResponse, KnowledgeError> {
    support::validate_identifier(&project_id, "projectId")?;
    let connection_id = support::parse_id(&connection_id, "connectionId")?;
    let snapshot_id = support::parse_id(&snapshot_id, "snapshotId")?;
    let query = request.query.trim();
    support::validate_required_text(query, 500, "query")?;
    let (kind, key, snapshot_key) = resolve_snapshot(&state, &project_id, connection_id, snapshot_id).await?;
    let result = if kind != "external_kb" {
        Err(search::Failure::Unconfigured)
    } else {
        match search::Binding::configured(&project_id, &key) {
            Ok(binding) => binding.search(&snapshot_key, query).await,
            Err(error) => Err(error),
        }
    };
    let (state, unavailable_reason, hits) = match result {
        Ok(hits) if hits.is_empty() => ("no_match", None, hits),
        Ok(hits) => ("matched", None, hits),
        Err(error) => ("source_unavailable", Some(error.code()), Vec::new()),
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(SearchBody { snapshot_id, snapshot_key, state, unavailable_reason, hits })))
}

async fn resolve_snapshot(
    state: &AppState, project_id: &str, connection_id: i64, snapshot_id: i64,
) -> Result<(String, String, String), KnowledgeError> {
    authorize(state, project_id, &support::READ_ROLES).await?;
    sqlx::query_as(
        "SELECT c.kind, c.ref_key, s.snapshot_key
         FROM knowledge_connections c JOIN knowledge_snapshots s ON s.connection_id = c.id
         WHERE c.project_id = $1 AND c.id = $2 AND s.id = $3",
    ).bind(project_id).bind(connection_id).bind(snapshot_id)
        .fetch_optional(state.store.pool()).await?
        .ok_or_else(|| support::not_found("スナップショットが見つかりません。").into())
}

async fn add_external_evidence(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
    support::JsonBody(request): support::JsonBody<AddEvidenceRequest>,
) -> Result<(StatusCode, Json<EvidenceBody>), KnowledgeError> {
    support::validate_identifier(&query.project_id, "projectId")?;
    support::validate_positive(run_id, "Run ID")?;
    support::validate_positive(request.snapshot_id, "snapshotId")?;
    support::validate_required_text(&request.locator, 400, "locator")?;
    support::validate_required_text(&request.excerpt, 4000, "excerpt")?;
    authorize(&state, &query.project_id, &support::INVESTIGATOR_ROLES).await?;
    let verified_source_id = if let Some(verification) = request.verification.as_ref() {
        support::validate_positive(verification.connection_id, "connectionId")?;
        support::validate_required_text(&verification.source_id, 200, "sourceId")?;
        // Check the authorized Run before invoking the external adapter; repeat under lock when saving.
        if !store::can_verify_evidence(
            state.store.pool(), &query.project_id, run_id, verification.connection_id, request.snapshot_id,
        ).await? {
            return Err(support::request_conflict("Run に固定されたナレッジ接続と Snapshot を使用してください。").into());
        }
        let (kind, key, snapshot_key) = resolve_snapshot(
            &state, &query.project_id, verification.connection_id, request.snapshot_id,
        ).await?;
        if kind != "external_kb" {
            return Err(verification_unavailable(search::Failure::Unconfigured));
        }
        let binding = search::Binding::configured(&query.project_id, &key).map_err(verification_unavailable)?;
        let verified = match &verification.lookup {
            EvidenceLookup::Search { query } => {
                let term = query.trim();
                support::validate_required_text(term, 500, "query")?;
                let hits = binding.search(&snapshot_key, term).await.map_err(verification_unavailable)?;
                hits.iter().any(|hit| hit.source_id == verification.source_id
                    && hit.locator == request.locator && hit.excerpt == request.excerpt)
            }
            EvidenceLookup::Graph { trace } => graph::recheck_evidence(
                &binding, &snapshot_key, trace, &verification.source_id, &request.locator, &request.excerpt,
            ).await?,
        };
        if !verified {
            return Err(support::request_conflict("固定版の資料と抜粋を再確認できません。再検索してください。").into());
        }
        Some(verification.source_id.as_str())
    } else {
        None
    };
    match store::add_external_evidence(
        state.store.pool(),
        &query.project_id,
        run_id,
        request.snapshot_id,
        &request.locator,
        &request.excerpt,
        verified_source_id,
    )
    .await?
    {
        EvidenceOutcome::Created(record) => Ok((StatusCode::CREATED, Json(EvidenceBody::from(record)))),
        EvidenceOutcome::Existing(record) => Ok((StatusCode::OK, Json(EvidenceBody::from(record)))),
        EvidenceOutcome::Conflict => Err(support::request_conflict(
            "同じ資料位置に異なる抜粋が既に登録されています。",
        )
        .into()),
        EvidenceOutcome::ScopeConflict => Err(support::request_conflict(
            "この Run で使用済みのスナップショットと同じ版を選択してください。",
        ).into()),
        EvidenceOutcome::Missing => Err(support::not_found("Run またはスナップショットが見つかりません。").into()),
    }
}

async fn list_external_evidence(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
) -> Result<impl axum::response::IntoResponse, KnowledgeError> {
    support::validate_identifier(&query.project_id, "projectId")?;
    support::validate_positive(run_id, "Run ID")?;
    authorize(&state, &query.project_id, &support::READ_ROLES).await?;
    let found: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM runs WHERE id = $1 AND project_id = $2)")
        .bind(run_id).bind(&query.project_id).fetch_one(state.store.pool()).await?;
    if !found {
        return Err(support::not_found("Run が見つかりません。").into());
    }
    let records = state.store.external_evidence(run_id).await?.into_iter()
        .map(crate::runs::ExternalEvidenceBody::from).collect::<Vec<_>>();
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(records)))
}

fn verification_unavailable(error: search::Failure) -> KnowledgeError {
    KnowledgeError::SourceUnavailable(error.code())
}

async fn list_submissions(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Query(query): Query<SubmissionQuery>,
) -> Result<Json<Vec<SubmissionBody>>, KnowledgeError> {
    support::validate_identifier(&project_id, "projectId")?;
    if let Some(state_filter) = query.state.as_deref() {
        support::validate_choice(state_filter, &SUBMISSION_STATES, "state")?;
    }
    authorize(&state, &project_id, &support::READ_ROLES).await?;
    let submissions =
        store::list_submissions(state.store.pool(), &project_id, query.state.as_deref()).await?;
    Ok(Json(submissions.into_iter().map(SubmissionBody::from).collect()))
}

async fn create_submission(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    support::JsonBody(request): support::JsonBody<CreateSubmissionRequest>,
) -> Result<(StatusCode, Json<SubmissionBody>), KnowledgeError> {
    support::validate_identifier(&project_id, "projectId")?;
    support::validate_identifier(&request.request_id, "requestId")?;
    support::validate_required_text(&request.reason, 2000, "reason")?;
    if let Some(run_id) = request.run_id {
        support::validate_positive(run_id, "runId")?;
    }
    authorize(&state, &project_id, &support::INVESTIGATOR_ROLES).await?;
    let payload = support::canonical(&json!({ "runId": request.run_id, "reason": request.reason }));
    match store::create_submission(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        &request.request_id,
        &payload,
        request.run_id,
        &request.reason,
    )
    .await?
    {
        SubmissionOutcome::Created(record) => Ok((StatusCode::CREATED, Json(SubmissionBody::from(record)))),
        SubmissionOutcome::Existing(record) => Ok((StatusCode::OK, Json(SubmissionBody::from(record)))),
        SubmissionOutcome::Conflict => {
            Err(support::request_conflict("同じ requestId で異なる内容が送信されました。").into())
        }
        SubmissionOutcome::Missing => Err(support::not_found("プロジェクトまたは Run が見つかりません。").into()),
    }
}

async fn decide_submission(
    State(state): State<AppState>,
    Path((project_id, submission_id)): Path<(String, String)>,
    support::JsonBody(request): support::JsonBody<DecideSubmissionRequest>,
) -> Result<Json<SubmissionBody>, KnowledgeError> {
    support::validate_identifier(&project_id, "projectId")?;
    support::validate_identifier(&request.request_id, "requestId")?;
    let submission_id = support::parse_id(&submission_id, "submissionId")?;
    support::validate_choice(&request.decision, &DECISIONS, "decision")?;
    support::validate_optional_text(request.comment.as_deref(), 2000, "comment")?;
    authorize(&state, &project_id, &support::REVIEWER_ROLES).await?;
    let payload = support::canonical(&json!({
        "submissionId": submission_id,
        "decision": request.decision,
        "comment": request.comment,
    }));
    match store::decide_submission(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        submission_id,
        &request.request_id,
        &payload,
        &request.decision,
        request.comment.as_deref(),
    )
    .await?
    {
        DecisionOutcome::Decided(record) | DecisionOutcome::Existing(record) => {
            Ok(Json(SubmissionBody::from(record)))
        }
        DecisionOutcome::Conflict => {
            Err(support::request_conflict("同じ requestId で異なる内容が送信されました。").into())
        }
        DecisionOutcome::Missing => Err(support::not_found("申請が見つかりません。").into()),
        DecisionOutcome::InvalidTransition => {
            Err(support::invalid_transition("この申請は既に審査済みです。").into())
        }
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route(
            "/api/projects/{projectId}/knowledge/connections",
            get(list_connections).post(create_connection),
        )
        .route(
            "/api/projects/{projectId}/knowledge/connections/{connectionId}/snapshots",
            get(list_snapshots).post(create_snapshot),
        )
        .route(
            "/api/projects/{projectId}/knowledge/connections/{connectionId}/snapshots/{snapshotId}/search",
            post(search_snapshot),
        )
        .route(
            "/api/projects/{projectId}/knowledge/connections/{connectionId}/snapshots/{snapshotId}/graph",
            post(graph::trace_snapshot),
        )
        .route("/api/runs/{id}/external-evidence", get(list_external_evidence).post(add_external_evidence))
        .route(
            "/api/projects/{projectId}/knowledge/submissions",
            get(list_submissions).post(create_submission),
        )
        .route(
            "/api/projects/{projectId}/knowledge/submissions/{submissionId}/decision",
            post(decide_submission),
        )
        .with_state(state)
}
