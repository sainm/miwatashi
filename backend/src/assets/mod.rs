mod models;
mod store;
mod trial;
mod validate;
mod worker;

pub use worker::spawn_worker;
pub(crate) use worker::recover_interrupted;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use serde_json::{Value, json};

use crate::runs::{ApiError, AppState};
use crate::support::{
    AUTHOR_ROLES, JsonBody, READ_ROLES, authorize_run, canonical, content_hash, invalid_input,
    invalid_transition, not_found, parse_id, request_conflict, revision_conflict, validate_choice, validate_identifier,
    validate_object, validate_required_text, validate_revision,
};
use models::{
    AssetBody, AssetListQuery, AssetReleaseBody, AssetSuggestionBody, AssetTrialBody, AssetValidationBody,
    CreateAssetReleaseRequest, CreateAssetRequest, SuggestAssetRequest, TrialAssetRequest, UpdateAssetRequest,
    ValidateAssetRequest,
};
use store::{
    AssetOutcome, AssetPatchOutcome, ReleaseOutcome, SuggestionOutcome, TrialOutcome, ValidationOutcome,
};
use validate::ASSET_KINDS;

const MAX_DRAFT_BYTES: usize = 262_144;
const MAX_DEPENDENCIES: usize = 100;
const MAX_RUNTIME_PROFILE_CHARS: usize = 100;
const MAX_INPUT_CHARS: usize = 4000;
const MAX_INSTRUCTION_CHARS: usize = 4000;

fn stale_validation() -> ApiError {
    ApiError::unprocessable("現在の草案に対応する検証結果がありません。検証をやり直してください。")
        .with_code("stale_validation")
}

fn validate_draft(draft: &Value) -> Result<(), ApiError> {
    validate_object(draft, "draft")?;
    if canonical(draft).len() > MAX_DRAFT_BYTES {
        return Err(invalid_input("草案は 256 KiB 以下にしてください。"));
    }
    Ok(())
}

async fn list_assets(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Query(query): Query<AssetListQuery>,
) -> Result<Json<Vec<AssetBody>>, ApiError> {
    validate_identifier(&project_id, "projectId")?;
    if let Some(kind) = query.kind.as_deref() {
        validate_choice(kind, &ASSET_KINDS, "kind")?;
    }
    authorize_run(&state, &project_id, &READ_ROLES).await?;
    let assets = store::list_assets(state.store.pool(), &project_id, query.kind.as_deref()).await?;
    Ok(Json(assets.into_iter().map(AssetBody::from).collect()))
}

