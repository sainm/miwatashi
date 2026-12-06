mod error;
pub(crate) mod hash;
mod models;
mod quality_gate;
pub(crate) mod store;
mod validate;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{FromRequest, Path, Request, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::runs::{ApiError, AppState};
use error::RegistryError;
use models::{
    AddProjectMemberRequest, CreateEngineRequest, CreateProfileRequest, CreateProfileVersionRequest,
    CreateProjectRequest, CreateReleaseRequest, EngineBody, ProfileBody, ProfileVersionBody, ProjectBody,
    ProjectMemberBody, ReleaseBody, SettingsBody, UpdateEngineRequest, UpdateProjectRequest, UpdateSettingsRequest,
    ValidateRevisionRequest, ValidationBody,
};
use store::{
    EngineOutcome, EnginePatchOutcome, MemberOutcome, ProfileOutcome, ProfileVersionOutcome, ProjectOutcome,
    ReleaseOutcome, SettingsOutcome, SettingsPatch, ValidationOutcome,
};

const MAX_NAME_CHARS: usize = 160;
const MAX_KEY_CHARS: usize = 100;
const MAX_SUBJECT_CHARS: usize = 100;
const MAX_DRAFT_BYTES: usize = 262_144;
const MAX_CONTENT_BYTES: usize = 262_144;
const MAX_ASSET_VERSIONS: usize = 100;
const READ_ROLES: [&str; 5] = ["reader", "investigator", "author", "reviewer", "admin"];
const AUTHOR_ROLES: [&str; 1] = ["author"];
const ADMIN_ROLES: [&str; 1] = ["admin"];
const MEMBER_ROLES: [&str; 5] = ["reader", "investigator", "author", "reviewer", "admin"];

pub struct JsonBody<T>(pub T);

impl<T, S> FromRequest<S> for JsonBody<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = RegistryError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let bytes = Bytes::from_request(request, state)
            .await
            .map_err(|_| invalid_input("リクエストの形式が不正です。"))?;
        let value = serde_json::from_slice(&bytes).map_err(|_| invalid_input("リクエストの形式が不正です。"))?;
        Ok(Self(value))
    }
}

fn invalid_input(message: impl Into<String>) -> RegistryError {
    ApiError::bad_request(message).with_code("invalid_input").into()
}

fn not_found(message: impl Into<String>) -> RegistryError {
    ApiError::not_found(message).with_code("not_found").into()
}

fn revision_conflict() -> RegistryError {
    ApiError::conflict("対象が更新されました。最新の内容を確認してください。")
        .with_code("revision_conflict")
        .into()
}

fn stale_validation() -> RegistryError {
    ApiError::unprocessable("現在の草案に対応する検証結果がありません。検証をやり直してください。")
        .with_code("stale_validation")
        .into()
}

fn validate_identifier(value: &str, label: &str) -> Result<(), RegistryError> {
    let valid = !value.is_empty()
        && value.len() <= 100
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if valid {
        Ok(())
    } else {
        Err(invalid_input(format!(
            "{label} は 1～100 バイトの英数字、_、- で指定してください。"
        )))
    }
}

fn parse_id(value: &str, label: &str) -> Result<i64, RegistryError> {
    match value.parse::<i64>() {
        Ok(parsed) if parsed > 0 => Ok(parsed),
        _ => Err(invalid_input(format!("{label} は正の整数で指定してください。"))),
    }
}

fn validate_revision(revision: i32) -> Result<(), RegistryError> {
    if revision > 0 {
        Ok(())
    } else {
        Err(invalid_input("revision は正の整数で指定してください。"))
    }
}

fn validate_choice(value: &str, allowed: &[&str], label: &str) -> Result<(), RegistryError> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        Err(invalid_input(format!(
            "{label} は {} のいずれかで指定してください。",
            allowed.join("、")
        )))
    }
}

fn validate_subject(value: &str) -> Result<(), RegistryError> {
    if value.trim().is_empty() {
        return Err(invalid_input("subjectId を指定してください。"));
    }
    if value.chars().count() > MAX_SUBJECT_CHARS {
        return Err(invalid_input(format!(
            "subjectId は {MAX_SUBJECT_CHARS} 文字以内で指定してください。"
        )));
    }
    Ok(())
}

fn validate_key(value: &str) -> Result<(), RegistryError> {
    if value.trim().is_empty() {
        return Err(invalid_input("key を指定してください。"));
    }
    if value.chars().count() > MAX_KEY_CHARS {
        return Err(invalid_input(format!("key は {MAX_KEY_CHARS} 文字以内で指定してください。")));
    }
    Ok(())
}

fn validate_content(content: &Value) -> Result<(), RegistryError> {
    if !content.is_object() {
        return Err(invalid_input("content はオブジェクトで指定してください。"));
    }
    if hash::canonical(content).len() > MAX_CONTENT_BYTES {
        return Err(invalid_input("content は 256 KiB 以下にしてください。"));
    }
    Ok(())
}

fn validate_name(name: &str) -> Result<(), RegistryError> {
    if name.trim().is_empty() {
        return Err(invalid_input("名前を指定してください。"));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(invalid_input(format!("名前は {MAX_NAME_CHARS} 文字以内で指定してください。")));
    }
    Ok(())
}

fn validate_draft(draft: &Value) -> Result<(), RegistryError> {
    if !draft.is_object() {
        return Err(invalid_input("草案はオブジェクトで指定してください。"));
    }
    if hash::canonical(draft).len() > MAX_DRAFT_BYTES {
        return Err(invalid_input("草案は 256 KiB 以下にしてください。"));
    }
    Ok(())
}

async fn authorize(state: &AppState, project_id: &str, accepted: &[&str]) -> Result<(), RegistryError> {
    let Some(roles) = store::member_roles(state.store.pool(), &crate::identity::subject(), project_id).await? else {
        return Err(not_found("プロジェクトが見つかりません。"));
    };
    let permitted = roles.iter().any(|role| role == "admin")
        || roles.iter().any(|role| accepted.contains(&role.as_str()));
    if permitted {
        Ok(())
    } else {
        Err(RegistryError::forbidden("この操作を行う権限がありません。"))
    }
}

async fn list_projects(State(state): State<AppState>) -> Result<Json<Vec<ProjectBody>>, RegistryError> {
    let projects = store::list_projects(state.store.pool(), &crate::identity::subject()).await?;
    Ok(Json(projects.into_iter().map(ProjectBody::from).collect()))
}

