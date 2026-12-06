use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction, postgres::PgRow};

use super::hash;
use crate::runtime::{EngineSpec, MAX_SOURCES_PER_EXECUTION};

pub const OPERATION_CREATE_CASE: &str = "evals.cases.create";
pub const OPERATION_CREATE_CASE_VERSION: &str = "evals.cases.versions.create";
pub const OPERATION_CREATE_RUN: &str = "evals.runs.create";

const SIDES: [&str; 2] = ["baseline", "comparison"];

const CASE_COLUMNS: &str = "c.id, c.project_id, c.key, c.created_at, (SELECT v.id FROM eval_case_versions v WHERE v.case_id = c.id ORDER BY v.version_no DESC LIMIT 1) AS latest_version_id";
const CASE_RETURN: &str = "id, project_id, key, created_at, NULL::bigint AS latest_version_id";
const VERSION_COLUMNS: &str =
    "v.id, v.case_id, v.version_no, v.objective, v.expected_json, v.content_hash, v.published_at";
const VERSION_RETURN: &str = "id, case_id, version_no, objective, expected_json, content_hash, published_at";
const RUN_COLUMNS: &str = "r.id, r.project_id, r.baseline_release_id, r.comparison_release_id, r.runtime_profile, r.state, r.failure_code, r.created_at, r.finished_at, r.source_mode, ARRAY(SELECT source_id FROM eval_run_sources pin WHERE pin.eval_run_id = r.id ORDER BY source_id) AS source_ids, ARRAY(SELECT DISTINCT case_version_id FROM eval_run_cases rc WHERE rc.eval_run_id = r.id ORDER BY case_version_id) AS case_version_ids";
const RUN_RETURN: &str = "id, project_id, baseline_release_id, comparison_release_id, runtime_profile, state, failure_code, created_at, finished_at, source_mode, ARRAY[]::bigint[] AS source_ids, ARRAY[]::bigint[] AS case_version_ids";
const RESULT_COLUMNS: &str = "id, eval_run_id, case_version_id, side, status, detail_json, created_at";

pub struct CaseRecord {
    pub id: i64,
    pub project_id: String,
    pub key: String,
    pub latest_version_id: Option<i64>,
    pub created_at: DateTime<Utc>,
}

pub struct CaseVersionRecord {
    pub id: i64,
    pub case_id: i64,
    pub version_no: i32,
    pub objective: String,
    pub expected: Value,
    pub content_hash: String,
    pub published_at: DateTime<Utc>,
}

pub struct EvalRunRecord {
    pub source_mode: String,
    pub source_ids: Vec<i64>,
    pub case_version_ids: Vec<i64>,
    pub id: i64,
    pub project_id: String,
    pub baseline_release_id: i64,
    pub comparison_release_id: i64,
    pub runtime_profile: String,
    pub state: String,
    pub failure_code: Option<String>,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

pub struct ResultRecord {
    pub id: i64,
    pub eval_run_id: i64,
    pub case_version_id: i64,
    pub side: String,
    pub status: String,
    pub detail: Value,
    pub created_at: DateTime<Utc>,
}

/// Worker が引き受けた評価実行。
pub struct ClaimedEvalRun {
    pub source_mode: String,
    pub source_ids: Vec<i64>,
    pub id: i64,
    pub project_id: String,
    pub baseline_release_id: i64,
    pub comparison_release_id: i64,
    pub runtime_profile: String,
}

/// 実行対象の case×side 1 件。
pub struct EvalCaseWork {
    pub case_version_id: i64,
    pub side: String,
    pub key: String,
    pub version_no: i32,
    pub objective: String,
    pub expected: Value,
}

pub enum CaseOutcome {
    Created(CaseRecord),
    Existing(CaseRecord),
    Conflict,
    Missing,
}

pub enum CaseVersionOutcome {
    Created(CaseVersionRecord),
    Existing(CaseVersionRecord),
    Conflict,
    Missing,
}

pub enum RunOutcome {
    Created(EvalRunRecord),
    Existing(EvalRunRecord),
    Conflict,
    Missing,
    UnknownRelease,
    UnsupportedSelfComparison,
    UnknownCaseVersion,
    UnknownSourceVersion,
}

pub async fn member_roles(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
) -> Result<Option<Vec<String>>, sqlx::Error> {
    let roles: Vec<String> = sqlx::query_scalar(
        "SELECT m.role FROM project_members m JOIN projects p ON p.id = m.project_id WHERE m.project_id = $1 AND m.subject_id = $2 ORDER BY m.role",
    )
    .bind(project_id)
    .bind(subject)
    .fetch_all(pool)
    .await?;
    Ok(if roles.is_empty() { None } else { Some(roles) })
}

pub async fn list_cases(pool: &PgPool, project_id: &str) -> Result<Vec<CaseRecord>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "SELECT {CASE_COLUMNS} FROM eval_cases c WHERE c.project_id = $1 ORDER BY c.id DESC"
    ))
    .bind(project_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(case_from_row).collect())
}

