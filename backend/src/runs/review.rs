use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::review_store::{ArchiveOutcome, ArchiveRecord, DecisionOutcome, SubmissionOutcome, SubmissionRecord};
use super::workflow::ReportBody;
use super::workflow_store::ReportOutcome;
use super::{ApiError, AppState, ProjectQuery, timestamp, validate_identifier, validate_positive};
use crate::support;

const SUBMISSION_STATES: [&str; 3] = ["submitted", "approved", "returned"];
const DECISIONS: [&str; 2] = ["approved", "returned"];

#[derive(Serialize)]
pub struct ArchiveBody {
    id: i64,
    #[serde(rename = "runId")]
    run_id: i64,
    revision: i32,
    #[serde(rename = "contentHash")]
    content_hash: String,
    report: Value,
    #[serde(rename = "archivedBy")]
    archived_by: String,
    #[serde(rename = "archivedAt")]
    archived_at: String,
}

impl From<ArchiveRecord> for ArchiveBody {
    fn from(record: ArchiveRecord) -> Self {
        Self {
            id: record.id,
            run_id: record.run_id,
            revision: record.revision,
            content_hash: record.content_hash,
            report: record.report,
            archived_by: record.archived_by,
            archived_at: timestamp(record.archived_at),
        }
    }
}

#[derive(Serialize)]
pub struct SubmissionBody {
    id: i64,
    #[serde(rename = "runId")]
    run_id: i64,
    #[serde(rename = "archiveId")]
    archive_id: i64,
    state: String,
    reason: String,
    #[serde(rename = "submittedBy")]
    submitted_by: String,
    #[serde(rename = "reviewerId")]
    reviewer_id: Option<String>,
    #[serde(rename = "decisionComment")]
    decision_comment: Option<String>,
    #[serde(rename = "createdAt")]
    created_at: String,
    #[serde(rename = "decidedAt")]
    decided_at: Option<String>,
}

impl From<SubmissionRecord> for SubmissionBody {
    fn from(record: SubmissionRecord) -> Self {
        Self {
            id: record.id,
            run_id: record.run_id,
            archive_id: record.archive_id,
            state: record.state,
            reason: record.reason,
            submitted_by: record.submitted_by,
            reviewer_id: record.reviewer_id,
            decision_comment: record.decision_comment,
            created_at: timestamp(record.created_at),
            decided_at: record.decided_at.map(timestamp),
        }
    }
}

#[derive(Deserialize)]
pub struct CreateArchiveRequest {
    #[serde(rename = "requestId")]
    request_id: String,
    #[serde(default)]
    revision: Option<i32>,
    #[serde(rename = "executionId", default)]
    execution_id: Option<i64>,
}

#[derive(Deserialize)]
pub struct CreateSubmissionRequest {
    #[serde(rename = "requestId")]
    request_id: String,
    #[serde(rename = "archiveId")]
    archive_id: i64,
    reason: String,
}

#[derive(Deserialize)]
pub struct DecideSubmissionRequest {
    #[serde(rename = "requestId")]
    request_id: String,
    decision: String,
    #[serde(default)]
    comment: Option<String>,
}

#[derive(Deserialize)]
pub struct SubmissionQuery {
    state: Option<String>,
}

pub async fn list_archives(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<Vec<ArchiveBody>>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_positive(run_id, "Run ID")?;
    support::authorize_run(&state, &query.project_id, &support::READ_ROLES).await?;
    let Some(archives) = state.store.list_archives(&query.project_id, run_id).await? else {
        return Err(support::not_found("Run が見つかりません。"));
    };
    Ok(Json(archives.into_iter().map(ArchiveBody::from).collect()))
}

pub async fn create_archive(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
    support::JsonBody(request): support::JsonBody<CreateArchiveRequest>,
) -> Result<(StatusCode, Json<ArchiveBody>), ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_positive(run_id, "Run ID")?;
    if let Some(revision) = request.revision {
        support::validate_revision(revision)?;
    }
    support::authorize_run(&state, &query.project_id, &support::INVESTIGATOR_ROLES).await?;
    if let Some(id) = request.execution_id { validate_positive(id, "実行 ID")?; }
    let mut request_spec = json!({ "revision": request.revision });
    if let Some(id) = request.execution_id { request_spec["executionId"] = json!(id); }
    let request_hash = support::content_hash(&request_spec);
    if let Some(outcome) = state.store.replay_archive(&query.project_id, run_id, &request.request_id, &request_hash).await? {
        return archive_response(outcome);
    }
    let report = match state.store.run_report(&query.project_id, run_id, None).await? {
        ReportOutcome::Ready(record) => {
            serde_json::to_value(ReportBody::from(record)).map_err(|error| {
                eprintln!("report serialization failure: {error}");
                ApiError::internal("報告の作成に失敗しました。")
            })?
        }
        ReportOutcome::Missing => return Err(support::not_found("Run が見つかりません。")),
        ReportOutcome::Unconfirmed => {
            return Err(support::invalid_transition(
                "最新の実行が終了していないか、確認待ちの所見があるため、アーカイブできません。",
            ));
        }
    };
    let content_hash = support::content_hash(&report);
    if request.execution_id.is_some() && request.execution_id != report["execution"]["id"].as_i64() {
        return archive_response(ArchiveOutcome::ExecutionChanged);
    }
    let outcome = state
        .store
        .create_archive(
            &query.project_id,
            run_id,
            &request.request_id,
            &request_hash,
            request.revision,
            &report,
            &content_hash,
        )
        .await?;
    archive_response(outcome)
}

