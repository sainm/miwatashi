//! Evals 実行ワーカー。`queued` の評価実行を引き受け、case×side の結果を 1 件ずつ保存する。
//!
//! 実行先が未設定でも `queued` のまま残さず、必ず終端させる。
//! 結果の分類は P09 に従う: 評価条件の不一致は `failed`、実行先の障害は `error`、
//! 実行できなかったケースは `not_evaluated`。

use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::expectation::{self, ExpectationError};
use super::store::{self, ClaimedEvalRun, EvalCaseWork};
use crate::runs::AppState;
use crate::runtime::{Adapter, CancellationSignal, ExecutionInput, ProgressSink};

const POLL_INTERVAL: Duration = Duration::from_millis(1000);

pub fn spawn_worker(state: AppState, mut stop: tokio::sync::watch::Receiver<bool>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let pool = state.store.pool().clone();
        while !*stop.borrow() {
            match store::claim_run(&pool).await {
                Ok(Some(claimed)) => run_eval(&state, claimed).await,
                Ok(None) => {}
                Err(error) => eprintln!("eval claim failure: {error}"),
            }
            tokio::select! {
                _ = stop.wait_for(|value| *value) => break,
                _ = tokio::time::sleep(POLL_INTERVAL) => {}
            }
        }
    })
}

pub(crate) async fn run_eval(state: &AppState, claimed: ClaimedEvalRun) {
    let pool = state.store.pool();
    if claimed.source_mode == "legacy_unpinned" {
        settle(pool, claimed.id, "failed", Some("eval_sources_not_pinned")).await;
        return;
    }
    let Some(adapter) = state.adapter.clone() else {
        // 実行先がないまま queued を残さない。結果は書かず、実行自体を失敗にする。
        settle(pool, claimed.id, "failed", Some("engine_unavailable")).await;
        return;
    };
    if adapter.name() != claimed.runtime_profile {
        settle(pool, claimed.id, "failed", Some("runtime_profile_mismatch")).await;
        return;
    }
    let cases = match store::run_cases(pool, claimed.id).await {
        Ok(cases) => cases,
        Err(error) => {
            eprintln!("eval case load failure: {error}");
            settle(pool, claimed.id, "failed", Some("storage_failed")).await;
            return;
        }
    };
    if cases.is_empty() {
        settle(pool, claimed.id, "failed", Some("no_cases")).await;
        return;
    }
    let mut errored = 0usize;
    for case in &cases {
        let release_id = if case.side == "baseline" {
            claimed.baseline_release_id
        } else {
            claimed.comparison_release_id
        };
        let before_fingerprint = adapter.gate_fingerprint();
        let (status, detail) = evaluate(state, &adapter, &claimed, case, release_id, &claimed.source_ids).await;
        if status == "error" {
            errored += 1;
        }
        let after_fingerprint = adapter.gate_fingerprint();
        let attested = before_fingerprint.as_deref().filter(|fingerprint| after_fingerprint.as_deref() == Some(*fingerprint));
        if let Err(error) = store::insert_result(pool, claimed.id, case.case_version_id, &case.side, status, &detail, attested).await
        {
            eprintln!("eval result failure: {error}");
            settle(pool, claimed.id, "failed", Some("storage_failed")).await;
            return;
        }
    }
    // 1 件も実行できなかった実行を succeeded にしない。
    if errored == cases.len() {
        settle(pool, claimed.id, "failed", Some("execution_failed")).await;
    } else {
        settle(pool, claimed.id, "succeeded", None).await;
    }
}

