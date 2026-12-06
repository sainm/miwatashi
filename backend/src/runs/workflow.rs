use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::execution::FindingBody;
use super::workflow_store::{
    AssessmentOutcome, AssessmentRecord, CandidateOutcome, CandidatePatchOutcome, CandidateRecord, ContextOutcome,
    ContextRecord, ExternalEvidenceRecord, ReportExecution, ReportOutcome, ReportRecord,
};
use super::{ApiError, AppState, EventBody, ProjectQuery, SourceBody, timestamp, validate_identifier, validate_positive};
use crate::support;

const CANDIDATE_KINDS: [&str; 3] = ["business_process", "business_rule", "technical_asset"];
const IMPACT_STATES: [&str; 4] = ["impact", "no_impact", "unknown", "not_examined"];
const ASSESSMENT_STATES: [&str; 4] = ["unknown", "not_examined", "impact", "no_impact"];

#[derive(Serialize)]
pub struct RunContextBody {
    #[serde(rename = "runId")]
    run_id: i64,
    #[serde(rename = "projectId")]
    project_id: String,
    #[serde(rename = "engineReleaseId")]
    engine_release_id: Option<i64>,
    #[serde(rename = "profileVersionId")]
    profile_version_id: Option<i64>,
    #[serde(rename = "knowledgeConnectionId")]
    knowledge_connection_id: Option<i64>,
    #[serde(rename = "createdAt")]
    created_at: String,
}

impl From<ContextRecord> for RunContextBody {
    fn from(record: ContextRecord) -> Self {
        Self {
            run_id: record.run_id,
            project_id: record.project_id,
            engine_release_id: record.engine_release_id,
            profile_version_id: record.profile_version_id,
            knowledge_connection_id: record.knowledge_connection_id,
            created_at: timestamp(record.created_at),
        }
    }
}

#[derive(Serialize)]
pub struct CandidateBody {
    id: i64,
    #[serde(rename = "runId")]
    run_id: i64,
    kind: String,
    target: Value,
    #[serde(rename = "impactState")]
    impact_state: String,
    rationale: String,
    revision: i32,
    #[serde(rename = "createdAt")]
    created_at: String,
    #[serde(rename = "updatedAt")]
    updated_at: String,
}

impl From<CandidateRecord> for CandidateBody {
    fn from(record: CandidateRecord) -> Self {
        Self {
            id: record.id,
            run_id: record.run_id,
            kind: record.kind,
            target: record.target,
            impact_state: record.impact_state,
            rationale: record.rationale,
            revision: record.revision,
            created_at: timestamp(record.created_at),
            updated_at: timestamp(record.updated_at),
        }
    }
}

#[derive(Serialize)]
pub struct AssessmentBody {
    id: i64,
    #[serde(rename = "runId")]
    run_id: i64,
    #[serde(rename = "candidateId")]
    candidate_id: Option<i64>,
    #[serde(rename = "processKey")]
    process_key: String,
    state: String,
    note: String,
    revision: i32,
    #[serde(rename = "updatedAt")]
    updated_at: String,
}

impl From<AssessmentRecord> for AssessmentBody {
    fn from(record: AssessmentRecord) -> Self {
        Self {
            id: record.id,
            run_id: record.run_id,
            candidate_id: record.candidate_id,
            process_key: record.process_key,
            state: record.state,
            note: record.note,
            revision: record.revision,
            updated_at: timestamp(record.updated_at),
        }
    }
}

#[derive(Serialize)]
pub struct ExternalEvidenceBody {
    id: i64,
    #[serde(rename = "runId")]
    run_id: i64,
    #[serde(rename = "snapshotId")]
    snapshot_id: i64,
    locator: String,
    excerpt: String,
    #[serde(rename = "snapshotKey")]
    snapshot_key: String,
    #[serde(rename = "verifiedSourceId")]
    verified_source_id: Option<String>,
    #[serde(rename = "contentHash")]
    content_hash: String,
    #[serde(rename = "createdAt")]
    created_at: String,
}

