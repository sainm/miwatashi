use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sqlx::{PgPool, Postgres, Row, Transaction, postgres::PgRow};

use crate::runs::{Store, WriteOutcome};

pub const OPERATION_CREATE_THREAD: &str = "threads.create";

const THREAD_COLUMNS: &str = "t.id, t.project_id, t.title, t.created_at, t.updated_at";
const THREAD_RETURN: &str = "id, project_id, title, created_at, updated_at";
const MESSAGE_COLUMNS: &str = "m.id, m.thread_id, m.role, m.mode, m.text, m.status, m.created_at";
const MESSAGE_RETURN: &str = "id, thread_id, role, mode, text, status, created_at";
const PREFERENCES_COLUMNS: &str = "subject_id, density, language, display_name, revision, updated_at";

pub struct ThreadRecord {
    pub id: i64,
    pub project_id: String,
    pub title: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub struct MessageRecord {
    pub id: i64,
    pub thread_id: i64,
    pub role: String,
    pub mode: String,
    pub text: String,
    pub status: String,
    pub run_ids: Vec<i64>,
    pub created_at: DateTime<Utc>,
}

pub struct PreferencesRecord {
    pub subject_id: String,
    pub density: String,
    pub language: String,
    pub display_name: Option<String>,
    pub revision: i32,
    pub updated_at: DateTime<Utc>,
}

pub enum ThreadOutcome {
    Created(ThreadRecord),
    Existing(ThreadRecord),
    Conflict,
    Missing,
}

pub enum MessageOutcome {
    Created(MessageRecord),
    Existing(MessageRecord),
    Conflict,
    Missing,
}

pub enum PreferencesOutcome {
    Updated(PreferencesRecord),
    Conflict,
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

pub async fn list_threads(pool: &PgPool, project_id: &str) -> Result<Vec<ThreadRecord>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "SELECT {THREAD_COLUMNS} FROM threads t WHERE t.project_id = $1 ORDER BY t.updated_at DESC, t.id DESC"
    ))
    .bind(project_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(thread_from_row).collect())
}

pub async fn create_thread(
    pool: &PgPool,
    subject: &str,
    project_id: &str,
    request_id: &str,
    request_fingerprint: &str,
    title: &str,
) -> Result<ThreadOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let locked = sqlx::query("SELECT id FROM projects WHERE id = $1 FOR UPDATE")
        .bind(project_id)
        .fetch_optional(&mut *transaction)
        .await?;
    if locked.is_none() {
        transaction.rollback().await?;
        return Ok(ThreadOutcome::Missing);
    }
    if let Some((stored, resource_id)) =
        journal_entry(&mut transaction, subject, project_id, OPERATION_CREATE_THREAD, request_id).await?
    {
        transaction.rollback().await?;
        if stored != request_fingerprint {
            return Ok(ThreadOutcome::Conflict);
        }
        let Some(thread_id) = resource_id else {
            return Ok(ThreadOutcome::Conflict);
        };
        return Ok(match thread_record(pool, project_id, thread_id).await? {
            Some(record) => ThreadOutcome::Existing(record),
            None => ThreadOutcome::Conflict,
        });
    }
    let row = sqlx::query(&format!(
        "INSERT INTO threads (project_id, title) VALUES ($1, $2) RETURNING {THREAD_RETURN}"
    ))
    .bind(project_id)
    .bind(title)
    .fetch_one(&mut *transaction)
    .await?;
    let record = thread_from_row(row);
    record_request(
        &mut transaction,
        subject,
        project_id,
        OPERATION_CREATE_THREAD,
        request_id,
        request_fingerprint,
        Some(record.id),
    )
    .await?;
    transaction.commit().await?;
    Ok(ThreadOutcome::Created(record))
}

pub async fn thread_exists(pool: &PgPool, project_id: &str, thread_id: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM threads WHERE id = $1 AND project_id = $2)")
        .bind(thread_id)
        .bind(project_id)
        .fetch_one(pool)
        .await
}

