use std::time::Duration;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};

use super::execution_store::{AdapterInfo, CancelOutcome, ClaimedExecution, EnqueueOutcome, ExecutionRecord, FinalizeOutcome};
use super::{ApiError, AppState, ProjectQuery, timestamp, validate_identifier, validate_positive};
use crate::runtime::{
    CancellationSignal, ExecutionFailure, ExecutionInput, ExecutionOutput, MAX_OPEN_QUESTIONS, MAX_SOURCES_PER_EXECUTION, ProgressSink,
};

const POLL_INTERVAL: Duration = Duration::from_millis(400);
const CANCEL_POLL: Duration = Duration::from_millis(300);

#[derive(Serialize)]
pub struct ExecutionBody {
    id: i64,
    #[serde(rename = "runId")]
    run_id: i64,
    status: String,
    mode: String,
    adapter: String,
    #[serde(rename = "adapterVersion")]
    adapter_version: String,
    #[serde(rename = "sourceIds")]
    source_ids: Vec<i64>,
    #[serde(rename = "externalEvidenceIds")]
    external_evidence_ids: Vec<i64>,
    #[serde(rename = "externalSnapshotId", skip_serializing_if = "Option::is_none")]
    external_snapshot_id: Option<i64>,
    #[serde(rename = "resultKind")]
    result_kind: Option<String>,
    #[serde(rename = "failureCode")]
    failure_code: Option<String>,
    #[serde(rename = "queuedAt")]
    queued_at: String,
    #[serde(rename = "startedAt")]
    started_at: Option<String>,
    #[serde(rename = "finishedAt")]
    finished_at: Option<String>,
}

impl From<ExecutionRecord> for ExecutionBody {
    fn from(record: ExecutionRecord) -> Self {
        Self {
            id: record.id,
            run_id: record.run_id,
            status: record.status,
            mode: record.mode,
            adapter: record.adapter,
            adapter_version: record.adapter_version,
            source_ids: record.source_ids,
            external_evidence_ids: record.external_evidence_ids,
            external_snapshot_id: record.external_snapshot_id,
            result_kind: record.result_kind,
            failure_code: record.failure_code,
            queued_at: timestamp(record.queued_at),
            started_at: record.started_at.map(timestamp),
            finished_at: record.finished_at.map(timestamp),
        }
    }
}

#[derive(Serialize)]
pub struct FindingBody {
    id: i64,
    #[serde(rename = "runId")]
    run_id: i64,
    #[serde(rename = "executionId")]
    execution_id: i64,
    target: serde_json::Value,
    #[serde(rename = "impactState")]
    impact_state: String,
    rationale: String,
    #[serde(rename = "openQuestions")]
    open_questions: Vec<String>,
    #[serde(rename = "evidenceSequences")]
    evidence_sequences: Vec<i32>,
    #[serde(rename = "reviewState")]
    review_state: String,
    revision: i32,
    #[serde(rename = "confirmedAt")]
    confirmed_at: Option<String>,
}

impl From<super::execution_store::FindingRecord> for FindingBody {
    fn from(record: super::execution_store::FindingRecord) -> Self {
        Self {
            id: record.id,
            run_id: record.run_id,
            execution_id: record.execution_id,
            target: record.target,
            impact_state: record.impact_state,
            rationale: record.rationale,
            open_questions: record.open_questions,
            evidence_sequences: record.evidence_sequences,
            review_state: record.review_state,
            revision: record.revision,
            confirmed_at: record.confirmed_at.map(timestamp),
        }
    }
}

#[derive(Serialize)]
pub struct ExecutionDetailBody {
    execution: ExecutionBody,
    findings: Vec<FindingBody>,
}

#[derive(Deserialize)]
pub struct CreateExecutionRequest {
    #[serde(rename = "requestId")]
    request_id: String,
    #[serde(rename = "sourceIds")]
    source_ids: Option<Vec<i64>>,
    #[serde(rename = "includeReadOnlyMcp", default)]
    include_read_only_mcp: bool,
    #[serde(rename = "includeVerifiedExternalEvidence", default)]
    include_verified_external_evidence: bool,
    #[serde(rename = "externalSnapshotId")]
    external_snapshot_id: Option<i64>,
}

