use chrono::{DateTime, Utc};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction, postgres::PgRow};

pub const OPERATION_CREATE_CONNECTION: &str = "knowledge.connections.create";
pub const OPERATION_CREATE_SNAPSHOT: &str = "knowledge.snapshots.create";
pub const OPERATION_CREATE_SUBMISSION: &str = "knowledge.submissions.create";
pub const OPERATION_DECIDE_SUBMISSION: &str = "knowledge.submissions.decide";

const CONNECTION_COLUMNS: &str =
    "c.id, c.project_id, c.kind, c.ref_key, c.display_name, c.state, c.created_at, c.updated_at";
const CONNECTION_RETURN: &str = "id, project_id, kind, ref_key, display_name, state, created_at, updated_at";
const SNAPSHOT_COLUMNS: &str = "s.id, s.connection_id, s.snapshot_key, s.captured_at";
const SNAPSHOT_RETURN: &str = "id, connection_id, snapshot_key, captured_at";
const EVIDENCE_COLUMNS: &str =
    "e.id, e.run_id, e.snapshot_id, e.locator, e.excerpt, e.verified_source_id, e.content_hash, e.created_at";
const EVIDENCE_RETURN: &str = "id, run_id, snapshot_id, locator, excerpt, verified_source_id, content_hash, created_at";
const SUBMISSION_COLUMNS: &str =
    "s.id, s.project_id, s.run_id, s.state, s.reason, s.decision_comment, s.created_at, s.decided_at";
const SUBMISSION_RETURN: &str = "id, project_id, run_id, state, reason, decision_comment, created_at, decided_at";
const CONNECTION_UNIQUE: &str = "knowledge_connections_project_id_ref_key_key";
const SNAPSHOT_UNIQUE: &str = "knowledge_snapshots_connection_id_snapshot_key_key";

pub struct ConnectionRecord {
    pub id: i64,
    pub project_id: String,
    pub kind: String,
    pub ref_key: String,
    pub display_name: String,
    pub state: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub struct SnapshotRecord {
    pub id: i64,
    pub connection_id: i64,
    pub snapshot_key: String,
    pub captured_at: DateTime<Utc>,
}

pub struct EvidenceRecord {
    pub id: i64,
    pub run_id: i64,
    pub snapshot_id: i64,
    pub locator: String,
    pub excerpt: String,
    pub verified_source_id: Option<String>,
    pub content_hash: String,
    pub created_at: DateTime<Utc>,
}

pub struct SubmissionRecord {
    pub id: i64,
    pub project_id: String,
    pub run_id: Option<i64>,
    pub state: String,
    pub reason: String,
    pub decision_comment: Option<String>,
    pub created_at: DateTime<Utc>,
    pub decided_at: Option<DateTime<Utc>>,
}

pub enum ConnectionOutcome {
    Created(ConnectionRecord),
    Existing(ConnectionRecord),
    Conflict,
    Missing,
}

pub enum SnapshotOutcome {
    Created(SnapshotRecord),
    Existing(SnapshotRecord),
    Conflict,
    Missing,
}

pub enum EvidenceOutcome {
    Created(EvidenceRecord),
    Existing(EvidenceRecord),
    Conflict,
    ScopeConflict,
    Missing,
}

pub enum SubmissionOutcome {
    Created(SubmissionRecord),
    Existing(SubmissionRecord),
    Conflict,
    Missing,
}

pub enum DecisionOutcome {
    Decided(SubmissionRecord),
    Existing(SubmissionRecord),
    Conflict,
    Missing,
    InvalidTransition,
}

pub async fn member_roles(pool: &PgPool, subject: &str, project_id: &str) -> Result<Option<Vec<String>>, sqlx::Error> {
    let roles: Vec<String> = sqlx::query_scalar(
        "SELECT m.role FROM project_members m JOIN projects p ON p.id = m.project_id WHERE m.project_id = $1 AND m.subject_id = $2 ORDER BY m.role",
    )
    .bind(project_id)
    .bind(subject)
    .fetch_all(pool)
    .await?;
    Ok(if roles.is_empty() { None } else { Some(roles) })
}

pub async fn list_connections(pool: &PgPool, project_id: &str) -> Result<Vec<ConnectionRecord>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "SELECT {CONNECTION_COLUMNS} FROM knowledge_connections c WHERE c.project_id = $1 ORDER BY c.id DESC"
    ))
    .bind(project_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(connection_from_row).collect())
}

