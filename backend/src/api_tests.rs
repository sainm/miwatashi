use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::runs::{AppState, Store, TEST_LOCK};

struct Harness {
    address: SocketAddr,
    store: Store,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

fn full_router(state: AppState) -> Router {
    Router::new()
        .merge(crate::runs::router(state.clone()))
        .merge(crate::registry::router(state.clone()))
        .merge(crate::conversations::router(state.clone()))
        .merge(crate::knowledge::router(state.clone()))
        .merge(crate::evals::router(state))
}

async fn harness() -> Harness {
    let guard = TEST_LOCK.lock().await;
    let url = std::env::var("MIWATASHI_TEST_DATABASE_URL")
        .expect("MIWATASHI_TEST_DATABASE_URL を設定してください。");
    let store = Store::connect(&url).await.expect("connect");
    store.initialize().await.expect("migrate");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    let state = AppState {
        store: store.clone(),
        adapter: None,
    };
    tokio::spawn(async move {
        let _ = axum::serve(listener, full_router(state)).await;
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
        Some(json!({ "projectId": project_id, "requestId": "project-1", "displayName": "API テスト" })),
    )
    .await;
    assert_eq!(status, 201, "{body}");
}

async fn create_run(harness: &Harness, project_id: &str, request_id: &str) -> i64 {
    let (status, body) = call(
        harness.address,
        "POST",
        "/api/runs",
        Some(json!({
            "projectId": project_id,
            "requestId": request_id,
            "title": "受付入力の確認",
            "objective": "入力条件の変更による後続工程の影響"
        })),
    )
    .await;
    assert_eq!(status, 201, "{body}");
    body["id"].as_i64().expect("run id")
}

async fn publish_engine(harness: &Harness, project_id: &str) -> (i64, i64) {
    let (status, engine) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/engines"),
        Some(json!({ "requestId": "engine-1", "name": "標準エンジン", "draft": draft() })),
    )
    .await;
    assert_eq!(status, 201, "{engine}");
    let engine_id = engine["id"].as_i64().expect("engine id");
    let (status, _) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/engines/{engine_id}/validations"),
        Some(json!({ "revision": 1 })),
    )
    .await;
    assert_eq!(status, 200);
    let (status, first) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/engines/{engine_id}/releases"),
        Some(json!({ "requestId": "release-1", "revision": 1 })),
    )
    .await;
    assert_eq!(status, 201, "{first}");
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
    let (status, _) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/engines/{engine_id}/validations"),
        Some(json!({ "revision": 2 })),
    )
    .await;
    assert_eq!(status, 200);
    let (status, second) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/engines/{engine_id}/releases"),
        Some(json!({ "requestId": "release-2", "revision": 2 })),
    )
    .await;
    assert_eq!(status, 201, "{second}");
    (
        first["id"].as_i64().expect("release 1"),
        second["id"].as_i64().expect("release 2"),
    )
}

async fn insert_confirmed_finding(harness: &Harness, run_id: i64) {
    let execution_id: i64 = sqlx::query_scalar(
        "INSERT INTO run_executions (run_id, request_id, request_spec_json, status, mode, adapter, adapter_version, result_kind, started_at, finished_at) VALUES ($1, 'exec-report', '{}'::jsonb, 'succeeded', 'fixture', 'fixture', 'fixture-1', 'findings_proposed', now(), now()) RETURNING id",
    )
    .bind(run_id)
    .fetch_one(harness.store.pool())
    .await
    .expect("execution");
    sqlx::query(
        "INSERT INTO run_findings (run_id, execution_id, target_json, impact_state, rationale, open_questions_json, review_state, revision, confirmed_at, confirm_request_id) VALUES ($1, $2, '{\"name\":\"受付\"}'::jsonb, 'impact', '根拠に基づく影響', '[]'::jsonb, 'confirmed', 1, now(), 'confirm-1')",
    )
    .bind(run_id)
    .bind(execution_id)
    .execute(harness.store.pool())
    .await
    .expect("finding");
}