fn normalize_source_ids(ids: Option<Vec<i64>>) -> Result<Option<Vec<i64>>, ApiError> {
    let Some(mut list) = ids else {
        return Ok(None);
    };
    if list.len() > MAX_SOURCES_PER_EXECUTION {
        return Err(ApiError::bad_request(format!(
            "実行対象の資料は {MAX_SOURCES_PER_EXECUTION} 件までです。"
        )));
    }
    for id in &list {
        validate_positive(*id, "資料 ID")?;
    }
    list.sort_unstable();
    list.dedup();
    Ok(Some(list))
}

pub async fn create_execution(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
    Json(request): Json<CreateExecutionRequest>,
) -> Result<(StatusCode, Json<ExecutionBody>), ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::INVESTIGATOR_ROLES).await?;
    validate_identifier(&request.request_id, "requestId")?;
    validate_positive(run_id, "Run ID")?;
    if let Some(id) = request.external_snapshot_id { validate_positive(id, "Snapshot ID")?; }
    let source_ids = normalize_source_ids(request.source_ids)?;
    // 冪等再送は実行先や Engine 版の設定より先に判定する。公開版を切り替えたあとの
    // 同じ requestId・同じ本文の再送は、既存の実行を返す。
    if let Some(existing) = state
        .store
        .find_execution_request(&query.project_id, run_id, &request.request_id)
        .await?
    {
        return if existing.source_ids == source_ids
            && existing.include_verified_external_evidence == request.include_verified_external_evidence
            && existing.include_read_only_mcp == request.include_read_only_mcp
            && existing.record.external_snapshot_id == request.external_snapshot_id
        {
            Ok((StatusCode::OK, Json(ExecutionBody::from(existing.record))))
        } else {
            Err(ApiError::conflict("同じ requestId で異なる内容が送信されました。").with_code("request_conflict"))
        };
    }
    let Some(adapter) = state.adapter.as_ref() else {
        return Err(ApiError::unavailable("実行先が設定されていません。").with_code("runtime_unconfigured"));
    };
    if request.include_read_only_mcp && adapter.mode() != "connected" {
        return Err(ApiError::unprocessable("読み取り専用 MCP には接続モードが必要です。").with_code("invalid_transition"));
    }
    let info = AdapterInfo {
        name: adapter.name().to_owned(),
        version: adapter.version().to_owned(),
        mode: adapter.mode().to_owned(),
    };
    let selected_release = state.store.engine_release_for_run(&query.project_id, run_id).await?;
    if let Some(release_id) = selected_release {
        if !crate::registry::store::permits_release_runtime(state.store.pool(), &query.project_id, release_id, adapter).await? {
            return Err(ApiError::unprocessable(
                "Engine の公開時と現在の実行環境が一致しません。現在の環境で評価と公開をやり直してください。",
            ).with_code("invalid_transition"));
        }
    }
    let engine_release_id = if adapter.mode() == "connected" {
        match selected_release {
            Some(release_id) => Some(release_id),
            None => {
                return Err(
                    ApiError::unavailable("公開済みの Engine 版がありません。").with_code("runtime_unconfigured")
                );
            }
        }
    } else {
        None
    };
    match state
        .store
        .enqueue_with_engine(
            &query.project_id,
            run_id,
            &request.request_id,
            source_ids.as_deref(),
            &info,
            engine_release_id,
            request.include_verified_external_evidence,
            request.include_read_only_mcp,
            request.external_snapshot_id,
        )
        .await?
    {
        EnqueueOutcome::Created(record) => Ok((StatusCode::ACCEPTED, Json(ExecutionBody::from(record)))),
        EnqueueOutcome::Existing(record) => Ok((StatusCode::OK, Json(ExecutionBody::from(record)))),
        EnqueueOutcome::Conflict => {
            Err(ApiError::conflict("同じ requestId で異なる内容が送信されました。").with_code("request_conflict"))
        }
        EnqueueOutcome::Missing => Err(ApiError::not_found("Run または資料が見つかりません。")),
        EnqueueOutcome::PluginUnauthorized => Err(ApiError::unprocessable(
            "エンジンが参照する市場資産の利用許可が無効です。",
        ).with_code("invalid_transition")),
        EnqueueOutcome::ExternalEvidenceUnavailable => Err(ApiError::unprocessable(
            "外部根拠の利用には、接続モードとこの Run の固定版で再確認済みの引用が必要です。",
        ).with_code("invalid_transition")),
        EnqueueOutcome::ExternalSnapshotUnavailable => Err(ApiError::unprocessable(
            "Run に固定した外部接続の Snapshot を一つ選択してください。他の外部照会方式とは併用できません。",
        ).with_code("invalid_transition")),
        EnqueueOutcome::Active => {
            Err(ApiError::conflict("この Run には未終端の実行があります。").with_code("execution_active"))
        }
    }
}