pub async fn create_connection(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    request_id: &str,
    payload: &str,
    kind: &str,
    ref_key: &str,
    display_name: &str,
) -> Result<ConnectionOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((matches, resource_id)) = journal_entry(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_CONNECTION,
        request_id,
        payload,
    )
    .await?
    {
        transaction.rollback().await?;
        if !matches {
            return Ok(ConnectionOutcome::Conflict);
        }
        let Some(connection_id) = resource_id else {
            return Ok(ConnectionOutcome::Missing);
        };
        let mut connection = pool.acquire().await?;
        return Ok(match connection_record(&mut connection, project_id, connection_id).await? {
            Some(record) => ConnectionOutcome::Existing(record),
            None => ConnectionOutcome::Missing,
        });
    }
    let duplicate: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM knowledge_connections WHERE project_id = $1 AND ref_key = $2)",
    )
    .bind(project_id)
    .bind(ref_key)
    .fetch_one(&mut *transaction)
    .await?;
    if duplicate {
        transaction.rollback().await?;
        return Ok(ConnectionOutcome::Conflict);
    }
    let inserted = sqlx::query(&format!(
        "INSERT INTO knowledge_connections (project_id, kind, ref_key, display_name, state) VALUES ($1, $2, $3, $4, 'unverified') RETURNING {CONNECTION_RETURN}"
    ))
    .bind(project_id)
    .bind(kind)
    .bind(ref_key)
    .bind(display_name)
    .fetch_one(&mut *transaction)
    .await;
    let row = match inserted {
        Ok(row) => row,
        Err(sqlx::Error::Database(error)) if error.constraint() == Some(CONNECTION_UNIQUE) => {
            transaction.rollback().await?;
            return Ok(ConnectionOutcome::Conflict);
        }
        Err(error) => return Err(error),
    };
    let record = connection_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_CONNECTION,
        request_id,
        payload,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(ConnectionOutcome::Created(record))
}

pub async fn list_snapshots(
    pool: &PgPool,
    project_id: &str,
    connection_id: i64,
) -> Result<Option<Vec<SnapshotRecord>>, sqlx::Error> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM knowledge_connections WHERE id = $1 AND project_id = $2)")
        .bind(connection_id)
        .bind(project_id)
        .fetch_one(pool)
        .await?;
    if !exists {
        return Ok(None);
    }
    let rows = sqlx::query(&format!(
        "SELECT {SNAPSHOT_COLUMNS} FROM knowledge_snapshots s WHERE s.connection_id = $1 ORDER BY s.id DESC"
    ))
    .bind(connection_id)
    .fetch_all(pool)
    .await?;
    Ok(Some(rows.into_iter().map(snapshot_from_row).collect()))
}

pub async fn create_snapshot(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    connection_id: i64,
    request_id: &str,
    payload: &str,
    snapshot_key: &str,
) -> Result<SnapshotOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((matches, resource_id)) = journal_entry(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_SNAPSHOT,
        request_id,
        payload,
    )
    .await?
    {
        transaction.rollback().await?;
        if !matches {
            return Ok(SnapshotOutcome::Conflict);
        }
        let Some(snapshot_id) = resource_id else {
            return Ok(SnapshotOutcome::Missing);
        };
        let mut connection = pool.acquire().await?;
        return Ok(match snapshot_record(&mut connection, connection_id, snapshot_id).await? {
            Some(record) => SnapshotOutcome::Existing(record),
            None => SnapshotOutcome::Missing,
        });
    }
    let locked = sqlx::query("SELECT id FROM knowledge_connections WHERE id = $1 AND project_id = $2 FOR UPDATE")
        .bind(connection_id)
        .bind(project_id)
        .fetch_optional(&mut *transaction)
        .await?;
    if locked.is_none() {
        transaction.rollback().await?;
        return Ok(SnapshotOutcome::Missing);
    }
    let existing = snapshot_by_key(&mut transaction, connection_id, snapshot_key).await?;
    if let Some(record) = existing {
        record_request(
            &mut transaction,
            subject,
            project_id,
            OPERATION_CREATE_SNAPSHOT,
            request_id,
            payload,
            Some(record.id),
        )
        .await?;
        transaction.commit().await?;
        return Ok(SnapshotOutcome::Existing(record));
    }
    let inserted = sqlx::query(&format!(
        "INSERT INTO knowledge_snapshots (connection_id, snapshot_key) VALUES ($1, $2) RETURNING {SNAPSHOT_RETURN}"
    ))
    .bind(connection_id)
    .bind(snapshot_key)
    .fetch_one(&mut *transaction)
    .await;
    let row = match inserted {
        Ok(row) => row,
        Err(sqlx::Error::Database(error)) if error.constraint() == Some(SNAPSHOT_UNIQUE) => {
            transaction.rollback().await?;
            let mut connection = pool.acquire().await?;
            return Ok(match snapshot_by_key(&mut connection, connection_id, snapshot_key).await? {
                Some(record) => SnapshotOutcome::Existing(record),
                None => SnapshotOutcome::Missing,
            });
        }
        Err(error) => return Err(error),
    };
    let record = snapshot_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_SNAPSHOT,
        request_id,
        payload,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(SnapshotOutcome::Created(record))
}

