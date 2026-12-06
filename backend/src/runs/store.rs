use std::{sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use sqlx::{
    PgPool, Postgres, Row, Transaction,
    postgres::{PgPoolOptions, PgRow},
};
use tokio::sync::Notify;

use super::sources;

#[derive(Clone)]
pub struct Store {
    pool: PgPool,
    notify: Arc<Notify>,
}

pub struct RunRecord {
    pub id: i64,
    pub project_id: String,
    pub title: String,
    pub objective: String,
    pub design_diff: Option<SourceRecord>,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone)]
pub struct EventSource {
    pub id: i64,
    pub name: String,
    pub line: i32,
}

pub struct EventRecord {
    pub sequence: i32,
    pub kind: String,
    pub text: Option<String>,
    pub occurred_at: DateTime<Utc>,
    pub source: Option<EventSource>,
    pub payload: Option<serde_json::Value>,
}

pub struct SourceRecord {
    pub id: i64,
    pub name: String,
    pub imported_at: DateTime<Utc>,
}

pub struct SearchHit {
    pub source_id: i64,
    pub name: String,
    pub line: i64,
    pub text: String,
}

pub enum WriteOutcome<T> {
    Created(T),
    Existing(T),
    Conflict,
    Missing,
    Rejected,
}

const RUN_COLUMNS: &str = "r.id, r.project_id, r.title, r.objective, r.created_at,
    d.id AS design_diff_id, d.name AS design_diff_name, d.imported_at AS design_diff_imported_at";
const RUN_FROM: &str = "FROM runs r LEFT JOIN local_sources d
    ON d.project_id = r.project_id AND d.id = r.design_diff_source_id";

pub(super) const EVENT_COLUMNS: &str =
    "e.sequence, e.kind, e.text, e.occurred_at, e.source_id, e.source_line, e.payload_json, s.name AS source_name";
pub(super) const EVENT_FROM: &str = "FROM run_events e LEFT JOIN local_sources s ON s.id = e.source_id";

impl Store {
    pub async fn connect(url: &str) -> Result<Self, sqlx::Error> {
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .acquire_timeout(Duration::from_secs(3))
            .after_connect(|connection, _metadata| {
                Box::pin(async move {
                    sqlx::query("SET lock_timeout = '3s'").execute(connection).await?;
                    Ok(())
                })
            })
            .connect(url)
            .await?;
        Ok(Self {
            pool,
            notify: Arc::new(Notify::new()),
        })
    }

    pub async fn initialize(&self) -> Result<(), sqlx::migrate::MigrateError> {
        sqlx::migrate!("./migrations").run(&self.pool).await
    }

    pub fn subscribe(&self) -> Arc<Notify> {
        Arc::clone(&self.notify)
    }

    pub(crate) fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub(crate) fn signal(&self) {
        self.notify.notify_waiters();
    }

