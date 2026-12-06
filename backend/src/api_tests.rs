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
        .merge(crate::assets::router(state.clone()))
        .merge(crate::market::router(state.clone()))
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

#[tokio::test]
async fn run_and_source_routes_enforce_project_roles_without_granting_admin() {
    let h = harness().await;
    let project = unique_id("run-roles");
    let outside = unique_id("run-outside");
    create_project(&h, &project).await;
    create_project(&h, &outside).await;
    let run = create_run(&h, &project, "run-owner").await;
    let outside_run = create_run(&h, &outside, "run-outside").await;
    let (created, doc) = call(h.address, "POST", "/api/local-sources", Some(json!({
        "projectId": project, "name": "Role fixture.md", "content": "Synthetic document."
    }))).await;
    assert_eq!(created, 201);
    let source = doc["id"].as_i64().expect("source id");
    let (created, doc) = call(h.address, "POST", "/api/local-sources", Some(json!({
        "projectId": project, "name": "Role fixture.md", "content": "Synthetic document version two."
    }))).await;
    assert_eq!(created, 201);
    let next_source = doc["id"].as_i64().expect("new source id");
    let change_review = json!({
        "beforeId": source, "afterId": next_source, "sourceId": next_source, "sourceLine": 1,
        "candidateId": 1, "candidateRevision": 1, "decision": "needs_more_evidence", "reason": "Synthetic note"
    });

    sqlx::query("DELETE FROM project_members WHERE project_id IN ($1, $2) AND subject_id = 'local-user'")
        .bind(&project).bind(&outside).execute(h.store.pool()).await.expect("set membership fixtures");
    sqlx::query("INSERT INTO project_members (project_id, subject_id, role) VALUES ($1, 'local-user', 'reader')")
        .bind(&project).execute(h.store.pool()).await.expect("reader");
    let here = format!("?projectId={project}");
    let there = format!("?projectId={outside}");
    for endpoint in [
        format!("/api/runs{here}"),
        format!("/api/runs/{run}{here}"),
        format!("/api/runs/{run}/executions{here}"),
        format!("/api/runs/{run}/change-reviews{here}&beforeId={source}&afterId={next_source}"),
        format!("/api/local-sources{here}"),
        format!("/api/local-sources/search{here}&q=Synthetic"),
    ] {
        assert_eq!(call(h.address, "GET", &endpoint, None).await.0, 200, "{endpoint}");
    }
    for endpoint in [
        format!("/api/runs{there}"),
        format!("/api/runs/{outside_run}{there}"),
        format!("/api/runs/{outside_run}/events{there}"),
        format!("/api/runs/{outside_run}/executions{there}"),
        format!("/api/runs/{outside_run}{here}"),
        format!("/api/local-sources{there}"),
        format!("/api/local-sources/search{there}&q=Synthetic"),
    ] {
        assert_eq!(call(h.address, "GET", &endpoint, None).await.0, 404, "{endpoint}");
    }
    let run_request = json!({
        "projectId": project, "requestId": "run-new", "title": "合成調査", "objective": "入力項目を確認"
    });
    let source_request = json!({
        "projectId": project, "name": "New.md", "content": "Synthetic data only."
    });
    for (method, endpoint, data) in [
        ("POST", "/api/runs".to_owned(), run_request.clone()),
        ("POST", "/api/local-sources".to_owned(), source_request.clone()),
        ("POST", format!("/api/runs/{run}/notes{here}"), json!({"requestId":"write-note","text":"合成メモ"})),
        ("POST", format!("/api/runs/{run}/evidence{here}"), json!({"sourceId":source,"line":1})),
        ("POST", format!("/api/runs/{run}/change-reviews{here}"), change_review.clone()),
        ("POST", format!("/api/runs/{run}/executions{here}"), json!({"requestId":"write-execution"})),
        ("POST", format!("/api/runs/{run}/executions/1/cancel{here}"), json!({})),
        ("PATCH", format!("/api/runs/{run}/findings/1{here}"), json!({
            "revision":1,"rationale":"合成","impactState":"unknown",
            "target":{"kind":"technical_asset","label":"合成資料"},
            "evidenceSequences":[],"openQuestions":[]
        })),
        ("POST", format!("/api/runs/{run}/findings/1/confirm{here}"), json!({"revision":1,"requestId":"finding-check"})),
    ] {
        let (status, body) = call(h.address, method, &endpoint, Some(data)).await;
        assert_eq!(status, 403, "{endpoint}: {body}");
    }

    for (endpoint, mut data) in [("/api/runs", run_request.clone()), ("/api/local-sources", source_request.clone())] {
        data["projectId"] = json!(outside);
        assert_eq!(call(h.address, "POST", endpoint, Some(data.clone())).await.0, 404, "{endpoint}");
        let unknown = unique_id("unregistered");
        data["projectId"] = json!(unknown);
        assert_eq!(call(h.address, "POST", endpoint, Some(data)).await.0, 404, "{endpoint}");
        let registered: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM projects WHERE id = $1)")
            .bind(unknown).fetch_one(h.store.pool()).await.expect("project existence");
        assert!(!registered);
    }

    sqlx::query("UPDATE project_members SET role = 'investigator' WHERE project_id = $1 AND subject_id = 'local-user' AND role = 'reader'")
        .bind(&project).execute(h.store.pool()).await.expect("investigator");
    assert_eq!(call(h.address, "POST", &format!("/api/runs/{run}/change-reviews{here}"), Some(change_review)).await.0, 403);
    assert_eq!(call(h.address, "POST", "/api/runs", Some(run_request)).await.0, 201);
    assert_eq!(call(h.address, "POST", "/api/local-sources", Some(source_request)).await.0, 201);
    assert_eq!(h.store.member_roles(&project).await.expect("roles").unwrap(), ["investigator"]);

    // Initially authorized stream gets replay, then closes on membership loss.
    let mut stream = TcpStream::connect(h.address).await.expect("SSE connect");
    let request = format!(
        "GET /api/runs/{run}/events{here} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.expect("SSE subscribe");
    let mut initial = Vec::new();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        let mut buf = [0u8; 1024];
        loop {
            let n = stream.read(&mut buf).await.expect("initial event");
            assert_ne!(n, 0, "authorized stream closed before replay");
            initial.extend_from_slice(&buf[..n]);
            if String::from_utf8_lossy(&initial).contains("run.created") {
                break;
            }
        }
    }).await.expect("initial SSE replay");
    assert!(String::from_utf8_lossy(&initial).starts_with("HTTP/1.1 200"));
    sqlx::query("DELETE FROM project_members WHERE project_id = $1 AND subject_id = 'local-user'")
        .bind(&project).execute(h.store.pool()).await.expect("remove membership");
    h.store.add_note(&project, run, "after-revocation", "SSE_REVOKED_TEST_VALUE")
        .await.expect("new test event");
    let mut remaining = Vec::new();
    tokio::time::timeout(std::time::Duration::from_secs(3), stream.read_to_end(&mut remaining))
        .await.expect("SSE closes on next update").expect("read until close");
    assert!(!String::from_utf8_lossy(&remaining).contains("SSE_REVOKED_TEST_VALUE"));

    cleanup(&h, &project).await;
    cleanup(&h, &outside).await;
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
    let finding_id: i64 = sqlx::query_scalar(
        "INSERT INTO run_findings (run_id, execution_id, target_json, impact_state, rationale, open_questions_json, review_state, revision, confirmed_at, confirm_request_id) VALUES ($1, $2, '{\"name\":\"受付\"}'::jsonb, 'impact', '根拠に基づく影響', '[]'::jsonb, 'confirmed', 1, now(), 'confirm-1') RETURNING id",
    )
    .bind(run_id)
    .bind(execution_id)
    .fetch_one(harness.store.pool())
    .await
    .expect("finding");
    let project: String = sqlx::query_scalar("SELECT project_id FROM runs WHERE id = $1")
        .bind(run_id).fetch_one(harness.store.pool()).await.expect("project");
    let source = match harness.store.import_source(&project, "confirmed-evidence.md", "受付の根拠（合成資料）")
        .await.expect("fixture source") {
        crate::runs::WriteOutcome::Created(source) | crate::runs::WriteOutcome::Existing(source) => source,
        _ => panic!("missing source"),
    };
    let event = match harness.store.add_evidence(&project, run_id, source.id, 1).await.expect("fixture evidence") {
        crate::runs::WriteOutcome::Created(event) | crate::runs::WriteOutcome::Existing(event) => event,
        _ => panic!("missing evidence"),
    };
    sqlx::query("INSERT INTO execution_sources (execution_id, source_id) VALUES ($1, $2)")
        .bind(execution_id).bind(source.id).execute(harness.store.pool()).await.expect("pin evidence source");
    sqlx::query("INSERT INTO finding_evidence (run_id, finding_id, evidence_sequence) VALUES ($1, $2, $3)")
        .bind(run_id).bind(finding_id).bind(event.sequence).execute(harness.store.pool()).await.expect("link evidence");
}

