mod draft;
mod models;
mod store;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use serde_json::{Value, json};

use crate::runs::{ApiError, AppState};
use crate::support::{
    AUTHOR_ROLES, JsonBody, READ_ROLES, REVIEWER_ROLES, SUBJECT_ID, authorize_run, canonical, content_hash,
    invalid_input, invalid_transition, not_found, parse_id, request_conflict, revision_conflict, validate_choice,
    validate_identifier, validate_object, validate_optional_text, validate_required_text, validate_revision,
};
use models::{
    CreateMarketPackageRequest, CreateMarketSubmissionRequest, DecideMarketSubmissionRequest, MarketPackageBody,
    MarketReleaseBody, MarketReleaseQuery, MarketSubmissionBody,
};
use store::{DecisionOutcome, PackageOutcome, SubmissionOutcome};

const MAX_DRAFT_BYTES: usize = 262_144;
const MAX_NAME_CHARS: usize = 160;
const MAX_CATEGORY_CHARS: usize = 100;
const MAX_SEMVER_CHARS: usize = 40;
const MAX_COMMENT_CHARS: usize = 2000;
const MAX_QUERY_CHARS: usize = 120;
const DECISIONS: [&str; 2] = ["approved", "returned"];

fn validate_draft(draft: &Value) -> Result<(), ApiError> {
    validate_object(draft, "draft")?;
    if canonical(draft).len() > MAX_DRAFT_BYTES {
        return Err(invalid_input("草案は 256 KiB 以下にしてください。"));
    }
    Ok(())
}