pub async fn create_case(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    request_id: &str,
    request_hash: &str,
    key: &str,
) -> Result<CaseOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_CASE, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(CaseOutcome::Conflict);
        }
        let Some(case_id) = resource_id else {
            return Ok(CaseOutcome::Missing);
        };
        let mut connection = pool.acquire().await?;
        return Ok(match case_record(&mut connection, project_id, case_id).await? {
            Some(record) => CaseOutcome::Existing(record),
            None => CaseOutcome::Missing,
        });
    }
    let duplicate: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM eval_cases WHERE project_id = $1 AND key = $2)")
        .bind(project_id)
        .bind(key)
        .fetch_one(&mut *transaction)
        .await?;
    if duplicate {
        transaction.rollback().await?;
        return Ok(CaseOutcome::Conflict);
    }
    let inserted = sqlx::query(&format!(
        "INSERT INTO eval_cases (project_id, key) VALUES ($1, $2) RETURNING {CASE_RETURN}"
    ))
    .bind(project_id)
    .bind(key)
    .fetch_one(&mut *transaction)
    .await;
    let row = match inserted {
        Ok(row) => row,
        Err(sqlx::Error::Database(error)) if error.constraint() == Some("eval_cases_project_id_key_key") => {
            transaction.rollback().await?;
            return Ok(CaseOutcome::Conflict);
        }
        Err(error) => return Err(error),
    };
    let mut record = case_from_row(row);
    record.latest_version_id = None;
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_CASE,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(CaseOutcome::Created(record))
}

pub async fn list_case_versions(
    pool: &PgPool,
    project_id: &str,
    case_id: i64,
) -> Result<Option<Vec<CaseVersionRecord>>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "SELECT {VERSION_COLUMNS} FROM eval_cases c LEFT JOIN eval_case_versions v ON v.case_id = c.id WHERE c.id = $1 AND c.project_id = $2 ORDER BY v.version_no DESC"
    ))
    .bind(case_id)
    .bind(project_id)
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        return Ok(None);
    }
    Ok(Some(rows.into_iter().filter(|row| row.get::<Option<i64>, _>("id").is_some()).map(version_from_row).collect()))
}

pub async fn create_case_version(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    case_id: i64,
    request_id: &str,
    request_hash: &str,
    objective: &str,
    expected: &Value,
) -> Result<CaseVersionOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_CASE_VERSION, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(CaseVersionOutcome::Conflict);
        }
        let Some(version_id) = resource_id else {
            return Ok(CaseVersionOutcome::Missing);
        };
        let mut connection = pool.acquire().await?;
        return Ok(match version_record(&mut connection, project_id, version_id).await? {
            Some(record) if record.case_id == case_id => CaseVersionOutcome::Existing(record),
            Some(_) => CaseVersionOutcome::Conflict,
            None => CaseVersionOutcome::Missing,
        });
    }
    let locked = sqlx::query("SELECT id FROM eval_cases WHERE id = $1 AND project_id = $2 FOR UPDATE")
        .bind(case_id)
        .bind(project_id)
        .fetch_optional(&mut *transaction)
        .await?;
    if locked.is_none() {
        transaction.rollback().await?;
        return Ok(CaseVersionOutcome::Missing);
    }
    let version_no: i32 = sqlx::query_scalar("SELECT COALESCE(MAX(version_no), 0) + 1 FROM eval_case_versions WHERE case_id = $1")
        .bind(case_id)
        .fetch_one(&mut *transaction)
        .await?;
    let content_hash = hash::content_hash(&json!({ "objective": objective, "expected": expected }));
    let row = sqlx::query(&format!(
        "INSERT INTO eval_case_versions (case_id, version_no, objective, expected_json, content_hash) VALUES ($1, $2, $3, $4, $5) RETURNING {VERSION_RETURN}"
    ))
    .bind(case_id)
    .bind(version_no)
    .bind(objective)
    .bind(expected)
    .bind(&content_hash)
    .fetch_one(&mut *transaction)
    .await?;
    let record = version_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_CASE_VERSION,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(CaseVersionOutcome::Created(record))
}