async fn create_asset(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    JsonBody(request): JsonBody<CreateAssetRequest>,
) -> Result<(StatusCode, Json<AssetBody>), ApiError> {
    validate_identifier(&project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_choice(&request.kind, &ASSET_KINDS, "kind")?;
    validate_required_text(&request.name, 160, "name")?;
    validate_draft(&request.draft)?;
    authorize_run(&state, &project_id, &AUTHOR_ROLES).await?;
    let request_hash = content_hash(&json!({
        "kind": request.kind,
        "name": request.name,
        "draft": request.draft,
    }));
    match store::create_asset(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        &request.request_id,
        &request_hash,
        &request.kind,
        &request.name,
        &request.draft,
    )
    .await?
    {
        AssetOutcome::Created(record) => Ok((StatusCode::CREATED, Json(AssetBody::from(record)))),
        AssetOutcome::Existing(record) => Ok((StatusCode::OK, Json(AssetBody::from(record)))),
        AssetOutcome::Conflict => Err(request_conflict(
            "同じ種類・名前の資産が既に存在するか、同じ requestId で異なる内容が送信されました。",
        )),
    }
}

async fn get_asset(
    State(state): State<AppState>,
    Path((project_id, asset_id)): Path<(String, String)>,
) -> Result<Json<AssetBody>, ApiError> {
    validate_identifier(&project_id, "projectId")?;
    let asset_id = parse_id(&asset_id, "assetId")?;
    authorize_run(&state, &project_id, &READ_ROLES).await?;
    match store::get_asset(state.store.pool(), &project_id, asset_id).await? {
        Some(record) => Ok(Json(AssetBody::from(record))),
        None => Err(not_found("資産が見つかりません。")),
    }
}

async fn patch_asset(
    State(state): State<AppState>,
    Path((project_id, asset_id)): Path<(String, String)>,
    JsonBody(request): JsonBody<UpdateAssetRequest>,
) -> Result<Json<AssetBody>, ApiError> {
    validate_identifier(&project_id, "projectId")?;
    let asset_id = parse_id(&asset_id, "assetId")?;
    validate_revision(request.revision)?;
    validate_draft(&request.draft)?;
    authorize_run(&state, &project_id, &AUTHOR_ROLES).await?;
    match store::patch_asset(
        state.store.pool(),
        &project_id,
        asset_id,
        request.revision,
        &request.draft,
    )
    .await?
    {
        AssetPatchOutcome::Updated(record) => Ok(Json(AssetBody::from(record))),
        AssetPatchOutcome::Conflict => Err(revision_conflict()),
        AssetPatchOutcome::Missing => Err(not_found("資産が見つかりません。")),
    }
}

async fn validate_asset(
    State(state): State<AppState>,
    Path((project_id, asset_id)): Path<(String, String)>,
    JsonBody(request): JsonBody<ValidateAssetRequest>,
) -> Result<Json<AssetValidationBody>, ApiError> {
    validate_identifier(&project_id, "projectId")?;
    let asset_id = parse_id(&asset_id, "assetId")?;
    validate_revision(request.revision)?;
    authorize_run(&state, &project_id, &AUTHOR_ROLES).await?;
    match store::create_validation(state.store.pool(), &project_id, asset_id, request.revision).await? {
        ValidationOutcome::Saved(record) => Ok(Json(AssetValidationBody::from(record))),
        ValidationOutcome::Conflict => Err(revision_conflict()),
        ValidationOutcome::Missing => Err(not_found("資産が見つかりません。")),
    }
}

async fn trial_asset(
    State(state): State<AppState>,
    Path((project_id, asset_id)): Path<(String, String)>,
    JsonBody(request): JsonBody<TrialAssetRequest>,
) -> Result<Json<AssetTrialBody>, ApiError> {
    validate_identifier(&project_id, "projectId")?;
    let asset_id = parse_id(&asset_id, "assetId")?;
    validate_revision(request.revision)?;
    validate_required_text(&request.runtime_profile, MAX_RUNTIME_PROFILE_CHARS, "runtimeProfile")?;
    validate_required_text(&request.input, MAX_INPUT_CHARS, "input")?;
    authorize_run(&state, &project_id, &AUTHOR_ROLES).await?;
    // 試行は草案に対して行う。版がずれていれば実行せずに衝突として返す。
    let Some(asset) = store::get_asset(state.store.pool(), &project_id, asset_id).await? else {
        return Err(not_found("資産が見つかりません。"));
    };
    if asset.revision != request.revision {
        return Err(revision_conflict());
    }
    if request.include_read_only_mcp {
        if asset.kind != "agent" {
            return Err(invalid_input("読み取り専用 MCP の組合せ試行は Agent のみです。"));
        }
        // The trial must not expose a runtime capability to an author who
        // cannot make the corresponding read-only request from a Run.
        authorize_run(&state, &project_id, &crate::support::INVESTIGATOR_ROLES).await?;
    }
    let report = match (&*asset.kind, state.adapter.as_ref()) {
        ("skill" | "agent", Some(adapter)) if adapter.mode() == "connected" => {
            trial::run_model(adapter, state.store.pool(), &project_id, &asset.kind, &asset.draft, &request.input, &request.runtime_profile, request.include_read_only_mcp).await
        }
        _ => trial::run(&asset.kind, &asset.draft, &request.input, &request.runtime_profile).await,
    };
    match store::save_trial(
        state.store.pool(),
        &project_id,
        asset_id,
        request.revision,
        &request.runtime_profile,
        report.result,
        &report.detail,
    )
    .await?
    {
        TrialOutcome::Saved(record) => Ok(Json(AssetTrialBody::from(record))),
        TrialOutcome::Conflict => Err(revision_conflict()),
        TrialOutcome::Missing => Err(not_found("資産が見つかりません。")),
    }
}

async fn list_asset_releases(
    State(state): State<AppState>,
    Path((project_id, asset_id)): Path<(String, String)>,
) -> Result<Json<Vec<AssetReleaseBody>>, ApiError> {
    validate_identifier(&project_id, "projectId")?;
    let asset_id = parse_id(&asset_id, "assetId")?;
    authorize_run(&state, &project_id, &READ_ROLES).await?;
    match store::list_releases(state.store.pool(), &project_id, asset_id).await? {
        Some(records) => Ok(Json(records.into_iter().map(AssetReleaseBody::from).collect())),
        None => Err(not_found("資産が見つかりません。")),
    }
}

async fn create_asset_release(
    State(state): State<AppState>,
    Path((project_id, asset_id)): Path<(String, String)>,
    JsonBody(request): JsonBody<CreateAssetReleaseRequest>,
) -> Result<(StatusCode, Json<AssetReleaseBody>), ApiError> {
    validate_identifier(&project_id, "projectId")?;
    let asset_id = parse_id(&asset_id, "assetId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_revision(request.revision)?;
    if request.dependency_ids.len() > MAX_DEPENDENCIES {
        return Err(invalid_input(format!(
            "依存する資産版は {MAX_DEPENDENCIES} 件以内で指定してください。"
        )));
    }
    if request.dependency_ids.iter().any(|id| *id < 1) {
        return Err(invalid_input("依存する資産版は正の整数で指定してください。"));
    }
    authorize_run(&state, &project_id, &AUTHOR_ROLES).await?;
    let request_hash = content_hash(&json!({
        "revision": request.revision,
        "dependencyIds": request.dependency_ids,
    }));
    match store::create_release(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        asset_id,
        &request.request_id,
        &request_hash,
        request.revision,
        &request.dependency_ids,
    )
    .await?
    {
        ReleaseOutcome::Created(record) | ReleaseOutcome::Existing(record) => {
            Ok((StatusCode::CREATED, Json(AssetReleaseBody::from(record))))
        }
        ReleaseOutcome::Conflict => Err(request_conflict("同じ requestId で異なる内容が送信されました。")),
        ReleaseOutcome::RevisionConflict => Err(revision_conflict()),
        ReleaseOutcome::Missing => Err(not_found("資産が見つかりません。")),
        ReleaseOutcome::StaleValidation => Err(stale_validation()),
        ReleaseOutcome::TrialRequired => Err(invalid_transition(
            "この草案で成功した隔離試行がありません。試行を通してから公開してください。",
        )),
        ReleaseOutcome::UnknownDependency => Err(not_found("指定された依存資産版が見つかりません。")),
    }
}

async fn suggest_asset(
    State(state): State<AppState>,
    Path((project_id, asset_id)): Path<(String, String)>,
    JsonBody(request): JsonBody<SuggestAssetRequest>,
) -> Result<(StatusCode, Json<AssetSuggestionBody>), ApiError> {
    validate_identifier(&project_id, "projectId")?;
    let asset_id = parse_id(&asset_id, "assetId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_revision(request.base_revision)?;
    validate_required_text(&request.instruction, MAX_INSTRUCTION_CHARS, "instruction")?;
    authorize_run(&state, &project_id, &AUTHOR_ROLES).await?;
    let request_hash = content_hash(&json!({
        "baseRevision": request.base_revision,
        "instruction": request.instruction,
    }));
    let configured = state.adapter.as_ref().is_some_and(|adapter| adapter.mode() == "connected");
    match store::create_suggestion(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        asset_id,
        &request.request_id,
        &request_hash,
        request.base_revision,
        if configured { "queued" } else { "failed" },
        (!configured).then_some("runtime_unconfigured"),
        &request.instruction,
    )
    .await?
    {
        SuggestionOutcome::Created(record) | SuggestionOutcome::Existing(record) => {
            Ok((StatusCode::ACCEPTED, Json(AssetSuggestionBody::from(record))))
        }
        SuggestionOutcome::Conflict => Err(request_conflict("同じ requestId で異なる内容が送信されました。")),
        SuggestionOutcome::RevisionConflict => Err(revision_conflict()),
        SuggestionOutcome::Missing => Err(not_found("資産が見つかりません。")),
    }
}

async fn get_asset_suggestion(
    State(state): State<AppState>,
    Path((project_id, asset_id, suggestion_id)): Path<(String, String, String)>,
) -> Result<Json<AssetSuggestionBody>, ApiError> {
    validate_identifier(&project_id, "projectId")?;
    let asset_id = parse_id(&asset_id, "assetId")?;
    let suggestion_id = parse_id(&suggestion_id, "suggestionId")?;
    authorize_run(&state, &project_id, &READ_ROLES).await?;
    match store::get_suggestion(state.store.pool(), &project_id, asset_id, suggestion_id).await? {
        Some(record) => Ok(Json(AssetSuggestionBody::from(record))),
        None => Err(not_found("草案生成が見つかりません。")),
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/projects/{projectId}/assets", get(list_assets).post(create_asset))
        .route(
            "/api/projects/{projectId}/assets/{assetId}",
            get(get_asset).patch(patch_asset),
        )
        .route(
            "/api/projects/{projectId}/assets/{assetId}/validations",
            post(validate_asset),
        )
        .route("/api/projects/{projectId}/assets/{assetId}/trials", post(trial_asset))
        .route(
            "/api/projects/{projectId}/assets/{assetId}/releases",
            get(list_asset_releases).post(create_asset_release),
        )
        .route(
            "/api/projects/{projectId}/assets/{assetId}/suggestions",
            post(suggest_asset),
        )
        .route(
            "/api/projects/{projectId}/assets/{assetId}/suggestions/{suggestionId}",
            get(get_asset_suggestion),
        )
        .with_state(state)
}
