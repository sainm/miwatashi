use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::Deserialize;

use super::execution_store::{FindingOutcome, FindingPatch};
use super::execution::FindingBody;
use super::{ApiError, AppState, ProjectQuery, validate_identifier, validate_positive};
use crate::runtime::Target;

#[derive(Deserialize)]
pub struct PatchFindingRequest {
    revision: i32,
    rationale: String,
    #[serde(rename = "impactState")]
    impact_state: String,
    target: Target,
    #[serde(rename = "openQuestions")]
    open_questions: Vec<String>,
    #[serde(rename = "evidenceSequences")]
    evidence_sequences: Vec<i32>,
}

#[derive(Deserialize)]
pub struct ConfirmFindingRequest {
    revision: i32,
    #[serde(rename = "requestId")]
    request_id: String,
}

pub async fn patch_finding(
    State(state): State<AppState>,
    Path((run_id, finding_id)): Path<(i64, i64)>,
    Query(query): Query<ProjectQuery>,
    Json(request): Json<PatchFindingRequest>,
) -> Result<Json<FindingBody>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::INVESTIGATOR_ROLES).await?;
    validate_positive(run_id, "Run ID")?;
    validate_positive(finding_id, "所見 ID")?;
    validate_positive(i64::from(request.revision), "revision")?;
    let patch = FindingPatch {
        revision: request.revision,
        rationale: request.rationale,
        impact_state: request.impact_state,
        target: request.target,
        open_questions: request.open_questions,
        evidence_sequences: request.evidence_sequences,
    };
    match state
        .store
        .patch_finding(&query.project_id, run_id, finding_id, &patch)
        .await?
    {
        FindingOutcome::Updated(record) | FindingOutcome::Existing(record) => Ok(Json(FindingBody::from(record))),
        FindingOutcome::Missing => Err(ApiError::not_found("所見が見つかりません。")),
        FindingOutcome::Conflict => {
            Err(ApiError::conflict("所見が更新されました。最新の内容を確認してください。").with_code("revision_conflict"))
        }
        FindingOutcome::Confirmed => {
            Err(ApiError::conflict("確認済みの所見は修正できません。").with_code("finding_confirmed"))
        }
        FindingOutcome::Rejected => {
            Err(ApiError::unprocessable("所見の内容または根拠の条件を満たしていません。").with_code("evidence_required"))
        }
    }
}

pub async fn confirm_finding(
    State(state): State<AppState>,
    Path((run_id, finding_id)): Path<(i64, i64)>,
    Query(query): Query<ProjectQuery>,
    Json(request): Json<ConfirmFindingRequest>,
) -> Result<Json<FindingBody>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::INVESTIGATOR_ROLES).await?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_positive(run_id, "Run ID")?;
    validate_positive(finding_id, "所見 ID")?;
    validate_positive(i64::from(request.revision), "revision")?;
    match state
        .store
        .confirm_finding(&query.project_id, run_id, finding_id, request.revision, &request.request_id)
        .await?
    {
        FindingOutcome::Updated(record) | FindingOutcome::Existing(record) => Ok(Json(FindingBody::from(record))),
        FindingOutcome::Missing => Err(ApiError::not_found("所見が見つかりません。")),
        FindingOutcome::Conflict | FindingOutcome::Confirmed => {
            Err(ApiError::conflict("所見が更新されました。最新の内容を確認してください。").with_code("revision_conflict"))
        }
        FindingOutcome::Rejected => {
            Err(ApiError::unprocessable("確認に必要な根拠または未確認事項が不足しています。").with_code("evidence_required"))
        }
    }
}