async fn cleanup(harness: &Harness, project_id: &str) {
    let statements = [
        "DELETE FROM eval_results WHERE eval_run_id IN (SELECT id FROM eval_runs WHERE project_id = $1)",
        "DELETE FROM eval_runs WHERE project_id = $1",
        "DELETE FROM eval_case_versions WHERE case_id IN (SELECT id FROM eval_cases WHERE project_id = $1)",
        "DELETE FROM eval_cases WHERE project_id = $1",
        "DELETE FROM finding_evidence WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM run_findings WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM execution_sources WHERE execution_id IN (SELECT e.id FROM run_executions e JOIN runs r ON r.id = e.run_id WHERE r.project_id = $1)",
        "DELETE FROM run_executions WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM run_events WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM run_external_evidence WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM run_contexts WHERE project_id = $1",
        "DELETE FROM run_review_submissions WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM run_archives WHERE run_id IN (SELECT id FROM runs WHERE project_id = $1)",
        "DELETE FROM runs WHERE project_id = $1",
        "DELETE FROM local_sources WHERE project_id = $1",
        "DELETE FROM knowledge_submissions WHERE project_id = $1",
        "DELETE FROM knowledge_connections WHERE project_id = $1",
        "DELETE FROM engine_release_market_assets WHERE project_id = $1",
        "DELETE FROM plugin_grant_events WHERE grant_id IN (SELECT id FROM plugin_grants WHERE project_id = $1)",
        "DELETE FROM plugin_grants WHERE project_id = $1",
        "DELETE FROM market_release_assets WHERE market_release_id IN (SELECT r.id FROM market_releases r JOIN market_packages p ON p.id = r.package_id WHERE p.project_id = $1) OR asset_version_id IN (SELECT r.id FROM asset_releases r JOIN assets a ON a.id = r.asset_id WHERE a.project_id = $1)",
        "DELETE FROM market_releases WHERE package_id IN (SELECT id FROM market_packages WHERE project_id = $1)",
        "DELETE FROM market_submissions WHERE package_id IN (SELECT id FROM market_packages WHERE project_id = $1)",
        "DELETE FROM market_packages WHERE project_id = $1",
        "DELETE FROM engine_release_assets WHERE asset_version_id IN (SELECT r.id FROM asset_releases r JOIN assets a ON a.id = r.asset_id WHERE a.project_id = $1)",
        "DELETE FROM asset_release_dependencies WHERE release_id IN (SELECT r.id FROM asset_releases r JOIN assets a ON a.id = r.asset_id WHERE a.project_id = $1) OR depends_on_release_id IN (SELECT r.id FROM asset_releases r JOIN assets a ON a.id = r.asset_id WHERE a.project_id = $1)",
        "DELETE FROM asset_suggestions WHERE asset_id IN (SELECT id FROM assets WHERE project_id = $1)",
        "DELETE FROM asset_trials WHERE asset_id IN (SELECT id FROM assets WHERE project_id = $1)",
        "DELETE FROM asset_validations WHERE asset_id IN (SELECT id FROM assets WHERE project_id = $1)",
        "DELETE FROM asset_releases WHERE asset_id IN (SELECT id FROM assets WHERE project_id = $1)",
        "DELETE FROM assets WHERE project_id = $1",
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
    assert_eq!(messages.as_array().expect("array").len(), 2);
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[1]["status"], "failed");

    let request = json!({ "requestId": "investigation-1", "text": "受付の業務影響を調査", "mode": "investigation" });
    let path = format!("/api/projects/{project_id}/threads/{thread_id}/messages");
    let (status, started) = call(harness.address, "POST", &path, Some(request.clone())).await;
    assert_eq!(status, 201, "{started}");
    let run_id = started["runIds"][0].as_i64().expect("linked Run");
    let (status, replayed) = call(harness.address, "POST", &path, Some(request)).await;
    assert_eq!(status, 200, "{replayed}");
    assert_eq!(replayed["runIds"], started["runIds"]);
    let (status, run) = call(harness.address, "GET", &format!("/api/runs/{run_id}?projectId={project_id}"), None).await;
    assert_eq!(status, 200, "{run}");
    assert_eq!(run["id"], run_id);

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

    let search_path = format!(
        "/api/projects/{project_id}/knowledge/connections/{connection_id}/snapshots/{snapshot_id}/search"
    );
    let search_request = json!({"query":"入力チェック"});
    let (status, result) = call(harness.address, "POST", &search_path, Some(search_request.clone())).await;
    assert_eq!(status, 200, "{result}");
    assert_eq!(result["snapshotId"], snapshot_id);
    assert_eq!(result["state"], "source_unavailable");
    assert_eq!(result["unavailableReason"], "mcp_unconfigured");
    assert_eq!(result["hits"], json!([]));

    let wrong_scope = format!("/api/projects/{project_id}/knowledge/connections/999999999/snapshots/{snapshot_id}/search");
    let (status, _) = call(harness.address, "POST", &wrong_scope, Some(search_request)).await;
    assert_eq!(status, 404);
    let (status, _) = call(harness.address, "POST", &search_path, Some(json!({"query":"   "}))).await;
    assert_eq!(status, 400);

    let graph_path = format!(
        "/api/projects/{project_id}/knowledge/connections/{connection_id}/snapshots/{snapshot_id}/graph"
    );
    let (status, graph) = call(harness.address, "POST", &graph_path,
        Some(json!({"sourceId":"screen.jsp","direction":"outgoing","depth":2}))).await;
    assert_eq!(status, 200);
    assert_eq!(graph["state"], "source_unavailable");
    let (status, _) = call(harness.address, "POST", &graph_path,
        Some(json!({"sourceId":"screen.jsp","direction":"outgoing","depth":4}))).await;
    assert_eq!(status, 400);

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

    let (status, listed_evidence) = call(harness.address, "GET", &evidence_path, None).await;
    assert_eq!(status, 200);
    assert_eq!(listed_evidence.as_array().unwrap().len(), 1);
    assert_eq!(listed_evidence[0]["id"], evidence["id"]);
    assert!(listed_evidence[0]["verifiedSourceId"].is_null());
    assert!(listed_evidence[0]["snapshotKey"].is_string());
    let (status, _) = call(
        harness.address, "GET",
        &format!("/api/runs/{run_id}/external-evidence?projectId={other_project}"), None,
    ).await;
    assert_eq!(status, 404);

    let other_run = create_run(&harness, &other_project, "run-1").await;
    let (status, crossed) = call(
        harness.address,
        "POST",
        &format!("/api/runs/{other_run}/external-evidence?projectId={other_project}"),
        Some(json!({ "snapshotId": snapshot_id, "locator": "doc-1#L10", "excerpt": "受付番号は任意とする。" })),
    )
    .await;
    assert_eq!(status, 404, "{crossed}");

    // Existing history remains readable, but an unbound record can never advance
    // through the formal archive review pathway or be changed by the old API.
    let legacy_id: i64 = sqlx::query_scalar(
        "INSERT INTO knowledge_submissions (project_id, state, reason) VALUES ($1, 'submitted', '合成: 旧方式の審査記録') RETURNING id",
    )
    .bind(&project_id)
    .fetch_one(harness.store.pool())
    .await
    .expect("legacy fixture");
    let legacy_path = format!("/api/projects/{project_id}/knowledge/submissions");
    for request in [
        json!({ "requestId": "submission-1", "runId": run_id, "reason": "正式反映の相談" }),
        json!({ "requestId": "submission-2", "reason": "調査なしの旧申請" }),
    ] {
        let (status, refused) = call(harness.address, "POST", &legacy_path, Some(request)).await;
        assert_eq!(status, 410, "{refused}");
        assert_eq!(refused["code"], "invalid_transition");
    }

    for decision in ["approved", "returned"] {
        let (status, refused) = call(
            harness.address, "POST", &format!("{legacy_path}/{legacy_id}/decision"),
            Some(json!({ "requestId": "legacy-decision", "decision": decision })),
        )
        .await;
        assert_eq!(status, 410, "{refused}");
        assert_eq!(refused["code"], "invalid_transition");
    }

    let (status, listed) = call(harness.address, "GET", &format!("{legacy_path}?state=submitted"), None).await;
    assert_eq!(status, 200, "{listed}");
    assert_eq!(listed.as_array().expect("array").len(), 1);
    assert_eq!(listed[0]["id"], legacy_id);
    assert_eq!(listed[0]["state"], "submitted");
    assert!(listed[0]["decidedAt"].is_null());
    let (status, approved) = call(harness.address, "GET", &format!("{legacy_path}?state=approved"), None).await;
    assert_eq!(status, 200, "{approved}");
    assert_eq!(approved, json!([]));
    let (status, invalid) = call(harness.address, "GET", &format!("{legacy_path}?state=unknown"), None).await;
    assert_eq!(status, 400, "{invalid}");
    let (status, outside) = call(
        harness.address, "GET", &format!("/api/projects/{other_project}/knowledge/submissions"), None,
    ).await;
    assert_eq!(status, 200, "{outside}");
    assert_eq!(outside, json!([]));
    let (status, formal) = call(
        harness.address, "GET", &format!("/api/projects/{project_id}/review-submissions"), None,
    ).await;
    assert_eq!(status, 200, "{formal}");
    assert_eq!(formal, json!([]));

    insert_confirmed_finding(&harness, run_id).await;
    let archive_path = format!("/api/runs/{run_id}/archives?projectId={project_id}");
    let (status, archive) = call(harness.address, "POST", &archive_path,
        Some(json!({"requestId":"pinned-review-archive", "revision":1}))).await;
    assert_eq!(status, 201, "{archive}");
    let eligible_id = archive["id"].as_i64().expect("eligible archive");
    assert!(archive["report"]["evidence"][0]["source"]["line"].is_number());
    let incomplete_id: i64 = sqlx::query_scalar(
        "INSERT INTO run_archives (run_id, revision, report_json, content_hash, archived_by) SELECT run_id, 2, report_json - 'evidence', content_hash, archived_by FROM run_archives WHERE id = $1 RETURNING id",
    ).bind(eligible_id).fetch_one(harness.store.pool()).await.expect("incomplete archived fixture");
    let formal_path = format!("/api/runs/{run_id}/review-submissions?projectId={project_id}");
    let (status, refused) = call(harness.address, "POST", &formal_path,
        Some(json!({"requestId":"incomplete-proof", "archiveId":incomplete_id, "reason":"出典が欠落した固定版"}))).await;
    assert_eq!(status, 422, "{refused}");
    assert_eq!(refused["code"], "invalid_transition");

    let (status, submitted) = call(harness.address, "POST", &formal_path,
        Some(json!({"requestId":"eligible-proof", "archiveId":eligible_id, "reason":"出典と原文が固定された記録"}))).await;
    assert_eq!(status, 201, "{submitted}");
    let formal_id = submitted["id"].as_i64().expect("formal submission");
    let decision_path = format!("/api/runs/{run_id}/review-submissions/{formal_id}/decision?projectId={project_id}");
    let (status, decision) = call(harness.address, "POST", &decision_path,
        Some(json!({"requestId":"eligible-decision", "decision":"approved"}))).await;
    assert_eq!(status, 200, "{decision}");
    assert_eq!(decision["state"], "approved");
    assert_eq!(decision["archiveId"], eligible_id);
    let (_, approved) = call(harness.address, "GET", &format!("{legacy_path}?state=approved"), None).await;
    assert_eq!(approved, json!([]), "formal review must not update the old table");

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
    let (status, empty) = call(harness.address, "GET", &version_path, None).await;
    assert_eq!((status, empty), (200, json!([])));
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
    let (status, history) = call(harness.address, "GET", &version_path, None).await;
    assert_eq!((status, history), (200, json!([second, first])));
    let other_project = unique_id("eval-isolated");
    create_project(&harness, &other_project).await;
    let (status, _) = call(harness.address, "GET", &format!("/api/projects/{other_project}/evals/cases/{case_id}/versions"), None).await;
    assert_eq!(status, 404);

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
    assert_eq!(detail["evalRun"]["caseVersionIds"], json!([version_id]));

    let (status, runs) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/evals/runs"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(runs.as_array().expect("array").len(), 1);
    assert_eq!(runs[0]["caseVersionIds"], json!([version_id]));
    assert_eq!(runs[0]["sourceIds"], json!([]));
    let (status, _) = call(harness.address, "POST", "/api/local-sources",
        Some(json!({"projectId": project_id, "name": "new.md", "content": "new version"}))).await;
    assert_eq!(status, 201);

    let replay_path = format!("/api/projects/{project_id}/evals/runs/{eval_run_id}/replays");
    let body = json!({"requestId": "replay-1"});
    let (one, two) = tokio::join!(
        call(harness.address, "POST", &replay_path, Some(body.clone())),
        call(harness.address, "POST", &replay_path, Some(body)),
    );
    assert!(matches!((one.0, two.0), (202, 200) | (200, 202)), "{one:?} {two:?}");
    assert_eq!(one.1, two.1);
    let replay = one.1;
    assert_ne!(replay["id"], run["id"]);
    for field in ["sourceMode", "sourceIds", "baselineReleaseId", "comparisonReleaseId", "runtimeProfile", "caseVersionIds"] {
        assert_eq!(replay[field], run[field], "{field}");
    }
    let (status, _) = call(harness.address, "POST", &format!("/api/projects/{other_project}/evals/runs/{eval_run_id}/replays"),
        Some(json!({"requestId": "replay-1"}))).await;
    assert_eq!(status, 404);
    sqlx::query("UPDATE eval_runs SET source_mode = 'legacy_unpinned' WHERE id = $1")
        .bind(eval_run_id).execute(harness.store.pool()).await.expect("legacy run");
    let (status, refused) = call(harness.address, "POST", &replay_path, Some(json!({"requestId": "replay-legacy"}))).await;
    assert_eq!(status, 422, "{refused}");

    cleanup(&harness, &project_id).await;
    cleanup(&harness, &other_project).await;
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

    let assessments_path = format!("/api/runs/{run_id}/assessments?projectId={project_id}");
    let (status, empty) = call(harness.address, "GET", &assessments_path, None).await;
    assert_eq!((status, empty), (200, json!([])));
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
    let (status, listed) = call(harness.address, "GET", &assessments_path, None).await;
    assert_eq!((status, listed), (200, json!([assessment])));
    let (status, duplicate) = call(harness.address, "PUT", &assessment_path,
        Some(json!({"requestId": "assessment-blind", "state": "no_impact"}))).await;
    assert_eq!(status, 409, "{duplicate}");
    let same_project_run = create_run(&harness, &project_id, "run-2").await;
    let (status, duplicate) = call(harness.address, "PUT",
        &format!("/api/runs/{same_project_run}/assessments/acceptance?projectId={project_id}"),
        Some(json!({"requestId": "assessment-1", "candidateId": candidate_id, "state": "impact", "note": "担当確認待ち"}))).await;
    assert_eq!(status, 409, "{duplicate}");
    let (status, isolated) = call(harness.address, "GET",
        &format!("/api/runs/{run_id}/assessments?projectId={other_project}"), None).await;
    assert_eq!(status, 404, "{isolated}");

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

    sqlx::query("DELETE FROM project_members WHERE project_id = $1 AND subject_id = 'local-user'")
        .bind(&project_id).execute(harness.store.pool()).await.expect("remove admin test role");
    sqlx::query("INSERT INTO project_members (project_id, subject_id, role) VALUES ($1, 'local-user', 'reader')")
        .bind(&project_id).execute(harness.store.pool()).await.expect("reader fixture");
    for path in [&assessments_path, &candidates_path] {
        let (status, body) = call(harness.address, "GET", path, None).await;
        assert_eq!(status, 200, "{body}");
    }
    let (status, forbidden) = call(harness.address, "PUT", &assessment_path,
        Some(json!({"requestId": "reader-attempt", "revision": 2, "state": "impact"}))).await;
    assert_eq!(status, 403, "{forbidden}");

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

fn skill_draft() -> Value {
    json!({
        "name": "受付スキル",
        "summary": "受付番号の根拠を整理する。",
        "files": {
            "SKILL.md": "---\nname: acceptance-skill\ndescription: 調査根拠を整理する。\n---\n\n# 調査スキル\n",
            "references/観点.md": "# 確認観点\n"
        }
    })
}

fn agent_draft(skill_id: i64, version: i64) -> Value {
    json!({
        "name": "調査エージェント",
        "summary": "資料を調べて所見を出す。",
        "agent": { "model": "fixture-v1", "maxSteps": 12, "refs": [{ "id": skill_id, "version": version }] },
        "files": {
            "AGENT.md": "---\nname: investigation-agent\ndescription: 調査を行う。\n---\n\n# 調査エージェント\n"
        }
    })
}

#[tokio::test]
async fn asset_drafts_validation_trials_and_releases() {
    let harness = harness().await;
    let project_id = unique_id("asset");
    let other_project = unique_id("asset-other");
    create_project(&harness, &project_id).await;
    create_project(&harness, &other_project).await;
    let assets_path = format!("/api/projects/{project_id}/assets");

    let (status, asset) = call(
        harness.address,
        "POST",
        &assets_path,
        Some(json!({ "requestId": "asset-1", "kind": "skill", "name": "受付スキル", "draft": skill_draft() })),
    )
    .await;
    assert_eq!(status, 201, "{asset}");
    assert_eq!(asset["revision"], 1);
    assert_eq!(asset["latestReleaseId"], Value::Null);
    let asset_id = asset["id"].as_i64().expect("asset id");

    let (status, resent) = call(
        harness.address,
        "POST",
        &assets_path,
        Some(json!({ "requestId": "asset-1", "kind": "skill", "name": "受付スキル", "draft": skill_draft() })),
    )
    .await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["id"], asset["id"]);

    let (status, conflict) = call(
        harness.address,
        "POST",
        &assets_path,
        Some(json!({ "requestId": "asset-2", "kind": "skill", "name": "受付スキル", "draft": skill_draft() })),
    )
    .await;
    assert_eq!(status, 409, "{conflict}");
    assert_eq!(conflict["code"], "request_conflict");

    let (status, invalid) = call(
        harness.address,
        "POST",
        &assets_path,
        Some(json!({ "requestId": "asset-3", "kind": "plugin", "name": "不正", "draft": skill_draft() })),
    )
    .await;
    assert_eq!(status, 400, "{invalid}");
    assert_eq!(invalid["code"], "invalid_input");

    let (status, listed) = call(harness.address, "GET", &format!("{assets_path}?kind=skill"), None).await;
    assert_eq!(status, 200);
    assert_eq!(listed.as_array().expect("array").len(), 1);
    let (status, invalid) = call(harness.address, "GET", &format!("{assets_path}?kind=plugin"), None).await;
    assert_eq!(status, 400, "{invalid}");

    let asset_path = format!("{assets_path}/{asset_id}");
    let (status, crossed) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{other_project}/assets/{asset_id}"),
        None,
    )
    .await;
    assert_eq!(status, 404, "{crossed}");
    assert_eq!(crossed["code"], "not_found");

    let mut broken = skill_draft();
    broken["files"]["SKILL.md"] = json!("# 見出しだけ\n");
    let (status, patched) = call(
        harness.address,
        "PATCH",
        &asset_path,
        Some(json!({ "revision": 1, "draft": broken })),
    )
    .await;
    assert_eq!(status, 200, "{patched}");
    assert_eq!(patched["revision"], 2);

    let (status, stale) = call(
        harness.address,
        "PATCH",
        &asset_path,
        Some(json!({ "revision": 1, "draft": skill_draft() })),
    )
    .await;
    assert_eq!(status, 409, "{stale}");
    assert_eq!(stale["code"], "revision_conflict");

    let validations_path = format!("{asset_path}/validations");
    let (status, failed) = call(harness.address, "POST", &validations_path, Some(json!({ "revision": 2 }))).await;
    assert_eq!(status, 200, "{failed}");
    assert_eq!(failed["result"], "failed");
    assert!(!failed["detail"]["problems"].as_array().expect("problems").is_empty());

    let (status, restored) = call(
        harness.address,
        "PATCH",
        &asset_path,
        Some(json!({ "revision": 2, "draft": skill_draft() })),
    )
    .await;
    assert_eq!(status, 200, "{restored}");
    assert_eq!(restored["revision"], 3);

    let (status, passed) = call(harness.address, "POST", &validations_path, Some(json!({ "revision": 3 }))).await;
    assert_eq!(status, 200, "{passed}");
    assert_eq!(passed["result"], "passed");
    assert_eq!(passed["detail"]["problems"], json!([]));
    let content_hash = passed["contentHash"].as_str().expect("hash").to_owned();

    let (status, stale) = call(harness.address, "POST", &validations_path, Some(json!({ "revision": 2 }))).await;
    assert_eq!(status, 409, "{stale}");
    assert_eq!(stale["code"], "revision_conflict");

    // Skill の試行は採用ランタイムが未接続のため、blocked として理由を残す。
    let trials_path = format!("{asset_path}/trials");
    let (status, trial) = call(
        harness.address,
        "POST",
        &trials_path,
        Some(json!({ "revision": 3, "runtimeProfile": "codex", "input": "受付番号の必須確認" })),
    )
    .await;
    assert_eq!(status, 200, "{trial}");
    assert_eq!(trial["result"], "blocked");
    assert_eq!(trial["detail"]["reason"], "model_runtime_unconfigured");
    assert_eq!(trial["contentHash"], content_hash.as_str());

    let releases_path = format!("{asset_path}/releases");
    let (status, blocked) = call(
        harness.address,
        "POST",
        &releases_path,
        Some(json!({ "requestId": "release-1", "revision": 3 })),
    )
    .await;
    assert_eq!(status, 422, "{blocked}");
    assert_eq!(blocked["code"], "invalid_transition");

    // 隔離 worker での成功を再現する（実ランタイムの代替はしない）。
    sqlx::query(
        "INSERT INTO asset_trials (asset_id, revision, content_hash, runtime_profile, result, detail_json) VALUES ($1, 3, $2, 'isolated-worker', 'passed', '{}'::jsonb) ON CONFLICT (asset_id, revision, content_hash, runtime_profile) DO UPDATE SET result = 'passed'",
    )
    .bind(asset_id)
    .bind(&content_hash)
    .execute(harness.store.pool())
    .await
    .expect("trial");

    let (status, unknown) = call(
        harness.address,
        "POST",
        &releases_path,
        Some(json!({ "requestId": "release-x", "revision": 3, "dependencyIds": [999_999] })),
    )
    .await;
    assert_eq!(status, 404, "{unknown}");
    assert_eq!(unknown["code"], "not_found");

    let (status, release) = call(
        harness.address,
        "POST",
        &releases_path,
        Some(json!({ "requestId": "release-2", "revision": 3 })),
    )
    .await;
    assert_eq!(status, 201, "{release}");
    assert_eq!(release["releaseNo"], 1);
    assert_eq!(release["revision"], 3);
    assert_eq!(release["contentHash"], content_hash.as_str());
    assert_eq!(release["dependencyIds"], json!([]));
    let release_id = release["id"].as_i64().expect("release id");

    let (status, resent) = call(
        harness.address,
        "POST",
        &releases_path,
        Some(json!({ "requestId": "release-2", "revision": 3 })),
    )
    .await;
    assert_eq!(status, 201, "{resent}");
    assert_eq!(resent["id"], release["id"]);

    let (status, changed) = call(
        harness.address,
        "POST",
        &releases_path,
        Some(json!({ "requestId": "release-2", "revision": 3, "dependencyIds": [release_id] })),
    )
    .await;
    assert_eq!(status, 409, "{changed}");
    assert_eq!(changed["code"], "request_conflict");

    let (status, releases) = call(harness.address, "GET", &releases_path, None).await;
    assert_eq!(status, 200);
    assert_eq!(releases.as_array().expect("array").len(), 1);

    let (status, detail) = call(harness.address, "GET", &asset_path, None).await;
    assert_eq!(status, 200);
    assert_eq!(detail["latestReleaseId"], release["id"]);

    // 公開済み版は Engine の検証から参照できる。
    let mut engine_draft = draft();
    engine_draft["refs"] = json!([{ "id": asset_id, "version": 1 }]);
    let (status, engine) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/engines"),
        Some(json!({ "requestId": "engine-1", "name": "標準エンジン", "draft": engine_draft })),
    )
    .await;
    assert_eq!(status, 201, "{engine}");
    let engine_id = engine["id"].as_i64().expect("engine id");
    let (status, engine_validation) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/engines/{engine_id}/validations"),
        Some(json!({ "revision": 1 })),
    )
    .await;
    assert_eq!(status, 200, "{engine_validation}");
    assert_eq!(engine_validation["result"], "passed");
    assert_eq!(engine_validation["detail"]["assetVersionIds"], json!([release_id]));

    // Agent は公開済みの依存版だけを参照できる。
    let (status, agent) = call(
        harness.address,
        "POST",
        &assets_path,
        Some(json!({ "requestId": "agent-1", "kind": "agent", "name": "調査エージェント", "draft": agent_draft(asset_id, 1) })),
    )
    .await;
    assert_eq!(status, 201, "{agent}");
    let agent_id = agent["id"].as_i64().expect("agent id");
    let (status, agent_validation) = call(
        harness.address,
        "POST",
        &format!("{assets_path}/{agent_id}/validations"),
        Some(json!({ "revision": 1 })),
    )
    .await;
    assert_eq!(status, 200, "{agent_validation}");
    assert_eq!(agent_validation["result"], "passed");
    assert_eq!(agent_validation["detail"]["dependencyIds"], json!([release_id]));

    let (status, unpublished) = call(
        harness.address,
        "POST",
        &assets_path,
        Some(json!({ "requestId": "agent-2", "kind": "agent", "name": "未公開参照", "draft": agent_draft(asset_id, 9) })),
    )
    .await;
    assert_eq!(status, 201, "{unpublished}");
    let unpublished_id = unpublished["id"].as_i64().expect("agent id");
    let (status, unpublished_validation) = call(
        harness.address,
        "POST",
        &format!("{assets_path}/{unpublished_id}/validations"),
        Some(json!({ "revision": 1 })),
    )
    .await;
    assert_eq!(status, 200, "{unpublished_validation}");
    assert_eq!(unpublished_validation["result"], "failed");
    assert_eq!(unpublished_validation["detail"]["dependencyIds"], json!([]));

    // 草案生成は実行先未接続のため、受付けて失敗として記録する。
    let suggestions_path = format!("{asset_path}/suggestions");
    let (status, suggestion) = call(
        harness.address,
        "POST",
        &suggestions_path,
        Some(json!({ "requestId": "suggestion-1", "baseRevision": 3, "instruction": "観点に後続工程を追加する。" })),
    )
    .await;
    assert_eq!(status, 202, "{suggestion}");
    assert_eq!(suggestion["state"], "failed");
    assert_eq!(suggestion["failureCode"], "runtime_unconfigured");
    assert_eq!(suggestion["proposal"], Value::Null);
    let suggestion_id = suggestion["id"].as_i64().expect("suggestion id");

    let (status, fetched) = call(
        harness.address,
        "GET",
        &format!("{suggestions_path}/{suggestion_id}"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{fetched}");
    assert_eq!(fetched["id"], suggestion["id"]);
    assert!(fetched["finishedAt"].is_string());

    let (status, stale) = call(
        harness.address,
        "POST",
        &suggestions_path,
        Some(json!({ "requestId": "suggestion-2", "baseRevision": 2, "instruction": "古い revision" })),
    )
    .await;
    assert_eq!(status, 409, "{stale}");
    assert_eq!(stale["code"], "revision_conflict");

    let (status, missing) = call(
        harness.address,
        "GET",
        &format!("{suggestions_path}/{}", suggestion_id + 1000),
        None,
    )
    .await;
    assert_eq!(status, 404, "{missing}");

    cleanup(&harness, &project_id).await;
    cleanup(&harness, &other_project).await;
}

/// 公開済みの Skill 版を作り、(assetId, releaseId) を返す。
async fn publish_skill(harness: &Harness, project_id: &str, request_prefix: &str) -> (i64, i64) {
    let assets_path = format!("/api/projects/{project_id}/assets");
    let (status, asset) = call(
        harness.address,
        "POST",
        &assets_path,
        Some(json!({
            "requestId": format!("{request_prefix}-asset"),
            "kind": "skill",
            "name": "受付スキル",
            "draft": skill_draft()
        })),
    )
    .await;
    assert_eq!(status, 201, "{asset}");
    let asset_id = asset["id"].as_i64().expect("asset id");
    let (status, validation) = call(
        harness.address,
        "POST",
        &format!("{assets_path}/{asset_id}/validations"),
        Some(json!({ "revision": 1 })),
    )
    .await;
    assert_eq!(status, 200, "{validation}");
    assert_eq!(validation["result"], "passed", "{validation}");
    let content_hash = validation["contentHash"].as_str().expect("hash").to_owned();
    // 隔離 worker での成功を再現する（実ランタイムの代替はしない）。
    sqlx::query(
        "INSERT INTO asset_trials (asset_id, revision, content_hash, runtime_profile, result, detail_json) VALUES ($1, 1, $2, 'isolated-worker', 'passed', '{}'::jsonb) ON CONFLICT (asset_id, revision, content_hash, runtime_profile) DO UPDATE SET result = 'passed'",
    )
    .bind(asset_id)
    .bind(&content_hash)
    .execute(harness.store.pool())
    .await
    .expect("trial");
    let (status, release) = call(
        harness.address,
        "POST",
        &format!("{assets_path}/{asset_id}/releases"),
        Some(json!({ "requestId": format!("{request_prefix}-release"), "revision": 1 })),
    )
    .await;
    assert_eq!(status, 201, "{release}");
    (asset_id, release["id"].as_i64().expect("release id"))
}

fn package_draft(asset_id: i64, release_no: i64) -> Value {
    json!({
        "summary": "受付番号の任意化を調べるプラグイン",
        "permissions": ["ナレッジの読み取り", "確定済み調査の読み取り"],
        "assets": [{ "assetId": asset_id, "releaseNo": release_no }]
    })
}

#[tokio::test]
async fn market_packages_submissions_and_catalog() {
    let harness = harness().await;
    let project_id = unique_id("market");
    let other_project = unique_id("market-other");
    create_project(&harness, &project_id).await;
    create_project(&harness, &other_project).await;
    let category = unique_id("cat");
    let packages_path = format!("/api/projects/{project_id}/market/packages");

    let (asset_id, asset_release_id) = publish_skill(&harness, &project_id, "market").await;

    let body = json!({
        "requestId": "package-1",
        "name": "受付調査パック",
        "category": category,
        "semver": "1.0.0",
        "draft": package_draft(asset_id, 1)
    });
    let (status, package) = call(harness.address, "POST", &packages_path, Some(body.clone())).await;
    assert_eq!(status, 201, "{package}");
    assert_eq!(package["projectId"], project_id.as_str());
    assert_eq!(package["revision"], 1);
    assert_eq!(package["draft"]["permissions"][0], "ナレッジの読み取り");
    let package_id = package["id"].as_i64().expect("package id");

    let (status, resent) = call(harness.address, "POST", &packages_path, Some(body)).await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["id"], package["id"]);

    let mut duplicate = json!({
        "requestId": "package-2",
        "name": "受付調査パック",
        "category": category,
        "semver": "1.0.0",
        "draft": package_draft(asset_id, 1)
    });
    duplicate["draft"]["summary"] = json!("別の説明");
    let (status, conflict) = call(harness.address, "POST", &packages_path, Some(duplicate)).await;
    assert_eq!(status, 409, "{conflict}");
    assert_eq!(conflict["code"], "request_conflict");

    let (status, invalid) = call(
        harness.address,
        "POST",
        &packages_path,
        Some(json!({
            "requestId": "package-3",
            "name": "  ",
            "category": category,
            "semver": "1.0.0",
            "draft": package_draft(asset_id, 1)
        })),
    )
    .await;
    assert_eq!(status, 400, "{invalid}");
    assert_eq!(invalid["code"], "invalid_input");

    let (status, listed) = call(harness.address, "GET", &packages_path, None).await;
    assert_eq!(status, 200);
    assert_eq!(listed.as_array().expect("array").len(), 1);
    let (status, other_listed) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{other_project}/market/packages"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(other_listed.as_array().expect("array").len(), 0);

    // 申請できない草案は 400 になる。
    let (status, incomplete) = call(
        harness.address,
        "POST",
        &packages_path,
        Some(json!({
            "requestId": "package-4",
            "name": "収録版なし",
            "category": category,
            "semver": "0.1.0",
            "draft": { "summary": "収録版がない" }
        })),
    )
    .await;
    assert_eq!(status, 201, "{incomplete}");
    let incomplete_id = incomplete["id"].as_i64().expect("package id");
    let (status, rejected) = call(
        harness.address,
        "POST",
        &format!("{packages_path}/{incomplete_id}/submissions"),
        Some(json!({ "requestId": "submission-x", "revision": 1 })),
    )
    .await;
    assert_eq!(status, 400, "{rejected}");
    assert_eq!(rejected["code"], "invalid_input");

    let (status, unknown_version) = call(
        harness.address,
        "POST",
        &packages_path,
        Some(json!({
            "requestId": "package-5",
            "name": "未公開版を参照",
            "category": category,
            "semver": "0.2.0",
            "draft": package_draft(asset_id, 9)
        })),
    )
    .await;
    assert_eq!(status, 201, "{unknown_version}");
    let unknown_version_id = unknown_version["id"].as_i64().expect("package id");
    let (status, unresolved) = call(
        harness.address,
        "POST",
        &format!("{packages_path}/{unknown_version_id}/submissions"),
        Some(json!({ "requestId": "submission-y", "revision": 1 })),
    )
    .await;
    assert_eq!(status, 400, "{unresolved}");
    assert_eq!(unresolved["code"], "invalid_input");

    // 申請と冪等性。
    let submissions_path = format!("{packages_path}/{package_id}/submissions");
    let (status, submission) = call(
        harness.address,
        "POST",
        &submissions_path,
        Some(json!({ "requestId": "submission-1", "revision": 1 })),
    )
    .await;
    assert_eq!(status, 201, "{submission}");
    assert_eq!(submission["state"], "submitted");
    assert_eq!(submission["packageId"], package_id);
    assert_eq!(submission["submittedBy"], "local-user");
    assert_eq!(submission["reviewerId"], Value::Null);
    assert_eq!(submission["decidedAt"], Value::Null);
    assert_eq!(submission["contentHash"].as_str().expect("hash").len(), 64);
    let submission_id = submission["id"].as_i64().expect("submission id");

    let (status, resent) = call(
        harness.address,
        "POST",
        &submissions_path,
        Some(json!({ "requestId": "submission-1", "revision": 1 })),
    )
    .await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["id"], submission["id"]);

    let (status, changed) = call(
        harness.address,
        "POST",
        &submissions_path,
        Some(json!({ "requestId": "submission-1", "revision": 2 })),
    )
    .await;
    assert_eq!(status, 409, "{changed}");
    assert_eq!(changed["code"], "request_conflict");

    let (status, open) = call(
        harness.address,
        "POST",
        &submissions_path,
        Some(json!({ "requestId": "submission-2", "revision": 1 })),
    )
    .await;
    assert_eq!(status, 409, "{open}");
    assert_eq!(open["code"], "request_conflict");

    let (status, stale) = call(
        harness.address,
        "POST",
        &submissions_path,
        Some(json!({ "requestId": "submission-3", "revision": 2 })),
    )
    .await;
    assert_eq!(status, 409, "{stale}");
    assert_eq!(stale["code"], "revision_conflict");

    let (status, crossed) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{other_project}/market/packages/{package_id}/submissions"),
        Some(json!({ "requestId": "submission-4", "revision": 1 })),
    )
    .await;
    assert_eq!(status, 404, "{crossed}");
    assert_eq!(crossed["code"], "not_found");

    // 審査前はカタログに出ない。
    let (status, catalog) = call(
        harness.address,
        "GET",
        &format!("/api/market/releases?category={category}"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(catalog.as_array().expect("array").len(), 0);

    // 承認すると配布版が発行され、カタログに現れる。
    let decision_path = format!("/api/projects/{project_id}/market/submissions/{submission_id}/decision");
    let (status, decided) = call(
        harness.address,
        "POST",
        &decision_path,
        Some(json!({ "requestId": "decision-1", "decision": "approved", "comment": "要求能力を確認済み" })),
    )
    .await;
    assert_eq!(status, 200, "{decided}");
    assert_eq!(decided["state"], "approved");
    assert_eq!(decided["reviewerId"], "local-user");
    assert_eq!(decided["comment"], "要求能力を確認済み");
    assert!(decided["decidedAt"].is_string());

    let (status, resent) = call(
        harness.address,
        "POST",
        &decision_path,
        Some(json!({ "requestId": "decision-1", "decision": "approved", "comment": "要求能力を確認済み" })),
    )
    .await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["id"], decided["id"]);

    let (status, again) = call(
        harness.address,
        "POST",
        &decision_path,
        Some(json!({ "requestId": "decision-2", "decision": "returned", "comment": "差し戻し" })),
    )
    .await;
    assert_eq!(status, 422, "{again}");
    assert_eq!(again["code"], "invalid_transition");

    let (status, invalid) = call(
        harness.address,
        "POST",
        &decision_path,
        Some(json!({ "requestId": "decision-3", "decision": "published" })),
    )
    .await;
    assert_eq!(status, 400, "{invalid}");
    assert_eq!(invalid["code"], "invalid_input");

    let (status, catalog) = call(
        harness.address,
        "GET",
        &format!("/api/market/releases?category={category}"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    let releases = catalog.as_array().expect("array");
    assert_eq!(releases.len(), 1, "{catalog}");
    let release = &releases[0];
    assert_eq!(release["packageId"], package_id);
    assert_eq!(release["releaseNo"], 1);
    assert_eq!(release["contentHash"].as_str().expect("hash").len(), 64);
    assert_eq!(release["content"]["name"], "受付調査パック");
    assert_eq!(release["content"]["semver"], "1.0.0");
    assert_eq!(
        release["content"]["draft"]["summary"],
        "受付番号の任意化を調べるプラグイン"
    );
    assert_eq!(release["assetVersionIds"], json!([asset_release_id]));
    assert!(release["publishedAt"].is_string());

    let (status, found) = call(
        harness.address,
        "GET",
        "/api/market/releases?q=%E5%8F%97%E4%BB%98%E8%AA%BF%E6%9F%BB",
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert!(
        found
            .as_array()
            .expect("array")
            .iter()
            .any(|item| item["packageId"] == json!(package_id)),
        "{found}"
    );
    let (status, missed) = call(
        harness.address,
        "GET",
        "/api/market/releases?q=%E5%AD%98%E5%9C%A8%E3%81%97%E3%81%AA%E3%81%84%E5%90%8D%E5%89%8D",
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert!(
        !missed
            .as_array()
            .expect("array")
            .iter()
            .any(|item| item["packageId"] == json!(package_id)),
        "{missed}"
    );
    let (status, invalid) = call(
        harness.address,
        "GET",
        &format!("/api/market/releases?q={}", "x".repeat(121)),
        None,
    )
    .await;
    assert_eq!(status, 400, "{invalid}");
    assert_eq!(invalid["code"], "invalid_input");

    // 差し戻しは配布版を作らない。同じ revision・同じ内容での再申請はできない。
    let (status, second) = call(
        harness.address,
        "POST",
        &packages_path,
        Some(json!({
            "requestId": "package-6",
            "name": "受付調査パック",
            "category": category,
            "semver": "1.1.0",
            "draft": package_draft(asset_id, 1)
        })),
    )
    .await;
    assert_eq!(status, 201, "{second}");
    let second_id = second["id"].as_i64().expect("package id");
    let second_submissions = format!("{packages_path}/{second_id}/submissions");
    let (status, second_submission) = call(
        harness.address,
        "POST",
        &second_submissions,
        Some(json!({ "requestId": "submission-5", "revision": 1 })),
    )
    .await;
    assert_eq!(status, 201, "{second_submission}");
    let second_submission_id = second_submission["id"].as_i64().expect("submission id");
    let (status, returned) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/market/submissions/{second_submission_id}/decision"),
        Some(json!({ "requestId": "decision-4", "decision": "returned", "comment": "要求能力を絞ってください" })),
    )
    .await;
    assert_eq!(status, 200, "{returned}");
    assert_eq!(returned["state"], "returned");
    let (status, resubmitted) = call(
        harness.address,
        "POST",
        &second_submissions,
        Some(json!({ "requestId": "submission-6", "revision": 1 })),
    )
    .await;
    assert_eq!(status, 409, "{resubmitted}");
    assert_eq!(resubmitted["code"], "request_conflict");

    let (status, catalog) = call(
        harness.address,
        "GET",
        &format!("/api/market/releases?category={category}"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(catalog.as_array().expect("array").len(), 1, "{catalog}");

    cleanup(&harness, &project_id).await;
    cleanup(&harness, &other_project).await;
}

/// パッケージを作成して申請し、承認まで通して配布版 ID を返す。
async fn publish_market_release(harness: &Harness, project_id: &str, prefix: &str, asset_id: i64) -> i64 {
    let packages_path = format!("/api/projects/{project_id}/market/packages");
    let (status, package) = call(
        harness.address,
        "POST",
        &packages_path,
        Some(json!({
            "requestId": format!("{prefix}-package"),
            "name": "受付調査パック",
            "category": "調査・分析",
            "semver": "1.0.0",
            "draft": package_draft(asset_id, 1)
        })),
    )
    .await;
    assert_eq!(status, 201, "{package}");
    let package_id = package["id"].as_i64().expect("package id");
    let (status, submission) = call(
        harness.address,
        "POST",
        &format!("{packages_path}/{package_id}/submissions"),
        Some(json!({ "requestId": format!("{prefix}-submission"), "revision": 1 })),
    )
    .await;
    assert_eq!(status, 201, "{submission}");
    let submission_id = submission["id"].as_i64().expect("submission id");
    let (status, decided) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{project_id}/market/submissions/{submission_id}/decision"),
        Some(json!({
            "requestId": format!("{prefix}-decision"),
            "decision": "approved",
            "comment": "要求能力を確認済み"
        })),
    )
    .await;
    assert_eq!(status, 200, "{decided}");
    sqlx::query_scalar("SELECT id FROM market_releases WHERE submission_id = $1")
        .bind(submission_id)
        .fetch_one(harness.store.pool())
        .await
        .expect("market release")
}

#[tokio::test]
async fn plugin_grants_follow_approved_releases() {
    let harness = harness().await;
    let project_id = unique_id("grant");
    let other_project = unique_id("grant-other");
    create_project(&harness, &project_id).await;
    create_project(&harness, &other_project).await;
    let grants_path = format!("/api/projects/{project_id}/grants");

    let (asset_id, asset_version_id) = publish_skill(&harness, &project_id, "grant").await;
    let release_id = publish_market_release(&harness, &project_id, "grant", asset_id).await;

    let (status, listed) = call(harness.address, "GET", &grants_path, None).await;
    assert_eq!(status, 200);
    assert_eq!(listed.as_array().expect("array").len(), 0);

    // 要求能力を同意に含めないと許可できない。
    let (status, refused) = call(
        harness.address,
        "POST",
        &grants_path,
        Some(json!({
            "requestId": "grant-1",
            "marketReleaseId": release_id,
            "consent": { "permissions": ["ナレッジの読み取り"] }
        })),
    )
    .await;
    assert_eq!(status, 400, "{refused}");
    assert_eq!(refused["code"], "invalid_input");

    let (status, missing) = call(
        harness.address,
        "POST",
        &grants_path,
        Some(json!({
            "requestId": "grant-x",
            "marketReleaseId": release_id + 100_000,
            "consent": { "permissions": ["ナレッジの読み取り", "確定済み調査の読み取り"] }
        })),
    )
    .await;
    assert_eq!(status, 404, "{missing}");
    assert_eq!(missing["code"], "not_found");

    let consent = json!({
        "permissions": ["ナレッジの読み取り", "確定済み調査の読み取り"],
        "note": "確認済み"
    });
    let body = json!({ "requestId": "grant-2", "marketReleaseId": release_id, "consent": consent });
    let (status, grant) = call(harness.address, "POST", &grants_path, Some(body.clone())).await;
    assert_eq!(status, 201, "{grant}");
    assert_eq!(grant["projectId"], project_id.as_str());
    assert_eq!(grant["marketReleaseId"], release_id);
    assert_eq!(grant["state"], "enabled");
    assert_eq!(grant["revision"], 1);
    assert_eq!(grant["consent"]["note"], "確認済み");
    let grant_id = grant["id"].as_i64().expect("grant id");

    // A published Engine pins the exact grant and the market's immutable asset version.
    let engines = format!("/api/projects/{project_id}/engines");
    let (status, engine) = call(harness.address, "POST", &engines, Some(json!({
        "name": "市場の Skill", "requestId": "market-engine",
        "draft": {
            "objective": "業務影響を調査する", "layers": "業務", "relations": "uses",
            "steps": 5, "depth": 2, "viewpoints": ["根拠を確認"], "evidence": "出典あり", "completion": "確認済み",
            "marketRefs": [{"grantId":grant_id, "assetVersionId":asset_version_id}]
        }
    }))).await;
    assert_eq!(status, 201, "{engine}");
    let engine_id = engine["id"].as_i64().expect("engine id");
    let (status, validation) = call(harness.address, "POST", &format!("{engines}/{engine_id}/validations"), Some(json!({
        "revision": 1
    }))).await;
    assert_eq!(status, 200, "{validation}");
    assert_eq!(validation["detail"]["assetVersionIds"], json!([asset_version_id]));
    let (status, release) = call(harness.address, "POST", &format!("{engines}/{engine_id}/releases"), Some(json!({
        "revision": 1, "requestId": "market-engine-v1", "assetVersionIds": [asset_version_id]
    }))).await;
    assert_eq!(status, 201, "{release}");
    let engine_release = release["id"].as_i64().expect("release id");
    let resolved = crate::runs::engine_assets::load(harness.store.pool(), &project_id, engine_release).await.unwrap();
    assert!(matches!(resolved, crate::runs::engine_assets::ReleaseAssets::Ready(assets)
        if assets.skills.len() == 1 && assets.skills[0].release_id == asset_version_id && assets.agent.is_none()));

    let (status, resent) = call(harness.address, "POST", &grants_path, Some(body)).await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["id"], grant["id"]);

    let (status, changed) = call(
        harness.address,
        "POST",
        &grants_path,
        Some(json!({
            "requestId": "grant-2",
            "marketReleaseId": release_id,
            "consent": { "permissions": ["ナレッジの読み取り", "確定済み調査の読み取り"], "note": "変更" }
        })),
    )
    .await;
    assert_eq!(status, 409, "{changed}");
    assert_eq!(changed["code"], "request_conflict");

    let (status, duplicated) = call(
        harness.address,
        "POST",
        &grants_path,
        Some(json!({ "requestId": "grant-3", "marketReleaseId": release_id, "consent": consent })),
    )
    .await;
    assert_eq!(status, 409, "{duplicated}");
    assert_eq!(duplicated["code"], "request_conflict");

    // 導入はプロジェクト単位なので、別プロジェクトは同じ配布版を許可できる。
    let (status, other_grant) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{other_project}/grants"),
        Some(json!({ "requestId": "grant-4", "marketReleaseId": release_id, "consent": consent })),
    )
    .await;
    assert_eq!(status, 201, "{other_grant}");

    let (status, crossed) = call(
        harness.address,
        "PATCH",
        &format!("/api/projects/{other_project}/grants/{grant_id}"),
        Some(json!({ "revision": 1, "state": "disabled" })),
    )
    .await;
    assert_eq!(status, 404, "{crossed}");
    assert_eq!(crossed["code"], "not_found");

    let grant_path = format!("{grants_path}/{grant_id}");
    let (status, disabled) = call(
        harness.address,
        "PATCH",
        &grant_path,
        Some(json!({ "revision": 1, "state": "disabled" })),
    )
    .await;
    assert_eq!(status, 200, "{disabled}");
    assert_eq!(disabled["state"], "disabled");
    assert_eq!(disabled["revision"], 2);

    let (status, stale) = call(
        harness.address,
        "PATCH",
        &grant_path,
        Some(json!({ "revision": 1, "state": "enabled" })),
    )
    .await;
    assert_eq!(status, 409, "{stale}");
    assert_eq!(stale["code"], "revision_conflict");

    let (status, same) = call(
        harness.address,
        "PATCH",
        &grant_path,
        Some(json!({ "revision": 2, "state": "disabled" })),
    )
    .await;
    assert_eq!(status, 422, "{same}");
    assert_eq!(same["code"], "invalid_transition");

    let (status, invalid) = call(
        harness.address,
        "PATCH",
        &grant_path,
        Some(json!({ "revision": 2, "state": "removed" })),
    )
    .await;
    assert_eq!(status, 400, "{invalid}");
    assert_eq!(invalid["code"], "invalid_input");

    let (status, enabled) = call(
        harness.address,
        "PATCH",
        &grant_path,
        Some(json!({ "revision": 2, "state": "enabled" })),
    )
    .await;
    assert_eq!(status, 200, "{enabled}");
    assert_eq!(enabled["revision"], 3);

    let (status, revoked) = call(
        harness.address,
        "PATCH",
        &grant_path,
        Some(json!({ "revision": 3, "state": "revoked" })),
    )
    .await;
    assert_eq!(status, 200, "{revoked}");
    assert_eq!(revoked["state"], "revoked");
    assert_eq!(revoked["revision"], 4);

    assert!(matches!(
        crate::runs::engine_assets::load(harness.store.pool(), &project_id, engine_release).await.unwrap(),
        crate::runs::engine_assets::ReleaseAssets::PluginUnauthorized
    ));

    // 撤回は終端で、戻せない。
    let (status, terminal) = call(
        harness.address,
        "PATCH",
        &grant_path,
        Some(json!({ "revision": 4, "state": "enabled" })),
    )
    .await;
    assert_eq!(status, 422, "{terminal}");
    assert_eq!(terminal["code"], "invalid_transition");

    let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plugin_grant_events WHERE grant_id = $1")
        .bind(grant_id)
        .fetch_one(harness.store.pool())
        .await
        .expect("events");
    assert_eq!(events, 4);

    let (status, listed) = call(harness.address, "GET", &grants_path, None).await;
    assert_eq!(status, 200);
    let items = listed.as_array().expect("array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["state"], "revoked");
    assert_eq!(items[0]["revision"], 4);

    // 撤回した配布版は再導入できない。
    let (status, again) = call(
        harness.address,
        "POST",
        &grants_path,
        Some(json!({ "requestId": "grant-5", "marketReleaseId": release_id, "consent": consent })),
    )
    .await;
    assert_eq!(status, 409, "{again}");
    assert_eq!(again["code"], "request_conflict");

    cleanup(&harness, &other_project).await;
    cleanup(&harness, &project_id).await;
}

#[tokio::test]
async fn project_members_are_listed_and_added() {
    let harness = harness().await;
    let project_id = unique_id("member");
    let other_project = unique_id("member-other");
    create_project(&harness, &project_id).await;
    create_project(&harness, &other_project).await;
    let members_path = format!("/api/projects/{project_id}/members");

    // 作成直後は作成者だけが admin。
    let (status, listed) = call(harness.address, "GET", &members_path, None).await;
    assert_eq!(status, 200);
    let members = listed.as_array().expect("array");
    assert_eq!(members.len(), 1, "{listed}");
    assert_eq!(members[0]["subjectId"], "local-user");
    assert_eq!(members[0]["role"], "admin");
    assert_eq!(members[0]["projectId"], project_id.as_str());
    assert!(members[0]["displayName"].is_string());

    // 存在しない利用者は自動作成しない。
    let (status, unknown) = call(
        harness.address,
        "POST",
        &members_path,
        Some(json!({ "requestId": "member-1", "subjectId": "unknown-user", "role": "reviewer" })),
    )
    .await;
    assert_eq!(status, 404, "{unknown}");
    assert_eq!(unknown["code"], "not_found");

    let (status, invalid) = call(
        harness.address,
        "POST",
        &members_path,
        Some(json!({ "requestId": "member-2", "subjectId": "local-user", "role": "owner" })),
    )
    .await;
    assert_eq!(status, 400, "{invalid}");
    assert_eq!(invalid["code"], "invalid_input");

    // 既存の利用者に役割を追加する。
    sqlx::query("INSERT INTO subjects (id, kind, display_name) VALUES ($1, 'user', $2)")
        .bind(format!("{project_id}-reviewer"))
        .bind("審査担当")
        .execute(harness.store.pool())
        .await
        .expect("subject");
    let reviewer = format!("{project_id}-reviewer");
    let body = json!({ "requestId": "member-3", "subjectId": reviewer, "role": "reviewer" });
    let (status, added) = call(harness.address, "POST", &members_path, Some(body.clone())).await;
    assert_eq!(status, 201, "{added}");
    assert_eq!(added["subjectId"], reviewer.as_str());
    assert_eq!(added["role"], "reviewer");
    assert_eq!(added["displayName"], "審査担当");

    let (status, resent) = call(harness.address, "POST", &members_path, Some(body)).await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["subjectId"], added["subjectId"]);

    let (status, changed) = call(
        harness.address,
        "POST",
        &members_path,
        Some(json!({ "requestId": "member-3", "subjectId": reviewer, "role": "author" })),
    )
    .await;
    assert_eq!(status, 409, "{changed}");
    assert_eq!(changed["code"], "request_conflict");

    let (status, duplicated) = call(
        harness.address,
        "POST",
        &members_path,
        Some(json!({ "requestId": "member-4", "subjectId": reviewer, "role": "reviewer" })),
    )
    .await;
    assert_eq!(status, 409, "{duplicated}");
    assert_eq!(duplicated["code"], "request_conflict");

    // 同じ利用者に別の役割は追加できる。
    let (status, second_role) = call(
        harness.address,
        "POST",
        &members_path,
        Some(json!({ "requestId": "member-5", "subjectId": reviewer, "role": "author" })),
    )
    .await;
    assert_eq!(status, 201, "{second_role}");

    let (status, listed) = call(harness.address, "GET", &members_path, None).await;
    assert_eq!(status, 200);
    let members = listed.as_array().expect("array");
    assert_eq!(members.len(), 3, "{listed}");

    // 他プロジェクトからは見えない。
    let (status, other_listed) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{other_project}/members"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(other_listed.as_array().expect("array").len(), 1);

    let (status, crossed) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{other_project}/members"),
        Some(json!({ "requestId": "member-6", "subjectId": reviewer, "role": "reader" })),
    )
    .await;
    assert_eq!(status, 201, "{crossed}");

    cleanup(&harness, &other_project).await;
    cleanup(&harness, &project_id).await;
    sqlx::query("DELETE FROM subjects WHERE id = $1")
        .bind(&reviewer)
        .execute(harness.store.pool())
        .await
        .expect("subject cleanup");
}

#[tokio::test]
async fn profiles_are_listed_and_created() {
    let harness = harness().await;
    let project_id = unique_id("profile");
    let other_project = unique_id("profile-other");
    create_project(&harness, &project_id).await;
    create_project(&harness, &other_project).await;
    let profiles_path = format!("/api/projects/{project_id}/profiles");

    let (status, listed) = call(harness.address, "GET", &profiles_path, None).await;
    assert_eq!(status, 200);
    assert_eq!(listed.as_array().expect("array").len(), 0);

    let body = json!({ "requestId": "profile-1", "key": "cis", "name": "CIS 接続" });
    let (status, profile) = call(harness.address, "POST", &profiles_path, Some(body.clone())).await;
    assert_eq!(status, 201, "{profile}");
    assert_eq!(profile["projectId"], project_id.as_str());
    assert_eq!(profile["key"], "cis");
    assert_eq!(profile["name"], "CIS 接続");
    assert_eq!(profile["latestVersionId"], Value::Null);
    let profile_id = profile["id"].as_i64().expect("profile id");

    let (status, resent) = call(harness.address, "POST", &profiles_path, Some(body)).await;
    assert_eq!(status, 200, "{resent}");
    assert_eq!(resent["id"], profile["id"]);

    let (status, changed) = call(
        harness.address,
        "POST",
        &profiles_path,
        Some(json!({ "requestId": "profile-1", "key": "cis", "name": "別の名前" })),
    )
    .await;
    assert_eq!(status, 409, "{changed}");
    assert_eq!(changed["code"], "request_conflict");

    let (status, duplicate) = call(
        harness.address,
        "POST",
        &profiles_path,
        Some(json!({ "requestId": "profile-2", "key": "cis", "name": "CIS 接続" })),
    )
    .await;
    assert_eq!(status, 409, "{duplicate}");
    assert_eq!(duplicate["code"], "request_conflict");

    let (status, blank) = call(
        harness.address,
        "POST",
        &profiles_path,
        Some(json!({ "requestId": "profile-3", "key": "  ", "name": "空の key" })),
    )
    .await;
    assert_eq!(status, 400, "{blank}");
    assert_eq!(blank["code"], "invalid_input");

    let (status, too_long) = call(
        harness.address,
        "POST",
        &profiles_path,
        Some(json!({ "requestId": "profile-4", "key": "k".repeat(101), "name": "長い key" })),
    )
    .await;
    assert_eq!(status, 400, "{too_long}");
    assert_eq!(too_long["code"], "invalid_input");

    let (status, second) = call(
        harness.address,
        "POST",
        &profiles_path,
        Some(json!({ "requestId": "profile-5", "key": "crm", "name": "CRM 接続" })),
    )
    .await;
    assert_eq!(status, 201, "{second}");

    let (status, listed) = call(harness.address, "GET", &profiles_path, None).await;
    assert_eq!(status, 200);
    let profiles = listed.as_array().expect("array");
    assert_eq!(profiles.len(), 2, "{listed}");
    assert!(
        profiles.iter().any(|item| item["id"] == json!(profile_id)),
        "{listed}"
    );

    // 他プロジェクトには見えない。
    let (status, other_listed) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{other_project}/profiles"),
        None,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(other_listed.as_array().expect("array").len(), 0);

    cleanup(&harness, &other_project).await;
    cleanup(&harness, &project_id).await;
}

#[tokio::test]
async fn profile_versions_are_published_and_referenced() {
    let harness = harness().await;
    let project_id = unique_id("pver");
    let other_project = unique_id("pver-other");
    create_project(&harness, &project_id).await;
    create_project(&harness, &other_project).await;
    let profiles_path = format!("/api/projects/{project_id}/profiles");

    let (status, profile) = call(
        harness.address,
        "POST",
        &profiles_path,
        Some(json!({ "requestId": "profile-1", "key": "cis", "name": "CIS 接続" })),
    )
    .await;
    assert_eq!(status, 201, "{profile}");
    let profile_id = profile["id"].as_i64().expect("profile id");
    let versions_path = format!("{profiles_path}/{profile_id}/versions");

    let (status, listed) = call(harness.address, "GET", &versions_path, None).await;
    assert_eq!(status, 200);
    assert_eq!(listed.as_array().expect("array").len(), 0);

    let content = json!({
        "endpoint": "https://cis.example.test", "scopes": ["read"],
        "domains": [{ "id": "intake", "name": "受付", "processes": [{ "id": "validate", "name": "受付を確認" }] }]
    });
    let body = json!({ "requestId": "version-1", "content": content });
    let (status, version) = call(harness.address, "POST", &versions_path, Some(body.clone())).await;
    assert_eq!(status, 201, "{version}");
    assert_eq!(version["profileId"], profile_id);
    assert_eq!(version["versionNo"], 1);
    assert_eq!(version["content"]["endpoint"], "https://cis.example.test");
    assert_eq!(version["contentHash"].as_str().expect("hash").len(), 64);
    assert!(version["publishedAt"].is_string());
    let version_id = version["id"].as_i64().expect("version id");

    // 契約に 200 の再送応答がないため、再送も 201 で同じ版を返す。
    let (status, resent) = call(harness.address, "POST", &versions_path, Some(body)).await;
    assert_eq!(status, 201, "{resent}");
    assert_eq!(resent["id"], version["id"]);
    assert_eq!(resent["versionNo"], 1);

    let (status, changed) = call(
        harness.address,
        "POST",
        &versions_path,
        Some(json!({ "requestId": "version-1", "content": { "endpoint": "https://other.example.test" } })),
    )
    .await;
    assert_eq!(status, 409, "{changed}");
    assert_eq!(changed["code"], "request_conflict");

    let (status, invalid) = call(
        harness.address,
        "POST",
        &versions_path,
        Some(json!({ "requestId": "version-2", "content": [] })),
    )
    .await;
    assert_eq!(status, 400, "{invalid}");
    assert_eq!(invalid["code"], "invalid_input");

    let (status, second) = call(
        harness.address,
        "POST",
        &versions_path,
        Some(json!({ "requestId": "version-3", "content": { "endpoint": "https://cis.example.test/v2" } })),
    )
    .await;
    assert_eq!(status, 201, "{second}");
    assert_eq!(second["versionNo"], 2);
    let second_id = second["id"].as_i64().expect("version id");

    let (status, listed) = call(harness.address, "GET", &versions_path, None).await;
    assert_eq!(status, 200);
    let versions = listed.as_array().expect("array");
    assert_eq!(versions.len(), 2, "{listed}");
    assert_eq!(versions[0]["versionNo"], 2);
    assert_eq!(versions[1]["versionNo"], 1);

    // 一覧の最新版は採番した版を指す。
    let (status, profiles) = call(harness.address, "GET", &profiles_path, None).await;
    assert_eq!(status, 200);
    assert_eq!(profiles[0]["latestVersionId"], second_id);

    // 公開した版はプロジェクト設定から参照できる。
    let (status, settings) = call(
        harness.address,
        "GET",
        &format!("/api/projects/{project_id}/settings"),
        None,
    )
    .await;
    assert_eq!(status, 200, "{settings}");
    let revision = settings["revision"].as_i64().expect("revision");
    let (status, updated) = call(
        harness.address,
        "PUT",
        &format!("/api/projects/{project_id}/settings"),
        Some(json!({ "revision": revision, "profileVersionId": version_id })),
    )
    .await;
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["profileVersionId"], version_id);

    let old = create_run(&harness, &project_id, "profile-plan-old").await;
    let first = format!("/api/runs/{old}/plan?projectId={project_id}");
    let (status, plan) = call(harness.address, "GET", &first, None).await;
    assert_eq!(status, 200, "{plan}");
    assert_eq!(plan["profileVersionId"], version_id);
    assert_eq!(plan["tasks"][0]["processId"], "validate");
    let revision = updated["revision"].as_i64().expect("settings revision");
    let (status, cleared) = call(harness.address, "PUT", &format!("/api/projects/{project_id}/settings"),
        Some(json!({"revision":revision, "profileVersionId":null}))).await;
    assert_eq!(status, 200, "{cleared}");
    let (_, old_plan) = call(harness.address, "GET", &first, None).await;
    assert_eq!(old_plan, plan);
    let new_run = create_run(&harness, &project_id, "profile-plan-new").await;
    let (_, new_plan) = call(harness.address, "GET", &format!("/api/runs/{new_run}/plan?projectId={project_id}"), None).await;
    assert_eq!(new_plan["profileVersionId"], Value::Null);

    // 未知のプロファイルと他プロジェクトは 404。
    let (status, missing) = call(
        harness.address,
        "GET",
        &format!("{profiles_path}/{}/versions", profile_id + 100_000),
        None,
    )
    .await;
    assert_eq!(status, 404, "{missing}");
    assert_eq!(missing["code"], "not_found");

    let (status, crossed) = call(
        harness.address,
        "POST",
        &format!("/api/projects/{other_project}/profiles/{profile_id}/versions"),
        Some(json!({ "requestId": "version-4", "content": { "endpoint": "https://cis.example.test" } })),
    )
    .await;
    assert_eq!(status, 404, "{crossed}");
    assert_eq!(crossed["code"], "not_found");

    cleanup(&harness, &other_project).await;
    cleanup(&harness, &project_id).await;
}