pub async fn list_runs(pool: &PgPool, project_id: &str) -> Result<Vec<EvalRunRecord>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "SELECT {RUN_COLUMNS} FROM eval_runs r WHERE r.project_id = $1 ORDER BY r.id DESC"
    ))
    .bind(project_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(run_from_row).collect())
}

pub async fn get_run_detail(
    pool: &PgPool,
    project_id: &str,
    eval_run_id: i64,
) -> Result<Option<(EvalRunRecord, Vec<ResultRecord>)>, sqlx::Error> {
    let Some(row) = sqlx::query(&format!(
        "SELECT {RUN_COLUMNS} FROM eval_runs r WHERE r.id = $1 AND r.project_id = $2"
    ))
    .bind(eval_run_id)
    .bind(project_id)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(None);
    };
    let record = run_from_row(row);
    let rows = sqlx::query(&format!(
        "SELECT {RESULT_COLUMNS} FROM eval_results WHERE eval_run_id = $1 ORDER BY id"
    ))
    .bind(eval_run_id)
    .fetch_all(pool)
    .await?;
    Ok(Some((record, rows.into_iter().map(result_from_row).collect())))
}

pub async fn create_run(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    request_id: &str,
    request_hash: &str,
    baseline_release_id: i64,
    comparison_release_id: i64,
    runtime_profile: &str,
    case_version_ids: &[i64],
    source_mode: &str,
    requested_source_ids: Option<&[i64]>,
) -> Result<RunOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    // Serialize simultaneous submissions with the same journal key before reading it.
    let lock_key = json!([subject, project_id, OPERATION_CREATE_RUN, request_id]).to_string();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(lock_key)
        .execute(&mut *transaction)
        .await?;
    if let Some((stored_hash, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_RUN, request_id).await?
    {
        transaction.rollback().await?;
        if stored_hash != request_hash {
            return Ok(RunOutcome::Conflict);
        }
        let Some(eval_run_id) = resource_id else {
            return Ok(RunOutcome::Missing);
        };
        let mut connection = pool.acquire().await?;
        return Ok(match run_record(&mut connection, project_id, eval_run_id).await? {
            Some(record) => RunOutcome::Existing(record),
            None => RunOutcome::Missing,
        });
    }
    let single = baseline_release_id == comparison_release_id;
    let releases: Vec<bool> = sqlx::query_scalar(
        "SELECT r.stage_pending OR r.quality_gate_json IS NOT NULL FROM engine_releases r
         JOIN engines e ON e.id = r.engine_id WHERE e.project_id = $1 AND r.id = ANY($2)",
    )
    .bind(project_id)
    .bind(vec![baseline_release_id, comparison_release_id])
    .fetch_all(&mut *transaction)
    .await?;
    if releases.len() != if single { 1 } else { 2 } {
        return Ok(RunOutcome::UnknownRelease);
    }
    if single && !releases[0] {
        return Ok(RunOutcome::UnsupportedSelfComparison);
    }
    let mut ids = case_version_ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if !ids.is_empty() {
        let versions: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM eval_case_versions v JOIN eval_cases c ON c.id = v.case_id WHERE c.project_id = $1 AND v.id = ANY($2)",
        )
        .bind(project_id)
        .bind(ids.clone())
        .fetch_one(&mut *transaction)
        .await?;
        if versions as usize != ids.len() {
            transaction.rollback().await?;
            return Ok(RunOutcome::UnknownCaseVersion);
        }
    }
    let source_ids: Vec<i64> = if source_mode == "agent_only" {
        Vec::new()
    } else if let Some(requested) = requested_source_ids {
        let selected = sqlx::query_scalar(
            "SELECT id FROM local_sources WHERE project_id = $1 AND id = ANY($2) ORDER BY id",
        ).bind(project_id).bind(requested).fetch_all(&mut *transaction).await?;
        if selected.len() != requested.len() {
            transaction.rollback().await?;
            return Ok(RunOutcome::UnknownSourceVersion);
        }
        selected
    } else {
        sqlx::query_scalar(
            "SELECT id FROM (SELECT DISTINCT ON (name) id FROM local_sources WHERE project_id = $1 ORDER BY name, id DESC) latest ORDER BY id LIMIT $2",
        ).bind(project_id).bind(MAX_SOURCES_PER_EXECUTION as i64).fetch_all(&mut *transaction).await?
    };
    let row = sqlx::query(&format!(
        "INSERT INTO eval_runs (project_id, baseline_release_id, comparison_release_id, runtime_profile, state, source_mode) VALUES ($1, $2, $3, $4, 'queued', $5) RETURNING {RUN_RETURN}"
    ))
    .bind(project_id)
    .bind(baseline_release_id)
    .bind(comparison_release_id)
    .bind(runtime_profile)
    .bind(source_mode)
    .fetch_one(&mut *transaction)
    .await?;
    let mut record = run_from_row(row);
    sqlx::query("INSERT INTO eval_run_sources (eval_run_id, source_id) SELECT $1, unnest($2::bigint[])")
        .bind(record.id).bind(&source_ids).execute(&mut *transaction).await?;
    record.source_ids = source_ids;
    record.case_version_ids = ids.clone();
    for case_version_id in &ids {
        for side in SIDES {
            sqlx::query("INSERT INTO eval_run_cases (eval_run_id, case_version_id, side) VALUES ($1, $2, $3)")
                .bind(record.id)
                .bind(case_version_id)
                .bind(side)
                .execute(&mut *transaction)
                .await?;
        }
    }
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_RUN,
        request_id,
        request_hash,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(RunOutcome::Created(record))
}