async fn create_project(
    State(state): State<AppState>,
    JsonBody(request): JsonBody<CreateProjectRequest>,
) -> Result<(StatusCode, Json<ProjectBody>), RegistryError> {
    validate_identifier(&request.project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_name(&request.display_name)?;
    let request_hash = hash::content_hash(&json!({
        "projectId": request.project_id,
        "requestId": request.request_id,
        "displayName": request.display_name,
    }));
    match store::create_project(
        state.store.pool(),
        &crate::identity::subject(),
        &request.project_id,
        &request.request_id,
        &request_hash,
        &request.display_name,
    )
    .await?
    {
        ProjectOutcome::Created(record) => Ok((StatusCode::CREATED, Json(ProjectBody::from(record)))),
        ProjectOutcome::Existing(record) => Ok((StatusCode::OK, Json(ProjectBody::from(record)))),
        ProjectOutcome::Conflict => Err(ApiError::conflict(
            "プロジェクトが既に存在するか、同じ requestId で異なる内容が送信されました。",
        )
        .with_code("request_conflict")
        .into()),
    }
}

async fn get_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<ProjectBody>, RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    authorize(&state, &project_id, &READ_ROLES).await?;
    match store::get_project(state.store.pool(), &crate::identity::subject(), &project_id).await? {
        Some(record) => Ok(Json(ProjectBody::from(record))),
        None => Err(not_found("プロジェクトが見つかりません。")),
    }
}

async fn update_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    JsonBody(request): JsonBody<UpdateProjectRequest>,
) -> Result<Json<ProjectBody>, RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    validate_revision(request.revision)?;
    validate_name(&request.display_name)?;
    authorize(&state, &project_id, &ADMIN_ROLES).await?;
    let project = store::update_project(
        state.store.pool(), &crate::identity::subject(), &project_id, request.revision, request.display_name.trim(),
    )
    .await?
    .ok_or_else(revision_conflict)?;
    Ok(Json(ProjectBody::from(project)))
}

async fn list_members(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<ProjectMemberBody>>, RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    authorize(&state, &project_id, &READ_ROLES).await?;
    let members = store::list_members(state.store.pool(), &project_id).await?;
    Ok(Json(members.into_iter().map(ProjectMemberBody::from).collect()))
}

async fn add_member(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    JsonBody(request): JsonBody<AddProjectMemberRequest>,
) -> Result<(StatusCode, Json<ProjectMemberBody>), RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_subject(&request.subject_id)?;
    validate_choice(&request.role, &MEMBER_ROLES, "role")?;
    authorize(&state, &project_id, &ADMIN_ROLES).await?;
    let request_hash = hash::content_hash(&json!({
        "subjectId": request.subject_id,
        "role": request.role,
    }));
    match store::add_member(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        &request.request_id,
        &request_hash,
        &request.subject_id,
        &request.role,
    )
    .await?
    {
        MemberOutcome::Created(record) => Ok((StatusCode::CREATED, Json(ProjectMemberBody::from(record)))),
        MemberOutcome::Existing(record) => Ok((StatusCode::OK, Json(ProjectMemberBody::from(record)))),
        MemberOutcome::Conflict => Err(ApiError::conflict(
            "同じ役割が既に付与されているか、同じ requestId で異なる内容が送信されました。",
        )
        .with_code("request_conflict")
        .into()),
        MemberOutcome::MissingProject => Err(not_found("プロジェクトが見つかりません。")),
        MemberOutcome::UnknownSubject => Err(not_found("対象の利用者が見つかりません。")),
        MemberOutcome::Forbidden => Err(RegistryError::forbidden("プロジェクト管理の権限がありません。")),
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RevokeRoleRequest {
    request_id: String,
    subject_id: String,
    role: String,
}

async fn revoke_role(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    JsonBody(request): JsonBody<RevokeRoleRequest>,
) -> Result<Json<store::RoleRevocation>, RegistryError> {
    use store::RoleRevokeOutcome;
    validate_identifier(&project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_subject(&request.subject_id)?;
    validate_choice(&request.role, &MEMBER_ROLES, "role")?;
    authorize(&state, &project_id, &ADMIN_ROLES).await?;
    match store::revoke_member_role(state.store.pool(), &project_id, &crate::identity::subject(),
        &request.subject_id, &request.role, &request.request_id).await?
    {
        RoleRevokeOutcome::Saved(row) => { state.store.signal(); Ok(Json(row)) }
        RoleRevokeOutcome::Conflict => Err(ApiError::conflict("同じ requestId の取消内容が異なります。").with_code("request_conflict").into()),
        RoleRevokeOutcome::LastAdmin => Err(ApiError::conflict("最後の管理者は取り消せません。").with_code("revision_conflict").into()),
        RoleRevokeOutcome::Missing => Err(not_found("対象の役割が見つかりません。")),
        RoleRevokeOutcome::Forbidden => Err(RegistryError::forbidden("プロジェクト管理の権限がありません。")),
    }
}

async fn list_profiles(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<ProfileBody>>, RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    authorize(&state, &project_id, &READ_ROLES).await?;
    let profiles = store::list_profiles(state.store.pool(), &project_id).await?;
    Ok(Json(profiles.into_iter().map(ProfileBody::from).collect()))
}

async fn create_profile(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    JsonBody(request): JsonBody<CreateProfileRequest>,
) -> Result<(StatusCode, Json<ProfileBody>), RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_key(&request.key)?;
    validate_name(&request.name)?;
    authorize(&state, &project_id, &AUTHOR_ROLES).await?;
    let request_hash = hash::content_hash(&json!({
        "key": request.key,
        "name": request.name,
    }));
    match store::create_profile(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        &request.request_id,
        &request_hash,
        &request.key,
        &request.name,
    )
    .await?
    {
        ProfileOutcome::Created(record) => Ok((StatusCode::CREATED, Json(ProfileBody::from(record)))),
        ProfileOutcome::Existing(record) => Ok((StatusCode::OK, Json(ProfileBody::from(record)))),
        ProfileOutcome::Conflict => Err(ApiError::conflict(
            "同じ key のプロファイルが既に存在するか、同じ requestId で異なる内容が送信されました。",
        )
        .with_code("request_conflict")
        .into()),
    }
}

async fn list_profile_versions(
    State(state): State<AppState>,
    Path((project_id, profile_id)): Path<(String, String)>,
) -> Result<Json<Vec<ProfileVersionBody>>, RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    let profile_id = parse_id(&profile_id, "profileId")?;
    authorize(&state, &project_id, &READ_ROLES).await?;
    match store::list_profile_versions(state.store.pool(), &project_id, profile_id).await? {
        Some(records) => Ok(Json(records.into_iter().map(ProfileVersionBody::from).collect())),
        None => Err(not_found("プロファイルが見つかりません。")),
    }
}