pub async fn can_verify_evidence(
    pool: &PgPool, project_id: &str, run_id: i64, connection_id: i64, snapshot_id: i64,
) -> Result<bool, sqlx::Error> {
    let mut db = pool.acquire().await?;
    let bound: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM run_contexts WHERE run_id = $1 AND project_id = $2 AND knowledge_connection_id = $3)",
    ).bind(run_id).bind(project_id).bind(connection_id).fetch_one(&mut *db).await?;
    Ok(bound && !super::run_snapshot::conflicts(&mut db, run_id, snapshot_id).await?)
}

pub async fn add_external_evidence(
    pool: &PgPool,
    project_id: &str,
    run_id: i64,
    snapshot_id: i64,
    locator: &str,
    excerpt: &str,
    verified_source_id: Option<&str>,
) -> Result<EvidenceOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let run = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2 FOR UPDATE")
        .bind(run_id).bind(project_id).fetch_optional(&mut *transaction).await?;
    if run.is_none() {
        return Ok(EvidenceOutcome::Missing);
    }
    let scope: Option<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT s.connection_id, ctx.knowledge_connection_id FROM knowledge_snapshots s
         JOIN knowledge_connections c ON c.id = s.connection_id
         LEFT JOIN run_contexts ctx ON ctx.run_id = $3 AND ctx.project_id = c.project_id
         WHERE s.id = $1 AND c.project_id = $2",
    ).bind(snapshot_id).bind(project_id).bind(run_id).fetch_optional(&mut *transaction).await?;
    let Some((connection, pinned_connection)) = scope else {
        return Ok(EvidenceOutcome::Missing);
    };
    if (verified_source_id.is_some() || pinned_connection.is_some()) && Some(connection) != pinned_connection {
        return Ok(EvidenceOutcome::ScopeConflict);
    }
    // The first explicitly attached citation pins the snapshot for both legacy and verified writers.
    let mismatched = super::run_snapshot::conflicts(&mut transaction, run_id, snapshot_id).await?;
    if mismatched {
        return Ok(EvidenceOutcome::ScopeConflict);
    }
    if let Some(record) = evidence_by_locator(&mut transaction, run_id, snapshot_id, locator).await? {
        return Ok(if record.excerpt == excerpt && (verified_source_id.is_none()
            || record.verified_source_id.as_deref() == verified_source_id) {
            EvidenceOutcome::Existing(record)
        } else {
            EvidenceOutcome::Conflict
        });
    }
    let row = sqlx::query(&format!(
        "INSERT INTO run_external_evidence (run_id, snapshot_id, locator, excerpt, verified_source_id, content_hash)
         VALUES ($1, $2, $3, $4, $5, encode(sha256(convert_to($4, 'UTF8')), 'hex')) RETURNING {EVIDENCE_RETURN}"
    )).bind(run_id).bind(snapshot_id).bind(locator).bind(excerpt).bind(verified_source_id)
        .fetch_one(&mut *transaction).await?;
    let record = evidence_from_row(row);
    transaction.commit().await?;
    Ok(EvidenceOutcome::Created(record))
}