    pub async fn list_runs(&self, project_id: &str) -> Result<Vec<RunRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {RUN_COLUMNS} {RUN_FROM} WHERE r.project_id = $1 ORDER BY r.id DESC"
        ))
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(run_from_row).collect())
    }

    pub async fn get_run(&self, project_id: &str, run_id: i64) -> Result<Option<RunRecord>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {RUN_COLUMNS} {RUN_FROM} WHERE r.id = $1 AND r.project_id = $2"
        ))
        .bind(run_id)
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(run_from_row))
    }

    /// Storage tests explicitly register their synthetic projects; no production write creates a project.
    #[cfg(test)]
    pub(crate) async fn seed_project_for_tests(&self, project_id: &str) -> Result<(), sqlx::Error> {
        sqlx::query("INSERT INTO projects (id, display_name) VALUES ($1, $1) ON CONFLICT (id) DO NOTHING")
            .bind(project_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    #[cfg(test)]
    pub async fn create_run(
        &self,
        project_id: &str,
        request_id: &str,
        title: &str,
        objective: &str,
    ) -> Result<WriteOutcome<RunRecord>, sqlx::Error> {
        self.create_run_with_diff(project_id, request_id, title, objective, None).await
    }

    pub async fn create_run_with_diff(
        &self,
        project_id: &str,
        request_id: &str,
        title: &str,
        objective: &str,
        diff: Option<(&str, &str)>,
    ) -> Result<WriteOutcome<RunRecord>, sqlx::Error> {
        let mut transaction = self.pool.begin().await?;
        let outcome = Self::create_run_with_diff_in(&mut transaction, project_id, request_id, title, objective, diff).await?;
        if matches!(outcome, WriteOutcome::Created(_)) {
            transaction.commit().await?;
            self.signal();
        } else {
            transaction.rollback().await?;
        }
        Ok(outcome)
    }

    pub(crate) async fn create_run_in(
        transaction: &mut Transaction<'_, Postgres>,
        project_id: &str,
        request_id: &str,
        title: &str,
        objective: &str,
    ) -> Result<WriteOutcome<RunRecord>, sqlx::Error> {
        Self::create_run_with_diff_in(transaction, project_id, request_id, title, objective, None).await
    }

    async fn create_run_with_diff_in(
        transaction: &mut Transaction<'_, Postgres>,
        project_id: &str,
        request_id: &str,
        title: &str,
        objective: &str,
        diff: Option<(&str, &str)>,
    ) -> Result<WriteOutcome<RunRecord>, sqlx::Error> {
        let row = sqlx::query(
            "INSERT INTO runs (project_id, request_id, title, objective) VALUES ($1, $2, $3, $4)
             ON CONFLICT (project_id, request_id) DO NOTHING
             RETURNING id, project_id, title, objective, created_at",
        )
        .bind(project_id)
        .bind(request_id)
        .bind(title)
        .bind(objective)
        .fetch_optional(&mut **transaction)
        .await?;
        if let Some(row) = row {
            let id: i64 = row.get("id");
            let design_diff = if let Some((name, text)) = diff {
                let Some(first_line) = sources::line_text(text, 1) else { return Ok(WriteOutcome::Rejected) };
                let (source, _) = Self::import_source_in(transaction, project_id, name, text).await?;
                sqlx::query("UPDATE runs SET design_diff_source_id = $2 WHERE id = $1")
                    .bind(id).bind(source.id).execute(&mut **transaction).await?;
                Some((source, first_line))
            } else {
                None
            };
            append_event(transaction, id, "run.created", None, Some(request_id), None, None).await?;
            if let Some((source, first_line)) = design_diff.as_ref() {
                append_event(transaction, id, "run.evidence_added", Some(first_line), None,
                    Some((source.id, 1, source.name.clone())), None).await?;
            }
            let run = RunRecord {
                id, project_id: row.get("project_id"), title: row.get("title"), objective: row.get("objective"),
                created_at: row.get("created_at"), design_diff: design_diff.map(|(source, _)| source),
            };
            let context = sqlx::query(
                "INSERT INTO run_contexts (run_id, project_id, engine_release_id, profile_version_id, knowledge_connection_id)
                 SELECT $1, project_id, engine_release_id, profile_version_id, knowledge_connection_id
                 FROM project_settings WHERE project_id = $2
                 AND (engine_release_id IS NOT NULL OR profile_version_id IS NOT NULL OR knowledge_connection_id IS NOT NULL)
                 RETURNING engine_release_id, profile_version_id, knowledge_connection_id",
            )
            .bind(run.id)
            .bind(project_id)
            .fetch_optional(&mut **transaction)
            .await?;
            if let Some(context) = context {
                append_event(transaction, run.id, "run.context_registered", None, None, None, Some(&serde_json::json!({
                    "runId": run.id,
                    "engineReleaseId": context.get::<Option<i64>, _>("engine_release_id"),
                    "profileVersionId": context.get::<Option<i64>, _>("profile_version_id"),
                    "knowledgeConnectionId": context.get::<Option<i64>, _>("knowledge_connection_id"),
                }))).await?;
            }
            return Ok(WriteOutcome::Created(run));
        }
        let row = sqlx::query(&format!(
            "SELECT {RUN_COLUMNS}, d.content AS design_diff_content {RUN_FROM} WHERE r.project_id = $1 AND r.request_id = $2"
        ))
        .bind(project_id)
        .bind(request_id)
        .fetch_one(&mut **transaction)
        .await?;
        let diff_content: Option<String> = row.get("design_diff_content");
        let run = run_from_row(row);
        let same_diff = match (run.design_diff.as_ref(), diff) {
            (None, None) => true,
            (Some(source), Some((name, text))) => source.name == name && diff_content.as_deref() == Some(text),
            _ => false,
        };
        Ok(if run.title == title && run.objective == objective && same_diff {
            WriteOutcome::Existing(run)
        } else {
            WriteOutcome::Conflict
        })
    }

    pub async fn add_note(
        &self,
        project_id: &str,
        run_id: i64,
        request_id: &str,
        text: &str,
    ) -> Result<WriteOutcome<EventRecord>, sqlx::Error> {
        let mut transaction = self.pool.begin().await?;
        let locked = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2 FOR UPDATE")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(&mut *transaction)
            .await?;
        if locked.is_none() {
            transaction.rollback().await?;
            return Ok(WriteOutcome::Missing);
        }
        let existing = sqlx::query(&format!(
            "SELECT {EVENT_COLUMNS} {EVENT_FROM} WHERE e.run_id = $1 AND e.request_id = $2"
        ))
        .bind(run_id)
        .bind(request_id)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some(row) = existing {
            let event = event_from_row(row);
            transaction.rollback().await?;
            return Ok(if event.text.as_deref() == Some(text) {
                WriteOutcome::Existing(event)
            } else {
                WriteOutcome::Conflict
            });
        }
        let event = append_event(&mut transaction, run_id, "run.note_added", Some(text), Some(request_id), None, None).await?;
        transaction.commit().await?;
        self.signal();
        Ok(WriteOutcome::Created(event))
    }

    pub async fn add_evidence(
        &self,
        project_id: &str,
        run_id: i64,
        source_id: i64,
        line: i64,
    ) -> Result<WriteOutcome<EventRecord>, sqlx::Error> {
        let mut transaction = self.pool.begin().await?;
        let locked = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2 FOR UPDATE")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(&mut *transaction)
            .await?;
        if locked.is_none() {
            transaction.rollback().await?;
            return Ok(WriteOutcome::Missing);
        }
        let source = sqlx::query("SELECT name, content FROM local_sources WHERE id = $1 AND project_id = $2")
            .bind(source_id)
            .bind(project_id)
            .fetch_optional(&mut *transaction)
            .await?;
        let Some(source) = source else {
            transaction.rollback().await?;
            return Ok(WriteOutcome::Missing);
        };
        let name: String = source.get("name");
        let content: String = source.get("content");
        let Some(text) = sources::line_text(&content, line) else {
            transaction.rollback().await?;
            return Ok(WriteOutcome::Rejected);
        };
        let existing = sqlx::query(&format!(
            "SELECT {EVENT_COLUMNS} {EVENT_FROM} WHERE e.run_id = $1 AND e.source_id = $2 AND e.source_line = $3"
        ))
        .bind(run_id)
        .bind(source_id)
        .bind(line as i32)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some(row) = existing {
            let event = event_from_row(row);
            transaction.rollback().await?;
            return Ok(WriteOutcome::Existing(event));
        }
        let event = append_event(
            &mut transaction,
            run_id,
            "run.evidence_added",
            Some(&text),
            None,
            Some((source_id, line as i32, name)),
            None,
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(WriteOutcome::Created(event))
    }

    pub async fn list_sources(&self, project_id: &str) -> Result<Vec<SourceRecord>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, name, imported_at FROM (SELECT DISTINCT ON (name) id, name, imported_at FROM local_sources WHERE project_id = $1 ORDER BY name, id DESC) latest ORDER BY id DESC",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(source_from_row).collect())
    }

    pub async fn import_source(
        &self,
        project_id: &str,
        name: &str,
        content: &str,
    ) -> Result<WriteOutcome<SourceRecord>, sqlx::Error> {
        let mut transaction = self.pool.begin().await?;
        let (source, created) = Self::import_source_in(&mut transaction, project_id, name, content).await?;
        transaction.commit().await?;
        Ok(if created { WriteOutcome::Created(source) } else { WriteOutcome::Existing(source) })
    }

    async fn import_source_in(
        transaction: &mut Transaction<'_, Postgres>,
        project_id: &str,
        name: &str,
        content: &str,
    ) -> Result<(SourceRecord, bool), sqlx::Error> {
        let latest = sqlx::query(
            "SELECT id, name, content, imported_at FROM local_sources WHERE project_id = $1 AND name = $2 ORDER BY id DESC LIMIT 1",
        )
        .bind(project_id)
        .bind(name)
        .fetch_optional(&mut **transaction)
        .await?;
        if let Some(row) = latest {
            let existing_content: String = row.get("content");
            if existing_content == content {
                let record = SourceRecord {
                    id: row.get("id"),
                    name: row.get("name"),
                    imported_at: row.get("imported_at"),
                };
                return Ok((record, false));
            }
        }
        let row = sqlx::query(
            "INSERT INTO local_sources (project_id, name, content) VALUES ($1, $2, $3) RETURNING id, name, imported_at",
        )
        .bind(project_id)
        .bind(name)
        .bind(content)
        .fetch_one(&mut **transaction)
        .await?;
        Ok((source_from_row(row), true))
    }

    pub async fn search_sources(&self, project_id: &str, query: &str) -> Result<(Vec<SearchHit>, bool), sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, name, content FROM (SELECT DISTINCT ON (name) id, name, content FROM local_sources WHERE project_id = $1 ORDER BY name, id DESC) latest ORDER BY id",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;
        let mut hits = Vec::new();
        let mut truncated = false;
        for row in rows {
            let source_id: i64 = row.get("id");
            let name: String = row.get("name");
            let content: String = row.get("content");
            let (found, source_truncated) = sources::search(&content, query);
            for (line, text) in found {
                if hits.len() == sources::MAX_SEARCH_HITS {
                    truncated = true;
                    break;
                }
                hits.push(SearchHit {
                    source_id,
                    name: name.clone(),
                    line,
                    text,
                });
            }
            if truncated {
                break;
            }
            if source_truncated {
                truncated = true;
                break;
            }
        }
        Ok((hits, truncated))
    }

    pub async fn events_after(
        &self,
        project_id: &str,
        run_id: i64,
        after: i32,
        limit: i64,
    ) -> Result<Option<Vec<EventRecord>>, sqlx::Error> {
        let exists = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(&self.pool)
            .await?;
        if exists.is_none() {
            return Ok(None);
        }
        let rows = sqlx::query(&format!(
            "SELECT {EVENT_COLUMNS} {EVENT_FROM} WHERE e.run_id = $1 AND e.sequence > $2 ORDER BY e.sequence LIMIT $3"
        ))
        .bind(run_id)
        .bind(after)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(Some(rows.into_iter().map(event_from_row).collect()))
    }
}