fn archive_response(outcome: ArchiveOutcome) -> Result<(StatusCode, Json<ArchiveBody>), ApiError> {
    match outcome {
        ArchiveOutcome::Created(record) | ArchiveOutcome::Existing(record) => {
            Ok((StatusCode::CREATED, Json(ArchiveBody::from(record))))
        }
        ArchiveOutcome::Conflict => {
            Err(support::request_conflict("同じ requestId で異なる内容が送信されました。"))
        }
        ArchiveOutcome::RevisionConflict => Err(support::revision_conflict()),
        ArchiveOutcome::ExecutionChanged => Err(ApiError::conflict("最新の調査実行が変わりました。再読み込みして対象を確認してください。").with_code("revision_conflict")),
        ArchiveOutcome::Missing => Err(support::not_found("Run が見つかりません。")),
    }
}

pub async fn create_submission(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
    support::JsonBody(request): support::JsonBody<CreateSubmissionRequest>,
) -> Result<(StatusCode, Json<SubmissionBody>), ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_positive(run_id, "Run ID")?;
    validate_positive(request.archive_id, "archiveId")?;
    support::validate_required_text(&request.reason, 2000, "reason")?;
    support::authorize_run(&state, &query.project_id, &support::INVESTIGATOR_ROLES).await?;
    let request_hash = support::content_hash(&json!({
        "archiveId": request.archive_id,
        "reason": request.reason,
    }));
    match state
        .store
        .create_review_submission(
            &query.project_id,
            run_id,
            &request.request_id,
            &request_hash,
            request.archive_id,
            &request.reason,
        )
        .await?
    {
        SubmissionOutcome::Created(record) => Ok((StatusCode::CREATED, Json(SubmissionBody::from(record)))),
        SubmissionOutcome::Existing(record) => Ok((StatusCode::OK, Json(SubmissionBody::from(record)))),
        SubmissionOutcome::Conflict => {
            Err(support::request_conflict("同じ requestId で異なる内容が送信されました。"))
        }
        SubmissionOutcome::Open => Err(support::request_conflict(
            "このアーカイブには進行中または承認済みの申請が既にあります。",
        )),
        SubmissionOutcome::Ineligible => Err(support::invalid_transition("確認済み所見と参照根拠（固定版・原文）を含む、単一の実行のアーカイブだけ申請できます。")),
        SubmissionOutcome::Missing => Err(support::not_found("Run またはアーカイブが見つかりません。")),
    }
}

pub async fn list_project_submissions(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Query(query): Query<SubmissionQuery>,
) -> Result<Json<Vec<SubmissionBody>>, ApiError> {
    validate_identifier(&project_id, "projectId")?;
    if let Some(state_filter) = query.state.as_deref() {
        support::validate_choice(state_filter, &SUBMISSION_STATES, "state")?;
    }
    support::authorize_run(&state, &project_id, &support::READ_ROLES).await?;
    let submissions = state
        .store
        .list_review_submissions(&project_id, query.state.as_deref())
        .await?;
    Ok(Json(submissions.into_iter().map(SubmissionBody::from).collect()))
}

pub async fn decide_submission(
    State(state): State<AppState>,
    Path((run_id, submission_id)): Path<(i64, i64)>,
    Query(query): Query<ProjectQuery>,
    support::JsonBody(request): support::JsonBody<DecideSubmissionRequest>,
) -> Result<Json<SubmissionBody>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_positive(run_id, "Run ID")?;
    validate_positive(submission_id, "申請 ID")?;
    support::validate_choice(&request.decision, &DECISIONS, "decision")?;
    support::validate_optional_text(request.comment.as_deref(), 2000, "comment")?;
    support::authorize_run(&state, &query.project_id, &support::REVIEWER_ROLES).await?;
    let request_hash = support::content_hash(&json!({
        "submissionId": submission_id,
        "decision": request.decision,
        "comment": request.comment,
    }));
    match state
        .store
        .decide_review_submission(
            &query.project_id,
            run_id,
            submission_id,
            &request.request_id,
            &request_hash,
            &request.decision,
            request.comment.as_deref(),
        )
        .await?
    {
        DecisionOutcome::Decided(record) | DecisionOutcome::Existing(record) => {
            Ok(Json(SubmissionBody::from(record)))
        }
        DecisionOutcome::Conflict => {
            Err(support::request_conflict("同じ requestId で異なる内容が送信されました。"))
        }
        DecisionOutcome::Missing => Err(support::not_found("申請が見つかりません。")),
        DecisionOutcome::IncompleteEvidence => Err(support::invalid_transition(
            "固定版の実行・確認済み所見・根拠を照合できません。差し戻して新しいアーカイブを提出してください。",
        )),
        DecisionOutcome::InvalidTransition => {
            Err(support::invalid_transition("この申請は既に審査済みです。"))
        }
    }
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/api/runs/{id}/archives", get(list_archives).post(create_archive))
        .route("/api/runs/{id}/review-submissions", post(create_submission))
        .route(
            "/api/runs/{id}/review-submissions/{submission_id}/decision",
            post(decide_submission),
        )
        .route(
            "/api/projects/{projectId}/review-submissions",
            get(list_project_submissions),
        )
}
