mod error;
mod models;
mod store;
mod worker;

pub use worker::spawn_worker;
pub(crate) use worker::recover_interrupted;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use serde_json::json;

use crate::runs::AppState;
use crate::support;
use error::ConversationsError;
use models::{
    CreateMessageRequest, CreateThreadRequest, MessageBody, PreferencesBody, ThreadBody, UpdatePreferencesRequest,
};
use store::{MessageOutcome, PreferencesOutcome, ThreadOutcome};

const MESSAGE_MODES: [&str; 2] = ["question", "investigation"];
const DENSITIES: [&str; 2] = ["comfortable", "compact"];

async fn authorize(state: &AppState, project_id: &str, accepted: &[&str]) -> Result<(), ConversationsError> {
    let Some(roles) = store::member_roles(state.store.pool(), &crate::identity::subject(), project_id).await? else {
        return Err(support::not_found("プロジェクトが見つかりません。").into());
    };
    if support::permitted(&roles, accepted) {
        Ok(())
    } else {
        Err(ConversationsError::forbidden("この操作を行う権限がありません。"))
    }
}

async fn list_threads(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<ThreadBody>>, ConversationsError> {
    support::validate_identifier(&project_id, "projectId")?;
    authorize(&state, &project_id, &support::READ_ROLES).await?;
    let threads = store::list_threads(state.store.pool(), &project_id).await?;
    Ok(Json(threads.into_iter().map(ThreadBody::from).collect()))
}

async fn create_thread(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    support::JsonBody(request): support::JsonBody<CreateThreadRequest>,
) -> Result<(StatusCode, Json<ThreadBody>), ConversationsError> {
    support::validate_identifier(&project_id, "projectId")?;
    support::validate_identifier(&request.request_id, "requestId")?;
    support::validate_required_text(&request.title, 160, "title")?;
    authorize(&state, &project_id, &support::INVESTIGATOR_ROLES).await?;
    let request_hash = support::content_hash(&json!({ "title": request.title }));
    match store::create_thread(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        &request.request_id,
        &request_hash,
        &request.title,
    )
    .await?
    {
        ThreadOutcome::Created(record) => Ok((StatusCode::CREATED, Json(ThreadBody::from(record)))),
        ThreadOutcome::Existing(record) => Ok((StatusCode::OK, Json(ThreadBody::from(record)))),
        ThreadOutcome::Conflict => {
            Err(support::request_conflict("同じ requestId で異なる内容が送信されました。").into())
        }
        ThreadOutcome::Missing => Err(support::not_found("プロジェクトが見つかりません。").into()),
    }
}

async fn list_messages(
    State(state): State<AppState>,
    Path((project_id, thread_id)): Path<(String, String)>,
) -> Result<Json<Vec<MessageBody>>, ConversationsError> {
    support::validate_identifier(&project_id, "projectId")?;
    let thread_id = support::parse_id(&thread_id, "threadId")?;
    authorize(&state, &project_id, &support::READ_ROLES).await?;
    let Some(messages) = store::list_messages(state.store.pool(), &project_id, thread_id).await? else {
        return Err(support::not_found("会話が見つかりません。").into());
    };
    Ok(Json(messages.into_iter().map(MessageBody::from).collect()))
}

async fn create_message(
    State(state): State<AppState>,
    Path((project_id, thread_id)): Path<(String, String)>,
    support::JsonBody(request): support::JsonBody<CreateMessageRequest>,
) -> Result<(StatusCode, Json<MessageBody>), ConversationsError> {
    support::validate_identifier(&project_id, "projectId")?;
    support::validate_identifier(&request.request_id, "requestId")?;
    let thread_id = support::parse_id(&thread_id, "threadId")?;
    support::validate_required_text(&request.text, 4000, "text")?;
    support::validate_choice(&request.mode, &MESSAGE_MODES, "mode")?;
    authorize(&state, &project_id, &support::INVESTIGATOR_ROLES).await?;
    match store::create_message(
        state.store.pool(),
        &project_id,
        thread_id,
        &request.request_id,
        &request.text,
        &request.mode,
        state.adapter.as_ref().is_some_and(|adapter| adapter.mode() == "connected"),
    )
    .await?
    {
        MessageOutcome::Created(record) => {
            if !record.run_ids.is_empty() {
                state.store.signal();
            }
            Ok((StatusCode::CREATED, Json(MessageBody::from(record))))
        }
        MessageOutcome::Existing(record) => Ok((StatusCode::OK, Json(MessageBody::from(record)))),
        MessageOutcome::Conflict => {
            Err(support::request_conflict("同じ requestId で異なる内容が送信されました。").into())
        }
        MessageOutcome::Missing => Err(support::not_found("会話が見つかりません。").into()),
    }
}

async fn get_preferences(State(state): State<AppState>) -> Result<Json<PreferencesBody>, ConversationsError> {
    let record = store::get_preferences(state.store.pool(), &crate::identity::subject()).await?;
    Ok(Json(PreferencesBody::from(record)))
}

async fn update_preferences(
    State(state): State<AppState>,
    support::JsonBody(request): support::JsonBody<UpdatePreferencesRequest>,
) -> Result<Json<PreferencesBody>, ConversationsError> {
    support::validate_revision(request.revision)?;
    support::validate_choice(&request.density, &DENSITIES, "density")?;
    support::validate_language(&request.language)?;
    if let Some(Some(display_name)) = request.display_name.as_ref() {
        support::validate_optional_text(Some(display_name), 160, "displayName")?;
    }
    match store::update_preferences(
        state.store.pool(),
        &crate::identity::subject(),
        request.revision,
        &request.density,
        &request.language,
        request.display_name,
    )
    .await?
    {
        PreferencesOutcome::Updated(record) => Ok(Json(PreferencesBody::from(record))),
        PreferencesOutcome::Conflict => Err(support::revision_conflict().into()),
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route(
            "/api/projects/{projectId}/threads",
            get(list_threads).post(create_thread),
        )
        .route(
            "/api/projects/{projectId}/threads/{threadId}/messages",
            get(list_messages).post(create_message),
        )
        .route("/api/preferences", get(get_preferences).put(update_preferences))
        .with_state(state)
}