pub async fn list_executions(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<Vec<ExecutionBody>>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::READ_ROLES).await?;
    validate_positive(run_id, "Run ID")?;
    let Some(executions) = state.store.list_executions(&query.project_id, run_id).await? else {
        return Err(ApiError::not_found("Run が見つかりません。"));
    };
    Ok(Json(executions.into_iter().map(ExecutionBody::from).collect()))
}

pub async fn get_execution(
    State(state): State<AppState>,
    Path((run_id, execution_id)): Path<(i64, i64)>,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<ExecutionDetailBody>, ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::READ_ROLES).await?;
    validate_positive(run_id, "Run ID")?;
    validate_positive(execution_id, "実行 ID")?;
    let Some((execution, findings)) = state
        .store
        .get_execution(&query.project_id, run_id, execution_id)
        .await?
    else {
        return Err(ApiError::not_found("実行が見つかりません。"));
    };
    Ok(Json(ExecutionDetailBody {
        execution: ExecutionBody::from(execution),
        findings: findings.into_iter().map(FindingBody::from).collect(),
    }))
}

pub async fn cancel_execution(
    State(state): State<AppState>,
    Path((run_id, execution_id)): Path<(i64, i64)>,
    Query(query): Query<ProjectQuery>,
) -> Result<(StatusCode, Json<ExecutionBody>), ApiError> {
    validate_identifier(&query.project_id, "projectId")?;
    crate::support::authorize_run(&state, &query.project_id, &crate::support::INVESTIGATOR_ROLES).await?;
    validate_positive(run_id, "Run ID")?;
    validate_positive(execution_id, "実行 ID")?;
    match state
        .store
        .request_cancel(&query.project_id, run_id, execution_id)
        .await?
    {
        CancelOutcome::Requested(record) => Ok((StatusCode::ACCEPTED, Json(ExecutionBody::from(record)))),
        CancelOutcome::Cancelled(record) => Ok((StatusCode::OK, Json(ExecutionBody::from(record)))),
        CancelOutcome::Terminal => {
            Err(ApiError::conflict("この実行は既に終端しています。").with_code("execution_terminal"))
        }
        CancelOutcome::Missing => Err(ApiError::not_found("実行が見つかりません。")),
    }
}

pub fn spawn_worker(state: AppState, mut stop: tokio::sync::watch::Receiver<bool>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let notify = state.store.subscribe();
        while !*stop.borrow() {
            // 停止要求だけ残して Worker が手放した実行を先に終端させる。
            if let Err(error) = state.store.settle_orphan_cancels().await {
                eprintln!("orphan cancel settlement failure: {error}");
            }
            if *stop.borrow() { break; }
            match state.store.claim_execution().await {
                Ok(Some(claimed)) => run_execution(&state, claimed).await,
                Ok(None) => {}
                Err(error) => eprintln!("execution claim failure: {error}"),
            }
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            tokio::select! {
                _ = stop.wait_for(|value| *value) => break,
                _ = &mut notified => {}
                _ = tokio::time::sleep(POLL_INTERVAL) => {}
            }
        }
    })
}