impl From<ExternalEvidenceRecord> for ExternalEvidenceBody {
    fn from(record: ExternalEvidenceRecord) -> Self {
        Self {
            id: record.id,
            run_id: record.run_id,
            snapshot_id: record.snapshot_id,
            locator: record.locator,
            excerpt: record.excerpt,
            snapshot_key: record.snapshot_key,
            verified_source_id: record.verified_source_id,
            content_hash: record.content_hash,
            created_at: timestamp(record.created_at),
        }
    }
}

#[derive(Serialize)]
pub struct ReportBody {
    execution: ReportExecution,
    #[serde(rename = "outcomeOnly")]
    outcome_only: bool,
    #[serde(rename = "runId")]
    run_id: i64,
    #[serde(rename = "generatedAt")]
    generated_at: String,
    objective: String,
    findings: Vec<FindingBody>,
    evidence: Vec<EventBody>,
    candidates: Vec<CandidateBody>,
    assessments: Vec<AssessmentBody>,
    #[serde(rename = "externalEvidence")]
    external_evidence: Vec<ExternalEvidenceBody>,
    #[serde(rename = "unlinkedSources")]
    unlinked_sources: Vec<SourceBody>,
}

impl From<ReportRecord> for ReportBody {
    fn from(record: ReportRecord) -> Self {
        Self {
            execution: record.execution,
            outcome_only: record.outcome_only,
            run_id: record.run_id,
            generated_at: timestamp(Utc::now()),
            objective: record.objective,
            findings: record.findings.into_iter().map(FindingBody::from).collect(),
            evidence: record.evidence.into_iter().map(EventBody::from).collect(),
            candidates: record.candidates.into_iter().map(CandidateBody::from).collect(),
            assessments: record.assessments.into_iter().map(AssessmentBody::from).collect(),
            external_evidence: record
                .external_evidence
                .into_iter()
                .map(ExternalEvidenceBody::from)
                .collect(),
            unlinked_sources: record.unlinked_sources.into_iter().map(SourceBody::from).collect(),
        }
    }
}

#[derive(Deserialize)]
pub struct RegisterContextRequest {
    #[serde(rename = "requestId")]
    request_id: String,
    #[serde(rename = "engineReleaseId", default)]
    engine_release_id: Option<i64>,
    #[serde(rename = "profileVersionId", default)]
    profile_version_id: Option<i64>,
    #[serde(rename = "knowledgeConnectionId", default)]
    knowledge_connection_id: Option<i64>,
}

#[derive(Deserialize)]
pub struct CreateCandidateRequest {
    #[serde(rename = "requestId")]
    request_id: String,
    kind: String,
    target: Value,
    #[serde(rename = "impactState")]
    impact_state: String,
    rationale: String,
}

#[derive(Deserialize)]
pub struct UpdateCandidateRequest {
    revision: i32,
    target: Value,
    #[serde(rename = "impactState")]
    impact_state: String,
    rationale: String,
}

#[derive(Deserialize)]
pub struct PutAssessmentRequest {
    #[serde(rename = "requestId")]
    request_id: String,
    #[serde(default)]
    revision: Option<i32>,
    #[serde(rename = "candidateId", default)]
    candidate_id: Option<i64>,
    state: String,
    #[serde(default)]
    note: String,
}

async fn authorize(state: &AppState, project_id: &str) -> Result<(), ApiError> {
    support::authorize_run(state, project_id, &support::INVESTIGATOR_ROLES).await
}