pub(super) async fn append_event(
    transaction: &mut Transaction<'_, Postgres>,
    run_id: i64,
    kind: &str,
    text: Option<&str>,
    request_id: Option<&str>,
    source: Option<(i64, i32, String)>,
    payload: Option<&serde_json::Value>,
) -> Result<EventRecord, sqlx::Error> {
    sqlx::query("SELECT id FROM runs WHERE id = $1 FOR UPDATE")
        .bind(run_id)
        .fetch_one(&mut **transaction)
        .await?;
    let sequence: i32 = sqlx::query_scalar("SELECT COALESCE(MAX(sequence), 0) + 1 FROM run_events WHERE run_id = $1")
        .bind(run_id)
        .fetch_one(&mut **transaction)
        .await?;
    let (source_id, source_line) = match &source {
        Some((id, line, _)) => (Some(*id), Some(*line)),
        None => (None, None),
    };
    let occurred_at: DateTime<Utc> = sqlx::query_scalar(
        "INSERT INTO run_events (run_id, sequence, kind, text, request_id, source_id, source_line, payload_json) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING occurred_at",
    )
    .bind(run_id)
    .bind(sequence)
    .bind(kind)
    .bind(text)
    .bind(request_id)
    .bind(source_id)
    .bind(source_line)
    .bind(payload)
    .fetch_one(&mut **transaction)
    .await?;
    Ok(EventRecord {
        sequence,
        kind: kind.to_owned(),
        text: text.map(str::to_owned),
        occurred_at,
        source: source.map(|(id, line, name)| EventSource { id, name, line }),
        payload: payload.cloned(),
    })
}