#[tokio::test]
#[ignore = "seeds a synthetic immutable asset in the loopback browser test database"]
async fn seed_readonly_mcp_browser_fixture() {
    let harness = harness().await;
    // Earlier storage tests may create the fixture project without membership.
    // This dedicated seeder runs only in the disposable browser test database.
    harness.store.seed_project_for_tests("cis").await.expect("browser fixture project");
    sqlx::query("INSERT INTO project_members (project_id, subject_id, role)
                 VALUES ('cis', 'local-user', 'admin') ON CONFLICT DO NOTHING")
        .execute(harness.store.pool()).await.expect("browser fixture membership");
    let draft = json!({
        "name": "合成調査 MCP", "summary":"ローカル試験だけに使用", "mode":"author",
        "files":{"src/index.py":"# This marketplace source must never be run."},
        "tools":[{
            "name":"check_metadata","description":"合成メタデータの読み取り","readOnly":true,
            "input":r#"{"type":"object","additionalProperties":false,"required":["objective"],"properties":{"objective":{"type":"string"}}}"#,
            "output":r#"{"type":"object","additionalProperties":false,"required":["hint"],"properties":{"hint":{"type":"string"}}}"#
        }]
    });
    let asset: i64 = sqlx::query_scalar(
        "INSERT INTO assets (project_id, kind, name, draft_json) VALUES ('cis', 'mcp', '合成調査 MCP', $1)
         ON CONFLICT (project_id, kind, name) DO UPDATE SET draft_json = EXCLUDED.draft_json RETURNING id",
    ).bind(&draft).fetch_one(harness.store.pool()).await.unwrap();
    sqlx::query(
        "INSERT INTO asset_releases (id, asset_id, release_no, revision, content_hash, content_json)
         OVERRIDING SYSTEM VALUE VALUES (77101, $1, 1, 1, 'synthetic-fixture', $2)
         ON CONFLICT (asset_id, release_no) DO NOTHING",
    ).bind(asset).bind(draft).execute(harness.store.pool()).await.unwrap();
}

#[tokio::test]
async fn shared_identity_separates_real_subject_records_on_isolated_fixture() {
    let h = harness().await;
    let alice = unique_id("identity-a");
    let bob = unique_id("identity-b");
    let unregistered = unique_id("identity-unknown");
    for user in [&alice, &bob] {
        sqlx::query("INSERT INTO subjects (id, kind, display_name) VALUES ($1, 'user', $1)")
            .bind(user).execute(h.store.pool()).await.expect("provision test identity");
    }
    let tokens = ["1".repeat(64), "2".repeat(64), "3".repeat(64)];
    let profiles = json!([
      {"subjectId": alice, "tokenSha256": crate::registry::hash::sha256_hex(tokens[0].as_bytes())},
      {"subjectId": bob, "tokenSha256": crate::registry::hash::sha256_hex(tokens[1].as_bytes())},
      {"subjectId": unregistered, "tokenSha256": crate::registry::hash::sha256_hex(tokens[2].as_bytes())}
    ]);
    let identity = crate::identity::Identity::shared(h.store.pool().clone(), &profiles.to_string()).expect("identity configuration");
    assert!(crate::identity::Identity::shared(h.store.pool().clone(), "[]").is_err());
    assert!(crate::identity::Identity::shared(h.store.pool().clone(),
        &json!([{"subjectId": "local-user", "tokenSha256": "0".repeat(64)}]).to_string()
    ).is_err());

    let app = identity.protect(full_router(AppState { store: h.store.clone(), adapter: None }));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    let test_server = tokio::spawn(async move { let _ = axum::serve(listener, app).await; });
    async fn request(address: SocketAddr, method: &str, path: &str, body: Option<Value>, token: Option<&str>) -> (u16, Value) {
        let payload = body.map(|value| value.to_string()).unwrap_or_default();
        let auth = token.map(|v| format!("Authorization: Bearer {v}\r\n")).unwrap_or_default();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        );
        let mut stream = TcpStream::connect(address).await.expect("connect");
        stream.write_all(request.as_bytes()).await.expect("write");
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.expect("read");
        let (head, raw) = split_response(&response);
        assert!(head.to_ascii_lowercase().contains("cache-control: no-store"));
        let status = head.lines().next().unwrap().split_whitespace().nth(1).unwrap().parse().unwrap();
        (status, serde_json::from_slice(&raw).unwrap_or(Value::Null))
    }
    let at = Some(tokens[0].as_str());
    let bt = Some(tokens[1].as_str());
    let project = unique_id("identity-project");
    let seed_project = json!({"projectId": project, "requestId": unique_id("create"), "displayName": "Shared fixture"});
    for credential in [None, Some(tokens[2].as_str()), Some("not-configured")] {
        let (status, body) = request(address, "GET", "/api/projects", None, credential).await;
        assert_eq!(status, 401);
        assert_eq!(body["code"], "session_required");
    }
    assert_eq!(request(address, "GET", "/api/market/releases", None, None).await.0, 401);
    assert_eq!(request(address, "POST", "/api/projects", Some(seed_project), at).await.0, 201);
    let (_, owner_projects) = request(address, "GET", "/api/projects", None, at).await;
    let (_, outside_projects) = request(address, "GET", "/api/projects", None, bt).await;
    assert!(owner_projects.as_array().unwrap().iter().any(|item| item["id"] == project.as_str()), "{owner_projects}");
    assert_eq!(outside_projects, json!([]));
    let (status, run) = request(address, "POST", "/api/runs", Some(json!({
        "projectId": project, "requestId": unique_id("run"), "title":"Shared fixture run", "objective":"Read-only isolation"
    })), at).await;
    assert_eq!(status, 201, "{run}");
    let run_id = run["id"].as_i64().unwrap();
    let endpoint = format!("/api/runs/{run_id}?projectId={project}");
    assert_eq!(request(address, "GET", &endpoint, None, bt).await.0, 404);
    let members = format!("/api/projects/{project}/members");
    assert_eq!(request(address, "POST", &members, Some(json!({
        "requestId": unique_id("grant"), "subjectId": bob, "role": "reader"
    })), at).await.0, 201);
    assert_eq!(request(address, "GET", &endpoint, None, bt).await.0, 200);
    let note_path = format!("/api/runs/{run_id}/notes?projectId={project}");
    assert_eq!(request(address, "POST", &note_path, Some(json!({"requestId": "reader-note", "text": "fixture"})), bt).await.0, 403);
    let mut versions = Vec::new();
    for text in ["fixture limit 20", "fixture limit 30"] {
        let (status, source) = request(address, "POST", "/api/local-sources", Some(json!({
            "projectId": project, "name": "identity-review.diff", "content": text,
        })), at).await;
        assert_eq!(status, 201, "{source}");
        versions.push(source["id"].as_i64().unwrap());
    }
    let (status, candidate) = request(address, "POST", &format!("/api/runs/{run_id}/candidates?projectId={project}"),
        Some(json!({"requestId":"candidate", "kind":"technical_asset", "target":{"label":"fixture"},
            "impactState":"impact", "rationale":"example only"})), at).await;
    assert_eq!(status, 201, "{candidate}");
    assert_eq!(request(address, "POST", &format!("/api/runs/{run_id}/evidence?projectId={project}"),
        Some(json!({"sourceId":versions[1], "line":1})), at).await.0, 201);
    let review_path = format!("/api/runs/{run_id}/change-reviews?projectId={project}");
    let review = json!({"beforeId":versions[0], "afterId":versions[1], "sourceId":versions[1], "sourceLine":1,
        "candidateId":candidate["id"], "candidateRevision":1, "decision":"confirmed", "reason":"fixture review"});
    assert_eq!(request(address, "POST", &review_path, Some(review.clone()), bt).await.0, 403);
    assert_eq!(request(address, "POST", &members, Some(json!({
        "requestId": unique_id("grant"), "subjectId": bob, "role": "reviewer"
    })), at).await.0, 201);
    let (status, recorded) = request(address, "POST", &review_path, Some(review), bt).await;
    assert_eq!(status, 200, "{recorded}");
    assert_eq!(recorded["reviewerId"], bob);
    // Preferences are tied to the authenticated actor, not the developer default.
    let (status, changed) = request(address, "PUT", "/api/preferences", Some(json!({
        "revision": 1, "density": "compact", "language": "ja", "displayName": "Alice fixture",
    })), at).await;
    assert_eq!(status, 200, "{changed}");
    let (status, other_preferences) = request(address, "GET", "/api/preferences", None, bt).await;
    assert_eq!(status, 200, "{other_preferences}");
    assert_ne!(other_preferences["displayName"], changed["displayName"]);
    let revocations = format!("{members}/revocations");
    let remove_reviewer = json!({"requestId":"remove-reviewer","subjectId":bob,"role":"reviewer"});
    assert_eq!(request(address, "POST", &revocations, Some(remove_reviewer.clone()), bt).await.0, 403);
    let (status, blocked) = request(address, "POST", &revocations, Some(json!({
        "requestId":"last-admin", "subjectId":alice,"role":"admin"
    })), at).await;
    assert_eq!(status, 409, "{blocked}");
    let (status, removed) = request(address, "POST", &revocations, Some(remove_reviewer.clone()), at).await;
    assert_eq!(status, 200, "{removed}");
    assert_eq!(removed["revokedBy"], alice);
    assert_eq!(removed["subjectId"], bob);
    assert_eq!(removed["role"], "reviewer");
    assert_eq!(request(address, "GET", &endpoint, None, bt).await.0, 200, "reader remains");
    assert_eq!(request(address, "POST", &members, Some(json!({
        "requestId": "grant-reviewer-again", "subjectId": bob, "role": "reviewer"
    })), at).await.0, 201);
    let (_, replay) = request(address, "POST", &revocations, Some(remove_reviewer), at).await;
    assert_eq!(replay, removed, "retry cannot remove a later grant");
    let (_, rows) = request(address, "GET", &members, None, bt).await;
    assert!(rows.as_array().unwrap().iter().any(|row| row["subjectId"] == bob && row["role"] == "reviewer"));

    let mut stream = TcpStream::connect(address).await.expect("SSE connects");
    stream.write_all(format!("GET /api/runs/{run_id}/events?projectId={project} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\n\r\n", tokens[1]).as_bytes())
        .await.expect("send SSE");
    let initial = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        let mut bytes = Vec::new();
        let mut buffer = [0; 1024];
        loop {
            let n = stream.read(&mut buffer).await.expect("read");
            assert_ne!(n, 0);
            bytes.extend_from_slice(&buffer[..n]);
            if bytes.windows(b"event:run.event".len()).any(|part| part == b"event:run.event")
                || bytes.windows(b"event: run.event".len()).any(|part| part == b"event: run.event") { return bytes; }
        }
    }).await.expect("SSE replays authenticated events");
    assert!(String::from_utf8_lossy(&initial).starts_with("HTTP/1.1 200"));
    for (role, request_id) in [("reader", "remove-reader"), ("reviewer", "remove-reviewer-new")] {
        let (status, record) = request(address, "POST", &revocations,
            Some(json!({"requestId":request_id,"subjectId":bob,"role":role})), at).await;
        assert_eq!(status, 200, "{record}");
    }
    assert_eq!(request(address, "GET", &endpoint, None, bt).await.0, 404);
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        let mut rest = Vec::new();
        // HTTP keep-alive can keep the connection alive after completion; the
        // terminating zero-sized chunk proves the authorized stream itself ended.
        let mut buffer = [0; 1024];
        loop {
            let n = stream.read(&mut buffer).await.expect("read stream end");
            if n == 0 { break; }
            rest.extend_from_slice(&buffer[..n]);
            if rest.windows(5).any(|part| part == b"0\r\n\r\n") { break; }
        }
    }).await.expect("revocation stops SSE after final role");
    let audit_count: i64 = sqlx::query_scalar("SELECT count(*) FROM project_role_revocations WHERE project_id = $1 AND revoked_by = $2 AND subject_id = $3")
        .bind(&project).bind(&alice).bind(&bob).fetch_one(h.store.pool()).await.expect("audit rows");
    assert_eq!(audit_count, 3);
    test_server.abort();
}
