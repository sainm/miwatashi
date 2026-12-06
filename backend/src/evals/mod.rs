mod error;
mod expectation;
mod hash;
mod models;
mod store;
mod worker;

pub use worker::spawn_worker;
pub(crate) use store::recover_interrupted;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use serde_json::json;

use crate::runs::AppState;
use crate::support;
use error::EvalsError;
use models::{
    CreateEvalCaseRequest, CreateEvalCaseVersionRequest, CreateEvalRunRequest, EvalCaseBody, EvalCaseVersionBody,
    EvalRunBody, EvalRunDetailBody, EvalResultBody, ReplayEvalRunRequest,
};
use store::{CaseOutcome, CaseVersionOutcome, RunOutcome};

async fn authorize(state: &AppState, project_id: &str, accepted: &[&str]) -> Result<(), EvalsError> {
    let Some(roles) = store::member_roles(state.store.pool(), &crate::identity::subject(), project_id).await? else {
        return Err(support::not_found("プロジェクトが見つかりません。").into());
    };
    if support::permitted(&roles, accepted) {
        Ok(())
    } else {
        Err(EvalsError::forbidden("この操作を行う権限がありません。"))
    }
}

async fn list_cases(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<EvalCaseBody>>, EvalsError> {
    support::validate_identifier(&project_id, "projectId")?;
    authorize(&state, &project_id, &support::READ_ROLES).await?;
    let cases = store::list_cases(state.store.pool(), &project_id).await?;
    Ok(Json(cases.into_iter().map(EvalCaseBody::from).collect()))
}

async fn create_case(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    support::JsonBody(request): support::JsonBody<CreateEvalCaseRequest>,
) -> Result<(StatusCode, Json<EvalCaseBody>), EvalsError> {
    support::validate_identifier(&project_id, "projectId")?;
    support::validate_identifier(&request.request_id, "requestId")?;
    support::validate_required_text(&request.key, 100, "key")?;
    authorize(&state, &project_id, &support::AUTHOR_ROLES).await?;
    let request_hash = support::content_hash(&json!({ "key": request.key }));
    match store::create_case(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        &request.request_id,
        &request_hash,
        &request.key,
    )
    .await?
    {
        CaseOutcome::Created(record) => Ok((StatusCode::CREATED, Json(EvalCaseBody::from(record)))),
        CaseOutcome::Existing(record) => Ok((StatusCode::OK, Json(EvalCaseBody::from(record)))),
        CaseOutcome::Conflict => Err(support::request_conflict(
            "同じ key のケースが既に存在するか、同じ requestId で異なる内容が送信されました。",
        )
        .into()),
        CaseOutcome::Missing => Err(support::not_found("プロジェクトが見つかりません。").into()),
    }
}

async fn list_case_versions(
    State(state): State<AppState>,
    Path((project_id, case_id)): Path<(String, String)>,
) -> Result<Json<Vec<EvalCaseVersionBody>>, EvalsError> {
    support::validate_identifier(&project_id, "projectId")?;
    let case_id = support::parse_id(&case_id, "caseId")?;
    authorize(&state, &project_id, &support::READ_ROLES).await?;
    let Some(versions) = store::list_case_versions(state.store.pool(), &project_id, case_id).await? else {
        return Err(support::not_found("ケースが見つかりません。").into());
    };
    Ok(Json(versions.into_iter().map(EvalCaseVersionBody::from).collect()))
}

async fn create_case_version(
    State(state): State<AppState>,
    Path((project_id, case_id)): Path<(String, String)>,
    support::JsonBody(request): support::JsonBody<CreateEvalCaseVersionRequest>,
) -> Result<(StatusCode, Json<EvalCaseVersionBody>), EvalsError> {
    support::validate_identifier(&project_id, "projectId")?;
    support::validate_identifier(&request.request_id, "requestId")?;
    let case_id = support::parse_id(&case_id, "caseId")?;
    support::validate_required_text(&request.objective, 4000, "objective")?;
    support::validate_object(&request.expected, "expected")?;
    // 判定できないケース版を作らない。未知の条件は拒否し、条件ゼロ件は 422 にする。
    match expectation::parse(&request.expected) {
        Ok(_) => {}
        Err(expectation::ExpectationError::Empty) => {
            return Err(support::invalid_transition(
                "判定条件を 1 件以上指定してください（requiredTaskKinds、requiredTargetRefs、minVerifiedEvidence、allowedImpactStates）。",
            )
            .into());
        }
        Err(expectation::ExpectationError::Invalid(message)) => {
            return Err(support::invalid_input(message).into());
        }
    }
    authorize(&state, &project_id, &support::AUTHOR_ROLES).await?;
    let request_hash = support::content_hash(&json!({
        "objective": request.objective,
        "expected": request.expected,
    }));
    match store::create_case_version(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        case_id,
        &request.request_id,
        &request_hash,
        &request.objective,
        &request.expected,
    )
    .await?
    {
        CaseVersionOutcome::Created(record) | CaseVersionOutcome::Existing(record) => {
            Ok((StatusCode::CREATED, Json(EvalCaseVersionBody::from(record))))
        }
        CaseVersionOutcome::Conflict => {
            Err(support::request_conflict("同じ requestId で異なる内容が送信されました。").into())
        }
        CaseVersionOutcome::Missing => Err(support::not_found("ケースが見つかりません。").into()),
    }
}

async fn list_runs(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<EvalRunBody>>, EvalsError> {
    support::validate_identifier(&project_id, "projectId")?;
    authorize(&state, &project_id, &support::READ_ROLES).await?;
    let runs = store::list_runs(state.store.pool(), &project_id).await?;
    Ok(Json(runs.into_iter().map(EvalRunBody::from).collect()))
}

async fn create_run(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    support::JsonBody(request): support::JsonBody<CreateEvalRunRequest>,
) -> Result<(StatusCode, Json<EvalRunBody>), EvalsError> {
    support::validate_identifier(&project_id, "projectId")?;
    support::validate_identifier(&request.request_id, "requestId")?;
    support::validate_positive(request.baseline_release_id, "baselineReleaseId")?;
    support::validate_positive(request.comparison_release_id, "comparisonReleaseId")?;
    support::validate_required_text(&request.runtime_profile, 100, "runtimeProfile")?;
    for case_version_id in &request.case_version_ids {
        support::validate_positive(*case_version_id, "caseVersionIds")?;
    }
    authorize(&state, &project_id, &support::AUTHOR_ROLES).await?;
    let source_mode = request.source_mode.as_deref().unwrap_or("local_sources");
    support::validate_choice(source_mode, &["agent_only", "local_sources"], "sourceMode")?;
    let mut source_ids = request.source_ids;
    if let Some(ids) = &mut source_ids {
        if source_mode != "local_sources" || ids.is_empty() || ids.len() > crate::runtime::MAX_SOURCES_PER_EXECUTION {
            return Err(support::invalid_input("sourceIds は資料あり評価で 1〜32 件指定してください。").into());
        }
        for id in ids.iter() {
            support::validate_positive(*id, "sourceIds")?;
        }
        ids.sort_unstable();
        ids.dedup();
    }
    let mut canonical = json!({
        "baselineReleaseId": request.baseline_release_id,
        "comparisonReleaseId": request.comparison_release_id,
        "runtimeProfile": request.runtime_profile,
        "caseVersionIds": request.case_version_ids,
    });
    // Keep historical request IDs replayable when using the same legacy defaults.
    if source_mode == "agent_only" {
        canonical["sourceMode"] = json!(source_mode);
    }
    if let Some(ids) = &source_ids {
        canonical["sourceIds"] = json!(ids);
    }
    let request_hash = support::content_hash(&canonical);
    run_response(store::create_run(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        &request.request_id,
        &request_hash,
        request.baseline_release_id,
        request.comparison_release_id,
        &request.runtime_profile,
        &request.case_version_ids,
        source_mode,
        source_ids.as_deref(),
    )
    .await?)
}

async fn replay_run(
    State(state): State<AppState>,
    Path((project_id, eval_run_id)): Path<(String, String)>,
    support::JsonBody(request): support::JsonBody<ReplayEvalRunRequest>,
) -> Result<(StatusCode, Json<EvalRunBody>), EvalsError> {
    support::validate_identifier(&project_id, "projectId")?;
    support::validate_identifier(&request.request_id, "requestId")?;
    let eval_run_id = support::parse_id(&eval_run_id, "evalRunId")?;
    authorize(&state, &project_id, &support::AUTHOR_ROLES).await?;
    let mut connection = state.store.pool().acquire().await?;
    let original = store::run_record(&mut connection, &project_id, eval_run_id).await?;
    drop(connection);
    let Some(original) = original else {
        return Err(support::not_found("評価実行が見つかりません。").into());
    };
    if original.source_mode == "legacy_unpinned" || original.case_version_ids.is_empty() {
        return Err(support::invalid_transition("元の実行の資料構成またはケース版が確定していないため、再実行できません。").into());
    }
    let request_hash = support::content_hash(&json!({ "replayEvalRunId": eval_run_id }));
    // Some(empty) is intentional: do not look up current sources when the original had none.
    run_response(store::create_run(
        state.store.pool(),
        &crate::identity::subject(),
        &project_id,
        &request.request_id,
        &request_hash,
        original.baseline_release_id,
        original.comparison_release_id,
        &original.runtime_profile,
        &original.case_version_ids,
        &original.source_mode,
        Some(&original.source_ids),
    ).await?)
}

fn run_response(outcome: RunOutcome) -> Result<(StatusCode, Json<EvalRunBody>), EvalsError> {
    match outcome {
        RunOutcome::Created(record) => Ok((StatusCode::ACCEPTED, Json(EvalRunBody::from(record)))),
        RunOutcome::Existing(record) => Ok((StatusCode::OK, Json(EvalRunBody::from(record)))),
        RunOutcome::Conflict => {
            Err(support::request_conflict("同じ requestId で異なる内容が送信されました。").into())
        }
        RunOutcome::Missing => Err(support::not_found("プロジェクトが見つかりません。").into()),
        RunOutcome::UnsupportedSelfComparison => Err(support::invalid_input(
            "基準版と比較版は異なる版を指定してください。ただし品質ゲート用の版は同じ版を指定できます。"
        ).into()),
        RunOutcome::UnknownRelease => Err(support::not_found("指定された Engine 版が見つかりません。").into()),
        RunOutcome::UnknownSourceVersion => Err(support::not_found("指定された資料版が見つかりません。").into()),
        RunOutcome::UnknownCaseVersion => Err(support::not_found("指定されたケース版が見つかりません。").into()),
    }
}

async fn get_run(
    State(state): State<AppState>,
    Path((project_id, eval_run_id)): Path<(String, String)>,
) -> Result<Json<EvalRunDetailBody>, EvalsError> {
    support::validate_identifier(&project_id, "projectId")?;
    let eval_run_id = support::parse_id(&eval_run_id, "evalRunId")?;
    authorize(&state, &project_id, &support::READ_ROLES).await?;
    let Some((record, results)) = store::get_run_detail(state.store.pool(), &project_id, eval_run_id).await? else {
        return Err(support::not_found("評価実行が見つかりません。").into());
    };
    Ok(Json(EvalRunDetailBody {
        eval_run: EvalRunBody::from(record),
        results: results.into_iter().map(EvalResultBody::from).collect(),
    }))
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route(
            "/api/projects/{projectId}/evals/cases",
            get(list_cases).post(create_case),
        )
        .route(
            "/api/projects/{projectId}/evals/cases/{caseId}/versions",
            get(list_case_versions).post(create_case_version),
        )
        .route(
            "/api/projects/{projectId}/evals/runs",
            get(list_runs).post(create_run),
        )
        .route("/api/projects/{projectId}/evals/runs/{evalRunId}", get(get_run))
        .route("/api/projects/{projectId}/evals/runs/{evalRunId}/replays", post(replay_run))
        .with_state(state)
}