pub async fn list_submissions(
    pool: &PgPool,
    project_id: &str,
    state: Option<&str>,
) -> Result<Vec<SubmissionRecord>, sqlx::Error> {
    let rows = match state {
        Some(state) => {
            sqlx::query(&format!(
                "SELECT {SUBMISSION_COLUMNS} FROM knowledge_submissions s WHERE s.project_id = $1 AND s.state = $2 ORDER BY s.id DESC"
            ))
            .bind(project_id)
            .bind(state)
            .fetch_all(pool)
            .await?
        }
        None => {
            sqlx::query(&format!(
                "SELECT {SUBMISSION_COLUMNS} FROM knowledge_submissions s WHERE s.project_id = $1 ORDER BY s.id DESC"
            ))
            .bind(project_id)
            .fetch_all(pool)
            .await?
        }
    };
    Ok(rows.into_iter().map(submission_from_row).collect())
}

pub async fn create_submission(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    request_id: &str,
    payload: &str,
    run_id: Option<i64>,
    reason: &str,
) -> Result<SubmissionOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((matches, resource_id)) = journal_entry(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_SUBMISSION,
        request_id,
        payload,
    )
    .await?
    {
        transaction.rollback().await?;
        if !matches {
            return Ok(SubmissionOutcome::Conflict);
        }
        let Some(submission_id) = resource_id else {
            return Ok(SubmissionOutcome::Missing);
        };
        let mut connection = pool.acquire().await?;
        return Ok(match submission_record(&mut connection, project_id, submission_id).await? {
            Some(record) => SubmissionOutcome::Existing(record),
            None => SubmissionOutcome::Missing,
        });
    }
    if let Some(run_id) = run_id {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM runs WHERE id = $1 AND project_id = $2)")
            .bind(run_id)
            .bind(project_id)
            .fetch_one(&mut *transaction)
            .await?;
        if !exists {
            transaction.rollback().await?;
            return Ok(SubmissionOutcome::Missing);
        }
    }
    let row = sqlx::query(&format!(
        "INSERT INTO knowledge_submissions (project_id, run_id, state, reason) VALUES ($1, $2, 'submitted', $3) RETURNING {SUBMISSION_RETURN}"
    ))
    .bind(project_id)
    .bind(run_id)
    .bind(reason)
    .fetch_one(&mut *transaction)
    .await?;
    let record = submission_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_SUBMISSION,
        request_id,
        payload,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(SubmissionOutcome::Created(record))
}

pub async fn decide_submission(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    submission_id: i64,
    request_id: &str,
    payload: &str,
    decision: &str,
    comment: Option<&str>,
) -> Result<DecisionOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    if let Some((matches, resource_id)) = journal_entry(
        &mut transaction,
        subject,
        project_id,
        OPERATION_DECIDE_SUBMISSION,
        request_id,
        payload,
    )
    .await?
    {
        transaction.rollback().await?;
        if !matches {
            return Ok(DecisionOutcome::Conflict);
        }
        let Some(recorded_id) = resource_id else {
            return Ok(DecisionOutcome::Missing);
        };
        let mut connection = pool.acquire().await?;
        return Ok(match submission_record(&mut connection, project_id, recorded_id).await? {
            Some(record) => DecisionOutcome::Existing(record),
            None => DecisionOutcome::Missing,
        });
    }
    let locked = sqlx::query(&format!(
        "SELECT {SUBMISSION_COLUMNS} FROM knowledge_submissions s WHERE s.id = $1 AND s.project_id = $2 FOR UPDATE"
    ))
    .bind(submission_id)
    .bind(project_id)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(row) = locked else {
        transaction.rollback().await?;
        return Ok(DecisionOutcome::Missing);
    };
    let current = submission_from_row(row);
    if current.state != "submitted" {
        transaction.rollback().await?;
        return Ok(DecisionOutcome::InvalidTransition);
    }
    let updated = sqlx::query(&format!(
        "UPDATE knowledge_submissions SET state = $3, decision_comment = $4, decided_by = $5, decided_at = now() WHERE id = $1 AND project_id = $2 AND state = 'submitted' RETURNING {SUBMISSION_RETURN}"
    ))
    .bind(submission_id)
    .bind(project_id)
    .bind(decision)
    .bind(comment)
    .bind(subject)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(row) = updated else {
        transaction.rollback().await?;
        return Ok(DecisionOutcome::InvalidTransition);
    };
    let record = submission_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_DECIDE_SUBMISSION,
        request_id,
        payload,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(DecisionOutcome::Decided(record))
}

async fn connection_record(
    connection: &mut PgConnection,
    project_id: &str,
    connection_id: i64,
) -> Result<Option<ConnectionRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {CONNECTION_COLUMNS} FROM knowledge_connections c WHERE c.id = $1 AND c.project_id = $2"
    ))
    .bind(connection_id)
    .bind(project_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(connection_from_row))
}