pub async fn list_messages(
    pool: &PgPool,
    project_id: &str,
    thread_id: i64,
) -> Result<Option<Vec<MessageRecord>>, sqlx::Error> {
    if !thread_exists(pool, project_id, thread_id).await? {
        return Ok(None);
    }
    let rows = sqlx::query(&format!(
        "SELECT {MESSAGE_COLUMNS} FROM messages m WHERE m.thread_id = $1 ORDER BY m.id"
    ))
    .bind(thread_id)
    .fetch_all(pool)
    .await?;
    let ids: Vec<i64> = rows.iter().map(|row| row.get::<i64, _>("id")).collect();
    let links = message_run_ids(pool, &ids).await?;
    Ok(Some(
        rows.into_iter()
            .map(|row| {
                let mut record = message_from_row(row);
                record.run_ids = links.get(&record.id).cloned().unwrap_or_default();
                record
            })
            .collect(),
    ))
}

pub async fn create_message(
    pool: &PgPool,
    project_id: &str,
    thread_id: i64,
    request_id: &str,
    text: &str,
    mode: &str,
    model_ready: bool,
) -> Result<MessageOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let locked = sqlx::query("SELECT id FROM threads WHERE id = $1 AND project_id = $2 FOR UPDATE")
        .bind(thread_id)
        .bind(project_id)
        .fetch_optional(&mut *transaction)
        .await?;
    if locked.is_none() {
        transaction.rollback().await?;
        return Ok(MessageOutcome::Missing);
    }
    let existing = sqlx::query(&format!(
        "SELECT {MESSAGE_COLUMNS} FROM messages m WHERE m.thread_id = $1 AND m.request_id = $2"
    ))
    .bind(thread_id)
    .bind(request_id)
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some(row) = existing {
        let mut record = message_from_row(row);
        record.run_ids = sqlx::query_scalar("SELECT run_id FROM message_runs WHERE message_id = $1 ORDER BY run_id")
            .bind(record.id)
            .fetch_all(&mut *transaction)
            .await?;
        transaction.rollback().await?;
        return Ok(if record.text == text && record.mode == mode {
            MessageOutcome::Existing(record)
        } else {
            MessageOutcome::Conflict
        });
    }
    let row = sqlx::query(&format!(
        "INSERT INTO messages (thread_id, role, mode, text, status, request_id) VALUES ($1, 'user', $2, $3, 'completed', $4) RETURNING {MESSAGE_RETURN}"
    ))
    .bind(thread_id)
    .bind(mode)
    .bind(text)
    .bind(request_id)
    .fetch_one(&mut *transaction)
    .await?;
    let mut record = message_from_row(row);
    if mode == "investigation" {
        let key = format!("conversation-message-{}", record.id);
        let title: String = text.trim().chars().take(160).collect();
        let run = match Store::create_run_in(&mut transaction, project_id, &key, &title, text).await? {
            WriteOutcome::Created(run) | WriteOutcome::Existing(run) => run,
            _ => {
                transaction.rollback().await?;
                return Ok(MessageOutcome::Conflict);
            }
        };
        sqlx::query("INSERT INTO message_runs (message_id, run_id) VALUES ($1, $2)")
            .bind(record.id).bind(run.id).execute(&mut *transaction).await?;
        record.run_ids.push(run.id);
    } else {
        let (status, reply) = if model_ready {
            ("queued", "")
        } else {
            ("failed", "実行先が未接続です。")
        };
        sqlx::query("INSERT INTO messages (thread_id, role, mode, text, status) VALUES ($1, 'assistant', 'question', $2, $3)")
            .bind(thread_id).bind(reply).bind(status).execute(&mut *transaction).await?;
    }
    sqlx::query("UPDATE threads SET updated_at = now() WHERE id = $1 AND project_id = $2")
        .bind(thread_id)
        .bind(project_id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(MessageOutcome::Created(record))
}