async fn run_execution(state: &AppState, claimed: ClaimedExecution) {
    let Some(adapter) = state.adapter.clone() else {
        let _ = state
            .store
            .settle_execution(claimed.run_id, claimed.id, Some("engine_unavailable"))
            .await;
        return;
    };
    if let Some(release) = &claimed.engine {
        let rejection = match crate::registry::store::permits_release_runtime(
            state.store.pool(), &claimed.project_id, release.release_id, &adapter,
        ).await {
            Ok(true) => None,
            Ok(false) => Some("engine_quality_runtime_changed"),
            Err(error) => {
                eprintln!("quality runtime check failed: {error}");
                Some("storage_failed")
            }
        };
        if let Some(code) = rejection {
            let _ = state.store.settle_execution(claimed.run_id, claimed.id, Some(code)).await;
            return;
        }
    }
    let cancellation = CancellationSignal::new();
    let watcher = {
        let store = state.store.clone();
        let cancellation = cancellation.clone();
        let execution_id = claimed.id;
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(CANCEL_POLL).await;
                match store.execution_status(execution_id).await {
                    Ok(Some(status)) if status != "running" => {
                        cancellation.cancel();
                        return;
                    }
                    Ok(Some(_)) => {}
                    _ => return,
                }
            }
        })
    };
    let plan = match super::plan::read(
        state.store.pool(), &claimed.project_id, claimed.run_id, claimed.engine.as_ref().map(|engine| engine.release_id),
    ).await {
        Ok(plan) => plan.unwrap_or_default(),
        Err(error) => {
            eprintln!("execution plan load failure: {error}");
            watcher.abort();
            let _ = state.store.settle_execution(claimed.run_id, claimed.id, Some("storage_failed")).await;
            return;
        }
    };
    let assets = if let Some(release) = &claimed.engine {
        use super::engine_assets::{ReleaseAssets, load};
        let result = load(state.store.pool(), &claimed.project_id, release.release_id).await;
        let failure = match result {
            Ok(ReleaseAssets::Ready(assets)) => Ok(assets),
            Ok(ReleaseAssets::PluginUnauthorized) => Err("plugin_unauthorized"),
            Ok(ReleaseAssets::UnsupportedAsset) => Err("engine_asset_unsupported"),
            Err(error) => {
                eprintln!("execution asset load failure: {error}");
                Err("storage_failed")
            }
        };
        match failure {
            Ok(assets) => assets,
            Err(code) => {
                watcher.abort();
                let _ = state.store.settle_execution(claimed.run_id, claimed.id, Some(code)).await;
                return;
            }
        }
    } else {
        Default::default()
    };
    let mut input = ExecutionInput {
        assets,
        mcp_hint: None,
        model_only: false,
        plan,
        run_id: claimed.run_id,
        execution_id: claimed.id,
        project_id: claimed.project_id,
        title: claimed.title,
        objective: claimed.objective,
        pinned_source_ids: claimed.source_ids,
        external_evidence: claimed.external_evidence,
        external_source_gaps: Vec::new(),
        engine: claimed.engine,
    };
    let progress = ProgressSink::new(state.store.clone(), &input, cancellation.clone());
    if !input.assets.skills.is_empty() {
        let skill_versions = input.assets.skills.iter().map(|skill| skill.release_id.to_string()).collect::<Vec<_>>().join("、");
        if let Err(error) = progress.report("plan", &format!("固定 Skill 版：{skill_versions}")).await {
            watcher.abort();
            let _ = state.store.settle_execution(input.run_id, input.execution_id, Some(error.code())).await;
            return;
        }
    }
    if let Some(asset) = &input.assets.mcp {
        let prepare = async {
            if !claimed.include_read_only_mcp {
                return Err("engine_mcp_opt_in_required");
            }
            if adapter.mode() != "connected" || input.assets.agent.as_ref().is_some_and(|agent| !adapter.accepts_agent_model(&agent.model)) {
                return Err("engine_asset_unsupported");
            }
            let binding = super::readonly_mcp::Binding::configured(&input.project_id, asset)?;
            progress.report("search", &format!("読み取り専用 MCP 版 {} を照会する", asset.release_id))
                .await.map_err(|error| error.code())?;
            // Verify market consent again immediately before calling the fixed operator binding.
            let release = input.engine.as_ref().ok_or("engine_mcp_unconfigured")?;
            let mut connection = state.store.pool().acquire().await.map_err(|_| "storage_failed")?;
            if !super::engine_assets::permits_market_assets(&mut connection, &input.project_id, release.release_id, false)
                .await.map_err(|_| "storage_failed")? {
                return Err("plugin_unauthorized");
            }
            drop(connection);
            let hint = binding.read(asset, &input.objective).await?;
            progress.report("verify", &format!("MCP 版 {} ／ {} の応答を受領（未検証ヒント）", hint.asset_release_id, hint.tool))
                .await.map_err(|error| error.code())?;
            Ok(hint)
        };
        let outcome = tokio::select! {
            biased;
            _ = cancellation.wait() => Err("engine_interrupted"),
            result = prepare => result,
        };
        match outcome {
            Ok(hint) => input.mcp_hint = Some(hint),
            Err(code) => {
                watcher.abort();
                let _ = state.store.settle_execution(input.run_id, input.execution_id, Some(code)).await;
                return;
            }
        }
    }
    if claimed.include_read_only_mcp && input.assets.mcp.is_none() {
        watcher.abort();
        let _ = state.store.settle_execution(input.run_id, input.execution_id, Some("engine_mcp_unconfigured")).await;
        return;
    }
    let outcome = tokio::select! {
        biased;
        _ = cancellation.wait() => Err(ExecutionFailure::Interrupted),
        result = async {
            if let Some(id) = claimed.external_snapshot_id {
                let mut conn = state.store.pool().acquire().await.map_err(|_| ExecutionFailure::StorageFailed)?;
                let snapshot = crate::knowledge::run_snapshot::Snapshot::resolve(
                    &mut conn, &input.project_id, input.run_id, id,
                ).await.map_err(|_| ExecutionFailure::StorageFailed)?.ok_or(ExecutionFailure::Unavailable)?;
                drop(conn);
                if state.store.execution_status(input.execution_id).await
                    .map_err(|_| ExecutionFailure::StorageFailed)?.as_deref() != Some("running")
                {
                    return Err(ExecutionFailure::Interrupted);
                }
                let hits = snapshot.search(&input.project_id, &input.objective).await;
                let (status, pins, gaps) = state.store.record_snapshot_search(input.execution_id, input.run_id, &snapshot, hits)
                    .await.map_err(|error| {
                        eprintln!("snapshot search persistence failure: {error}");
                        ExecutionFailure::StorageFailed
                    })?.ok_or(ExecutionFailure::Interrupted)?;
                if pins.is_empty() {
                    let is_partial = status == "partial";
                    return Ok(ExecutionOutput {
                        result_kind: if is_partial { "insufficient_evidence".to_owned() } else { status },
                        findings: Vec::new(), evidence_refs: Vec::new(), evidence_scopes: Vec::new(),
                        examined_scopes: Vec::new(), open_questions: source_gap_questions(&gaps),
                    });
                }
                input.external_evidence = pins;
                input.external_source_gaps = gaps;
            }
            let mut output = adapter.execute(&input, &progress, &cancellation).await?;
            if !input.external_source_gaps.is_empty() {
                apply_snapshot_partial(&mut output, &input.external_source_gaps)?;
            }
            Ok(output)
        } => result,
    };
    watcher.abort();
    match outcome {
        Ok(output) => match state.store.finalize_execution(claimed.run_id, claimed.id, &output).await {
            Ok(FinalizeOutcome::Saved) => {}
            Ok(FinalizeOutcome::Discarded) => {
                // 停止要求と完成が競合した。結果は捨てるが、実行は終端させる。
                let _ = state.store.settle_execution(claimed.run_id, claimed.id, None).await;
            }
            Ok(FinalizeOutcome::InvalidEvidence) | Ok(FinalizeOutcome::InvalidFinding) => {
                let _ = state
                    .store
                    .settle_execution(claimed.run_id, claimed.id, Some("engine_invalid_output"))
                    .await;
            }
            Err(error) => {
                eprintln!("execution finalize failure: {error}");
                let _ = state
                    .store
                    .settle_execution(claimed.run_id, claimed.id, Some("storage_failed"))
                    .await;
            }
        },
        Err(failure) => {
            let code = match failure {
                ExecutionFailure::Interrupted => None,
                other => Some(other.code()),
            };
            let _ = state.store.settle_execution(claimed.run_id, claimed.id, code).await;
        }
    }
}

fn source_gap_questions(gaps: &[crate::knowledge::search::SourceGap]) -> Vec<String> {
    gaps.iter().map(|gap| {
        let scope = gap.related_source_id.as_ref()
            .map_or_else(|| gap.source_id.clone(), |available| format!("{available} → {}", gap.source_id));
        format!("{scope}：未確認（{}）。", gap.reason.text())
    }).collect()
}

fn apply_snapshot_partial(
    output: &mut ExecutionOutput, gaps: &[crate::knowledge::search::SourceGap],
) -> Result<(), ExecutionFailure> {
    // Coverage came from MCP, not model prose. Never finalize a definite conclusion
    // from an explicitly incomplete Snapshot, even if it cites an available quote.
    if output.result_kind != "insufficient_evidence"
        || output.findings.iter().any(|finding| finding.impact_state != "unknown")
    {
        return Err(ExecutionFailure::InvalidOutput);
    }
    let mut questions = source_gap_questions(gaps);
    for question in output.open_questions.drain(..) {
        if !questions.contains(&question) {
            questions.push(question);
        }
    }
    if questions.len() > MAX_OPEN_QUESTIONS {
        return Err(ExecutionFailure::InvalidOutput);
    }
    output.open_questions = questions;
    Ok(())
}