async fn snapshot_record(
    connection: &mut PgConnection,
    connection_id: i64,
    snapshot_id: i64,
) -> Result<Option<SnapshotRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {SNAPSHOT_COLUMNS} FROM knowledge_snapshots s WHERE s.id = $1 AND s.connection_id = $2"
    ))
    .bind(snapshot_id)
    .bind(connection_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(snapshot_from_row))
}

async fn snapshot_by_key(
    connection: &mut PgConnection,
    connection_id: i64,
    snapshot_key: &str,
) -> Result<Option<SnapshotRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {SNAPSHOT_COLUMNS} FROM knowledge_snapshots s WHERE s.connection_id = $1 AND s.snapshot_key = $2"
    ))
    .bind(connection_id)
    .bind(snapshot_key)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(snapshot_from_row))
}

async fn evidence_by_locator(
    connection: &mut PgConnection,
    run_id: i64,
    snapshot_id: i64,
    locator: &str,
) -> Result<Option<EvidenceRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {EVIDENCE_COLUMNS} FROM run_external_evidence e WHERE e.run_id = $1 AND e.snapshot_id = $2 AND e.locator = $3"
    ))
    .bind(run_id)
    .bind(snapshot_id)
    .bind(locator)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(evidence_from_row))
}

async fn submission_record(
    connection: &mut PgConnection,
    project_id: &str,
    submission_id: i64,
) -> Result<Option<SubmissionRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {SUBMISSION_COLUMNS} FROM knowledge_submissions s WHERE s.id = $1 AND s.project_id = $2"
    ))
    .bind(submission_id)
    .bind(project_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(submission_from_row))
}

async fn journal_entry(
    transaction: &mut Transaction<'_, Postgres>,
    subject: &str,
    project_id: &str,
    operation: &str,
    request_id: &str,
    payload: &str,
) -> Result<Option<(bool, Option<i64>)>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT request_hash = encode(sha256(convert_to($5, 'UTF8')), 'hex') AS matches, resource_id FROM request_journal WHERE subject_id = $1 AND project_id = $2 AND operation = $3 AND request_id = $4",
    )
    .bind(subject)
    .bind(project_id)
    .bind(operation)
    .bind(request_id)
    .bind(payload)
    .fetch_optional(&mut **transaction)
    .await?;
    Ok(row.map(|row| {
        (
            row.get::<bool, _>("matches"),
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
    payload: &str,
    resource_id: Option<i64>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO request_journal (subject_id, project_id, operation, request_id, request_hash, resource_id) VALUES ($1, $2, $3, $4, encode(sha256(convert_to($5, 'UTF8')), 'hex'), $6)",
    )
    .bind(subject)
    .bind(project_id)
    .bind(operation)
    .bind(request_id)
    .bind(payload)
    .bind(resource_id)
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

fn connection_from_row(row: PgRow) -> ConnectionRecord {
    ConnectionRecord {
        id: row.get("id"),
        project_id: row.get("project_id"),
        kind: row.get("kind"),
        ref_key: row.get("ref_key"),
        display_name: row.get("display_name"),
        state: row.get("state"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

fn snapshot_from_row(row: PgRow) -> SnapshotRecord {
    SnapshotRecord {
        id: row.get("id"),
        connection_id: row.get("connection_id"),
        snapshot_key: row.get("snapshot_key"),
        captured_at: row.get("captured_at"),
    }
}

fn evidence_from_row(row: PgRow) -> EvidenceRecord {
    EvidenceRecord {
        id: row.get("id"),
        run_id: row.get("run_id"),
        snapshot_id: row.get("snapshot_id"),
        locator: row.get("locator"),
        excerpt: row.get("excerpt"),
        verified_source_id: row.get("verified_source_id"),
        content_hash: row.get("content_hash"),
        created_at: row.get("created_at"),
    }
}

fn submission_from_row(row: PgRow) -> SubmissionRecord {
    SubmissionRecord {
        id: row.get("id"),
        project_id: row.get("project_id"),
        run_id: row.get("run_id"),
        state: row.get("state"),
        reason: row.get("reason"),
        decision_comment: row.get("decision_comment"),
        created_at: row.get("created_at"),
        decided_at: row.get("decided_at"),
    }
}