async fn cleanup(harness: &Harness, project_id: &str) {
    let statements = [
        "DELETE FROM eval_results WHERE eval_run_id IN (SELECT id FROM eval_runs WHERE project_id = $1)",
        "DELETE FROM eval_runs WHERE project_id = $1",
        "DELETE FROM eval_case_versions WHERE case_id IN (SELECT id FROM eval_cases WHERE project_id = $1)",
        "DELETE FROM eval_cases WHERE project_id = $1",
        "DELETE FROM run_external_evidence WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM finding_evidence WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM run_findings WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM execution_sources WHERE execution_id IN (SELECT e.id FROM run_executions e JOIN runs r ON r.id = e.run_id WHERE r.project_id = $1)",
        "DELETE FROM run_executions WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM run_events WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM run_contexts WHERE project_id = $1",
        "DELETE FROM run_review_submissions WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM run_archives WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM runs WHERE project_id = $1",
        "DELETE FROM local_sources WHERE project_id = $1",
        "DELETE FROM knowledge_submissions WHERE project_id = $1",
        "DELETE FROM knowledge_connections WHERE project_id = $1",
        "DELETE FROM project_settings WHERE project_id = $1",
        "DELETE FROM projects WHERE id = $1",
    ];
    for statement in statements {
        sqlx::query(statement)
            .bind(project_id)
            .execute(harness.store.pool())
            .await
            .unwrap_or_else(|error| panic!("cleanup failed: {statement}: {error}"));
    }
}

#[tokio::test]
async fn threads_messages_and_preferences_round_trip() {
    let harness = harness().await;
    let project_id = unique_id("conv");
    let other_project = unique_id("conv-other");
    create_project(&harness, &project_id).await;
    create_project(&harness, &other_project).await;

    let (status, thread) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/threads"),
        Some(json!({ "requestId": "thread-1", "title": "受付番号の任意化" })),
    )
    .await;
    assert_eq!(status, 201, "{thread}");
    let thread_id = thread["id"].as_i64().expect("thread id");
    assert_eq!(thread["projectId"], project_id.as_str());

    let (status, resent) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/threads"),
        Some(json!({ "requestId": "thread-1", "title": "受付番号の任意化" })),
    )
    .await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["id"], thread["id"]);

    let (status, conflict) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/threads"),
        Some(json!({ "requestId": "thread-1", "title": "別の件名" })),
    )
    .await;
    assert_eq!(status, 409, "{conflict}");
    assert_eq!(conflict["code"], "request_conflict");

    let (status, threads) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/threads"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(threads.as_array().expect("array").len(), 1);

    let (status, message) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/threads/{thread_id}/messages"),
        Some(json!({ "requestId": "message-1", "text": "影響範囲を調べたい", "mode": "question" })),
    )
    .await;
    assert_eq!(status, 201, "{message}");
    assert_eq!(message["role"], "user");
    assert_eq!(message["status"], "completed");
    assert_eq!(message["runIds"], json!([]));

    let (status, resent) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/threads/{thread_id}/messages"),
        Some(json!({ "requestId": "message-1", "text": "影響範囲を調べたい", "mode": "question" })),
    )
    .await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["id"], message["id"]);

    let (status, conflict) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/threads/{thread_id}/messages"),
        Some(json!({ "requestId": "message-1", "text": "別の本文", "mode": "question" })),
    )
    .await;
    assert_eq!(status, 409, "{conflict}");

    let (status, invalid) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/threads/{thread_id}/messages"),
        Some(json!({ "requestId": "message-2", "text": "本文", "mode": "chat" })),
    )
    .await;
    assert_eq!(status, 400, "{invalid}");
    assert_eq!(invalid["code"], "invalid_input");

    let (status, messages) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/threads/{thread_id}/messages"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(messages.as_array().expect("array").len(), 1);

    let (status, crossed) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{other_project}/threads/{thread_id}/messages"),
        None,
    )
    .await;
    assert_eq!(status, 404, "{crossed}");
    assert_eq!(crossed["code"], "not_found");

    let (status, preferences) = call(harness.address, "GET", "/api/preferences", None).await;
    assert_eq!(status, 200, "{preferences}");
    assert_eq!(preferences["density"], "comfortable");
    assert_eq!(preferences["language"], "ja");
    let revision = preferences["revision"].as_i64().expect("revision");

    let (status, updated) = call(
        harness.address,
        "PUT",
        "/api/preferences",
        Some(json!({
            "revision": revision,
            "density": "compact",
            "language": "ja-JP",
            "displayName": "表示名"
        })),
    )
    .await;
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["revision"], revision + 1);
    assert_eq!(updated["displayName"], "表示名");

    let (status, stale) = call(
        harness.address,
        "PUT",
        "/api/preferences",
        Some(json!({ "revision": revision, "density": "compact", "language": "ja" })),
    )
    .await;
    assert_eq!(status, 409, "{stale}");
    assert_eq!(stale["code"], "revision_conflict");

    let (status, invalid) = call(
        harness.address,
        "PUT",
        "/api/preferences",
        Some(json!({ "revision": revision + 1, "density": "compact", "language": "JAPANESE" })),
    )
    .await;
    assert_eq!(status, 400, "{invalid}");

    let (status, cleared) = call(
        harness.address,
        "PUT",
        "/api/preferences",
        Some(json!({ "revision": revision + 1, "density": "comfortable", "language": "ja", "displayName": null })),
    )
    .await;
    assert_eq!(status, 200, "{cleared}");
    assert_eq!(cleared["displayName"], Value::Null);

    cleanup(&harness, &project_id).await;
    cleanup(&harness, &other_project).await;
}