/// 前回の Worker が終端させなかった実行を、失敗として確定する。
pub async fn recover_interrupted(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let done = sqlx::query(
        "UPDATE eval_runs SET state = 'failed', failure_code = 'engine_interrupted', finished_at = now() WHERE state = 'running'",
    )
    .execute(pool)
    .await?;
    Ok(done.rows_affected())
}

/// `queued` の実行を 1 件だけ引き受ける。行ロックで同時に 2 件取らないようにする。
pub async fn claim_run(pool: &PgPool) -> Result<Option<ClaimedEvalRun>, sqlx::Error> {
    let row = sqlx::query(
        "UPDATE eval_runs SET state = 'running' WHERE id = (SELECT id FROM eval_runs WHERE state = 'queued' ORDER BY id LIMIT 1 FOR UPDATE SKIP LOCKED) RETURNING id, project_id, baseline_release_id, comparison_release_id, runtime_profile, source_mode,
         ARRAY(SELECT source_id FROM eval_run_sources pin WHERE pin.eval_run_id = eval_runs.id ORDER BY source_id) AS source_ids",
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| ClaimedEvalRun {
        source_mode: row.get("source_mode"),
        source_ids: row.get("source_ids"),
        id: row.get("id"),
        project_id: row.get("project_id"),
        baseline_release_id: row.get("baseline_release_id"),
        comparison_release_id: row.get("comparison_release_id"),
        runtime_profile: row.get("runtime_profile"),
    }))
}

pub async fn run_cases(pool: &PgPool, eval_run_id: i64) -> Result<Vec<EvalCaseWork>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT rc.case_version_id, rc.side, c.key, v.version_no, v.objective, v.expected_json FROM eval_run_cases rc JOIN eval_case_versions v ON v.id = rc.case_version_id JOIN eval_cases c ON c.id = v.case_id WHERE rc.eval_run_id = $1 ORDER BY rc.case_version_id, rc.side",
    )
    .bind(eval_run_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| EvalCaseWork {
            case_version_id: row.get("case_version_id"),
            side: row.get("side"),
            key: row.get("key"),
            version_no: row.get("version_no"),
            objective: row.get("objective"),
            expected: row.get("expected_json"),
        })
        .collect())
}

/// 実行に使う Engine 版。project 外の版は見つからない扱いにする。
pub async fn engine_spec(pool: &PgPool, project_id: &str, release_id: i64) -> Result<Option<EngineSpec>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT r.id, r.content_json, r.budget_json FROM engine_releases r JOIN engines e ON e.id = r.engine_id WHERE r.id = $1 AND e.project_id = $2",
    )
    .bind(release_id)
    .bind(project_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| EngineSpec {
        release_id: row.get("id"),
        content: row.get("content_json"),
        budget: row.get("budget_json"),
    }))
}

pub async fn insert_result(
    pool: &PgPool,
    eval_run_id: i64,
    case_version_id: i64,
    side: &str,
    status: &str,
    detail: &Value,
    runtime_fingerprint: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO eval_results (eval_run_id, case_version_id, side, status, detail_json, runtime_fingerprint) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (eval_run_id, case_version_id, side) DO NOTHING",
    )
    .bind(eval_run_id)
    .bind(case_version_id)
    .bind(side)
    .bind(status)
    .bind(detail)
    .bind(runtime_fingerprint)
    .execute(pool)
    .await?;
    Ok(())
}