pub async fn register_context(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
    support::JsonBody(request): support::JsonBody<RegisterContextRequest>,
) -> Result<(StatusCode, Json<RunContextBody>), ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_positive(run_id, "Run ID")?;
    for value in [
        request.engine_release_id,
        request.profile_version_id,
        request.knowledge_connection_id,
    ] {
        if let Some(id) = value {
            validate_positive(id, "参照する ID")?;
        }
    }
    authorize(&state, &query.project_id).await?;
    let request_hash = support::content_hash(&json!({
        "engineReleaseId": request.engine_release_id,
        "profileVersionId": request.profile_version_id,
        "knowledgeConnectionId": request.knowledge_connection_id,
    }));
    match state
        .store
        .register_context(
            &query.project_id,
            run_id,
            &request.request_id,
            &request_hash,
            request.engine_release_id,
            request.profile_version_id,
            request.knowledge_connection_id,
        )
        .await?
    {
        ContextOutcome::Created(record) => Ok((StatusCode::CREATED, Json(RunContextBody::from(record)))),
        ContextOutcome::Existing(record) => Ok((StatusCode::OK, Json(RunContextBody::from(record)))),
        ContextOutcome::Conflict => Err(support::request_conflict(
            "この Run には既に文脈が登録されているか、同じ requestId で異なる内容が送信されました。",
        )),
        ContextOutcome::Missing => Err(support::not_found("Run が見つかりません。")),
        ContextOutcome::UnknownReference => Err(support::not_found("指定された版または接続が見つかりません。")),
    }
}

pub async fn list_candidates(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<Vec<CandidateBody>>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_positive(run_id, "Run ID")?;
    support::authorize_run(&state, &query.project_id, &support::READ_ROLES).await?;
    let Some(candidates) = state.store.list_candidates(&query.project_id, run_id).await? else {
        return Err(support::not_found("Run が見つかりません。"));
    };
    Ok(Json(candidates.into_iter().map(CandidateBody::from).collect()))
}

pub async fn create_candidate(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
    support::JsonBody(request): support::JsonBody<CreateCandidateRequest>,
) -> Result<(StatusCode, Json<CandidateBody>), ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_positive(run_id, "Run ID")?;
    support::validate_choice(&request.kind, &CANDIDATE_KINDS, "kind")?;
    support::validate_object(&request.target, "target")?;
    support::validate_choice(&request.impact_state, &IMPACT_STATES, "impactState")?;
    support::validate_required_text(&request.rationale, 2000, "rationale")?;
    authorize(&state, &query.project_id).await?;
    let request_hash = support::content_hash(&json!({
        "kind": request.kind,
        "target": request.target,
        "impactState": request.impact_state,
        "rationale": request.rationale,
    }));
    match state
        .store
        .create_candidate(
            &query.project_id,
            run_id,
            &request.request_id,
            &request_hash,
            &request.kind,
            &request.target,
            &request.impact_state,
            &request.rationale,
        )
        .await?
    {
        CandidateOutcome::Created(record) => Ok((StatusCode::CREATED, Json(CandidateBody::from(record)))),
        CandidateOutcome::Existing(record) => Ok((StatusCode::OK, Json(CandidateBody::from(record)))),
        CandidateOutcome::Conflict => {
            Err(support::request_conflict("同じ requestId で異なる内容が送信されました。"))
        }
        CandidateOutcome::Missing => Err(support::not_found("Run が見つかりません。")),
    }
}

pub async fn update_candidate(
    State(state): State<AppState>,
    Path((run_id, candidate_id)): Path<(i64, i64)>,
    Query(query): Query<ProjectQuery>,
    support::JsonBody(request): support::JsonBody<UpdateCandidateRequest>,
) -> Result<Json<CandidateBody>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_positive(run_id, "Run ID")?;
    validate_positive(candidate_id, "候補 ID")?;
    support::validate_revision(request.revision)?;
    support::validate_object(&request.target, "target")?;
    support::validate_choice(&request.impact_state, &IMPACT_STATES, "impactState")?;
    support::validate_required_text(&request.rationale, 2000, "rationale")?;
    authorize(&state, &query.project_id).await?;
    match state
        .store
        .update_candidate(
            &query.project_id,
            run_id,
            candidate_id,
            request.revision,
            &request.target,
            &request.impact_state,
            &request.rationale,
        )
        .await?
    {
        CandidatePatchOutcome::Updated(record) => Ok(Json(CandidateBody::from(record))),
        CandidatePatchOutcome::Conflict => Err(support::revision_conflict()),
        CandidatePatchOutcome::Missing => Err(support::not_found("候補が見つかりません。")),
    }
}