#[tokio::test]
async fn knowledge_connection_snapshot_evidence_and_review() {
    let harness = harness().await;
    let project_id = unique_id("know");
    let other_project = unique_id("know-other");
    create_project(&harness, &project_id).await;
    create_project(&harness, &other_project).await;

    let (status, connection) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/knowledge/connections"),
        Some(json!({
            "requestId": "connection-1",
            "kind": "external_kb",
            "refKey": "kb-main",
            "displayName": "既存ナレッジ"
        })),
    )
    .await;
    assert_eq!(status, 201, "{connection}");
    assert_eq!(connection["state"], "unverified");
    let connection_id = connection["id"].as_i64().expect("connection id");

    let (status, duplicate) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/knowledge/connections"),
        Some(json!({
            "requestId": "connection-2",
            "kind": "external_kb",
            "refKey": "kb-main",
            "displayName": "既存ナレッジ"
        })),
    )
    .await;
    assert_eq!(status, 409, "{duplicate}");

    let (status, connections) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/knowledge/connections"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(connections.as_array().expect("array").len(), 1);

    let (status, snapshot) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/knowledge/connections/{connection_id}/snapshots"),
        Some(json!({ "requestId": "snapshot-1", "snapshotKey": "2026-12-05" })),
    )
    .await;
    assert_eq!(status, 201, "{snapshot}");
    let snapshot_id = snapshot["id"].as_i64().expect("snapshot id");

    let (status, resent) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/knowledge/connections/{connection_id}/snapshots"),
        Some(json!({ "requestId": "snapshot-1", "snapshotKey": "2026-12-05" })),
    )
    .await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["id"], snapshot["id"]);

    let (status, conflict) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/knowledge/connections/{connection_id}/snapshots"),
        Some(json!({ "requestId": "snapshot-1", "snapshotKey": "2026-12-06" })),
    )
    .await;
    assert_eq!(status, 409, "{conflict}");

    let (status, snapshots) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/knowledge/connections/{connection_id}/snapshots"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(snapshots.as_array().expect("array").len(), 1);

    let run_id = create_run(&harness, &project_id, "run-1").await;
    let evidence_path = format!("/api/runs/{run_id}/external-evidence?projectId={project_id}");
    let (status, evidence) = call(
        harness.address,
        "POST",
        &evidence_path,
        Some(json!({ "snapshotId": snapshot_id, "locator": "doc-1#L10", "excerpt": "受付番号は任意とする。" })),
    )
    .await;
    assert_eq!(status, 201, "{evidence}");
    assert_eq!(evidence["contentHash"].as_str().expect("hash").len(), 64);

    let (status, resent) = call(
        harness.address,
        "POST",
        &evidence_path,
        Some(json!({ "snapshotId": snapshot_id, "locator": "doc-1#L10", "excerpt": "受付番号は任意とする。" })),
    )
    .await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["id"], evidence["id"]);

    let (status, conflict) = call(
        harness.address,
        "POST",
        &evidence_path,
        Some(json!({ "snapshotId": snapshot_id, "locator": "doc-1#L10", "excerpt": "別の抜粋" })),
    )
    .await;
    assert_eq!(status, 409, "{conflict}");

    let other_run = create_run(&harness, &other_project, "run-1").await;
    let (status, crossed) = call(
        harness.address,
        "POST",
        &format!("/api/runs/{other_run}/external-evidence?projectId={other_project}"),
        Some(json!({ "snapshotId": snapshot_id, "locator": "doc-1#L10", "excerpt": "受付番号は任意とする。" })),
    )
    .await;
    assert_eq!(status, 404, "{crossed}");

    let (status, submission) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/knowledge/submissions"),
        Some(json!({ "requestId": "submission-1", "runId": run_id, "reason": "正式反映の相談" })),
    )
    .await;
    assert_eq!(status, 201, "{submission}");
    assert_eq!(submission["state"], "submitted");
    let submission_id = submission["id"].as_i64().expect("submission id");

    let (status, listed) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/knowledge/submissions?state=submitted"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(listed.as_array().expect("array").len(), 1);

    let (status, invalid) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/knowledge/submissions?state=unknown"),
        None,
    )
    .await;
    assert_eq!(status, 400, "{invalid}");

    let decision_path = format!("/api/projects/{project_id}/knowledge/submissions/{submission_id}/decision");
    let (status, decided) = call(
        harness.address,
        "POST",
        &decision_path,
        Some(json!({ "requestId": "decision-1", "decision": "approved", "comment": "確認済み" })),
    )
    .await;
    assert_eq!(status, 200, "{decided}");
    assert_eq!(decided["state"], "approved");
    assert!(decided["decidedAt"].is_string());

    let (status, resent) = call(
        harness.address,
        "POST",
        &decision_path,
        Some(json!({ "requestId": "decision-1", "decision": "approved", "comment": "確認済み" })),
    )
    .await;
    assert_eq!(status, 200, "{resent}");

    let (status, again) = call(
        harness.address,
        "POST",
        &decision_path,
        Some(json!({ "requestId": "decision-2", "decision": "returned" })),
    )
    .await;
    assert_eq!(status, 422, "{again}");
    assert_eq!(again["code"], "invalid_transition");

    cleanup(&harness, &project_id).await;
    cleanup(&harness, &other_project).await;
}