async fn evaluate(
    state: &AppState,
    adapter: &Adapter,
    claimed: &ClaimedEvalRun,
    case: &EvalCaseWork,
    release_id: i64,
    source_ids: &[i64],
) -> (&'static str, Value) {
    let pool = state.store.pool();
    let mut base = base_detail(adapter, claimed, case, release_id, source_ids);
    let engine = match store::engine_spec(pool, &claimed.project_id, release_id).await {
        Ok(Some(spec)) => spec,
        Ok(None) => {
            return (
                "error",
                with_reason(base, "engine_release_missing", "指定された Engine 版が見つかりません。"),
            );
        }
        Err(error) => {
            eprintln!("eval engine load failure: {error}");
            return ("error", with_reason(base, "storage_failed", "Engine 版の取得に失敗しました。"));
        }
    };
    use crate::runs::engine_assets::{ReleaseAssets, load};
    let assets = match load(pool, &claimed.project_id, release_id).await {
        Ok(ReleaseAssets::Ready(assets)) if assets.mcp.is_none() => assets,
        Ok(ReleaseAssets::Ready(_)) => return ("error", with_reason(base, "engine_mcp_opt_in_required", "評価実行に外部 MCP の利用許可はありません。")),
        Ok(ReleaseAssets::PluginUnauthorized) => return ("error", with_reason(base, "plugin_unauthorized", "市場資産の利用許可が無効です。")),
        Ok(ReleaseAssets::UnsupportedAsset) => return ("error", with_reason(base, "engine_asset_unsupported", "この実行先では利用できない資産です。")),
        Err(error) => {
            eprintln!("eval asset load failure: {error}");
            return ("error", with_reason(base, "storage_failed", "参照資産の取得に失敗しました。"));
        }
    };
    let expectation = match expectation::parse(&case.expected) {
        Ok(expectation) => expectation,
        Err(ExpectationError::Empty) => {
            return (
                "not_evaluated",
                with_reason(base, "expectation_empty", "判定条件が 1 件も指定されていません。"),
            );
        }
        Err(ExpectationError::Invalid(message)) => {
            return ("not_evaluated", with_reason(base, "expectation_unsupported", &message));
        }
    };
    // 実行レコードを持たないので、進捗は保存せずタスク種別だけ記録する。
    let cancellation = CancellationSignal::new();
    let (progress, stages) = ProgressSink::recording(cancellation.clone());
    let plan = crate::runs::plan::InvestigationPlan::for_eval(&case.objective, &engine);
    let input = ExecutionInput {
        assets,
        mcp_hint: None,
        model_only: true,
        plan,
        run_id: 0,
        execution_id: 0,
        project_id: claimed.project_id.clone(),
        title: format!("{} v{}", case.key, case.version_no),
        objective: case.objective.clone(),
        pinned_source_ids: source_ids.to_vec(),
        external_evidence: Vec::new(),
        external_source_gaps: Vec::new(),
        engine: Some(engine),
    };
    let started = Instant::now();
    let output = adapter.execute(&input, &progress, &cancellation).await;
    // Round up to avoid treating a sub-millisecond measurement as absent or free.
    let elapsed_ms = started.elapsed().as_nanos().div_ceil(1_000_000).max(1);
    base["adapterElapsedMs"] = json!(u64::try_from(elapsed_ms).unwrap_or(u64::MAX));
    let search = stages.local_search();
    match output {
        Ok(output) => {
            let mut judgement = expectation::judge_with_mode(&expectation, &output, &stages.kinds(), source_ids, claimed.source_mode == "agent_only");
            expectation::judge_pinned_retrieval(&mut judgement, &expectation, &output, source_ids, search.as_ref());
            (judgement.status, merge(base, judgement.detail))
        }
        Err(failure) => {
            let mut detail = with_reason(base, failure.code(), "実行先で障害が発生しました。");
            if let Some(trace) = search {
                detail["localSearchState"] = json!(trace.state);
                detail["localSearch"] = json!(trace);
            }
            ("error", detail)
        },
    }
}

fn base_detail(
    adapter: &Adapter,
    claimed: &ClaimedEvalRun,
    case: &EvalCaseWork,
    release_id: i64,
    source_ids: &[i64],
) -> Value {
    json!({
        "caseKey": case.key,
        "caseVersionId": case.case_version_id,
        "caseVersionNo": case.version_no,
        "engineReleaseId": release_id,
        "runtimeProfile": claimed.runtime_profile,
        "adapter": adapter.name(),
        "adapterVersion": adapter.version(),
        "runtimeMismatch": adapter.name() != claimed.runtime_profile,
        "sourceMode": claimed.source_mode,
        "sourceIds": source_ids,
    })
}

fn with_reason(mut base: Value, reason: &str, message: &str) -> Value {
    if let Some(object) = base.as_object_mut() {
        object.insert("reason".to_owned(), json!(reason));
        object.insert("message".to_owned(), json!(message));
    }
    base
}

fn merge(base: Value, extra: Value) -> Value {
    let mut object = match base {
        Value::Object(object) => object,
        _ => Map::new(),
    };
    if let Value::Object(extra) = extra {
        for (key, value) in extra {
            object.insert(key, value);
        }
    }
    Value::Object(object)
}