async fn create_profile_version(
    State(state): State<AppState>,
    Path((project_id, profile_id)): Path<(String, String)>,
    JsonBody(request): JsonBody<CreateProfileVersionRequest>,
) -> Result<(StatusCode, Json<ProfileVersionBody>), RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    let profile_id = parse_id(&profile_id, "profileId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_content(&request.content)?;
    authorize(&state, &project_id, &AUTHOR_ROLES).await?;
    let request_hash = hash::content_hash(&json!({
        "profileId": profile_id,
        "content": request.content,
    }));
    match store::create_profile_version(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        profile_id,
        &request.request_id,
        &request_hash,
        &request.content,
    )
    .await?
    {
        // 契約に 200 の再送応答がないため、同一内容の再送も 201 で同じ版を返す。
        ProfileVersionOutcome::Created(record) | ProfileVersionOutcome::Existing(record) => {
            Ok((StatusCode::CREATED, Json(ProfileVersionBody::from(record))))
        }
        ProfileVersionOutcome::Conflict => Err(ApiError::conflict(
            "同じ requestId で異なる内容が送信されました。",
        )
        .with_code("request_conflict")
        .into()),
        ProfileVersionOutcome::Missing => Err(not_found("プロファイルが見つかりません。")),
    }
}

async fn get_settings(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<SettingsBody>, RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    authorize(&state, &project_id, &READ_ROLES).await?;
    match store::get_settings(state.store.pool(), &project_id).await? {
        Some(record) => Ok(Json(SettingsBody::from(record))),
        None => Err(not_found("プロジェクトが見つかりません。")),
    }
}

async fn update_settings(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    JsonBody(request): JsonBody<UpdateSettingsRequest>,
) -> Result<Json<SettingsBody>, RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    validate_revision(request.revision)?;
    for value in [request.engine_release_id, request.profile_version_id, request.knowledge_connection_id] {
        if let Some(Some(id)) = value {
            if id < 1 {
                return Err(invalid_input("参照する ID は正の整数で指定してください。"));
            }
        }
    }
    authorize(&state, &project_id, &ADMIN_ROLES).await?;
    let patch = SettingsPatch {
        engine_release_id: request.engine_release_id,
        profile_version_id: request.profile_version_id,
        knowledge_connection_id: request.knowledge_connection_id,
    };
    match store::update_settings(state.store.pool(), &project_id, request.revision, &patch).await? {
        SettingsOutcome::Updated(record) => Ok(Json(SettingsBody::from(record))),
        SettingsOutcome::Conflict => Err(revision_conflict()),
        SettingsOutcome::Missing => Err(not_found("プロジェクトが見つかりません。")),
        SettingsOutcome::UnknownReference => Err(not_found("指定された版または接続が見つかりません。")),
    }
}

async fn list_engines(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<EngineBody>>, RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    authorize(&state, &project_id, &READ_ROLES).await?;
    let engines = store::list_engines(state.store.pool(), &project_id).await?;
    Ok(Json(engines.into_iter().map(EngineBody::from).collect()))
}

async fn create_engine(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    JsonBody(request): JsonBody<CreateEngineRequest>,
) -> Result<(StatusCode, Json<EngineBody>), RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_name(&request.name)?;
    validate_draft(&request.draft)?;
    authorize(&state, &project_id, &AUTHOR_ROLES).await?;
    let request_hash = hash::content_hash(&json!({ "name": request.name, "draft": request.draft }));
    match store::create_engine(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        &request.request_id,
        &request_hash,
        &request.name,
        &request.draft,
    )
    .await?
    {
        EngineOutcome::Created(record) => Ok((StatusCode::CREATED, Json(EngineBody::from(record)))),
        EngineOutcome::Existing(record) => Ok((StatusCode::OK, Json(EngineBody::from(record)))),
        EngineOutcome::Conflict => Err(ApiError::conflict(
            "同じ名前のエンジンが既に存在するか、同じ requestId で異なる内容が送信されました。",
        )
        .with_code("request_conflict")
        .into()),
        EngineOutcome::Missing => Err(not_found("エンジンが見つかりません。")),
    }
}

async fn get_engine(
    State(state): State<AppState>,
    Path((project_id, engine_id)): Path<(String, String)>,
) -> Result<Json<EngineBody>, RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    let engine_id = parse_id(&engine_id, "engineId")?;
    authorize(&state, &project_id, &READ_ROLES).await?;
    match store::get_engine(state.store.pool(), &project_id, engine_id).await? {
        Some(record) => Ok(Json(EngineBody::from(record))),
        None => Err(not_found("エンジンが見つかりません。")),
    }
}

async fn patch_engine(
    State(state): State<AppState>,
    Path((project_id, engine_id)): Path<(String, String)>,
    JsonBody(request): JsonBody<UpdateEngineRequest>,
) -> Result<Json<EngineBody>, RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    let engine_id = parse_id(&engine_id, "engineId")?;
    validate_revision(request.revision)?;
    validate_draft(&request.draft)?;
    authorize(&state, &project_id, &AUTHOR_ROLES).await?;
    match store::patch_engine(state.store.pool(), &project_id, engine_id, request.revision, &request.draft).await? {
        EnginePatchOutcome::Updated(record) => Ok(Json(EngineBody::from(record))),
        EnginePatchOutcome::Conflict => Err(revision_conflict()),
        EnginePatchOutcome::Missing => Err(not_found("エンジンが見つかりません。")),
    }
}

async fn create_validation(
    State(state): State<AppState>,
    Path((project_id, engine_id)): Path<(String, String)>,
    JsonBody(request): JsonBody<ValidateRevisionRequest>,
) -> Result<Json<ValidationBody>, RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    let engine_id = parse_id(&engine_id, "engineId")?;
    validate_revision(request.revision)?;
    authorize(&state, &project_id, &AUTHOR_ROLES).await?;
    match store::create_validation(state.store.pool(), &project_id, engine_id, request.revision).await? {
        ValidationOutcome::Saved(record) => Ok(Json(ValidationBody::from(record))),
        ValidationOutcome::Conflict => Err(revision_conflict()),
        ValidationOutcome::Missing => Err(not_found("エンジンが見つかりません。")),
    }
}