#[tokio::test]
async fn eval_cases_versions_and_runs() {
    let harness = harness().await;
    let project_id = unique_id("eval");
    create_project(&harness, &project_id).await;

    let (status, case) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/evals/cases"),
        Some(json!({ "requestId": "case-1", "key": "acceptance-number" })),
    )
    .await;
    assert_eq!(status, 201, "{case}");
    assert_eq!(case["latestVersionId"], Value::Null);
    let case_id = case["id"].as_i64().expect("case id");

    let (status, duplicate) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/evals/cases"),
        Some(json!({ "requestId": "case-2", "key": "acceptance-number" })),
    )
    .await;
    assert_eq!(status, 409, "{duplicate}");

    let version_path = format!("/api/projects/{project_id}/evals/cases/{case_id}/versions");
    let (status, first) = call(
        harness.address,
        "POST",
        &version_path,
        Some(json!({
            "requestId": "version-1",
            "objective": "受付番号の任意化",
            "expected": { "requiredTaskKinds": ["search"], "minVerifiedEvidence": 1 }
        })),
    )
    .await;
    assert_eq!(status, 201, "{first}");
    assert_eq!(first["versionNo"], 1);
    assert_eq!(first["contentHash"].as_str().expect("hash").len(), 64);

    let (status, second) = call(
        harness.address,
        "POST",
        &version_path,
        Some(json!({
            "requestId": "version-2",
            "objective": "受付番号の任意化（改訂）",
            "expected": { "requiredTaskKinds": ["search", "verify"], "minVerifiedEvidence": 2 }
        })),
    )
    .await;
    assert_eq!(status, 201, "{second}");
    assert_eq!(second["versionNo"], 2);

    let (status, invalid) = call(
        harness.address,
        "POST",
        &version_path,
        Some(json!({ "requestId": "version-3", "objective": "不正", "expected": [1, 2] })),
    )
    .await;
    assert_eq!(status, 400, "{invalid}");

    let (status, cases) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/evals/cases"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(cases[0]["latestVersionId"], second["id"]);

    let (baseline, comparison) = publish_engine(&harness, &project_id).await;
    let version_id = first["id"].as_i64().expect("version id");
    let (status, run) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/evals/runs"),
        Some(json!({
            "requestId": "eval-run-1",
            "baselineReleaseId": baseline,
            "comparisonReleaseId": comparison,
            "runtimeProfile": "codex",
            "caseVersionIds": [version_id]
        })),
    )
    .await;
    assert_eq!(status, 202, "{run}");
    assert_eq!(run["state"], "queued");
    let eval_run_id = run["id"].as_i64().expect("eval run id");

    let (status, resent) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/evals/runs"),
        Some(json!({
            "requestId": "eval-run-1",
            "baselineReleaseId": baseline,
            "comparisonReleaseId": comparison,
            "runtimeProfile": "codex",
            "caseVersionIds": [version_id]
        })),
    )
    .await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["id"], run["id"]);

    let (status, conflict) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/evals/runs"),
        Some(json!({
            "requestId": "eval-run-1",
            "baselineReleaseId": baseline,
            "comparisonReleaseId": comparison,
            "runtimeProfile": "fixture",
            "caseVersionIds": [version_id]
        })),
    )
    .await;
    assert_eq!(status, 409, "{conflict}");

    let (status, same) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/evals/runs"),
        Some(json!({
            "requestId": "eval-run-2",
            "baselineReleaseId": baseline,
            "comparisonReleaseId": baseline,
            "runtimeProfile": "codex"
        })),
    )
    .await;
    assert_eq!(status, 400, "{same}");

    let (status, unknown) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/evals/runs"),
        Some(json!({
            "requestId": "eval-run-3",
            "baselineReleaseId": baseline,
            "comparisonReleaseId": comparison + 1000,
            "runtimeProfile": "codex"
        })),
    )
    .await;
    assert_eq!(status, 404, "{unknown}");

    let (status, detail) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/evals/runs/{eval_run_id}"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{detail}");
    assert_eq!(detail["evalRun"]["state"], "queued");
    assert_eq!(detail["results"], json!([]));

    let (status, runs) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/evals/runs"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(runs.as_array().expect("array").len(), 1);

    cleanup(&harness, &project_id).await;
}