async fn list_market_packages(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<MarketPackageBody>>, ApiError> {
    validate_identifier(&project_id, "projectId")?;
    authorize_run(&state, &project_id, &READ_ROLES).await?;
    let packages = store::list_packages(state.store.pool(), &project_id).await?;
    Ok(Json(packages.into_iter().map(MarketPackageBody::from).collect()))
}

async fn create_market_package(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    JsonBody(request): JsonBody<CreateMarketPackageRequest>,
) -> Result<(StatusCode, Json<MarketPackageBody>), ApiError> {
    validate_identifier(&project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_required_text(&request.name, MAX_NAME_CHARS, "name")?;
    validate_required_text(&request.category, MAX_CATEGORY_CHARS, "category")?;
    validate_required_text(&request.semver, MAX_SEMVER_CHARS, "semver")?;
    validate_draft(&request.draft)?;
    authorize_run(&state, &project_id, &AUTHOR_ROLES).await?;
    let request_hash = content_hash(&json!({
        "name": request.name,
        "category": request.category,
        "semver": request.semver,
        "draft": request.draft,
    }));
    match store::create_package(
        state.store.pool(),
        SUBJECT_ID,
        &project_id,
        &request.request_id,
        &request_hash,
        &request.name,
        &request.category,
        &request.semver,
        &request.draft,
    )
    .await?
    {
        PackageOutcome::Created(record) => Ok((StatusCode::CREATED, Json(MarketPackageBody::from(record)))),
        PackageOutcome::Existing(record) => Ok((StatusCode::OK, Json(MarketPackageBody::from(record)))),
        PackageOutcome::Conflict => Err(request_conflict(
            "同じ名前・バージョンのパッケージが既に存在するか、同じ requestId で異なる内容が送信されました。",
        )),
    }
}

async fn create_market_submission(
    State(state): State<AppState>,
    Path((project_id, package_id)): Path<(String, String)>,
    JsonBody(request): JsonBody<CreateMarketSubmissionRequest>,
) -> Result<(StatusCode, Json<MarketSubmissionBody>), ApiError> {
    validate_identifier(&project_id, "projectId")?;
    let package_id = parse_id(&package_id, "packageId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_revision(request.revision)?;
    authorize_run(&state, &project_id, &AUTHOR_ROLES).await?;
    let request_hash = content_hash(&json!({
        "packageId": package_id,
        "revision": request.revision,
    }));
    match store::create_submission(
        state.store.pool(),
        SUBJECT_ID,
        &project_id,
        package_id,
        &request.request_id,
        &request_hash,
        request.revision,
    )
    .await?
    {
        SubmissionOutcome::Created(record) => Ok((StatusCode::CREATED, Json(MarketSubmissionBody::from(record)))),
        SubmissionOutcome::Existing(record) => Ok((StatusCode::OK, Json(MarketSubmissionBody::from(record)))),
        SubmissionOutcome::Conflict => Err(request_conflict("同じ requestId で異なる内容が送信されました。")),
        SubmissionOutcome::RevisionConflict => Err(revision_conflict()),
        SubmissionOutcome::Missing => Err(not_found("パッケージが見つかりません。")),
        SubmissionOutcome::InvalidDraft(problems) => Err(invalid_input(problems.join(" "))),
        SubmissionOutcome::OpenSubmission => Err(request_conflict(
            "このパッケージは申請中または公開済みです。追加の出品は新しいバージョンで作成してください。",
        )),
        SubmissionOutcome::Duplicate => Err(request_conflict(
            "同じ revision・同じ内容で申請済みです。差し戻し後の再申請は新しいバージョンのパッケージを作成してください。",
        )),
    }
}

async fn decide_market_submission(
    State(state): State<AppState>,
    Path((project_id, submission_id)): Path<(String, String)>,
    JsonBody(request): JsonBody<DecideMarketSubmissionRequest>,
) -> Result<Json<MarketSubmissionBody>, ApiError> {
    validate_identifier(&project_id, "projectId")?;
    let submission_id = parse_id(&submission_id, "submissionId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_choice(&request.decision, &DECISIONS, "decision")?;
    validate_optional_text(request.comment.as_deref(), MAX_COMMENT_CHARS, "comment")?;
    authorize_run(&state, &project_id, &REVIEWER_ROLES).await?;
    let request_hash = content_hash(&json!({
        "submissionId": submission_id,
        "decision": request.decision,
        "comment": request.comment,
    }));
    match store::decide_submission(
        state.store.pool(),
        SUBJECT_ID,
        &project_id,
        submission_id,
        &request.request_id,
        &request_hash,
        &request.decision,
        request.comment.as_deref(),
    )
    .await?
    {
        DecisionOutcome::Decided(record) | DecisionOutcome::Existing(record) => {
            Ok(Json(MarketSubmissionBody::from(record)))
        }
        DecisionOutcome::Conflict => Err(request_conflict("同じ requestId で異なる内容が送信されました。")),
        DecisionOutcome::Missing => Err(not_found("申請が見つかりません。")),
        DecisionOutcome::AlreadyDecided => Err(invalid_transition("この申請は既に審査済みです。")),
        DecisionOutcome::DraftChanged => Err(invalid_transition(
            "申請後に草案が変わっています。申請し直してください。",
        )),
        DecisionOutcome::UnresolvedAssets => Err(invalid_transition(
            "承認対象の収録版を解決できません。公開版の構成を確認してください。",
        )),
    }
}

async fn list_market_releases(
    State(state): State<AppState>,
    Query(query): Query<MarketReleaseQuery>,
) -> Result<Json<Vec<MarketReleaseBody>>, ApiError> {
    validate_optional_text(query.category.as_deref(), MAX_CATEGORY_CHARS, "category")?;
    validate_optional_text(query.q.as_deref(), MAX_QUERY_CHARS, "q")?;
    let releases = store::list_releases(state.store.pool(), query.category.as_deref(), query.q.as_deref()).await?;
    Ok(Json(releases.into_iter().map(MarketReleaseBody::from).collect()))
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route(
            "/api/projects/{projectId}/market/packages",
            get(list_market_packages).post(create_market_package),
        )
        .route(
            "/api/projects/{projectId}/market/packages/{packageId}/submissions",
            post(create_market_submission),
        )
        .route(
            "/api/projects/{projectId}/market/submissions/{submissionId}/decision",
            post(decide_market_submission),
        )
        .route("/api/market/releases", get(list_market_releases))
        .with_state(state)
}