fn run_from_row(row: PgRow) -> RunRecord {
    RunRecord {
        id: row.get("id"),
        project_id: row.get("project_id"),
        title: row.get("title"),
        objective: row.get("objective"),
        design_diff: row.get::<Option<i64>, _>("design_diff_id").map(|id| SourceRecord {
            id,
            name: row.get("design_diff_name"),
            imported_at: row.get("design_diff_imported_at"),
        }),
        created_at: row.get("created_at"),
    }
}

pub(super) fn event_from_row(row: PgRow) -> EventRecord {
    let source_id: Option<i64> = row.get("source_id");
    let source_line: Option<i32> = row.get("source_line");
    let source_name: Option<String> = row.get("source_name");
    EventRecord {
        sequence: row.get("sequence"),
        kind: row.get("kind"),
        text: row.get("text"),
        occurred_at: row.get("occurred_at"),
        source: match (source_id, source_line, source_name) {
            (Some(id), Some(line), Some(name)) => Some(EventSource { id, name, line }),
            _ => None,
        },
        payload: row.get("payload_json"),
    }
}

fn source_from_row(row: PgRow) -> SourceRecord {
    SourceRecord {
        id: row.get("id"),
        name: row.get("name"),
        imported_at: row.get("imported_at"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runs::TEST_LOCK;

    async fn store() -> (Store, tokio::sync::MutexGuard<'static, ()>) {
        let guard = TEST_LOCK.lock().await;
        let url = std::env::var("MIWATASHI_TEST_DATABASE_URL").expect("MIWATASHI_TEST_DATABASE_URL を設定してください。");
        let store = Store::connect(&url).await.expect("connect");
        store.initialize().await.expect("migrate");
        store.seed_project_for_tests("cis").await.expect("project");
        sqlx::query("TRUNCATE run_events, runs, local_sources RESTART IDENTITY CASCADE")
            .execute(&store.pool)
            .await
            .expect("truncate");
        (store, guard)
    }

    #[tokio::test]
    async fn create_run_is_idempotent_and_rejects_changed_payload() {
        let (store, _guard) = store().await;
        let WriteOutcome::Created(run) = store
            .create_run("cis", "req-1", "受付入力の確認", "目的")
            .await
            .expect("create")
        else {
            panic!("expected created");
        };
        let resend = store
            .create_run("cis", "req-1", "受付入力の確認", "目的")
            .await
            .expect("resend");
        match resend {
            WriteOutcome::Existing(existing) => assert_eq!(existing.id, run.id),
            _ => panic!("expected existing"),
        }
        let changed = store
            .create_run("cis", "req-1", "別件名", "目的")
            .await
            .expect("conflict");
        assert!(matches!(changed, WriteOutcome::Conflict));
        assert_eq!(store.list_runs("cis").await.expect("list").len(), 1);
    }

    #[tokio::test]
    async fn uploaded_design_diff_is_atomic_and_replays_the_original_version() {
        let (store, _guard) = store().await;
        let name = "screen.diff";
        let first = "元の差分\n変更内容\n";
        let other = "次の差分\n";
        let rejected = store.create_run_with_diff("cis", "empty", "件名", "目的", Some((name, "")))
            .await.expect("reject empty");
        assert!(matches!(rejected, WriteOutcome::Rejected));
        assert!(store.list_runs("cis").await.expect("list").is_empty());
        assert!(store.list_sources("cis").await.expect("list").is_empty());

        let WriteOutcome::Created(run) =
            store.create_run_with_diff("cis", "fixed", "件名", "目的", Some((name, first))).await.expect("create")
        else { panic!("expected created") };
        let pinned = run.design_diff.expect("pinned").id;
        let WriteOutcome::Created(next) = store.import_source("cis", name, other).await.expect("import")
        else { panic!("expected new version") };
        assert_ne!(pinned, next.id);
        let WriteOutcome::Existing(replay) =
            store.create_run_with_diff("cis", "fixed", "件名", "目的", Some((name, first))).await.expect("replay")
        else { panic!("expected exact retry") };
        assert_eq!(replay.id, run.id);
        assert_eq!(replay.design_diff.expect("pinned").id, pinned);
        let changed = store.create_run_with_diff("cis", "fixed", "件名", "目的", Some(("should-not-exist.diff", other)))
            .await.expect("conflict");
        assert!(matches!(changed, WriteOutcome::Conflict));
        assert_eq!(store.list_sources("cis").await.expect("list").len(), 1);
        let history = store.events_after("cis", run.id, 0, 128).await.expect("events").expect("run");
        let evidence: Vec<_> = history.iter().filter(|entry| entry.kind == "run.evidence_added").collect();
        assert_eq!(evidence.len(), 1);
        assert_eq!(evidence[0].text.as_deref(), Some("元の差分"));
        assert_eq!(evidence[0].source.as_ref().expect("source").id, pinned);
    }

    #[tokio::test]
    async fn events_use_per_run_sequence() {
        let (store, _guard) = store().await;
        let WriteOutcome::Created(run) = store.create_run("cis", "req-1", "件名", "目的").await.expect("create") else {
            panic!("expected created");
        };
        let WriteOutcome::Created(note) = store
            .add_note("cis", run.id, "note-1", "メモ")
            .await
            .expect("note")
        else {
            panic!("expected created");
        };
        assert_eq!(note.sequence, 2);
        let events = store.events_after("cis", run.id, 0, 128).await.expect("events").expect("run");
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].kind, "run.created");
        assert_eq!(events[0].text, None);
        assert_eq!(events[1].sequence, 2);
        let tail = store.events_after("cis", run.id, 1, 128).await.expect("events").expect("run");
        assert_eq!(tail.len(), 1);
        let resend = store.add_note("cis", run.id, "note-1", "メモ").await.expect("resend");
        assert!(matches!(resend, WriteOutcome::Existing(_)));
        let changed = store.add_note("cis", run.id, "note-1", "別のメモ").await.expect("conflict");
        assert!(matches!(changed, WriteOutcome::Conflict));
    }

    #[tokio::test]
    async fn evidence_quotes_server_text_and_deduplicates() {
        let (store, _guard) = store().await;
        let WriteOutcome::Created(source) = store
            .import_source("cis", "受付ルール.md", "# 受付\n受付番号は必須。\n")
            .await
            .expect("import")
        else {
            panic!("expected created");
        };
        let WriteOutcome::Created(run) = store.create_run("cis", "req-1", "件名", "目的").await.expect("create") else {
            panic!("expected created");
        };
        let WriteOutcome::Created(event) = store
            .add_evidence("cis", run.id, source.id, 2)
            .await
            .expect("evidence")
        else {
            panic!("expected created");
        };
        assert_eq!(event.text.as_deref(), Some("受付番号は必須。"));
        let body = event.source.clone().expect("source");
        assert_eq!(body.name, "受付ルール.md");
        assert_eq!(body.line, 2);
        let resend = store.add_evidence("cis", run.id, source.id, 2).await.expect("resend");
        match resend {
            WriteOutcome::Existing(existing) => assert_eq!(existing.sequence, event.sequence),
            _ => panic!("expected existing"),
        }
        let out_of_range = store.add_evidence("cis", run.id, source.id, 99).await.expect("range");
        assert!(matches!(out_of_range, WriteOutcome::Rejected));
        let events = store.events_after("cis", run.id, 0, 128).await.expect("events").expect("run");
        assert_eq!(events.len(), 2);
    }

    #[tokio::test]
    async fn other_project_is_not_visible() {
        let (store, _guard) = store().await;
        let WriteOutcome::Created(run) = store.create_run("cis", "req-1", "件名", "目的").await.expect("create") else {
            panic!("expected created");
        };
        let WriteOutcome::Created(source) = store
            .import_source("cis", "受付ルール.md", "受付番号は必須。\n")
            .await
            .expect("import")
        else {
            panic!("expected created");
        };
        assert!(store.get_run("crm", run.id).await.expect("get").is_none());
        assert!(store.events_after("crm", run.id, 0, 128).await.expect("events").is_none());
        assert!(matches!(
            store.add_note("crm", run.id, "note-1", "メモ").await.expect("note"),
            WriteOutcome::Missing
        ));
        assert!(matches!(
            store.add_evidence("crm", run.id, source.id, 1).await.expect("evidence"),
            WriteOutcome::Missing
        ));
        assert!(store.list_sources("crm").await.expect("sources").is_empty());
    }

    #[tokio::test]
    async fn search_is_case_insensitive_and_caps_hits() {
        let (store, _guard) = store().await;
        let content = (1..=45)
            .map(|index| format!("Line {index} 受付番号"))
            .collect::<Vec<_>>()
            .join("\n");
        store.import_source("cis", "受付ルール.md", &content).await.expect("import");
        let (hits, truncated) = store.search_sources("cis", "受付番号").await.expect("search");
        assert_eq!(hits.len(), 40);
        assert!(truncated);
        let (single, single_truncated) = store.search_sources("cis", "line 1 受付").await.expect("search");
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].line, 1);
        assert!(!single_truncated);
    }

    #[tokio::test]
    async fn migrations_can_run_twice() {
        let (store, _guard) = store().await;
        store.initialize().await.expect("second migrate");
        let WriteOutcome::Created(run) = store.create_run("cis", "req-1", "件名", "目的").await.expect("create") else {
            panic!("expected created");
        };
        assert_eq!(run.id, 1);
        assert_eq!(store.list_runs("cis").await.expect("list").len(), 1);
    }

    #[tokio::test]
    async fn source_versions_keep_previous_ids() {
        let (store, _guard) = store().await;
        let WriteOutcome::Created(first) = store
            .import_source("cis", "受付ルール.md", "受付番号は必須。\n")
            .await
            .expect("import")
        else {
            panic!("expected created");
        };
        let resend = store
            .import_source("cis", "受付ルール.md", "受付番号は必須。\n")
            .await
            .expect("resend");
        assert!(matches!(resend, WriteOutcome::Existing(_)));
        let WriteOutcome::Created(second) = store
            .import_source("cis", "受付ルール.md", "受付番号は任意。\n")
            .await
            .expect("new version")
        else {
            panic!("expected created");
        };
        assert!(second.id > first.id);
        let listed = store.list_sources("cis").await.expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, second.id);
    }
}