#[tokio::test]
async fn run_context_candidates_assessments_and_report() {
    let harness = harness().await;
    let project_id = unique_id("flow");
    let other_project = unique_id("flow-other");
    create_project(&harness, &project_id).await;
    create_project(&harness, &other_project).await;
    let (baseline, _) = publish_engine(&harness, &project_id).await;
    let run_id = create_run(&harness, &project_id, "run-1").await;

    let context_path = format!("/api/runs/{run_id}/context?projectId={project_id}");
    let (status, context) = call(
        harness.address,
        "POST",
        &context_path,
        Some(json!({ "requestId": "context-1", "engineReleaseId": baseline })),
    )
    .await;
    assert_eq!(status, 201, "{context}");
    assert_eq!(context["engineReleaseId"], baseline);
    assert_eq!(context["profileVersionId"], Value::Null);

    let (status, resent) = call(
        harness.address,
        "POST",
        &context_path,
        Some(json!({ "requestId": "context-1", "engineReleaseId": baseline })),
    )
    .await;
    assert_eq!(status, 200, "{resent}");

    let (status, conflict) = call(
        harness.address,
        "POST",
        &context_path,
        Some(json!({ "requestId": "context-2", "engineReleaseId": baseline })),
    )
    .await;
    assert_eq!(status, 409, "{conflict}");

    let other_run = create_run(&harness, &other_project, "run-1").await;
    let (status, unknown) = call(
        harness.address,
        "POST",
        &format!("/api/runs/{other_run}/context?projectId={other_project}"),
        Some(json!({ "requestId": "context-1", "engineReleaseId": baseline })),
    )
    .await;
    assert_eq!(status, 404, "{unknown}");

    let candidates_path = format!("/api/runs/{run_id}/candidates?projectId={project_id}");
    let (status, candidate) = call(
        harness.address,
        "POST",
        &candidates_path,
        Some(json!({
            "requestId": "candidate-1",
            "kind": "business_process",
            "target": { "processKey": "acceptance", "name": "受付" },
            "impactState": "impact",
            "rationale": "入力条件の変更で後続工程が変わる。"
        })),
    )
    .await;
    assert_eq!(status, 201, "{candidate}");
    assert_eq!(candidate["revision"], 1);
    let candidate_id = candidate["id"].as_i64().expect("candidate id");

    let (status, invalid) = call(
        harness.address,
        "POST",
        &candidates_path,
        Some(json!({
            "requestId": "candidate-2",
            "kind": "business_process",
            "target": { "processKey": "acceptance" },
            "impactState": "maybe",
            "rationale": "不正な状態"
        })),
    )
    .await;
    assert_eq!(status, 400, "{invalid}");

    let (status, listed) = call(harness.address, "GET", &candidates_path, None).await;
    assert_eq!(status, 200);
    assert_eq!(listed.as_array().expect("array").len(), 1);

    let candidate_path = format!("/api/runs/{run_id}/candidates/{candidate_id}?projectId={project_id}");
    let (status, patched) = call(
        harness.address,
        "PATCH",
        &candidate_path,
        Some(json!({
            "revision": 1,
            "target": { "processKey": "acceptance", "name": "受付（改訂）" },
            "impactState": "unknown",
            "rationale": "再確認が必要。"
        })),
    )
    .await;
    assert_eq!(status, 200, "{patched}");
    assert_eq!(patched["revision"], 2);

    let (status, stale) = call(
        harness.address,
        "PATCH",
        &candidate_path,
        Some(json!({
            "revision": 1,
            "target": { "processKey": "acceptance" },
            "impactState": "impact",
            "rationale": "古い revision"
        })),
    )
    .await;
    assert_eq!(status, 409, "{stale}");
    assert_eq!(stale["code"], "revision_conflict");

    let assessment_path = format!("/api/runs/{run_id}/assessments/acceptance?projectId={project_id}");
    let (status, assessment) = call(
        harness.address,
        "PUT",
        &assessment_path,
        Some(json!({ "requestId": "assessment-1", "candidateId": candidate_id, "state": "impact", "note": "担当確認待ち" })),
    )
    .await;
    assert_eq!(status, 200, "{assessment}");
    assert_eq!(assessment["revision"], 1);

    let (status, updated) = call(
        harness.address,
        "PUT",
        &assessment_path,
        Some(json!({ "requestId": "assessment-2", "revision": 1, "state": "unknown", "note": "再調査" })),
    )
    .await;
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["revision"], 2);
    assert_eq!(updated["candidateId"], Value::Null);

    let (status, stale) = call(
        harness.address,
        "PUT",
        &assessment_path,
        Some(json!({ "requestId": "assessment-3", "revision": 1, "state": "impact" })),
    )
    .await;
    assert_eq!(status, 409, "{stale}");
    assert_eq!(stale["code"], "revision_conflict");

    let report_path = format!("/api/runs/{run_id}/report?projectId={project_id}");
    let (status, unconfirmed) = call(harness.address, "GET", &report_path, None).await;
    assert_eq!(status, 422, "{unconfirmed}");
    assert_eq!(unconfirmed["code"], "invalid_transition");

    insert_confirmed_finding(&harness, run_id).await;

    let (status, report) = call(harness.address, "GET", &report_path, None).await;
    assert_eq!(status, 200, "{report}");
    assert_eq!(report["runId"], run_id);
    assert_eq!(report["findings"].as_array().expect("findings").len(), 1);
    assert_eq!(report["candidates"].as_array().expect("candidates").len(), 1);
    assert_eq!(report["assessments"].as_array().expect("assessments").len(), 1);
    assert_eq!(report["externalEvidence"], json!([]));
    assert!(report["generatedAt"].is_string());

    let (status, crossed) = call(
        harness.address,
        "GET",
        &format!("/api/runs/{run_id}/report?projectId={other_project}"),
        None,
    )
    .await;
    assert_eq!(status, 404, "{crossed}");

    let events: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM run_events WHERE run_id = $1 AND kind IN ('run.context_registered', 'run.candidate_updated', 'run.assessment_updated')",
    )
    .bind(run_id)
    .fetch_one(harness.store.pool())
    .await
    .expect("events");
    assert_eq!(events, 5);

    cleanup(&harness, &project_id).await;
    cleanup(&harness, &other_project).await;
}