pub async fn list_assessments(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<Vec<AssessmentBody>>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_positive(run_id, "Run ID")?;
    support::authorize_run(&state, &query.project_id, &support::READ_ROLES).await?;
    let Some(assessments) = state.store.list_assessments(&query.project_id, run_id).await? else {
        return Err(support::not_found("Run が見つかりません。"));
    };
    Ok(Json(assessments.into_iter().map(AssessmentBody::from).collect()))
}

pub async fn put_assessment(
    State(state): State<AppState>,
    Path((run_id, process_key)): Path<(i64, String)>,
    Query(query): Query<ProjectQuery>,
    support::JsonBody(request): support::JsonBody<PutAssessmentRequest>,
) -> Result<Json<AssessmentBody>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_positive(run_id, "Run ID")?;
    support::validate_required_text(&process_key, 120, "processKey")?;
    support::validate_choice(&request.state, &ASSESSMENT_STATES, "state")?;
    support::validate_optional_text(Some(&request.note), 2000, "note")?;
    if let Some(revision) = request.revision {
        support::validate_revision(revision)?;
    }
    if let Some(candidate_id) = request.candidate_id {
        validate_positive(candidate_id, "candidateId")?;
    }
    authorize(&state, &query.project_id).await?;
    let request_hash = support::content_hash(&json!({
        "processKey": process_key,
        "revision": request.revision,
        "candidateId": request.candidate_id,
        "state": request.state,
        "note": request.note,
    }));
    match state
        .store
        .put_assessment(
            &query.project_id,
            run_id,
            &process_key,
            &request.request_id,
            &request_hash,
            request.revision,
            request.candidate_id,
            &request.state,
            &request.note,
        )
        .await?
    {
        AssessmentOutcome::Saved(record) | AssessmentOutcome::Existing(record) => {
            Ok(Json(AssessmentBody::from(record)))
        }
        AssessmentOutcome::Conflict => {
            Err(support::request_conflict("同じ requestId で異なる内容が送信されました。"))
        }
        AssessmentOutcome::RevisionConflict => Err(support::revision_conflict()),
        AssessmentOutcome::Missing => Err(support::not_found("Run または候補が見つかりません。")),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportQuery {
    project_id: String,
    execution_id: Option<i64>,
}

pub async fn get_report(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ReportQuery>,
) -> Result<Json<ReportBody>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    validate_positive(run_id, "Run ID")?;
    if let Some(id) = query.execution_id { validate_positive(id, "実行 ID")?; }
    authorize(&state, &query.project_id).await?;
    match state.store.run_report(&query.project_id, run_id, query.execution_id).await? {
        ReportOutcome::Ready(record) => Ok(Json(ReportBody::from(record))),
        ReportOutcome::Missing => Err(support::not_found("Run または実行が見つかりません。")),
        ReportOutcome::Unconfirmed => Err(support::invalid_transition(
            "対象の実行が終了していないか、確認待ちの所見があるため、報告を作成できません。",
        )),
    }
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/api/runs/{id}/context", post(register_context))
        .route(
            "/api/runs/{id}/candidates",
            get(list_candidates).post(create_candidate),
        )
        .route("/api/runs/{id}/candidates/{candidate_id}", axum::routing::patch(update_candidate))
        .route("/api/runs/{id}/assessments", get(list_assessments))
        .route("/api/runs/{id}/assessments/{process_key}", axum::routing::put(put_assessment))
        .route("/api/runs/{id}/report", get(get_report))
}