async fn settle(pool: &sqlx::PgPool, eval_run_id: i64, state: &str, failure_code: Option<&str>) {
    if let Err(error) = store::settle_run(pool, eval_run_id, state, failure_code).await {
        eprintln!("eval settle failure: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runs::{Store, TEST_LOCK};
    use crate::runtime::fixture::FixtureAdapter;
    use sqlx::Row;

    const DOCUMENT: &str = "# 受付\n受付番号は必須。\n受付番号が空の場合は、入力者に差し戻す。\n";
    const OBJECTIVE: &str = "受付番号を任意にした場合の影響";

    struct Fixture {
        store: Store,
        project_id: String,
        _guard: tokio::sync::MutexGuard<'static, ()>,
    }

    async fn prepare() -> Fixture {
        let guard = TEST_LOCK.lock().await;
        let url =
            std::env::var("MIWATASHI_TEST_DATABASE_URL").expect("MIWATASHI_TEST_DATABASE_URL を設定してください。");
        let store = Store::connect(&url).await.expect("connect");
        store.initialize().await.expect("migrate");
        // 他のテストが残した queued を巻き込まない。
        sqlx::query(
            "UPDATE eval_runs SET state = 'failed', failure_code = 'engine_interrupted', finished_at = now() WHERE state IN ('queued', 'running')",
        )
        .execute(store.pool())
        .await
        .expect("settle leftovers");
        let project_id = format!(
            "eval-worker-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        );
        sqlx::query("INSERT INTO subjects (id, kind, display_name) VALUES ('local-user', 'user', 'local') ON CONFLICT (id) DO NOTHING")
            .execute(store.pool())
            .await
            .expect("subject");
        sqlx::query("INSERT INTO projects (id, display_name) VALUES ($1, 'Evals worker test')")
            .bind(&project_id)
            .execute(store.pool())
            .await
            .expect("project");
        Fixture {
            store,
            project_id,
            _guard: guard,
        }
    }

    /// Engine を 1 件作り、baseline/comparison の 2 版を公開する。
    async fn publish_releases(store: &Store, project_id: &str) -> (i64, i64) {
        let engine_id: i64 = sqlx::query_scalar(
            "INSERT INTO engines (project_id, name, draft_json) VALUES ($1, '標準エンジン', '{}'::jsonb) RETURNING id",
        )
        .bind(project_id)
        .fetch_one(store.pool())
        .await
        .expect("engine");
        let mut releases = Vec::new();
        for release_no in 1..=2 {
            let release_id: i64 = sqlx::query_scalar(
                "INSERT INTO engine_releases (engine_id, release_no, revision, content_hash, content_json, budget_json) VALUES ($1, $2, 1, $3, '{}'::jsonb, '{}'::jsonb) RETURNING id",
            )
            .bind(engine_id)
            .bind(release_no)
            .bind(format!("hash-{release_no}"))
            .fetch_one(store.pool())
            .await
            .expect("release");
            releases.push(release_id);
        }
        (releases[0], releases[1])
    }

    async fn create_case_version(store: &Store, project_id: &str, expected: Value) -> i64 {
        let case_id: i64 =
            sqlx::query_scalar("INSERT INTO eval_cases (project_id, key) VALUES ($1, 'acceptance-number') RETURNING id")
                .bind(project_id)
                .fetch_one(store.pool())
                .await
                .expect("case");
        sqlx::query_scalar(
            "INSERT INTO eval_case_versions (case_id, version_no, objective, expected_json, content_hash) VALUES ($1, 1, $2, $3, 'hash') RETURNING id",
        )
        .bind(case_id)
        .bind(OBJECTIVE)
        .bind(expected)
        .fetch_one(store.pool())
        .await
        .expect("version")
    }

    async fn create_run(
        store: &Store,
        project_id: &str,
        baseline: i64,
        comparison: i64,
        case_version_ids: &[i64],
    ) -> i64 {
        let store::RunOutcome::Created(record) = store::create_run(
            store.pool(), crate::support::SUBJECT_ID, project_id, "worker-test-run", "worker-test-run",
            baseline, comparison, "fixture", case_version_ids, "local_sources", None,
        ).await.expect("create run") else { panic!("expected created run") };
        record.id
    }

    async fn run_state(store: &Store, run_id: i64) -> (String, Option<String>, bool) {
        let row = sqlx::query("SELECT state, failure_code, finished_at IS NOT NULL AS finished FROM eval_runs WHERE id = $1")
            .bind(run_id)
            .fetch_one(store.pool())
            .await
            .expect("run row");
        (
            row.get("state"),
            row.get("failure_code"),
            row.get::<bool, _>("finished"),
        )
    }

    async fn results(store: &Store, run_id: i64) -> Vec<(String, String, Value)> {
        let rows = sqlx::query("SELECT side, status, detail_json FROM eval_results WHERE eval_run_id = $1 ORDER BY side")
            .bind(run_id)
            .fetch_all(store.pool())
            .await
            .expect("results");
        rows.into_iter()
            .map(|row| (row.get("side"), row.get("status"), row.get("detail_json")))
            .collect()
    }

    fn state_with(store: &Store, adapter: Option<Adapter>) -> AppState {
        AppState {
            store: store.clone(),
            adapter,
        }
    }

    #[tokio::test]
    async fn unconfigured_runtime_fails_fast_instead_of_staying_queued() {
        let fixture = prepare().await;
        let (baseline, comparison) = publish_releases(&fixture.store, &fixture.project_id).await;
        let version_id =
            create_case_version(&fixture.store, &fixture.project_id, json!({ "minVerifiedEvidence": 1 })).await;
        let run_id = create_run(&fixture.store, &fixture.project_id, baseline, comparison, &[version_id]).await;

        let claimed = store::claim_run(fixture.store.pool()).await.expect("claim").expect("claimed");
        assert_eq!(claimed.id, run_id);
        run_eval(&state_with(&fixture.store, None), claimed).await;

        let (state, failure_code, finished) = run_state(&fixture.store, run_id).await;
        assert_eq!(state, "failed");
        assert_eq!(failure_code.as_deref(), Some("engine_unavailable"));
        assert!(finished);
        assert!(results(&fixture.store, run_id).await.is_empty());
    }

    #[tokio::test]
    async fn fixture_runtime_evaluates_both_sides_and_settles_run() {
        let fixture = prepare().await;
        let (baseline, comparison) = publish_releases(&fixture.store, &fixture.project_id).await;
        fixture
            .store
            .import_source(&fixture.project_id, "受付.md", DOCUMENT)
            .await
            .expect("source");
        let version_id = create_case_version(
            &fixture.store,
            &fixture.project_id,
            json!({
                "requiredTaskKinds": ["search"],
                "minVerifiedEvidence": 2,
                "allowedImpactStates": ["impact"],
            }),
        )
        .await;
        let run_id = create_run(&fixture.store, &fixture.project_id, baseline, comparison, &[version_id]).await;

        let pins = store::get_run_detail(fixture.store.pool(), &fixture.project_id, run_id).await.unwrap().unwrap().0.source_ids;
        assert_eq!(pins.len(), 1);
        let replacement = fixture.store.import_source(&fixture.project_id, "受付.md", "改訂版に根拠なし。").await.unwrap();
        assert!(matches!(replacement, crate::runs::WriteOutcome::Created(_)));

        let claimed = store::claim_run(fixture.store.pool()).await.expect("claim").expect("claimed");
        let adapter = Adapter::Fixture(FixtureAdapter::new(fixture.store.clone()));
        run_eval(&state_with(&fixture.store, Some(adapter)), claimed).await;

        let (state, failure_code, finished) = run_state(&fixture.store, run_id).await;
        assert_eq!(state, "succeeded");
        assert_eq!(failure_code, None);
        assert!(finished);
        let rows = results(&fixture.store, run_id).await;
        assert_eq!(rows.len(), 2);
        for (side, status, detail) in &rows {
            assert!(side == "baseline" || side == "comparison");
            assert_eq!(status, "passed", "{detail}");
            assert_eq!(detail["adapter"], "fixture");
            assert_eq!(detail["runtimeMismatch"], false);
            assert!(detail["adapterElapsedMs"].as_u64().is_some_and(|elapsed| elapsed > 0));
            assert_eq!(detail["sourceIds"], json!(pins));
            assert_eq!(detail["unverifiedEvidenceCount"], 0);
            assert_eq!(detail["verifiedEvidence"].as_array().expect("refs").len(), 2);
            assert_eq!(detail["checks"].as_array().expect("checks").len(), 3);
        }
    }

    #[tokio::test]
    async fn agent_only_passes_abstention_without_sending_existing_project_sources() {
        let fixture = prepare().await;
        let (baseline, comparison) = publish_releases(&fixture.store, &fixture.project_id).await;
        fixture.store.import_source(&fixture.project_id, "受付.md", DOCUMENT).await.unwrap();
        let version = create_case_version(&fixture.store, &fixture.project_id, json!({
            "requiredTaskKinds": ["plan"], "expectedResultKind": "source_unavailable", "maxUnverifiedEvidence": 0,
        })).await;
        let store::RunOutcome::Created(run) = store::create_run(
            fixture.store.pool(), crate::support::SUBJECT_ID, &fixture.project_id, "agent-only", "agent-only",
            baseline, comparison, "fixture", &[version], "agent_only", None,
        ).await.unwrap() else { panic!("expected created run") };
        assert!(run.source_ids.is_empty());
        let claimed = store::claim_run(fixture.store.pool()).await.unwrap().unwrap();
        assert!(claimed.source_ids.is_empty());
        run_eval(&state_with(&fixture.store, Some(Adapter::Fixture(FixtureAdapter::new(fixture.store.clone())))), claimed).await;
        let rows = results(&fixture.store, run.id).await;
        assert_eq!(rows.len(), 2);
        for (_, status, detail) in rows {
            assert_eq!(status, "passed", "{detail}");
            assert_eq!(detail["sourceMode"], "agent_only");
            assert_eq!(detail["sourceIds"], json!([]));
            assert_eq!(detail["verifiedEvidenceCount"], 0);
        }
    }

    #[tokio::test]
    async fn unmet_expectation_is_failed_but_run_succeeds() {
        let fixture = prepare().await;
        let (baseline, comparison) = publish_releases(&fixture.store, &fixture.project_id).await;
        fixture
            .store
            .import_source(&fixture.project_id, "受付.md", DOCUMENT)
            .await
            .expect("source");
        let version_id = create_case_version(
            &fixture.store,
            &fixture.project_id,
            json!({ "requiredTaskKinds": ["replan"], "minVerifiedEvidence": 5 }),
        )
        .await;
        let run_id = create_run(&fixture.store, &fixture.project_id, baseline, comparison, &[version_id]).await;

        let claimed = store::claim_run(fixture.store.pool()).await.expect("claim").expect("claimed");
        let adapter = Adapter::Fixture(FixtureAdapter::new(fixture.store.clone()));
        run_eval(&state_with(&fixture.store, Some(adapter)), claimed).await;

        let (state, failure_code, _) = run_state(&fixture.store, run_id).await;
        assert_eq!(state, "succeeded");
        assert_eq!(failure_code, None);
        for (_, status, detail) in results(&fixture.store, run_id).await {
            assert_eq!(status, "failed", "{detail}");
            let checks = detail["checks"].as_array().expect("checks");
            assert!(checks.iter().all(|check| check["status"] == "failed"));
        }
    }

    #[tokio::test]
    async fn run_without_cases_fails_with_no_cases() {
        let fixture = prepare().await;
        let (baseline, comparison) = publish_releases(&fixture.store, &fixture.project_id).await;
        let run_id = create_run(&fixture.store, &fixture.project_id, baseline, comparison, &[]).await;

        let claimed = store::claim_run(fixture.store.pool()).await.expect("claim").expect("claimed");
        let adapter = Adapter::Fixture(FixtureAdapter::new(fixture.store.clone()));
        run_eval(&state_with(&fixture.store, Some(adapter)), claimed).await;

        let (state, failure_code, _) = run_state(&fixture.store, run_id).await;
        assert_eq!(state, "failed");
        assert_eq!(failure_code.as_deref(), Some("no_cases"));
    }

    #[tokio::test]
    async fn interrupted_run_is_recovered_as_failed() {
        let fixture = prepare().await;
        let (baseline, comparison) = publish_releases(&fixture.store, &fixture.project_id).await;
        let run_id = create_run(&fixture.store, &fixture.project_id, baseline, comparison, &[]).await;
        store::claim_run(fixture.store.pool()).await.expect("claim").expect("claimed");

        let recovered = store::recover_interrupted(fixture.store.pool()).await.expect("recover");
        assert!(recovered >= 1);

        let (state, failure_code, finished) = run_state(&fixture.store, run_id).await;
        assert_eq!(state, "failed");
        assert_eq!(failure_code.as_deref(), Some("engine_interrupted"));
        assert!(finished);
        // 終端済みの実行は上書きしない。
        assert!(!store::settle_run(fixture.store.pool(), run_id, "succeeded", None)
            .await
            .expect("settle"));
    }
}