async fn list_releases(
    State(state): State<AppState>,
    Path((project_id, engine_id)): Path<(String, String)>,
) -> Result<Json<Vec<ReleaseBody>>, RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    let engine_id = parse_id(&engine_id, "engineId")?;
    authorize(&state, &project_id, &READ_ROLES).await?;
    match store::list_releases(state.store.pool(), &project_id, engine_id).await? {
        Some(records) => Ok(Json(records.into_iter().map(ReleaseBody::from).collect())),
        None => Err(not_found("エンジンが見つかりません。")),
    }
}

async fn create_release(
    State(state): State<AppState>,
    Path((project_id, engine_id)): Path<(String, String)>,
    JsonBody(request): JsonBody<CreateReleaseRequest>,
) -> Result<(StatusCode, Json<ReleaseBody>), RegistryError> {
    validate_identifier(&project_id, "projectId")?;
    let engine_id = parse_id(&engine_id, "engineId")?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_revision(request.revision)?;
    if request.asset_version_ids.len() > MAX_ASSET_VERSIONS {
        return Err(invalid_input(format!(
            "参照する資産版は {MAX_ASSET_VERSIONS} 件以内で指定してください。"
        )));
    }
    if request.asset_version_ids.iter().any(|id| *id < 1) {
        return Err(invalid_input("参照する資産版は正の整数で指定してください。"));
    }
    let mut request = request;
    if let Some(promotion) = request.promote.as_mut() {
        if request.stage_for_evaluation || !request.asset_version_ids.is_empty()
            || promotion.candidate_release_id <= 0 || promotion.eval_run_id <= 0
            || !(1..=300_000).contains(&promotion.max_latency_ms)
            || !(2..=50).contains(&promotion.reviewed_case_version_ids.len())
            || promotion.reviewed_case_version_ids.iter().any(|id| *id <= 0)
        {
            return Err(invalid_input("候補版・評価実行・確認済みのケース版 2～50 件と、1～300000 ms の上限を指定してください。"));
        }
        promotion.reviewed_case_version_ids.sort_unstable();
        if promotion.reviewed_case_version_ids.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(invalid_input("確認済みケース版 ID が重複しています。"));
        }
        authorize(&state, &project_id, &ADMIN_ROLES).await?;
    } else {
        authorize(&state, &project_id, if request.stage_for_evaluation { &ADMIN_ROLES } else { &AUTHOR_ROLES }).await?;
    }
    if request.stage_for_evaluation != request.quality_policy.is_some() {
        return Err(invalid_input("公開候補を登録する時だけ、確認済みの評価方針が必要です。"));
    }
    if let Some(policy) = request.quality_policy.as_mut() {
        policy.required_case_version_ids.sort_unstable();
        if !(1..=300_000).contains(&policy.max_latency_ms)
            || !(2..=50).contains(&policy.required_case_version_ids.len())
            || policy.required_case_version_ids.iter().any(|id| *id <= 0)
            || policy.required_case_version_ids.windows(2).any(|pair| pair[0] == pair[1])
        {
            return Err(invalid_input("異なるケース版 2～50 件と、1～300000 ms の固定上限を指定してください。"));
        }
    }
    let runtime = if request.stage_for_evaluation || request.promote.is_some() {
        state.adapter.as_ref().and_then(|adapter| adapter.gate_fingerprint().map(|fingerprint| (adapter.name(), fingerprint)))
    } else { None };
    let mut canonical = json!({
        "revision": request.revision,
        "assetVersionIds": request.asset_version_ids,
    });
    if request.stage_for_evaluation {
        canonical["stageForEvaluation"] = json!(true);
        canonical["qualityPolicy"] = json!(request.quality_policy);
    }
    if let Some(promotion) = &request.promote {
        canonical["promote"] = json!(promotion);
    }
    let request_hash = hash::content_hash(&canonical);
    match store::create_release(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        engine_id,
        &request.request_id,
        &request_hash,
        request.revision,
        &request.asset_version_ids,
        request.stage_for_evaluation,
        request.promote.as_ref(),
        request.quality_policy.as_ref(),
        runtime.as_ref().map(|(profile, fingerprint)| (*profile, fingerprint.as_str())),
    )
    .await?
    {
        ReleaseOutcome::Created(record) | ReleaseOutcome::Existing(record) => {
            Ok((StatusCode::CREATED, Json(ReleaseBody::from(record))))
        }
        ReleaseOutcome::Conflict => Err(ApiError::conflict("同じ requestId で異なる内容が送信されました。")
            .with_code("request_conflict")
            .into()),
        ReleaseOutcome::RevisionConflict => Err(revision_conflict()),
        ReleaseOutcome::Missing => Err(not_found("エンジンが見つかりません。")),
        ReleaseOutcome::Stale => Err(stale_validation()),
        ReleaseOutcome::UnknownAssetVersion => Err(not_found("指定された資産版が見つかりません。")),
        ReleaseOutcome::GateRequired => Err(crate::support::invalid_transition("このエンジンは公開前の品質ゲートが必須です。候補を登録して評価してください。").into()),
        ReleaseOutcome::GateRejected(reason) => Err(crate::support::invalid_transition(reason).into()),
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/projects", get(list_projects).post(create_project))
        .route("/api/projects/{projectId}", get(get_project).patch(update_project))
        .route(
            "/api/projects/{projectId}/members",
            get(list_members).post(add_member),
        )
        .route("/api/projects/{projectId}/members/revocations", post(revoke_role))
        .route(
            "/api/projects/{projectId}/profiles",
            get(list_profiles).post(create_profile),
        )
        .route(
            "/api/projects/{projectId}/profiles/{profileId}/versions",
            get(list_profile_versions).post(create_profile_version),
        )
        .route(
            "/api/projects/{projectId}/settings",
            get(get_settings).put(update_settings),
        )
        .route("/api/projects/{projectId}/engines", get(list_engines).post(create_engine))
        .route(
            "/api/projects/{projectId}/engines/{engineId}",
            get(get_engine).patch(patch_engine),
        )
        .route(
            "/api/projects/{projectId}/engines/{engineId}/validations",
            post(create_validation),
        )
        .route(
            "/api/projects/{projectId}/engines/{engineId}/releases",
            get(list_releases).post(create_release),
        )
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicU64, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    use super::*;
    use crate::runs::{Store, TEST_LOCK};

    struct Harness {
        address: SocketAddr,
        store: Store,
        _guard: tokio::sync::MutexGuard<'static, ()>,
    }

    async fn harness() -> Harness {
        harness_with_fixture(false).await
    }

    async fn harness_with_fixture(fixture: bool) -> Harness {
        let guard = TEST_LOCK.lock().await;
        let url = std::env::var("MIWATASHI_TEST_DATABASE_URL")
            .expect("MIWATASHI_TEST_DATABASE_URL を設定してください。");
        let store = Store::connect(&url).await.expect("connect");
        store.initialize().await.expect("migrate");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        let state = AppState {
            store: store.clone(),
            adapter: fixture.then(|| crate::runtime::Adapter::Fixture(crate::runtime::fixture::FixtureAdapter::new(store.clone()))),
        };
        tokio::spawn(async move {
            let _ = axum::serve(listener, router(state)).await;
        });
        Harness {
            address,
            store,
            _guard: guard,
        }
    }

    async fn call(address: SocketAddr, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let payload = body.map(|value| value.to_string()).unwrap_or_default();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        );
        let mut stream = TcpStream::connect(address).await.expect("connect");
        stream.write_all(request.as_bytes()).await.expect("write");
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.expect("read");
        let (head, raw) = split_response(&response);
        let status = head
            .lines()
            .next()
            .expect("status line")
            .split_whitespace()
            .nth(1)
            .expect("status code")
            .parse::<u16>()
            .expect("status number");
        (status, serde_json::from_slice(&raw).unwrap_or(Value::Null))
    }

    fn split_response(response: &[u8]) -> (String, Vec<u8>) {
        let index = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .expect("header separator");
        let head = String::from_utf8_lossy(&response[..index]).into_owned();
        let raw = &response[index + 4..];
        let body = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
            dechunk(raw)
        } else {
            raw.to_vec()
        };
        (head, body)
    }

    fn dechunk(raw: &[u8]) -> Vec<u8> {
        let mut output = Vec::new();
        let mut rest = raw;
        loop {
            let Some(position) = rest.windows(2).position(|window| window == b"\r\n") else {
                break;
            };
            let size = usize::from_str_radix(String::from_utf8_lossy(&rest[..position]).trim(), 16).unwrap_or(0);
            if size == 0 {
                break;
            }
            let start = position + 2;
            if rest.len() < start + size {
                break;
            }
            output.extend_from_slice(&rest[start..start + size]);
            rest = &rest[(start + size + 2).min(rest.len())..];
        }
        output
    }

    fn unique_id(prefix: &str) -> String {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        format!(
            "{prefix}-{}-{nanos}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        )
    }

    fn draft() -> Value {
        json!({
            "objective": "受付番号の任意化による影響",
            "layers": "画面、API、DB",
            "relations": "depends_on",
            "dynamic": true,
            "replan": false,
            "steps": 12,
            "depth": 3,
            "viewpoints": ["入力工程", "後続工程"],
            "evidence": "原文の引用を必須にする。",
            "completion": "全ての観点が判定済みになること。",
            "refs": [],
            "budget": { "maxSteps": 12 }
        })
    }

    async fn create_project(harness: &Harness, project_id: &str) {
        let (status, body) = call(
            harness.address,
            "POST",
            "/api/projects",
            Some(json!({ "projectId": project_id, "requestId": "project-1", "displayName": "登録テスト" })),
        )
        .await;
        assert_eq!(status, 201, "{body}");
    }

    async fn create_engine(harness: &Harness, project_id: &str, request_id: &str, draft: Value) -> Value {
        let (status, body) = call(
            harness.address,
            "POST",
            &format!("/api/projects/{project_id}/engines"),
            Some(json!({ "requestId": request_id, "name": "標準エンジン", "draft": draft })),
        )
        .await;
        assert_eq!(status, 201, "{body}");
        body
    }

    async fn cleanup(harness: &Harness, project_id: &str) {
        sqlx::query(
            "DELETE FROM engine_release_assets WHERE release_id IN (SELECT r.id FROM engine_releases r JOIN engines e ON e.id = r.engine_id WHERE e.project_id = $1)",
        )
        .bind(project_id)
        .execute(harness.store.pool())
        .await
        .expect("links");
        sqlx::query("DELETE FROM project_settings WHERE project_id = $1")
            .bind(project_id)
            .execute(harness.store.pool())
            .await
            .expect("settings");
        sqlx::query("DELETE FROM projects WHERE id = $1")
            .bind(project_id)
            .execute(harness.store.pool())
            .await
            .expect("project");
    }

    #[tokio::test]
    async fn engine_lifecycle_validates_and_publishes() {
        let harness = harness().await;
        let project_id = unique_id("reg");
        create_project(&harness, &project_id).await;
        let engine = create_engine(&harness, &project_id, "engine-1", draft()).await;
        let engine_id = engine["id"].as_i64().expect("engine id");
        assert_eq!(engine["revision"], 1);
        assert_eq!(engine["projectId"], project_id.as_str());
        assert_eq!(engine["latestReleaseId"], Value::Null);
        assert!(engine.get("latestValidation").is_none());
        let (status, validation) = call(
            harness.address,
            "POST",
            &format!("/api/projects/{project_id}/engines/{engine_id}/validations"),
            Some(json!({ "revision": 1 })),
        )
        .await;
        assert_eq!(status, 200, "{validation}");
        assert_eq!(validation["result"], "passed");
        assert_eq!(validation["revision"], 1);
        assert_eq!(validation["contentHash"].as_str().expect("hash").len(), 64);
        assert_eq!(validation["detail"]["problems"], json!([]));
        let (status, release) = call(
            harness.address,
            "POST",
            &format!("/api/projects/{project_id}/engines/{engine_id}/releases"),
            Some(json!({ "requestId": "release-1", "revision": 1 })),
        )
        .await;
        assert_eq!(status, 201, "{release}");
        assert_eq!(release["releaseNo"], 1);
        assert_eq!(release["revision"], 1);
        assert_eq!(release["contentHash"], validation["contentHash"]);
        assert_eq!(release["budget"], json!({ "maxSteps": 12 }));
        assert_eq!(release["assetVersionIds"], json!([]));
        let (status, releases) = call(
            harness.address,
            "GET",
            &format!("/api/projects/{project_id}/engines/{engine_id}/releases"),
            None,
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(releases.as_array().expect("array").len(), 1);
        let (status, engine_after) = call(
            harness.address,
            "GET",
            &format!("/api/projects/{project_id}/engines/{engine_id}"),
            None,
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(engine_after["latestReleaseId"], release["id"]);
        assert_eq!(engine_after["latestValidation"]["result"], "passed");
        let (status, listed) = call(harness.address, "GET", &format!("/api/projects/{project_id}/engines"), None).await;
        assert_eq!(status, 200);
        assert_eq!(listed.as_array().expect("array").len(), 1);
        let releases: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM engine_releases WHERE engine_id = $1")
            .bind(engine_id)
            .fetch_one(harness.store.pool())
            .await
            .expect("count");
        assert_eq!(releases, 1);
        let journal: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM request_journal WHERE project_id = $1 AND operation = 'engines.releases.create'",
        )
        .bind(&project_id)
        .fetch_one(harness.store.pool())
        .await
        .expect("journal");
        assert_eq!(journal, 1);
        cleanup(&harness, &project_id).await;
    }

    #[tokio::test]
    async fn staged_engine_requires_admin_and_cannot_enter_runtime_fallback() {
        let harness = harness_with_fixture(true).await;
        let project_id = unique_id("registry-gate");
        create_project(&harness, &project_id).await;
        let engine = create_engine(&harness, &project_id, "engine", draft()).await;
        let engine_id = engine["id"].as_i64().unwrap();
        let releases = format!("/api/projects/{project_id}/engines/{engine_id}/releases");
        let validations = format!("/api/projects/{project_id}/engines/{engine_id}/validations");
        assert_eq!(call(harness.address, "POST", &validations, Some(json!({"revision":1}))).await.0, 200);
        let eval_case: i64 = sqlx::query_scalar("INSERT INTO eval_cases (project_id, key) VALUES ($1, 'gate-test') RETURNING id")
            .bind(&project_id).fetch_one(harness.store.pool()).await.unwrap();
        let versions: Vec<i64> = sqlx::query_scalar(
            "INSERT INTO eval_case_versions (case_id, version_no, objective, expected_json, content_hash)
             VALUES ($1, 1, 'test', '{}', 'a'), ($1, 2, 'test', '{}', 'b') RETURNING id",
        ).bind(eval_case).fetch_all(harness.store.pool()).await.unwrap();
        let staged = json!({"requestId":"staged","revision":1,"stageForEvaluation":true,
            "qualityPolicy":{"requiredCaseVersionIds":versions,"maxLatencyMs":2000}});
        sqlx::query("UPDATE project_members SET role = 'author' WHERE project_id = $1 AND subject_id = 'local-user'")
            .bind(&project_id).execute(harness.store.pool()).await.unwrap();
        assert_eq!(call(harness.address, "POST", &releases, Some(staged.clone())).await.0, 403);
        sqlx::query("UPDATE project_members SET role = 'admin' WHERE project_id = $1 AND subject_id = 'local-user'")
            .bind(&project_id).execute(harness.store.pool()).await.unwrap();
        let (status, candidate) = call(harness.address, "POST", &releases, Some(staged)).await;
        assert_eq!(status, 201, "{candidate}");
        assert_eq!(candidate["candidate"], true);
        assert_eq!(harness.store.active_engine_release(&project_id).await.unwrap(), None);
        let candidate_id = candidate["id"].as_i64().unwrap();
        assert_eq!(call(harness.address, "PUT", &format!("/api/projects/{project_id}/settings"), Some(json!({
            "revision":1,"engineReleaseId":candidate_id,
        }))).await.0, 404);
        sqlx::query("UPDATE project_members SET role = 'author' WHERE project_id = $1 AND subject_id = 'local-user'")
            .bind(&project_id).execute(harness.store.pool()).await.unwrap();
        let promotion = json!({
            "requestId":"promote","revision":1,"promote":{
                "candidateReleaseId":candidate_id,"evalRunId":1,
                "reviewedCaseVersionIds":[10,20],"maxLatencyMs":2000,
            }
        });
        assert_eq!(call(harness.address, "POST", &releases, Some(promotion)).await.0, 403);
        assert_eq!(call(harness.address, "POST", &releases, Some(json!({"requestId":"direct","revision":1}))).await.0, 422);
        cleanup(&harness, &project_id).await;
    }

    #[tokio::test]
    async fn publish_requires_passing_validation_for_current_revision() {
        let harness = harness().await;
        let project_id = unique_id("reg");
        create_project(&harness, &project_id).await;
        let engine = create_engine(&harness, &project_id, "engine-1", draft()).await;
        let engine_id = engine["id"].as_i64().expect("engine id");
        let path = format!("/api/projects/{project_id}/engines/{engine_id}/releases");
        let (status, body) = call(harness.address, "POST", &path, Some(json!({ "requestId": "r-1", "revision": 1 }))).await;
        assert_eq!(status, 422, "{body}");
        assert_eq!(body["code"], "stale_validation");
        let (status, failed) = call(
            harness.address,
            "POST",
            &format!("/api/projects/{project_id}/engines/{engine_id}/validations"),
            Some(json!({ "revision": 1 })),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(failed["result"], "passed");
        let mut changed = draft();
        changed["steps"] = json!(20);
        let (status, patched) = call(
            harness.address,
            "PATCH",
            &format!("/api/projects/{project_id}/engines/{engine_id}"),
            Some(json!({ "revision": 1, "draft": changed })),
        )
        .await;
        assert_eq!(status, 200, "{patched}");
        assert_eq!(patched["revision"], 2);
        let (status, body) = call(harness.address, "POST", &path, Some(json!({ "requestId": "r-2", "revision": 2 }))).await;
        assert_eq!(status, 422, "{body}");
        assert_eq!(body["code"], "stale_validation");
        let (status, validation) = call(
            harness.address,
            "POST",
            &format!("/api/projects/{project_id}/engines/{engine_id}/validations"),
            Some(json!({ "revision": 2 })),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(validation["result"], "passed");
        let (status, release) = call(harness.address, "POST", &path, Some(json!({ "requestId": "r-3", "revision": 2 }))).await;
        assert_eq!(status, 201, "{release}");
        assert_eq!(release["releaseNo"], 1);
        let broken = json!({ "objective": "目的だけ" });
        let (status, invalid_engine) = call(
            harness.address,
            "POST",
            &format!("/api/projects/{project_id}/engines"),
            Some(json!({ "requestId": "engine-2", "name": "不完全なエンジン", "draft": broken })),
        )
        .await;
        assert_eq!(status, 201, "{invalid_engine}");
        let invalid_id = invalid_engine["id"].as_i64().expect("engine id");
        let (status, failed_validation) = call(
            harness.address,
            "POST",
            &format!("/api/projects/{project_id}/engines/{invalid_id}/validations"),
            Some(json!({ "revision": 1 })),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(failed_validation["result"], "failed");
        assert!(failed_validation["detail"]["problems"].as_array().expect("problems").len() >= 4);
        let (status, body) = call(
            harness.address,
            "POST",
            &format!("/api/projects/{project_id}/engines/{invalid_id}/releases"),
            Some(json!({ "requestId": "r-4", "revision": 1 })),
        )
        .await;
        assert_eq!(status, 422, "{body}");
        assert_eq!(body["code"], "stale_validation");
        cleanup(&harness, &project_id).await;
    }

    #[tokio::test]
    async fn revision_mismatch_is_rejected() {
        let harness = harness().await;
        let project_id = unique_id("reg");
        create_project(&harness, &project_id).await;
        let engine = create_engine(&harness, &project_id, "engine-1", draft()).await;
        let engine_id = engine["id"].as_i64().expect("engine id");
        let engine_path = format!("/api/projects/{project_id}/engines/{engine_id}");
        let (status, body) = call(
            harness.address,
            "PATCH",
            &engine_path,
            Some(json!({ "revision": 99, "draft": draft() })),
        )
        .await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["code"], "revision_conflict");
        let (status, patched) = call(
            harness.address,
            "PATCH",
            &engine_path,
            Some(json!({ "revision": 1, "draft": draft() })),
        )
        .await;
        assert_eq!(status, 200, "{patched}");
        assert_eq!(patched["revision"], 2);
        let (status, body) = call(
            harness.address,
            "PATCH",
            &engine_path,
            Some(json!({ "revision": 1, "draft": draft() })),
        )
        .await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["code"], "revision_conflict");
        let (status, body) = call(
            harness.address,
            "POST",
            &format!("{engine_path}/validations"),
            Some(json!({ "revision": 1 })),
        )
        .await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["code"], "revision_conflict");
        let (status, body) = call(
            harness.address,
            "POST",
            &format!("{engine_path}/releases"),
            Some(json!({ "requestId": "r-1", "revision": 1 })),
        )
        .await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["code"], "revision_conflict");
        let settings_path = format!("/api/projects/{project_id}/settings");
        let (status, settings) = call(harness.address, "GET", &settings_path, None).await;
        assert_eq!(status, 200);
        assert_eq!(settings["revision"], 1);
        assert_eq!(settings["engineReleaseId"], Value::Null);
        let (status, body) = call(harness.address, "PUT", &settings_path, Some(json!({ "revision": 5 }))).await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["code"], "revision_conflict");
        let (status, updated) = call(
            harness.address,
            "PUT",
            &settings_path,
            Some(json!({ "revision": 1, "knowledgeConnectionId": null })),
        )
        .await;
        assert_eq!(status, 200, "{updated}");
        assert_eq!(updated["revision"], 2);
        let stored: i32 = sqlx::query_scalar("SELECT revision FROM project_settings WHERE project_id = $1")
            .bind(&project_id)
            .fetch_one(harness.store.pool())
            .await
            .expect("revision");
        assert_eq!(stored, 2);
        cleanup(&harness, &project_id).await;
    }

    #[tokio::test]
    async fn other_project_targets_are_not_found() {
        let harness = harness().await;
        let owner = unique_id("reg");
        let stranger = unique_id("reg");
        create_project(&harness, &owner).await;
        create_project(&harness, &stranger).await;
        let engine = create_engine(&harness, &owner, "engine-1", draft()).await;
        let engine_id = engine["id"].as_i64().expect("engine id");
        let foreign = format!("/api/projects/{stranger}/engines/{engine_id}");
        let (status, body) = call(harness.address, "GET", &foreign, None).await;
        assert_eq!(status, 404, "{body}");
        assert_eq!(body["code"], "not_found");
        let (status, body) = call(
            harness.address,
            "PATCH",
            &foreign,
            Some(json!({ "revision": 1, "draft": draft() })),
        )
        .await;
        assert_eq!(status, 404, "{body}");
        let (status, body) = call(harness.address, "POST", &format!("{foreign}/validations"), Some(json!({ "revision": 1 }))).await;
        assert_eq!(status, 404, "{body}");
        let (status, body) = call(harness.address, "GET", &format!("{foreign}/releases"), None).await;
        assert_eq!(status, 404, "{body}");
        let (status, body) = call(
            harness.address,
            "POST",
            &format!("{foreign}/releases"),
            Some(json!({ "requestId": "r-1", "revision": 1 })),
        )
        .await;
        assert_eq!(status, 404, "{body}");
        let (status, engines) = call(harness.address, "GET", &format!("/api/projects/{stranger}/engines"), None).await;
        assert_eq!(status, 200);
        assert!(engines.as_array().expect("array").is_empty());
        let hidden = unique_id("reg");
        sqlx::query("INSERT INTO projects (id, display_name) VALUES ($1, $1)")
            .bind(&hidden)
            .execute(harness.store.pool())
            .await
            .expect("hidden project");
        let (status, body) = call(harness.address, "GET", &format!("/api/projects/{hidden}"), None).await;
        assert_eq!(status, 404, "{body}");
        assert_eq!(body["code"], "not_found");
        let (status, body) = call(harness.address, "GET", "/api/projects/unknown-project", None).await;
        assert_eq!(status, 404, "{body}");
        cleanup(&harness, &owner).await;
        cleanup(&harness, &stranger).await;
        cleanup(&harness, &hidden).await;
    }

    #[tokio::test]
    async fn request_id_replay_returns_original_and_conflicts_on_change() {
        let harness = harness().await;
        let project_id = unique_id("reg");
        let project_body = json!({ "projectId": project_id, "requestId": "project-1", "displayName": "登録テスト" });
        let (status, created) = call(harness.address, "POST", "/api/projects", Some(project_body.clone())).await;
        assert_eq!(status, 201, "{created}");
        let (status, replay) = call(harness.address, "POST", "/api/projects", Some(project_body.clone())).await;
        assert_eq!(status, 200, "{replay}");
        assert_eq!(replay["id"], created["id"]);
        let mut changed = project_body.clone();
        changed["displayName"] = json!("別の名前");
        let (status, body) = call(harness.address, "POST", "/api/projects", Some(changed)).await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["code"], "request_conflict");
        let engine_body = json!({ "requestId": "engine-1", "name": "標準エンジン", "draft": draft() });
        let engines_path = format!("/api/projects/{project_id}/engines");
        let (status, engine) = call(harness.address, "POST", &engines_path, Some(engine_body.clone())).await;
        assert_eq!(status, 201, "{engine}");
        let (status, replay) = call(harness.address, "POST", &engines_path, Some(engine_body.clone())).await;
        assert_eq!(status, 200, "{replay}");
        assert_eq!(replay["id"], engine["id"]);
        let mut renamed = engine_body.clone();
        renamed["name"] = json!("別のエンジン");
        let (status, body) = call(harness.address, "POST", &engines_path, Some(renamed)).await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["code"], "request_conflict");
        let mut other_request = engine_body.clone();
        other_request["requestId"] = json!("engine-2");
        let (status, body) = call(harness.address, "POST", &engines_path, Some(other_request)).await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["code"], "request_conflict");
        let engine_id = engine["id"].as_i64().expect("engine id");
        call(
            harness.address,
            "POST",
            &format!("/api/projects/{project_id}/engines/{engine_id}/validations"),
            Some(json!({ "revision": 1 })),
        )
        .await;
        let releases_path = format!("/api/projects/{project_id}/engines/{engine_id}/releases");
        let release_body = json!({ "requestId": "release-1", "revision": 1 });
        let (status, release) = call(harness.address, "POST", &releases_path, Some(release_body.clone())).await;
        assert_eq!(status, 201, "{release}");
        let (status, replay) = call(harness.address, "POST", &releases_path, Some(release_body)).await;
        assert_eq!(status, 201, "{replay}");
        assert_eq!(replay["id"], release["id"]);
        let (status, body) = call(
            harness.address,
            "POST",
            &releases_path,
            Some(json!({ "requestId": "release-1", "revision": 1, "assetVersionIds": [1] })),
        )
        .await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(body["code"], "request_conflict");
        let releases: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM engine_releases WHERE engine_id = $1")
            .bind(engine_id)
            .fetch_one(harness.store.pool())
            .await
            .expect("count");
        assert_eq!(releases, 1);
        cleanup(&harness, &project_id).await;
    }

    #[tokio::test]
    async fn engine_release_links_assets_and_pins_project_settings() {
        let harness = harness().await;
        let project_id = unique_id("reg");
        create_project(&harness, &project_id).await;
        let asset_id: i64 = sqlx::query_scalar(
            "INSERT INTO assets (project_id, kind, name, draft_json) VALUES ($1, 'skill', '受付スキル', '{}'::jsonb) RETURNING id",
        )
        .bind(&project_id)
        .fetch_one(harness.store.pool())
        .await
        .expect("asset");
        let asset_version_id: i64 = sqlx::query_scalar(
            "INSERT INTO asset_releases (asset_id, release_no, revision, content_hash, content_json) VALUES ($1, 1, 1, 'hash', '{}'::jsonb) RETURNING id",
        )
        .bind(asset_id)
        .fetch_one(harness.store.pool())
        .await
        .expect("asset release");
        let mut referencing = draft();
        referencing["refs"] = json!([{ "id": asset_id, "version": 1 }]);
        let engine = create_engine(&harness, &project_id, "engine-1", referencing).await;
        let engine_id = engine["id"].as_i64().expect("engine id");
        let (status, validation) = call(
            harness.address,
            "POST",
            &format!("/api/projects/{project_id}/engines/{engine_id}/validations"),
            Some(json!({ "revision": 1 })),
        )
        .await;
        assert_eq!(status, 200, "{validation}");
        assert_eq!(validation["result"], "passed");
        assert_eq!(validation["detail"]["assetVersionIds"], json!([asset_version_id]));
        let (status, body) = call(
            harness.address,
            "POST",
            &format!("/api/projects/{project_id}/engines/{engine_id}/releases"),
            Some(json!({ "requestId": "release-1", "revision": 1, "assetVersionIds": [asset_version_id, 999_999] })),
        )
        .await;
        assert_eq!(status, 404, "{body}");
        assert_eq!(body["code"], "not_found");
        let (status, release) = call(
            harness.address,
            "POST",
            &format!("/api/projects/{project_id}/engines/{engine_id}/releases"),
            Some(json!({ "requestId": "release-2", "revision": 1, "assetVersionIds": [asset_version_id] })),
        )
        .await;
        assert_eq!(status, 201, "{release}");
        assert_eq!(release["assetVersionIds"], json!([asset_version_id]));
        let linked: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM engine_release_assets WHERE release_id = $1")
            .bind(release["id"].as_i64().expect("release id"))
            .fetch_one(harness.store.pool())
            .await
            .expect("links");
        assert_eq!(linked, 1);
        let settings_path = format!("/api/projects/{project_id}/settings");
        let (status, body) = call(
            harness.address,
            "PUT",
            &settings_path,
            Some(json!({ "revision": 1, "engineReleaseId": 999_999 })),
        )
        .await;
        assert_eq!(status, 404, "{body}");
        assert_eq!(body["code"], "not_found");
        let (status, settings) = call(
            harness.address,
            "PUT",
            &settings_path,
            Some(json!({ "revision": 1, "engineReleaseId": release["id"] })),
        )
        .await;
        assert_eq!(status, 200, "{settings}");
        assert_eq!(settings["engineReleaseId"], release["id"]);
        assert_eq!(settings["revision"], 2);
        let (status, read_back) = call(harness.address, "GET", &settings_path, None).await;
        assert_eq!(status, 200);
        assert_eq!(read_back["engineReleaseId"], release["id"]);
        cleanup(&harness, &project_id).await;
    }
}