#[tokio::test]
async fn archive_submission_and_review_stay_separate() {
    let harness = harness().await;
    let project_id = unique_id("rev");
    let other_project = unique_id("rev-other");
    create_project(&harness, &project_id).await;
    create_project(&harness, &other_project).await;
    let run_id = create_run(&harness, &project_id, "run-1").await;

    let archives_path = format!("/api/runs/{run_id}/archives?projectId={project_id}");
    let (status, unconfirmed) = call(
        harness.address,
        "POST",
        &archives_path,
        Some(json!({ "requestId": "archive-0" })),
    )
    .await;
    assert_eq!(status, 422, "{unconfirmed}");
    assert_eq!(unconfirmed["code"], "invalid_transition");

    insert_confirmed_finding(&harness, run_id).await;

    let (status, archive) = call(
        harness.address,
        "POST",
        &archives_path,
        Some(json!({ "requestId": "archive-1", "revision": 1 })),
    )
    .await;
    assert_eq!(status, 201, "{archive}");
    assert_eq!(archive["revision"], 1);
    assert_eq!(archive["contentHash"].as_str().expect("hash").len(), 64);
    assert_eq!(archive["report"]["findings"].as_array().expect("findings").len(), 1);
    let archive_id = archive["id"].as_i64().expect("archive id");

    let (status, resent) = call(
        harness.address,
        "POST",
        &archives_path,
        Some(json!({ "requestId": "archive-1", "revision": 1 })),
    )
    .await;
    assert_eq!(status, 201, "{resent}");
    assert_eq!(resent["id"], archive["id"]);

    let (status, stale) = call(
        harness.address,
        "POST",
        &archives_path,
        Some(json!({ "requestId": "archive-2", "revision": 1 })),
    )
    .await;
    assert_eq!(status, 409, "{stale}");
    assert_eq!(stale["code"], "revision_conflict");

    let (status, second) = call(
        harness.address,
        "POST",
        &archives_path,
        Some(json!({ "requestId": "archive-3" })),
    )
    .await;
    assert_eq!(status, 201, "{second}");
    assert_eq!(second["revision"], 2);

    let (status, archives) = call(harness.address, "GET", &archives_path, None).await;
    assert_eq!(status, 200);
    assert_eq!(archives.as_array().expect("array").len(), 2);

    let (status, before) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/review-submissions"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(before, json!([]), "アーカイブで申請が自動生成されないこと");

    let submissions_path = format!("/api/runs/{run_id}/review-submissions?projectId={project_id}");
    let (status, submission) = call(
        harness.address,
        "POST",
        &submissions_path,
        Some(json!({ "requestId": "submission-1", "archiveId": archive_id, "reason": "正式反映の相談" })),
    )
    .await;
    assert_eq!(status, 201, "{submission}");
    assert_eq!(submission["state"], "submitted");
    assert_eq!(submission["reviewerId"], Value::Null);
    let submission_id = submission["id"].as_i64().expect("submission id");

    let (status, resent) = call(
        harness.address,
        "POST",
        &submissions_path,
        Some(json!({ "requestId": "submission-1", "archiveId": archive_id, "reason": "正式反映の相談" })),
    )
    .await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["id"], submission["id"]);

    let (status, conflict) = call(
        harness.address,
        "POST",
        &submissions_path,
        Some(json!({ "requestId": "submission-1", "archiveId": archive_id, "reason": "別の理由" })),
    )
    .await;
    assert_eq!(status, 409, "{conflict}");
    assert_eq!(conflict["code"], "request_conflict");

    let (status, duplicated) = call(
        harness.address,
        "POST",
        &submissions_path,
        Some(json!({ "requestId": "submission-2", "archiveId": archive_id, "reason": "再申請" })),
    )
    .await;
    assert_eq!(status, 409, "{duplicated}");

    let (status, unknown) = call(
        harness.address,
        "POST",
        &submissions_path,
        Some(json!({ "requestId": "submission-3", "archiveId": archive_id + 1000, "reason": "存在しないアーカイブ" })),
    )
    .await;
    assert_eq!(status, 404, "{unknown}");

    let (status, listed) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/review-submissions?state=submitted"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(listed.as_array().expect("array").len(), 1);

    let (status, invalid) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/review-submissions?state=pending"),
        None,
    )
    .await;
    assert_eq!(status, 400, "{invalid}");

    let (status, other) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{other_project}/review-submissions"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(other, json!([]));

    let decision_path =
        format!("/api/runs/{run_id}/review-submissions/{submission_id}/decision?projectId={project_id}");
    let (status, decided) = call(
        harness.address,
        "POST",
        &decision_path,
        Some(json!({ "requestId": "decision-1", "decision": "approved", "comment": "確認済み" })),
    )
    .await;
    assert_eq!(status, 200, "{decided}");
    assert_eq!(decided["state"], "approved");
    assert_eq!(decided["decisionComment"], "確認済み");
    assert!(decided["decidedAt"].is_string());

    let (status, resent) = call(
        harness.address,
        "POST",
        &decision_path,
        Some(json!({ "requestId": "decision-1", "decision": "approved", "comment": "確認済み" })),
    )
    .await;
    assert_eq!(status, 200, "{resent}");

    let (status, again) = call(
        harness.address,
        "POST",
        &decision_path,
        Some(json!({ "requestId": "decision-2", "decision": "returned" })),
    )
    .await;
    assert_eq!(status, 422, "{again}");
    assert_eq!(again["code"], "invalid_transition");

    let (status, after_approval) = call(
        harness.address,
        "POST",
        &submissions_path,
        Some(json!({ "requestId": "submission-4", "archiveId": archive_id, "reason": "承認後の再申請" })),
    )
    .await;
    assert_eq!(status, 409, "{after_approval}");

    let events: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM run_events WHERE run_id = $1 AND kind IN ('run.archived', 'run.review_submitted', 'run.review_decided')",
    )
    .bind(run_id)
    .fetch_one(harness.store.pool())
    .await
    .expect("events");
    assert_eq!(events, 4);

    cleanup(&harness, &project_id).await;
    cleanup(&harness, &other_project).await;
}