pub async fn get_preferences(pool: &PgPool, subject: &str) -> Result<PreferencesRecord, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {PREFERENCES_COLUMNS} FROM user_preferences WHERE subject_id = $1"
    ))
    .bind(subject)
    .fetch_optional(pool)
    .await?;
    Ok(match row {
        Some(row) => preferences_from_row(row),
        None => PreferencesRecord {
            subject_id: subject.to_owned(),
            density: "comfortable".to_owned(),
            language: "ja".to_owned(),
            display_name: None,
            revision: 1,
            updated_at: Utc::now(),
        },
    })
}

pub async fn update_preferences(
    pool: &PgPool,
    subject: &str,
    revision: i32,
    density: &str,
    language: &str,
    display_name: Option<Option<String>>,
) -> Result<PreferencesOutcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let existing = sqlx::query(&format!(
        "SELECT {PREFERENCES_COLUMNS} FROM user_preferences WHERE subject_id = $1 FOR UPDATE"
    ))
    .bind(subject)
    .fetch_optional(&mut *transaction)
    .await?;
    let (current_revision, current_display_name) = match &existing {
        Some(row) => (
            row.get::<i32, _>("revision"),
            row.get::<Option<String>, _>("display_name"),
        ),
        None => (1, None),
    };
    if current_revision != revision {
        transaction.rollback().await?;
        return Ok(PreferencesOutcome::Conflict);
    }
    let display_name = display_name.unwrap_or(current_display_name);
    sqlx::query(
        "INSERT INTO user_preferences (subject_id, density, language, display_name, revision, updated_at) VALUES ($1, $2, $3, $4, $5, now()) ON CONFLICT (subject_id) DO UPDATE SET density = EXCLUDED.density, language = EXCLUDED.language, display_name = EXCLUDED.display_name, revision = EXCLUDED.revision, updated_at = now()",
    )
    .bind(subject)
    .bind(density)
    .bind(language)
    .bind(display_name)
    .bind(revision + 1)
    .execute(&mut *transaction)
    .await?;
    let row = sqlx::query(&format!(
        "SELECT {PREFERENCES_COLUMNS} FROM user_preferences WHERE subject_id = $1"
    ))
    .bind(subject)
    .fetch_one(&mut *transaction)
    .await?;
    let record = preferences_from_row(row);
    transaction.commit().await?;
    Ok(PreferencesOutcome::Updated(record))
}

async fn thread_record(
    pool: &PgPool,
    project_id: &str,
    thread_id: i64,
) -> Result<Option<ThreadRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {THREAD_COLUMNS} FROM threads t WHERE t.id = $1 AND t.project_id = $2"
    ))
    .bind(thread_id)
    .bind(project_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(thread_from_row))
}

async fn message_run_ids(pool: &PgPool, message_ids: &[i64]) -> Result<HashMap<i64, Vec<i64>>, sqlx::Error> {
    if message_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query(
        "SELECT message_id, run_id FROM message_runs WHERE message_id = ANY($1) ORDER BY message_id, run_id",
    )
    .bind(message_ids.to_vec())
    .fetch_all(pool)
    .await?;
    let mut links: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in rows {
        links
            .entry(row.get::<i64, _>("message_id"))
            .or_default()
            .push(row.get::<i64, _>("run_id"));
    }
    Ok(links)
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

fn thread_from_row(row: PgRow) -> ThreadRecord {
    ThreadRecord {
        id: row.get("id"),
        project_id: row.get("project_id"),
        title: row.get("title"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

fn message_from_row(row: PgRow) -> MessageRecord {
    MessageRecord {
        id: row.get("id"),
        thread_id: row.get("thread_id"),
        role: row.get("role"),
        mode: row.get("mode"),
        text: row.get("text"),
        status: row.get("status"),
        run_ids: Vec::new(),
        created_at: row.get("created_at"),
    }
}

fn preferences_from_row(row: PgRow) -> PreferencesRecord {
    PreferencesRecord {
        subject_id: row.get("subject_id"),
        density: row.get("density"),
        language: row.get("language"),
        display_name: row.get("display_name"),
        revision: row.get("revision"),
        updated_at: row.get("updated_at"),
    }
}