/// 実行を終端させる。`state` は `succeeded` か `failed` のみ受け付ける。
pub async fn settle_run(
    pool: &PgPool,
    eval_run_id: i64,
    state: &str,
    failure_code: Option<&str>,
) -> Result<bool, sqlx::Error> {
    debug_assert!(matches!(state, "succeeded" | "failed"));
    let done = sqlx::query(
        "UPDATE eval_runs SET state = $2, failure_code = $3, finished_at = now() WHERE id = $1 AND state = 'running'",
    )
    .bind(eval_run_id)
    .bind(state)
    .bind(failure_code)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}

async fn case_record(
    connection: &mut PgConnection,
    project_id: &str,
    case_id: i64,
) -> Result<Option<CaseRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {CASE_COLUMNS} FROM eval_cases c WHERE c.id = $1 AND c.project_id = $2"
    ))
    .bind(case_id)
    .bind(project_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(case_from_row))
}

async fn version_record(
    connection: &mut PgConnection,
    project_id: &str,
    version_id: i64,
) -> Result<Option<CaseVersionRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {VERSION_COLUMNS} FROM eval_case_versions v JOIN eval_cases c ON c.id = v.case_id WHERE v.id = $1 AND c.project_id = $2"
    ))
    .bind(version_id)
    .bind(project_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(version_from_row))
}

pub(super) async fn run_record(
    connection: &mut PgConnection,
    project_id: &str,
    eval_run_id: i64,
) -> Result<Option<EvalRunRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {RUN_COLUMNS} FROM eval_runs r WHERE r.id = $1 AND r.project_id = $2"
    ))
    .bind(eval_run_id)
    .bind(project_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(run_from_row))
}

async fn journal_entry(
    transaction: &mut Transaction<'_, Postgres>,
    subject: &str,
    project_id: &str,
    operation: &str,
    request_id: &str,
) -> Result<Option<(String, Option<i64>)>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT request_hash, resource_id FROM request_journal WHERE subject_id = $1 AND project_id = $2 AND operation = $3 AND request_id = $4",
    )
    .bind(subject)
    .bind(project_id)
    .bind(operation)
    .bind(request_id)
    .fetch_optional(&mut **transaction)
    .await?;
    Ok(row.map(|row| {
        (
            row.get::<String, _>("request_hash"),
            row.get::<Option<i64>, _>("resource_id"),
        )
    }))
}

async fn record_request(
    transaction: &mut Transaction<'_, Postgres>,
    subject: &str,
    project_id: &str,
    operation: &str,
    request_id: &str,
    request_hash: &str,
    resource_id: Option<i64>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO request_journal (subject_id, project_id, operation, request_id, request_hash, resource_id) VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(subject)
    .bind(project_id)
    .bind(operation)
    .bind(request_id)
    .bind(request_hash)
    .bind(resource_id)
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

fn case_from_row(row: PgRow) -> CaseRecord {
    CaseRecord {
        id: row.get("id"),
        project_id: row.get("project_id"),
        key: row.get("key"),
        latest_version_id: row.try_get("latest_version_id").ok().flatten(),
        created_at: row.get("created_at"),
    }
}

fn version_from_row(row: PgRow) -> CaseVersionRecord {
    CaseVersionRecord {
        id: row.get("id"),
        case_id: row.get("case_id"),
        version_no: row.get("version_no"),
        objective: row.get("objective"),
        expected: row.get("expected_json"),
        content_hash: row.get("content_hash"),
        published_at: row.get("published_at"),
    }
}

fn run_from_row(row: PgRow) -> EvalRunRecord {
    EvalRunRecord {
        case_version_ids: row.get("case_version_ids"),
        source_mode: row.get("source_mode"),
        source_ids: row.get("source_ids"),
        id: row.get("id"),
        project_id: row.get("project_id"),
        baseline_release_id: row.get("baseline_release_id"),
        comparison_release_id: row.get("comparison_release_id"),
        runtime_profile: row.get("runtime_profile"),
        state: row.get("state"),
        failure_code: row.get("failure_code"),
        created_at: row.get("created_at"),
        finished_at: row.get("finished_at"),
    }
}

fn result_from_row(row: PgRow) -> ResultRecord {
    ResultRecord {
        id: row.get("id"),
        eval_run_id: row.get("eval_run_id"),
        case_version_id: row.get("case_version_id"),
        side: row.get("side"),
        status: row.get("status"),
        detail: row.get("detail_json"),
        created_at: row.get("created_at"),
    }
}
