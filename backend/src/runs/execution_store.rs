use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};

use super::store::append_event;
use crate::knowledge::{run_snapshot::{self, Snapshot}, search::{Hit, SourceGap, SourceResults}};
use super::{Store, sources};
use crate::runtime::{
    EngineSpec, ExaminedScope, PinnedExternalEvidence, MAX_EXTERNAL_EVIDENCE_PER_EXECUTION, ExecutionOutput, FindingDraft, EvidenceRef, Target, MAX_EVIDENCE_PER_FINDING,
    MAX_FINDINGS, MAX_OPEN_QUESTIONS, MAX_OPEN_QUESTION_CHARS, MAX_RATIONALE_CHARS, MAX_SOURCES_PER_EXECUTION,
    scope_covers, codex::{finding_permitted, result_is_consistent},
};

pub struct ExecutionRecord {
    pub id: i64,
    pub run_id: i64,
    pub status: String,
    pub mode: String,
    pub adapter: String,
    pub adapter_version: String,
    pub result_kind: Option<String>,
    pub failure_code: Option<String>,
    pub queued_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub source_ids: Vec<i64>,
    pub external_evidence_ids: Vec<i64>,
    pub external_snapshot_id: Option<i64>,
}

pub struct FindingRecord {
    pub id: i64,
    pub run_id: i64,
    pub execution_id: i64,
    pub target: Value,
    pub impact_state: String,
    pub rationale: String,
    pub open_questions: Vec<String>,
    pub evidence_sequences: Vec<i32>,
    pub review_state: String,
    pub revision: i32,
    pub confirmed_at: Option<DateTime<Utc>>,
}

pub struct SourceText {
    pub id: i64,
    pub name: String,
    pub content: String,
}

pub struct ClaimedExecution {
    pub external_snapshot_id: Option<i64>,
    pub include_read_only_mcp: bool,
    pub id: i64,
    pub run_id: i64,
    pub project_id: String,
    pub title: String,
    pub objective: String,
    pub source_ids: Vec<i64>,
    pub external_evidence: Vec<PinnedExternalEvidence>,
    pub engine: Option<EngineSpec>,
}

pub struct AdapterInfo {
    pub name: String,
    pub version: String,
    pub mode: String,
}

/// 既存の実行と、その実行が要求されたときの資料指定。
pub struct ExecutionRequest {
    pub include_read_only_mcp: bool,
    pub record: ExecutionRecord,
    pub include_verified_external_evidence: bool,
    pub source_ids: Option<Vec<i64>>,
}

pub struct FindingPatch {
    pub revision: i32,
    pub rationale: String,
    pub impact_state: String,
    pub target: Target,
    pub open_questions: Vec<String>,
    pub evidence_sequences: Vec<i32>,
}

pub enum EnqueueOutcome {
    Created(ExecutionRecord),
    Existing(ExecutionRecord),
    Conflict,
    Missing,
    Active,
    PluginUnauthorized,
    ExternalEvidenceUnavailable,
    ExternalSnapshotUnavailable,
}

pub enum CancelOutcome {
    Requested(ExecutionRecord),
    Cancelled(ExecutionRecord),
    Terminal,
    Missing,
}

pub enum FinalizeOutcome {
    Saved,
    Discarded,
    InvalidEvidence,
    InvalidFinding,
}

pub enum FindingOutcome {
    Updated(FindingRecord),
    Existing(FindingRecord),
    Missing,
    Conflict,
    Confirmed,
    Rejected,
}

const EXECUTION_COLUMNS: &str = "e.id, e.run_id, e.status, e.mode, e.adapter, e.adapter_version, e.result_kind, e.failure_code, e.queued_at, e.started_at, e.finished_at, (e.request_spec_json->>'externalSnapshotId')::bigint AS external_snapshot_id, COALESCE((SELECT array_agg(s.source_id ORDER BY s.source_id) FROM execution_sources s WHERE s.execution_id = e.id), ARRAY[]::bigint[]) AS source_ids, COALESCE((SELECT array_agg(x.evidence_id ORDER BY x.evidence_id) FROM execution_external_evidence x WHERE x.execution_id = e.id), ARRAY[]::bigint[]) AS external_evidence_ids";
const EXECUTION_FROM: &str = "FROM run_executions e";
const EXECUTION_RETURN: &str = "id, run_id, status, mode, adapter, adapter_version, result_kind, failure_code, queued_at, started_at, finished_at, (request_spec_json->>'externalSnapshotId')::bigint AS external_snapshot_id, COALESCE((SELECT array_agg(s.source_id ORDER BY s.source_id) FROM execution_sources s WHERE s.execution_id = run_executions.id), ARRAY[]::bigint[]) AS source_ids, ARRAY[]::bigint[] AS external_evidence_ids";
pub(crate) const FINDING_COLUMNS: &str = "f.id, f.run_id, f.execution_id, f.target_json, f.impact_state, f.rationale, f.open_questions_json, f.review_state, f.revision, f.confirmed_at, COALESCE((SELECT array_agg(fe.evidence_sequence ORDER BY fe.evidence_sequence) FROM finding_evidence fe WHERE fe.run_id = f.run_id AND fe.finding_id = f.id), ARRAY[]::integer[]) AS evidence_sequences";
pub(crate) const FINDING_FROM: &str = "FROM run_findings f";

fn execution_from_row(row: PgRow) -> ExecutionRecord {
    ExecutionRecord {
        id: row.get("id"),
        run_id: row.get("run_id"),
        status: row.get("status"),
        mode: row.get("mode"),
        adapter: row.get("adapter"),
        adapter_version: row.get("adapter_version"),
        result_kind: row.get("result_kind"),
        failure_code: row.get("failure_code"),
        queued_at: row.get("queued_at"),
        started_at: row.get("started_at"),
        finished_at: row.get("finished_at"),
        source_ids: row.get("source_ids"),
        external_evidence_ids: row.get("external_evidence_ids"),
        external_snapshot_id: row.get("external_snapshot_id"),
    }
}

pub(crate) fn finding_from_row(row: PgRow) -> FindingRecord {
    let questions: Value = row.get("open_questions_json");
    FindingRecord {
        id: row.get("id"),
        run_id: row.get("run_id"),
        execution_id: row.get("execution_id"),
        target: row.get("target_json"),
        impact_state: row.get("impact_state"),
        rationale: row.get("rationale"),
        open_questions: serde_json::from_value(questions).unwrap_or_default(),
        evidence_sequences: row.get("evidence_sequences"),
        review_state: row.get("review_state"),
        revision: row.get("revision"),
        confirmed_at: row.get("confirmed_at"),
    }
}

fn valid_target(target: &Target) -> bool {
    !target.kind.trim().is_empty()
        && !target.label.trim().is_empty()
        && !target.label.chars().any(char::is_control)
}

fn valid_impact(state: &str) -> bool {
    matches!(state, "impact" | "no_impact" | "unknown" | "not_examined")
}

fn valid_rationale(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= MAX_RATIONALE_CHARS
}

fn valid_questions(questions: &[String]) -> bool {
    questions.len() <= MAX_OPEN_QUESTIONS
        && questions
            .iter()
            .all(|question| !question.trim().is_empty() && question.chars().count() <= MAX_OPEN_QUESTION_CHARS)
}

fn valid_draft(draft: &FindingDraft) -> bool {
    valid_target(&draft.target)
        && valid_impact(&draft.impact_state)
        && valid_rationale(&draft.rationale)
        && valid_questions(&draft.open_questions)
        && draft.evidence_refs.len() <= MAX_EVIDENCE_PER_FINDING
}

impl Store {
    #[cfg(test)]
    pub async fn enqueue_execution(
        &self,
        project_id: &str,
        run_id: i64,
        request_id: &str,
        source_ids: Option<&[i64]>,
        adapter: &AdapterInfo,
    ) -> Result<EnqueueOutcome, sqlx::Error> {
        self.enqueue_with_engine(project_id, run_id, request_id, source_ids, adapter, None, false, false, None)
            .await
    }

    /// requestId から既存の実行を引く。Engine 設定を解決する前に呼び出す。
    pub async fn find_execution_request(
        &self,
        project_id: &str,
        run_id: i64,
        request_id: &str,
    ) -> Result<Option<ExecutionRequest>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {EXECUTION_COLUMNS}, e.request_spec_json {EXECUTION_FROM} JOIN runs r ON r.id = e.run_id WHERE e.run_id = $1 AND e.request_id = $2 AND r.project_id = $3"
        ))
        .bind(run_id)
        .bind(request_id)
        .bind(project_id)
        .fetch_optional(self.pool())
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let stored: Value = row.get("request_spec_json");
        let source_ids = match stored.get("sourceIds") {
            None | Some(Value::Null) => None,
            Some(value) => Some(serde_json::from_value::<Vec<i64>>(value.clone()).unwrap_or_default()),
        };
        Ok(Some(ExecutionRequest {
            record: execution_from_row(row),
            include_read_only_mcp: stored["includeReadOnlyMcp"].as_bool().unwrap_or(false),
            include_verified_external_evidence: stored["includeVerifiedExternalEvidence"].as_bool().unwrap_or(false),
            source_ids,
        }))
    }

    pub async fn enqueue_with_engine(
        &self,
        project_id: &str,
        run_id: i64,
        request_id: &str,
        source_ids: Option<&[i64]>,
        adapter: &AdapterInfo,
        engine_release_id: Option<i64>,
        include_verified_external_evidence: bool,
        include_read_only_mcp: bool,
        external_snapshot_id: Option<i64>,
    ) -> Result<EnqueueOutcome, sqlx::Error> {
        let spec = json!({
            "sourceIds": source_ids, "engineReleaseId": engine_release_id,
            "includeVerifiedExternalEvidence": include_verified_external_evidence, "includeReadOnlyMcp": include_read_only_mcp, "externalSnapshotId": external_snapshot_id,
        });
        let mut transaction = self.pool().begin().await?;
        let locked = sqlx::query("SELECT design_diff_source_id FROM runs WHERE id = $1 AND project_id = $2 FOR UPDATE")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(&mut *transaction)
            .await?;
        let Some(locked) = locked else {
            transaction.rollback().await?;
            return Ok(EnqueueOutcome::Missing);
        };
        let design_diff_source_id: Option<i64> = locked.get("design_diff_source_id");
        let existing = sqlx::query(&format!(
            "SELECT {EXECUTION_COLUMNS}, e.request_spec_json {EXECUTION_FROM} WHERE e.run_id = $1 AND e.request_id = $2"
        ))
        .bind(run_id)
        .bind(request_id)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some(row) = existing {
            let stored: Value = row.get("request_spec_json");
            let record = execution_from_row(row);
            transaction.rollback().await?;
            // 冪等判定は依頼内容（資料指定）だけで行う。Engine 版は実行時に解決する設定なので、
            // 公開版を切り替えたあとの再送を衝突扱いにしない。
            return Ok(if stored.get("sourceIds") == spec.get("sourceIds")
                && stored["includeVerifiedExternalEvidence"].as_bool().unwrap_or(false) == include_verified_external_evidence
                && stored["includeReadOnlyMcp"].as_bool().unwrap_or(false) == include_read_only_mcp
                && stored["externalSnapshotId"].as_i64() == external_snapshot_id
            {
                EnqueueOutcome::Existing(record)
            } else {
                EnqueueOutcome::Conflict
            });
        }
        if let Some(snapshot_id) = external_snapshot_id {
            if adapter.mode != "connected" || adapter.name != "codex-app-server"
                || include_verified_external_evidence || include_read_only_mcp
                || Snapshot::resolve(&mut transaction, project_id, run_id, snapshot_id).await?.is_none()
                || run_snapshot::conflicts(&mut transaction, run_id, snapshot_id).await?
            {
                return Ok(EnqueueOutcome::ExternalSnapshotUnavailable);
            }
        }
        let resolved: Vec<i64> = match source_ids {
            Some(ids) => {
                if ids.is_empty() {
                    Vec::new()
                } else {
                    let count: i64 = sqlx::query_scalar(
                        "SELECT COUNT(*) FROM local_sources WHERE project_id = $1 AND id = ANY($2)",
                    )
                    .bind(project_id)
                    .bind(ids.to_vec())
                    .fetch_one(&mut *transaction)
                    .await?;
                    if count as usize != ids.len() {
                        transaction.rollback().await?;
                        return Ok(EnqueueOutcome::Missing);
                    }
                    ids.to_vec()
                }
            }
            None if design_diff_source_id.is_some() => design_diff_source_id.into_iter().collect(),
            None => sqlx::query_scalar(
                "SELECT id FROM (SELECT DISTINCT ON (name) id FROM local_sources WHERE project_id = $1 ORDER BY name, id DESC) latest ORDER BY id LIMIT $2",
            )
            .bind(project_id)
            .bind(MAX_SOURCES_PER_EXECUTION as i64)
            .fetch_all(&mut *transaction)
            .await?,
        };
        if let Some(release_id) = engine_release_id {
            let owned: Option<i64> = sqlx::query_scalar(
                "SELECT r.id FROM engine_releases r JOIN engines e ON e.id = r.engine_id WHERE r.id = $1 AND e.project_id = $2 AND NOT r.stage_pending",
            )
            .bind(release_id)
            .bind(project_id)
            .fetch_optional(&mut *transaction)
            .await?;
            if owned.is_none() {
                transaction.rollback().await?;
                return Ok(EnqueueOutcome::Missing);
            }
            if !super::engine_assets::permits_market_assets(&mut transaction, project_id, release_id, true).await? {
                transaction.rollback().await?;
                return Ok(EnqueueOutcome::PluginUnauthorized);
            }
        }
        let inserted = sqlx::query(&format!(
            "INSERT INTO run_executions (run_id, request_id, request_spec_json, status, mode, adapter, adapter_version, engine_release_id, profile_version_id)
             VALUES ($1, $2, $3, 'queued', $4, $5, $6, $7, (SELECT profile_version_id FROM run_contexts WHERE run_id = $1)) RETURNING {EXECUTION_RETURN}"
        ))
        .bind(run_id)
        .bind(request_id)
        .bind(&spec)
        .bind(&adapter.mode)
        .bind(&adapter.name)
        .bind(&adapter.version)
        .bind(engine_release_id)
        .fetch_one(&mut *transaction)
        .await;
        let row = match inserted {
            Ok(row) => row,
            Err(sqlx::Error::Database(error)) if error.constraint() == Some("one_active_execution") => {
                transaction.rollback().await?;
                return Ok(EnqueueOutcome::Active);
            }
            Err(error) => return Err(error),
        };
        let mut record = execution_from_row(row);
        for source_id in &resolved {
            sqlx::query("INSERT INTO execution_sources (execution_id, source_id) VALUES ($1, $2)")
                .bind(record.id)
                .bind(source_id)
                .execute(&mut *transaction)
                .await?;
        }
        record.source_ids = resolved;
        if include_verified_external_evidence {
            if adapter.mode != "connected" || adapter.name != "codex-app-server" {
                return Ok(EnqueueOutcome::ExternalEvidenceUnavailable);
            }
            record.external_evidence_ids = sqlx::query_scalar(
                "INSERT INTO execution_external_evidence (run_id, execution_id, evidence_id)
                 SELECT q.run_id, $2, q.id FROM run_external_evidence q
                 JOIN knowledge_snapshots s ON s.id = q.snapshot_id
                 JOIN run_contexts c ON c.run_id = q.run_id AND c.knowledge_connection_id = s.connection_id
                 WHERE q.run_id = $1 AND q.verified_source_id IS NOT NULL
                   AND NOT EXISTS (SELECT 1 FROM run_external_evidence old WHERE old.run_id = q.run_id AND old.snapshot_id <> q.snapshot_id)
                 ORDER BY q.id LIMIT $3 RETURNING evidence_id",
            ).bind(run_id).bind(record.id).bind(MAX_EXTERNAL_EVIDENCE_PER_EXECUTION as i64)
                .fetch_all(&mut *transaction).await?;
            if record.external_evidence_ids.is_empty() {
                return Ok(EnqueueOutcome::ExternalEvidenceUnavailable);
            }
            record.external_evidence_ids.sort_unstable();
        }

        append_event(
            &mut transaction,
            run_id,
            "execution.queued",
            None,
            None,
            None,
            Some(&json!({ "executionId": record.id, "mode": adapter.mode })),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(EnqueueOutcome::Created(record))
    }

    pub async fn list_executions(
        &self,
        project_id: &str,
        run_id: i64,
    ) -> Result<Option<Vec<ExecutionRecord>>, sqlx::Error> {
        let exists = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(self.pool())
            .await?;
        if exists.is_none() {
            return Ok(None);
        }
        let rows = sqlx::query(&format!(
            "SELECT {EXECUTION_COLUMNS} {EXECUTION_FROM} WHERE e.run_id = $1 ORDER BY e.id DESC"
        ))
        .bind(run_id)
        .fetch_all(self.pool())
        .await?;
        Ok(Some(rows.into_iter().map(execution_from_row).collect()))
    }

    pub async fn get_execution(
        &self,
        project_id: &str,
        run_id: i64,
        execution_id: i64,
    ) -> Result<Option<(ExecutionRecord, Vec<FindingRecord>)>, sqlx::Error> {
        let row = sqlx::query(&format!(
            "SELECT {EXECUTION_COLUMNS} {EXECUTION_FROM} JOIN runs r ON r.id = e.run_id WHERE e.id = $1 AND e.run_id = $2 AND r.project_id = $3"
        ))
        .bind(execution_id)
        .bind(run_id)
        .bind(project_id)
        .fetch_optional(self.pool())
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let findings = self.list_findings(run_id, execution_id).await?;
        Ok(Some((execution_from_row(row), findings)))
    }

    pub async fn list_findings(
        &self,
        run_id: i64,
        execution_id: i64,
    ) -> Result<Vec<FindingRecord>, sqlx::Error> {
        let rows = sqlx::query(&format!(
            "SELECT {FINDING_COLUMNS} {FINDING_FROM} WHERE f.run_id = $1 AND f.execution_id = $2 ORDER BY f.id"
        ))
        .bind(run_id)
        .bind(execution_id)
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().map(finding_from_row).collect())
    }

    pub async fn request_cancel(
        &self,
        project_id: &str,
        run_id: i64,
        execution_id: i64,
    ) -> Result<CancelOutcome, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let exists = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(&mut *transaction)
            .await?;
        if exists.is_none() {
            transaction.rollback().await?;
            return Ok(CancelOutcome::Missing);
        }
        let locked = sqlx::query("SELECT status FROM run_executions WHERE id = $1 AND run_id = $2 FOR UPDATE")
            .bind(execution_id)
            .bind(run_id)
            .fetch_optional(&mut *transaction)
            .await?;
        let Some(locked) = locked else {
            transaction.rollback().await?;
            return Ok(CancelOutcome::Missing);
        };
        let status: String = locked.get("status");
        match status.as_str() {
            "queued" => {
                sqlx::query("UPDATE run_executions SET status = 'cancelled', finished_at = now() WHERE id = $1")
                    .bind(execution_id)
                    .execute(&mut *transaction)
                    .await?;
                append_event(
                    &mut transaction,
                    run_id,
                    "execution.finished",
                    None,
                    None,
                    None,
                    Some(&json!({ "executionId": execution_id, "status": "cancelled" })),
                )
                .await?;
            }
            "running" => {
                sqlx::query(
                    "UPDATE run_executions SET status = 'cancel_requested', cancel_requested_at = now() WHERE id = $1",
                )
                .bind(execution_id)
                .execute(&mut *transaction)
                .await?;
                append_event(
                    &mut transaction,
                    run_id,
                    "execution.cancel_requested",
                    None,
                    None,
                    None,
                    Some(&json!({ "executionId": execution_id })),
                )
                .await?;
            }
            "cancel_requested" | "cancelled" | "succeeded" | "failed" => {}
            _ => {}
        }
        let row = sqlx::query(&format!(
            "SELECT {EXECUTION_COLUMNS} {EXECUTION_FROM} WHERE e.id = $1"
        ))
        .bind(execution_id)
        .fetch_one(&mut *transaction)
        .await?;
        let record = execution_from_row(row);
        transaction.commit().await?;
        self.signal();
        Ok(match record.status.as_str() {
            "cancel_requested" => CancelOutcome::Requested(record),
            "cancelled" => CancelOutcome::Cancelled(record),
            _ => CancelOutcome::Terminal,
        })
    }

    pub async fn claim_execution(&self) -> Result<Option<ClaimedExecution>, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let row = sqlx::query(
            "UPDATE run_executions SET status = 'running', started_at = now() WHERE id = (SELECT id FROM run_executions WHERE status = 'queued' ORDER BY queued_at, id LIMIT 1 FOR UPDATE SKIP LOCKED) RETURNING id, run_id, request_spec_json",
        )
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(row) = row else {
            transaction.rollback().await?;
            return Ok(None);
        };
        let execution_id: i64 = row.get("id");
        let run_id: i64 = row.get("run_id");
        let run = sqlx::query("SELECT project_id, title, objective FROM runs WHERE id = $1")
            .bind(run_id)
            .fetch_one(&mut *transaction)
            .await?;
        let source_ids: Vec<i64> =
            sqlx::query_scalar("SELECT source_id FROM execution_sources WHERE execution_id = $1 ORDER BY source_id")
                .bind(execution_id)
                .fetch_all(&mut *transaction)
                .await?;
        let external_evidence = sqlx::query(
            "SELECT q.id, q.snapshot_id, s.snapshot_key, q.verified_source_id, q.locator, q.excerpt, q.content_hash
             FROM execution_external_evidence x JOIN run_external_evidence q ON q.run_id = x.run_id AND q.id = x.evidence_id
             JOIN knowledge_snapshots s ON s.id = q.snapshot_id
             WHERE x.execution_id = $1 AND q.verified_source_id IS NOT NULL ORDER BY q.id",
        ).bind(execution_id).fetch_all(&mut *transaction).await?.into_iter().map(|row| PinnedExternalEvidence {
            id: row.get("id"), snapshot_id: row.get("snapshot_id"), snapshot_key: row.get("snapshot_key"),
            source_id: row.get("verified_source_id"), locator: row.get("locator"),
            excerpt: row.get("excerpt"), content_hash: row.get("content_hash"),
        }).collect();
        let engine = sqlx::query(
            "SELECT r.id, r.content_json, r.budget_json FROM run_executions x JOIN engine_releases r ON r.id = x.engine_release_id WHERE x.id = $1",
        )
        .bind(execution_id)
        .fetch_optional(&mut *transaction)
        .await?
        .map(|row| EngineSpec {
            release_id: row.get("id"),
            content: row.get("content_json"),
            budget: row.get("budget_json"),
        });
        append_event(
            &mut transaction,
            run_id,
            "execution.started",
            None,
            None,
            None,
            Some(&json!({ "executionId": execution_id })),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(Some(ClaimedExecution {
            external_snapshot_id: row.get::<Value, _>("request_spec_json")["externalSnapshotId"].as_i64(),
            include_read_only_mcp: row.get::<Value, _>("request_spec_json")["includeReadOnlyMcp"].as_bool().unwrap_or(false),
            id: execution_id,
            run_id,
            project_id: run.get("project_id"),
            title: run.get("title"),
            objective: run.get("objective"),
            source_ids,
            external_evidence,
            engine,
        }))
    }

    pub async fn engine_release_for_run(&self, project_id: &str, run_id: i64) -> Result<Option<i64>, sqlx::Error> {
        let bound: Option<i64> = sqlx::query_scalar(
            "SELECT COALESCE(c.engine_release_id, (
                 SELECT x.engine_release_id FROM run_executions x WHERE x.run_id = r.id AND x.engine_release_id IS NOT NULL
                 ORDER BY x.id ASC LIMIT 1
             )) FROM runs r LEFT JOIN run_contexts c ON c.run_id = r.id WHERE r.project_id = $1 AND r.id = $2",
        ).bind(project_id).bind(run_id).fetch_optional(self.pool()).await?.flatten();
        if bound.is_some() {
            Ok(bound)
        } else {
            self.active_engine_release(project_id).await
        }
    }

    pub async fn active_engine_release(&self, project_id: &str) -> Result<Option<i64>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT r.id FROM engine_releases r JOIN engines e ON e.id = r.engine_id WHERE e.project_id = $1 AND NOT r.stage_pending AND (r.id = (SELECT engine_release_id FROM project_settings WHERE project_id = $1) OR NOT EXISTS (SELECT 1 FROM project_settings WHERE project_id = $1 AND engine_release_id IS NOT NULL)) ORDER BY r.published_at DESC, r.id DESC LIMIT 1",
        )
        .bind(project_id)
        .fetch_optional(self.pool())
        .await
    }

    pub async fn read_source_versions(
        &self,
        project_id: &str,
        ids: &[i64],
    ) -> Result<Vec<SourceText>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, name, content FROM local_sources WHERE project_id = $1 AND id = ANY($2) ORDER BY id",
        )
        .bind(project_id)
        .bind(ids.to_vec())
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| SourceText {
                id: row.get("id"),
                name: row.get("name"),
                content: row.get("content"),
            })
            .collect())
    }

    /// Persist only what this read returned, not every citation already attached to the Run.
    /// Returning None means this execution was stopped before its results could be committed.
    pub(crate) async fn record_snapshot_search(
        &self, execution_id: i64, run_id: i64, snapshot: &Snapshot,
        result: Result<SourceResults, crate::knowledge::search::Failure>,
    ) -> Result<Option<(String, Vec<PinnedExternalEvidence>, Vec<SourceGap>)>, sqlx::Error> {
        let mut tx = self.pool().begin().await?;
        let running: Option<String> = sqlx::query_scalar(
            "SELECT status FROM run_executions WHERE id = $1 AND run_id = $2
             AND (request_spec_json->>'externalSnapshotId')::bigint = $3 FOR UPDATE",
        ).bind(execution_id).bind(run_id).bind(snapshot.id).fetch_optional(&mut *tx).await?;
        if running.as_deref() != Some("running") {
            return Ok(None);
        }
        sqlx::query("SELECT id FROM runs WHERE id = $1 FOR UPDATE")
            .bind(run_id).fetch_one(&mut *tx).await?;

        let mut reason = None;
        let mut hits: Vec<Hit> = Vec::new();
        let mut source_gaps = Vec::new();
        match result {
            Err(error) => reason = Some(error.code()),
            Ok(outcome) => {
                source_gaps = outcome.source_gaps;
                for hit in outcome.hits {
                    if let Some(old) = hits.iter().find(|old| old.locator == hit.locator) {
                        if old.excerpt != hit.excerpt || old.source_id != hit.source_id {
                            reason = Some("mcp_invalid_response");
                            break;
                        }
                    } else {
                        hits.push(hit);
                    }
                }
            }
        }
        let returned = hits.len();
        let mut pins = Vec::new();
        if reason.is_none() {
            hits.truncate(MAX_EXTERNAL_EVIDENCE_PER_EXECUTION);
            // Never replace an old source or upgrade an unverified manual citation.
            for hit in &hits {
                let old: Option<(Option<String>, String)> = sqlx::query_as(
                    "SELECT verified_source_id, excerpt FROM run_external_evidence
                     WHERE run_id = $1 AND snapshot_id = $2 AND locator = $3",
                ).bind(run_id).bind(snapshot.id).bind(&hit.locator).fetch_optional(&mut *tx).await?;
                if let Some((source, excerpt)) = old {
                    if source.as_deref() != Some(&hit.source_id) || excerpt != hit.excerpt {
                        reason = Some("snapshot_evidence_conflict");
                        break;
                    }
                }
            }
        }
        if reason.is_none() {
            for hit in hits {
                let row = sqlx::query(
                    "WITH inserted AS (
                       INSERT INTO run_external_evidence (run_id, snapshot_id, locator, excerpt, verified_source_id, content_hash)
                       VALUES ($1, $2, $3, $4, $5, encode(sha256(convert_to($4, 'UTF8')), 'hex'))
                       ON CONFLICT (run_id, snapshot_id, locator) DO NOTHING RETURNING id, content_hash
                     )
                     SELECT id, content_hash FROM inserted UNION ALL
                     SELECT id, content_hash FROM run_external_evidence
                     WHERE run_id = $1 AND snapshot_id = $2 AND locator = $3 LIMIT 1",
                ).bind(run_id).bind(snapshot.id).bind(&hit.locator).bind(&hit.excerpt).bind(&hit.source_id)
                    .fetch_one(&mut *tx).await?;
                let id: i64 = row.get("id");
                sqlx::query("INSERT INTO execution_external_evidence (run_id, execution_id, evidence_id) VALUES ($1, $2, $3)")
                    .bind(run_id).bind(execution_id).bind(id).execute(&mut *tx).await?;
                pins.push(PinnedExternalEvidence {
                    id, snapshot_id: snapshot.id, snapshot_key: snapshot.key.clone(), source_id: hit.source_id,
                    locator: hit.locator, excerpt: hit.excerpt, content_hash: row.get("content_hash"),
                });
            }
        }
        let (state, message) = if reason.is_some() {
            source_gaps.clear();
            ("source_unavailable", "固定 Snapshot を取得できません。所見は生成しません。")
        } else if !source_gaps.is_empty() {
            ("partial", "固定 Snapshot の一部を取得できません。確認できた引用と、未確認の資料範囲を分けて保存しました。")
        } else if pins.is_empty() {
            ("no_match", "固定 Snapshot の検索は成功しましたが該当なし（0 件）。所見は生成しません。")
        } else {
            ("matched", "固定 Snapshot で一致した読み取り専用の根拠を固定しました。")
        };
        let mut payload = json!({
            "executionId": execution_id, "stage": "external_snapshot_search", "message": message,
            "externalSnapshotSearch": { "snapshotId": snapshot.id, "snapshotKey": snapshot.key,
                "state": state, "hitCount": if reason.is_some() { None } else { Some(returned) },
                "pinnedCount": pins.len(), "unavailableReason": reason },
        });
        if !source_gaps.is_empty() {
            payload["externalSnapshotSearch"]["sourceGaps"] = json!(&source_gaps);
        }
        append_event(&mut tx, run_id, "execution.progress", None, None, None, Some(&payload)).await?;
        tx.commit().await?;
        self.signal();
        Ok(Some((state.to_owned(), pins, source_gaps)))
    }

    pub async fn execution_status(&self, execution_id: i64) -> Result<Option<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT status FROM run_executions WHERE id = $1")
            .bind(execution_id)
            .fetch_optional(self.pool())
            .await
    }

    pub(crate) async fn append_execution_progress(
        &self,
        run_id: i64,
        execution_id: i64,
        stage: &str,
        message: &str,
        plan: Option<&crate::runtime::PlanProgress>,
        search: Option<&crate::runtime::local_search::SearchTrace>,
        budget: Option<&crate::runtime::budget::BudgetTrace>,
    ) -> Result<(), sqlx::Error> {
        let mut payload = json!({ "executionId": execution_id, "stage": stage, "message": message });
        if let Some(plan) = plan {
            payload["taskOrder"] = json!(plan.task_order);
            payload["proposedChecks"] = json!(plan.proposed_checks);
        }
        if let Some(search) = search {
            payload["localSearch"] = json!(search);
        }
        if let Some(budget) = budget {
            payload["runtimeBudget"] = json!(budget);
        }
        let mut transaction = self.pool().begin().await?;
        append_event(
            &mut transaction,
            run_id,
            "execution.progress",
            None,
            None,
            None,
            Some(&payload),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(())
    }

    pub async fn finalize_execution(
        &self,
        run_id: i64,
        execution_id: i64,
        output: &ExecutionOutput,
    ) -> Result<FinalizeOutcome, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let status: Option<String> = sqlx::query_scalar(
            "SELECT status FROM run_executions WHERE id = $1 AND run_id = $2 FOR UPDATE",
        )
        .bind(execution_id)
        .bind(run_id)
        .fetch_optional(&mut *transaction)
        .await?;
        if status.as_deref() != Some("running") {
            transaction.rollback().await?;
            return Ok(FinalizeOutcome::Discarded);
        }
        if !result_is_consistent(output) || output.findings.len() > MAX_FINDINGS
            || output.findings.iter().any(|draft| !valid_draft(draft)) {
            transaction.rollback().await?;
            return Ok(FinalizeOutcome::InvalidFinding);
        }
        let mut references = output
            .evidence_refs
            .iter()
            .chain(output.findings.iter().flat_map(|draft| draft.evidence_refs.iter()))
            .copied()
            .collect::<Vec<EvidenceRef>>();
        references.sort_by_key(|reference| (reference.source_id, reference.line));
        references.dedup_by_key(|reference| (reference.source_id, reference.line));
        let mut sequences = HashMap::new();
        for reference in &references {
            let Some(sequence) =
                save_evidence(&mut transaction, run_id, execution_id, reference, &output.evidence_scopes).await?
            else {
                transaction.rollback().await?;
                return Ok(FinalizeOutcome::InvalidEvidence);
            };
            sequences.insert((reference.source_id, reference.line), sequence);
        }
        for draft in &output.findings {
            let target = serde_json::to_value(&draft.target).unwrap_or(Value::Null);
            let questions = serde_json::to_value(&draft.open_questions).unwrap_or(Value::Null);
            let row = sqlx::query(
                "INSERT INTO run_findings (run_id, execution_id, target_json, impact_state, rationale, open_questions_json) VALUES ($1, $2, $3, $4, $5, $6) RETURNING id, revision",
            )
            .bind(run_id)
            .bind(execution_id)
            .bind(target)
            .bind(&draft.impact_state)
            .bind(&draft.rationale)
            .bind(questions)
            .fetch_one(&mut *transaction)
            .await?;
            let finding_id: i64 = row.get("id");
            let revision: i32 = row.get("revision");
            for reference in &draft.evidence_refs {
                let Some(sequence) = sequences.get(&(reference.source_id, reference.line)) else {
                    transaction.rollback().await?;
                    return Ok(FinalizeOutcome::InvalidEvidence);
                };
                sqlx::query("INSERT INTO finding_evidence (run_id, finding_id, evidence_sequence) VALUES ($1, $2, $3)")
                    .bind(run_id)
                    .bind(finding_id)
                    .bind(sequence)
                    .execute(&mut *transaction)
                    .await?;
            }
            append_event(
                &mut transaction,
                run_id,
                "finding.proposed",
                None,
                None,
                None,
                Some(&json!({ "executionId": execution_id, "findingId": finding_id, "revision": revision })),
            )
            .await?;
        }
        sqlx::query(
            "UPDATE run_executions SET status = 'succeeded', result_kind = $2, finished_at = now() WHERE id = $1 AND status = 'running'",
        )
        .bind(execution_id)
        .bind(&output.result_kind)
        .execute(&mut *transaction)
        .await?;
        append_event(
            &mut transaction,
            run_id,
            "execution.finished",
            None,
            None,
            None,
            Some(&json!({
                "executionId": execution_id,
                "status": "succeeded",
                "resultKind": output.result_kind,
                "examinedScopes": output.examined_scopes,
                "openQuestions": output.open_questions,
            })),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(FinalizeOutcome::Saved)
    }

    pub async fn settle_execution(
        &self,
        run_id: i64,
        execution_id: i64,
        failure_code: Option<&str>,
    ) -> Result<(), sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let locked = sqlx::query("SELECT status FROM run_executions WHERE id = $1 AND run_id = $2 FOR UPDATE")
            .bind(execution_id)
            .bind(run_id)
            .fetch_optional(&mut *transaction)
            .await?;
        let Some(locked) = locked else {
            transaction.rollback().await?;
            return Ok(());
        };
        let status: String = locked.get("status");
        if !matches!(status.as_str(), "queued" | "running" | "cancel_requested") {
            transaction.rollback().await?;
            return Ok(());
        }
        let cancelled = status == "cancel_requested" || failure_code.is_none();
        let final_status = if cancelled { "cancelled" } else { "failed" };
        let code = if cancelled { None } else { failure_code };
        sqlx::query(
            "UPDATE run_executions SET status = $2, failure_code = $3, finished_at = now() WHERE id = $1",
        )
        .bind(execution_id)
        .bind(final_status)
        .bind(code)
        .execute(&mut *transaction)
        .await?;
        let mut payload = json!({ "executionId": execution_id, "status": final_status });
        if let Some(code) = code {
            payload["failureCode"] = json!(code);
        }
        append_event(
            &mut transaction,
            run_id,
            "execution.finished",
            None,
            None,
            None,
            Some(&payload),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(())
    }

    /// 停止要求を受けたまま Worker に見捨てられた実行を終端させる。
    /// 単一 Worker 前提なので、Worker が次の実行を取りに行く前に呼ぶ。
    pub async fn settle_orphan_cancels(&self) -> Result<u64, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let rows = sqlx::query(
            "SELECT id, run_id FROM run_executions WHERE status = 'cancel_requested' ORDER BY id FOR UPDATE SKIP LOCKED",
        )
        .fetch_all(&mut *transaction)
        .await?;
        let mut settled = 0u64;
        for row in rows {
            let execution_id: i64 = row.get("id");
            let run_id: i64 = row.get("run_id");
            sqlx::query(
                "UPDATE run_executions SET status = 'cancelled', failure_code = NULL, finished_at = now() WHERE id = $1 AND status = 'cancel_requested'",
            )
            .bind(execution_id)
            .execute(&mut *transaction)
            .await?;
            append_event(
                &mut transaction,
                run_id,
                "execution.finished",
                None,
                None,
                None,
                Some(&json!({ "executionId": execution_id, "status": "cancelled" })),
            )
            .await?;
            settled += 1;
        }
        transaction.commit().await?;
        if settled > 0 {
            self.signal();
        }
        Ok(settled)
    }

    pub async fn recover_interrupted(&self) -> Result<u64, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let rows = sqlx::query(
            "SELECT id, run_id, status FROM run_executions WHERE status IN ('running', 'cancel_requested') ORDER BY id FOR UPDATE",
        )
        .fetch_all(&mut *transaction)
        .await?;
        let mut recovered = 0u64;
        for row in rows {
            let execution_id: i64 = row.get("id");
            let run_id: i64 = row.get("run_id");
            let status: String = row.get("status");
            let (final_status, code) = if status == "running" {
                ("failed", Some("engine_interrupted"))
            } else {
                ("cancelled", None)
            };
            sqlx::query(
                "UPDATE run_executions SET status = $2, failure_code = $3, finished_at = now() WHERE id = $1",
            )
            .bind(execution_id)
            .bind(final_status)
            .bind(code)
            .execute(&mut *transaction)
            .await?;
            let mut payload = json!({ "executionId": execution_id, "status": final_status });
            if let Some(code) = code {
                payload["failureCode"] = json!(code);
            }
            append_event(
                &mut transaction,
                run_id,
                "execution.finished",
                None,
                None,
                None,
                Some(&payload),
            )
            .await?;
            recovered += 1;
        }
        transaction.commit().await?;
        if recovered > 0 {
            self.signal();
        }
        Ok(recovered)
    }

    pub async fn patch_finding(
        &self,
        project_id: &str,
        run_id: i64,
        finding_id: i64,
        patch: &FindingPatch,
    ) -> Result<FindingOutcome, sqlx::Error> {
        if !valid_target(&patch.target)
            || !valid_impact(&patch.impact_state)
            || !valid_rationale(&patch.rationale)
            || !valid_questions(&patch.open_questions)
            || patch.evidence_sequences.len() > MAX_EVIDENCE_PER_FINDING
        {
            return Ok(FindingOutcome::Rejected);
        }
        let mut transaction = self.pool().begin().await?;
        let locked = sqlx::query(&format!(
            "SELECT {FINDING_COLUMNS}, f.confirm_request_id {FINDING_FROM} JOIN runs r ON r.id = f.run_id WHERE f.id = $1 AND f.run_id = $2 AND r.project_id = $3 FOR UPDATE OF f"
        ))
        .bind(finding_id)
        .bind(run_id)
        .bind(project_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(locked) = locked else {
            transaction.rollback().await?;
            return Ok(FindingOutcome::Missing);
        };
        let record = finding_from_row(locked);
        if record.review_state != "draft" {
            transaction.rollback().await?;
            return Ok(FindingOutcome::Confirmed);
        }
        if record.revision != patch.revision {
            transaction.rollback().await?;
            return Ok(FindingOutcome::Conflict);
        }
        let mut sequences = patch.evidence_sequences.clone();
        sequences.sort_unstable();
        sequences.dedup();
        if !sequences.is_empty() {
            let count: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM run_events WHERE run_id = $1 AND kind = 'run.evidence_added' AND sequence = ANY($2)",
            )
            .bind(run_id)
            .bind(sequences.clone())
            .fetch_one(&mut *transaction)
            .await?;
            if count as usize != sequences.len() {
                transaction.rollback().await?;
                return Ok(FindingOutcome::Rejected);
            }
        }
        let target = serde_json::to_value(&patch.target).unwrap_or(Value::Null);
        let questions = serde_json::to_value(&patch.open_questions).unwrap_or(Value::Null);
        sqlx::query(
            "UPDATE run_findings SET target_json = $3, impact_state = $4, rationale = $5, open_questions_json = $6, revision = revision + 1 WHERE id = $1 AND run_id = $2 AND review_state = 'draft' AND revision = $7",
        )
        .bind(finding_id)
        .bind(run_id)
        .bind(target)
        .bind(&patch.impact_state)
        .bind(&patch.rationale)
        .bind(questions)
        .bind(patch.revision)
        .execute(&mut *transaction)
        .await?;
        sqlx::query("DELETE FROM finding_evidence WHERE run_id = $1 AND finding_id = $2")
            .bind(run_id)
            .bind(finding_id)
            .execute(&mut *transaction)
            .await?;
        for sequence in &sequences {
            sqlx::query("INSERT INTO finding_evidence (run_id, finding_id, evidence_sequence) VALUES ($1, $2, $3)")
                .bind(run_id)
                .bind(finding_id)
                .bind(sequence)
                .execute(&mut *transaction)
                .await?;
        }
        let updated = sqlx::query(&format!(
            "SELECT {FINDING_COLUMNS} {FINDING_FROM} WHERE f.id = $1"
        ))
        .bind(finding_id)
        .fetch_one(&mut *transaction)
        .await?;
        let updated = finding_from_row(updated);
        append_event(
            &mut transaction,
            run_id,
            "finding.updated",
            None,
            None,
            None,
            Some(&json!({ "findingId": finding_id, "revision": updated.revision })),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(FindingOutcome::Updated(updated))
    }

    pub async fn confirm_finding(
        &self,
        project_id: &str,
        run_id: i64,
        finding_id: i64,
        revision: i32,
        request_id: &str,
    ) -> Result<FindingOutcome, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let locked = sqlx::query(&format!(
            "SELECT {FINDING_COLUMNS}, f.confirm_request_id {FINDING_FROM} JOIN runs r ON r.id = f.run_id WHERE f.id = $1 AND f.run_id = $2 AND r.project_id = $3 FOR UPDATE OF f"
        ))
        .bind(finding_id)
        .bind(run_id)
        .bind(project_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(locked) = locked else {
            transaction.rollback().await?;
            return Ok(FindingOutcome::Missing);
        };
        let confirm_request_id: Option<String> = locked.get("confirm_request_id");
        let record = finding_from_row(locked);
        if record.review_state == "confirmed" {
            transaction.rollback().await?;
            return Ok(if confirm_request_id.as_deref() == Some(request_id) {
                FindingOutcome::Existing(record)
            } else {
                FindingOutcome::Conflict
            });
        }
        if record.revision != revision {
            transaction.rollback().await?;
            return Ok(FindingOutcome::Conflict);
        }
        // 旧バージョンで保存された矛盾した下書きは追認しない。
        let originating_status: Option<String> = sqlx::query_scalar(
            "SELECT result_kind FROM run_executions WHERE id = $1 AND run_id = $2",
        ).bind(record.execution_id).bind(run_id).fetch_one(&mut *transaction).await?;
        if !originating_status.as_deref().is_some_and(|kind| finding_permitted(kind, &record.impact_state)) {
            transaction.rollback().await?;
            return Ok(FindingOutcome::Rejected);
        }
        let satisfied = match record.impact_state.as_str() {
            "impact" | "no_impact" => !record.rationale.trim().is_empty() && !record.evidence_sequences.is_empty(),
            "unknown" => !record.open_questions.is_empty(),
            _ => false,
        };
        if !satisfied {
            transaction.rollback().await?;
            return Ok(FindingOutcome::Rejected);
        }
        sqlx::query(
            "UPDATE run_findings SET review_state = 'confirmed', confirmed_at = now(), confirm_request_id = $4 WHERE id = $1 AND run_id = $2 AND revision = $3 AND review_state = 'draft'",
        )
        .bind(finding_id)
        .bind(run_id)
        .bind(revision)
        .bind(request_id)
        .execute(&mut *transaction)
        .await?;
        let confirmed = sqlx::query(&format!(
            "SELECT {FINDING_COLUMNS} {FINDING_FROM} WHERE f.id = $1"
        ))
        .bind(finding_id)
        .fetch_one(&mut *transaction)
        .await?;
        let confirmed = finding_from_row(confirmed);
        append_event(
            &mut transaction,
            run_id,
            "finding.confirmed",
            None,
            None,
            None,
            Some(&json!({ "findingId": finding_id, "revision": confirmed.revision })),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(FindingOutcome::Updated(confirmed))
    }
}

async fn save_evidence(
    transaction: &mut Transaction<'_, Postgres>,
    run_id: i64,
    execution_id: i64,
    reference: &EvidenceRef,
    scopes: &[ExaminedScope],
) -> Result<Option<i32>, sqlx::Error> {
    // モデルへ実際に渡した資料版・行範囲だけを出典として保存する。
    if !scope_covers(scopes, reference) {
        return Ok(None);
    }
    if reference.source_id < 0 {
        let Some(evidence_id) = reference.source_id.checked_neg() else { return Ok(None) };
        return save_external_citation(transaction, run_id, execution_id, evidence_id, reference.line).await;
    }
    let pinned: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM execution_sources WHERE execution_id = $1 AND source_id = $2)",
    )
    .bind(execution_id)
    .bind(reference.source_id)
    .fetch_one(&mut **transaction)
    .await?;
    if !pinned {
        return Ok(None);
    }
    let row = sqlx::query("SELECT name, content FROM local_sources WHERE id = $1")
        .bind(reference.source_id)
        .fetch_optional(&mut **transaction)
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let name: String = row.get("name");
    let content: String = row.get("content");
    let Some(text) = sources::line_text(&content, reference.line) else {
        return Ok(None);
    };
    let existing: Option<i32> = sqlx::query_scalar(
        "SELECT sequence FROM run_events WHERE run_id = $1 AND kind = 'run.evidence_added' AND source_id = $2 AND source_line = $3",
    )
    .bind(run_id)
    .bind(reference.source_id)
    .bind(reference.line as i32)
    .fetch_optional(&mut **transaction)
    .await?;
    if let Some(sequence) = existing {
        return Ok(Some(sequence));
    }
    let event = append_event(
        transaction,
        run_id,
        "run.evidence_added",
        Some(&text),
        None,
        Some((reference.source_id, reference.line as i32, name)),
        None,
    )
    .await?;
    Ok(Some(event.sequence))
}

async fn save_external_citation(
    transaction: &mut Transaction<'_, Postgres>, run_id: i64, execution_id: i64, evidence_id: i64, quote_line: i64,
) -> Result<Option<i32>, sqlx::Error> {
    if quote_line != 1 {
        return Ok(None);
    }
    let row = sqlx::query(
        "SELECT q.snapshot_id, s.snapshot_key, q.verified_source_id, q.locator, q.excerpt, q.content_hash
         FROM execution_external_evidence x JOIN run_external_evidence q ON q.run_id = x.run_id AND q.id = x.evidence_id
         JOIN knowledge_snapshots s ON s.id = q.snapshot_id
         WHERE x.run_id = $1 AND x.execution_id = $2 AND x.evidence_id = $3 AND q.verified_source_id IS NOT NULL",
    ).bind(run_id).bind(execution_id).bind(evidence_id).fetch_optional(&mut **transaction).await?;
    let Some(row) = row else { return Ok(None) };
    let existing: Option<i32> = sqlx::query_scalar(
        "SELECT sequence FROM run_events WHERE run_id = $1 AND external_evidence_id = $2",
    ).bind(run_id).bind(evidence_id).fetch_optional(&mut **transaction).await?;
    if existing.is_some() {
        return Ok(existing);
    }
    let payload = json!({
        "externalEvidenceId": evidence_id,
        "snapshotId": row.get::<i64, _>("snapshot_id"),
        "snapshotKey": row.get::<String, _>("snapshot_key"),
        "verifiedSourceId": row.get::<String, _>("verified_source_id"),
        "locator": row.get::<String, _>("locator"),
        "contentHash": row.get::<String, _>("content_hash"),
    });
    let excerpt: String = row.get("excerpt");
    let event = append_event(transaction, run_id, "run.evidence_added", Some(&excerpt), None, None, Some(&payload)).await?;
    Ok(Some(event.sequence))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runs::TEST_LOCK;
    use crate::runs::store::WriteOutcome;
    use crate::runtime::fixture::FixtureAdapter;
    use crate::runtime::{CancellationSignal, ExecutionInput, ProgressSink};

    const DOCUMENT: &str = "# 受付\n受付番号は必須。\n受付番号が空の場合は、入力者に差し戻す。\n";
    const OBJECTIVE: &str = "受付番号を任意にした場合の影響";

    async fn store() -> (Store, tokio::sync::MutexGuard<'static, ()>) {
        let guard = TEST_LOCK.lock().await;
        let url =
            std::env::var("MIWATASHI_TEST_DATABASE_URL").expect("MIWATASHI_TEST_DATABASE_URL を設定してください。");
        let store = Store::connect(&url).await.expect("connect");
        store.initialize().await.expect("migrate");
        for project in ["cis", "other"] {
            store.seed_project_for_tests(project).await.expect("project");
        }
        sqlx::query("TRUNCATE run_events, runs, local_sources RESTART IDENTITY CASCADE")
            .execute(store.pool())
            .await
            .expect("truncate");
        (store, guard)
    }

    fn adapter() -> AdapterInfo {
        AdapterInfo {
            name: "fixture".to_owned(),
            version: "1".to_owned(),
            mode: "fixture".to_owned(),
        }
    }

    fn target(label: &str) -> Target {
        Target {
            kind: "business_process".to_owned(),
            label: label.to_owned(),
            domain_id: None,
            process_id: None,
            role_ids: None,
            asset_ref: None,
        }
    }

    async fn prepare(store: &Store, project: &str, request: &str) -> (i64, i64) {
        store.seed_project_for_tests(project).await.expect("project");
        let WriteOutcome::Created(run) = store
            .create_run(project, request, "受付入力の確認", OBJECTIVE)
            .await
            .expect("run")
        else {
            panic!("expected created");
        };
        let WriteOutcome::Created(source) = store
            .import_source(project, "受付.md", DOCUMENT)
            .await
            .expect("source")
        else {
            panic!("expected created");
        };
        (run.id, source.id)
    }

    async fn execute_fixture(store: &Store, project: &str, run_id: i64, request: &str) -> (i64, ExecutionOutput) {
        let EnqueueOutcome::Created(_) = store
            .enqueue_execution(project, run_id, request, None, &adapter())
            .await
            .expect("enqueue")
        else {
            panic!("expected created");
        };
        let claimed = store.claim_execution().await.expect("claim").expect("claimed");
        let input = ExecutionInput {
            assets: Default::default(),
            mcp_hint: None,
            model_only: false,
            plan: Default::default(),
            run_id,
            execution_id: claimed.id,
            project_id: project.to_owned(),
            title: claimed.title,
            objective: claimed.objective,
            pinned_source_ids: claimed.source_ids,
            external_evidence: claimed.external_evidence,
            external_source_gaps: Vec::new(),
            engine: claimed.engine,
        };
        let cancellation = CancellationSignal::new();
        let progress = ProgressSink::new(store.clone(), &input, cancellation.clone());
        let output = FixtureAdapter::new(store.clone())
            .execute(&input, &progress, &cancellation)
            .await
            .expect("execute");
        (claimed.id, output)
    }

    #[tokio::test]
    async fn enqueue_pins_latest_versions_and_guards_requests() {
        let (store, _guard) = store().await;
        let (run_id, first_source) = prepare(&store, "cis", "req-1").await;
        let WriteOutcome::Created(second_source) = store
            .import_source("cis", "受付.md", "更新版\n受付番号は必須。\n")
            .await
            .expect("source")
        else {
            panic!("expected created");
        };
        assert!(second_source.id > first_source);
        let EnqueueOutcome::Created(execution) = store
            .enqueue_execution("cis", run_id, "exec-1", None, &adapter())
            .await
            .expect("enqueue")
        else {
            panic!("expected created");
        };
        assert_eq!(execution.status, "queued");
        assert_eq!(execution.source_ids, vec![second_source.id]);
        let pinned: Vec<i64> =
            sqlx::query_scalar("SELECT source_id FROM execution_sources WHERE execution_id = $1 ORDER BY source_id")
                .bind(execution.id)
                .fetch_all(store.pool())
                .await
                .expect("pinned");
        assert_eq!(pinned, vec![second_source.id]);
        let resend = store
            .enqueue_execution("cis", run_id, "exec-1", None, &adapter())
            .await
            .expect("resend");
        assert!(matches!(resend, EnqueueOutcome::Existing(record) if record.id == execution.id));
        let changed = store
            .enqueue_execution("cis", run_id, "exec-1", Some(&[second_source.id]), &adapter())
            .await
            .expect("conflict");
        assert!(matches!(changed, EnqueueOutcome::Conflict));
        let active = store
            .enqueue_execution("cis", run_id, "exec-2", None, &adapter())
            .await
            .expect("active");
        assert!(matches!(active, EnqueueOutcome::Active));
        let unknown_source = store
            .enqueue_execution("cis", run_id, "exec-3", Some(&[999_999]), &adapter())
            .await
            .expect("missing");
        assert!(matches!(unknown_source, EnqueueOutcome::Missing));
        let other_project = store
            .enqueue_execution("other", run_id, "exec-4", None, &adapter())
            .await
            .expect("other");
        assert!(matches!(other_project, EnqueueOutcome::Missing));
    }

    #[tokio::test]
    async fn fixture_execution_saves_verified_evidence_and_findings() {
        let (store, _guard) = store().await;
        let (run_id, source_id) = prepare(&store, "cis", "req-1").await;
        let (execution_id, output) = execute_fixture(&store, "cis", run_id, "exec-1").await;
        assert_eq!(output.result_kind, "findings_proposed");
        assert_eq!(output.findings.len(), 1);
        assert!(matches!(
            store
                .finalize_execution(run_id, execution_id, &output)
                .await
                .expect("finalize"),
            FinalizeOutcome::Saved
        ));
        let (record, findings) = store
            .get_execution("cis", run_id, execution_id)
            .await
            .expect("detail")
            .expect("execution");
        assert_eq!(record.status, "succeeded");
        assert_eq!(record.result_kind.as_deref(), Some("findings_proposed"));
        assert_eq!(record.source_ids, vec![source_id]);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].review_state, "draft");
        assert_eq!(findings[0].revision, 1);
        assert_eq!(findings[0].evidence_sequences.len(), 2);
        assert_eq!(findings[0].target["label"], "受付内容の入力");
        let events = store
            .events_after("cis", run_id, 0, 128)
            .await
            .expect("events")
            .expect("run");
        let evidence = events
            .iter()
            .filter(|event| event.kind == "run.evidence_added")
            .collect::<Vec<_>>();
        assert_eq!(evidence.len(), 2);
        let lines = evidence
            .iter()
            .map(|event| event.source.as_ref().expect("source").line)
            .collect::<Vec<_>>();
        assert_eq!(lines, vec![2, 3]);
        assert_eq!(evidence[0].text.as_deref(), Some("受付番号は必須。"));
        assert_eq!(
            evidence[1].text.as_deref(),
            Some("受付番号が空の場合は、入力者に差し戻す。")
        );
        let proposed = events
            .iter()
            .position(|event| event.kind == "finding.proposed")
            .expect("proposed");
        let last_evidence = events
            .iter()
            .rposition(|event| event.kind == "run.evidence_added")
            .expect("evidence");
        assert!(proposed > last_evidence);
        assert_eq!(events.last().expect("last").kind, "execution.finished");
        assert_eq!(
            events.last().expect("last").payload.as_ref().expect("payload")["status"],
            "succeeded"
        );
        let sequences = findings[0].evidence_sequences.clone();
        let quoted: Vec<i32> = sqlx::query_scalar(
            "SELECT evidence_sequence FROM finding_evidence WHERE run_id = $1 AND finding_id = $2 ORDER BY evidence_sequence",
        )
        .bind(run_id)
        .bind(findings[0].id)
        .fetch_all(store.pool())
        .await
        .expect("links");
        assert_eq!(quoted, sequences);
        assert!(sequences.iter().all(|sequence| evidence
            .iter()
            .any(|event| event.sequence == *sequence)));
    }

    #[tokio::test]
    async fn connected_execution_pins_verified_quotes_at_enqueue_and_checks_them_at_save() {
        let (store, _guard) = store().await;
        let (run_id, _) = prepare(&store, "cis", "external-execution-run").await;
        let connection: i64 = sqlx::query_scalar(
            "INSERT INTO knowledge_connections (project_id, kind, ref_key, display_name, state)
             VALUES ('cis', 'external_kb', 'test-pin-quotes', 'test', 'ready')
             ON CONFLICT (project_id, ref_key) DO UPDATE SET display_name = EXCLUDED.display_name RETURNING id",
        ).fetch_one(store.pool()).await.unwrap();
        let snapshot: i64 = sqlx::query_scalar(
            "INSERT INTO knowledge_snapshots (connection_id, snapshot_key) VALUES ($1, 'v1')
             ON CONFLICT (connection_id, snapshot_key) DO UPDATE SET snapshot_key = EXCLUDED.snapshot_key RETURNING id",
        ).bind(connection).fetch_one(store.pool()).await.unwrap();
        sqlx::query(
            "INSERT INTO run_contexts (run_id, project_id, knowledge_connection_id) VALUES ($1, 'cis', $2)
             ON CONFLICT (run_id) DO UPDATE SET knowledge_connection_id = EXCLUDED.knowledge_connection_id",
        ).bind(run_id).bind(connection).execute(store.pool()).await.unwrap();
        let insert = "INSERT INTO run_external_evidence (run_id, snapshot_id, locator, excerpt, content_hash, verified_source_id)
                      VALUES ($1, $2, $3, '固定された引用', repeat('0', 64), $4) RETURNING id";
        let verified: i64 = sqlx::query_scalar(insert).bind(run_id).bind(snapshot).bind("doc:1").bind(Some("doc"))
            .fetch_one(store.pool()).await.unwrap();
        let manual: i64 = sqlx::query_scalar(insert).bind(run_id).bind(snapshot).bind("doc:2").bind(None::<String>)
            .fetch_one(store.pool()).await.unwrap();
        let engine: i64 = sqlx::query_scalar(
            "INSERT INTO engines (project_id, name, draft_json) VALUES ('cis', 'test-pin-quotes', '{}')
             ON CONFLICT (project_id, name) DO UPDATE SET name = EXCLUDED.name RETURNING id",
        ).fetch_one(store.pool()).await.unwrap();
        let release: i64 = sqlx::query_scalar(
            "INSERT INTO engine_releases (engine_id, release_no, revision, content_hash, content_json, budget_json)
             VALUES ($1, 1, 1, 'test', '{}', '{}')
             ON CONFLICT (engine_id, release_no) DO UPDATE SET content_hash = EXCLUDED.content_hash RETURNING id",
        ).bind(engine).fetch_one(store.pool()).await.unwrap();
        let adapter = AdapterInfo { name: "codex-app-server".into(), version: "test".into(), mode: "connected".into() };
        let EnqueueOutcome::Created(execution) = store.enqueue_with_engine(
            "cis", run_id, "external-execution", Some(&[]), &adapter, Some(release), true, false, None,
        ).await.unwrap() else { panic!("execution was not queued") };
        assert_eq!(execution.external_evidence_ids, vec![verified]);
        let late: i64 = sqlx::query_scalar(insert).bind(run_id).bind(snapshot).bind("doc:3").bind(Some("late"))
            .fetch_one(store.pool()).await.unwrap();
        let claimed = store.claim_execution().await.unwrap().unwrap();
        assert_eq!(claimed.external_evidence.iter().map(|q| q.id).collect::<Vec<_>>(), vec![verified]);
        for invalid in [manual, late] {
            // Even if a caller forges its model-input scope, persistence checks the actual execution pin.
            let outcome = store.finalize_execution(run_id, execution.id, &ExecutionOutput {
                result_kind: "insufficient_evidence".into(), findings: Vec::new(),
                evidence_refs: vec![EvidenceRef { source_id: -invalid, line: 1 }],
                evidence_scopes: vec![ExaminedScope { source_id: -invalid, first_line: 1, lines: 1 }],
                examined_scopes: Vec::new(), open_questions: Vec::new(),
            }).await.unwrap();
            assert!(matches!(outcome, FinalizeOutcome::InvalidEvidence));
        }
        let outcome = store.finalize_execution(run_id, execution.id, &ExecutionOutput {
            result_kind: "insufficient_evidence".into(), findings: Vec::new(),
            evidence_refs: vec![EvidenceRef { source_id: -verified, line: 1 }],
            evidence_scopes: vec![ExaminedScope { source_id: -verified, first_line: 1, lines: 1 }],
            examined_scopes: Vec::new(), open_questions: Vec::new(),
        }).await.unwrap();
        assert!(matches!(outcome, FinalizeOutcome::Saved));
        let stored: (i64, String) = sqlx::query_as(
            "SELECT external_evidence_id, text FROM run_events WHERE run_id = $1 AND kind = 'run.evidence_added'",
        ).bind(run_id).fetch_one(store.pool()).await.unwrap();
        assert_eq!(stored, (verified, "固定された引用".into()));
    }

    #[tokio::test]
    async fn contradictory_findings_are_neither_saved_nor_confirmed() {
        let (store, _guard) = store().await;
        let (run_id, source_id) = prepare(&store, "cis", "state-consistency").await;
        let (execution_id, mut output) = execute_fixture(&store, "cis", run_id, "state-consistency-run").await;
        assert_eq!(output.findings[0].impact_state, "impact");
        for kind in ["no_match", "source_unavailable", "insufficient_evidence"] {
            output.result_kind = kind.to_owned();
            assert!(matches!(store.finalize_execution(run_id, execution_id, &output).await.unwrap(), FinalizeOutcome::InvalidFinding));
        }
        output.result_kind = "insufficient_evidence".to_owned();
        output.findings[0].impact_state = "unknown".to_owned();
        output.findings[0].open_questions = vec!["DB 定義は未確認です。".to_owned()];
        assert!(matches!(store.finalize_execution(run_id, execution_id, &output).await.unwrap(), FinalizeOutcome::Saved));
        let finding = store.get_execution("cis", run_id, execution_id).await.unwrap().unwrap().1.remove(0);
        assert_eq!(finding.impact_state, "unknown");
        assert!(finding.evidence_sequences.len() > 0);
        assert!(output.evidence_refs.iter().any(|reference| reference.source_id == source_id));

        // A historical row saved by the old parser remains visible but cannot be confirmed.
        sqlx::query("UPDATE run_executions SET result_kind = 'source_unavailable' WHERE id = $1")
            .bind(execution_id).execute(store.pool()).await.unwrap();
        assert!(matches!(store.confirm_finding("cis", run_id, finding.id, finding.revision, "legacy-reject").await.unwrap(), FindingOutcome::Rejected));
        sqlx::query("UPDATE run_executions SET result_kind = 'insufficient_evidence' WHERE id = $1")
            .bind(execution_id).execute(store.pool()).await.unwrap();
        assert!(matches!(store.confirm_finding("cis", run_id, finding.id, finding.revision, "partial-confirm").await.unwrap(), FindingOutcome::Updated(_)));
    }

    #[tokio::test]
    async fn finalize_rejects_unpinned_and_out_of_range_evidence() {
        let (store, _guard) = store().await;
        let (run_id, source_id) = prepare(&store, "cis", "req-1").await;
        let WriteOutcome::Created(other_source) = store
            .import_source("other", "他案件.md", "受付番号は必須。\n")
            .await
            .expect("source")
        else {
            panic!("expected created");
        };
        let EnqueueOutcome::Created(_) = store
            .enqueue_execution("cis", run_id, "exec-1", None, &adapter())
            .await
            .expect("enqueue")
        else {
            panic!("expected created");
        };
        let claimed = store.claim_execution().await.expect("claim").expect("claimed");
        let unpinned = ExecutionOutput {
            result_kind: "findings_proposed".to_owned(),
            findings: vec![FindingDraft {
                target: target("受付内容の入力"),
                impact_state: "impact".to_owned(),
                rationale: "他案件の出典".to_owned(),
                open_questions: Vec::new(),
                evidence_refs: vec![EvidenceRef {
                    source_id: other_source.id,
                    line: 1,
                }],
            }],
            evidence_refs: Vec::new(),
            examined_scopes: Vec::new(),
            evidence_scopes: vec![ExaminedScope {
                source_id: other_source.id,
                first_line: 1, lines: 1,
            }],
            open_questions: Vec::new(),
        };
        assert!(matches!(
            store
                .finalize_execution(run_id, claimed.id, &unpinned)
                .await
                .expect("finalize"),
            FinalizeOutcome::InvalidEvidence
        ));
        let out_of_range = ExecutionOutput {
            result_kind: "findings_proposed".to_owned(),
            findings: vec![FindingDraft {
                target: target("受付内容の入力"),
                impact_state: "impact".to_owned(),
                rationale: "存在しない行".to_owned(),
                open_questions: Vec::new(),
                evidence_refs: vec![EvidenceRef {
                    source_id,
                    line: 999_999,
                }],
            }],
            evidence_refs: Vec::new(),
            examined_scopes: Vec::new(),
            evidence_scopes: vec![ExaminedScope {
                source_id,
                first_line: 1, lines: 999_999,
            }],
            open_questions: Vec::new(),
        };
        assert!(matches!(
            store
                .finalize_execution(run_id, claimed.id, &out_of_range)
                .await
                .expect("finalize"),
            FinalizeOutcome::InvalidEvidence
        ));
        // 資料には存在するが、モデルへ渡していない行は出典にできない。
        let unread = ExecutionOutput {
            result_kind: "findings_proposed".to_owned(),
            findings: vec![FindingDraft {
                target: target("受付内容の入力"),
                impact_state: "impact".to_owned(),
                rationale: "Prompt に含めていない行".to_owned(),
                open_questions: Vec::new(),
                evidence_refs: vec![EvidenceRef { source_id, line: 3 }],
            }],
            evidence_refs: Vec::new(),
            examined_scopes: Vec::new(),
            evidence_scopes: vec![ExaminedScope { source_id, first_line: 1, lines: 2 }],
            open_questions: Vec::new(),
        };
        assert!(matches!(
            store
                .finalize_execution(run_id, claimed.id, &unread)
                .await
                .expect("finalize"),
            FinalizeOutcome::InvalidEvidence
        ));
        let (record, findings) = store
            .get_execution("cis", run_id, claimed.id)
            .await
            .expect("detail")
            .expect("execution");
        assert_eq!(record.status, "running");
        assert!(findings.is_empty());
        let evidence: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM run_events WHERE run_id = $1 AND kind = 'run.evidence_added'")
                .bind(run_id)
                .fetch_one(store.pool())
                .await
                .expect("count");
        assert_eq!(evidence, 0);
        store
            .settle_execution(run_id, claimed.id, Some("engine_invalid_output"))
            .await
            .expect("settle");
        let (record, _) = store
            .get_execution("cis", run_id, claimed.id)
            .await
            .expect("detail")
            .expect("execution");
        assert_eq!(record.status, "failed");
        assert_eq!(record.failure_code.as_deref(), Some("engine_invalid_output"));
        assert!(record.finished_at.is_some());
    }

    #[tokio::test]
    async fn cancel_and_recovery_follow_the_state_machine() {
        let (store, _guard) = store().await;
        let (run_id, _) = prepare(&store, "cis", "req-1").await;
        let EnqueueOutcome::Created(queued) = store
            .enqueue_execution("cis", run_id, "exec-1", None, &adapter())
            .await
            .expect("enqueue")
        else {
            panic!("expected created");
        };
        let cancelled = store
            .request_cancel("cis", run_id, queued.id)
            .await
            .expect("cancel");
        assert!(matches!(cancelled, CancelOutcome::Cancelled(record) if record.status == "cancelled"));
        let resend = store
            .request_cancel("cis", run_id, queued.id)
            .await
            .expect("resend");
        assert!(matches!(resend, CancelOutcome::Cancelled(_)));
        let EnqueueOutcome::Created(running) = store
            .enqueue_execution("cis", run_id, "exec-2", None, &adapter())
            .await
            .expect("enqueue")
        else {
            panic!("expected created");
        };
        let claimed = store.claim_execution().await.expect("claim").expect("claimed");
        assert_eq!(claimed.id, running.id);
        let requested = store
            .request_cancel("cis", run_id, running.id)
            .await
            .expect("cancel");
        assert!(matches!(requested, CancelOutcome::Requested(record) if record.status == "cancel_requested"));
        let blocked = store
            .enqueue_execution("cis", run_id, "exec-3", None, &adapter())
            .await
            .expect("active");
        assert!(matches!(blocked, EnqueueOutcome::Active));
        assert_eq!(store.recover_interrupted().await.expect("recover"), 1);
        let (record, _) = store
            .get_execution("cis", run_id, running.id)
            .await
            .expect("detail")
            .expect("execution");
        assert_eq!(record.status, "cancelled");
        assert_eq!(record.failure_code, None);
        assert_eq!(store.recover_interrupted().await.expect("recover"), 0);
        let EnqueueOutcome::Created(third) = store
            .enqueue_execution("cis", run_id, "exec-3", None, &adapter())
            .await
            .expect("enqueue")
        else {
            panic!("expected created");
        };
        let claimed = store.claim_execution().await.expect("claim").expect("claimed");
        assert_eq!(claimed.id, third.id);
        assert_eq!(store.recover_interrupted().await.expect("recover"), 1);
        let (record, _) = store
            .get_execution("cis", run_id, third.id)
            .await
            .expect("detail")
            .expect("execution");
        assert_eq!(record.status, "failed");
        assert_eq!(record.failure_code.as_deref(), Some("engine_interrupted"));
        let terminal = store
            .request_cancel("cis", run_id, third.id)
            .await
            .expect("cancel");
        assert!(matches!(terminal, CancelOutcome::Terminal));
        let missing = store
            .request_cancel("other", run_id, third.id)
            .await
            .expect("missing");
        assert!(matches!(missing, CancelOutcome::Missing));
        let listed = store
            .list_executions("cis", run_id)
            .await
            .expect("list")
            .expect("run");
        assert_eq!(listed.len(), 3);
        assert_eq!(listed[0].id, third.id);
        assert!(store.list_executions("other", run_id).await.expect("list").is_none());
    }

    #[tokio::test]
    async fn findings_enforce_revision_and_confirmation_rules() {
        let (store, _guard) = store().await;
        let (run_id, _) = prepare(&store, "cis", "req-1").await;
        let (execution_id, output) = execute_fixture(&store, "cis", run_id, "exec-1").await;
        assert!(matches!(
            store
                .finalize_execution(run_id, execution_id, &output)
                .await
                .expect("finalize"),
            FinalizeOutcome::Saved
        ));
        let (_, findings) = store
            .get_execution("cis", run_id, execution_id)
            .await
            .expect("detail")
            .expect("execution");
        let finding = &findings[0];
        let evidence = finding.evidence_sequences.clone();
        let patch = FindingPatch {
            revision: 1,
            rationale: "受付番号の必須化は入力工程に影響する。".to_owned(),
            impact_state: "impact".to_owned(),
            target: target("受付内容の入力"),
            open_questions: vec!["後続工程への影響は未確認。".to_owned()],
            evidence_sequences: evidence.clone(),
        };
        let updated = store
            .patch_finding("cis", run_id, finding.id, &patch)
            .await
            .expect("patch");
        assert!(matches!(updated, FindingOutcome::Updated(record) if record.revision == 2));
        let stale = store
            .patch_finding("cis", run_id, finding.id, &patch)
            .await
            .expect("stale");
        assert!(matches!(stale, FindingOutcome::Conflict));
        let unknown_evidence = FindingPatch {
            revision: 2,
            rationale: "根拠が不正".to_owned(),
            impact_state: "impact".to_owned(),
            target: target("受付内容の入力"),
            open_questions: Vec::new(),
            evidence_sequences: vec![999_999],
        };
        assert!(matches!(
            store
                .patch_finding("cis", run_id, finding.id, &unknown_evidence)
                .await
                .expect("rejected"),
            FindingOutcome::Rejected
        ));
        let other_project = store
            .patch_finding("other", run_id, finding.id, &patch)
            .await
            .expect("missing");
        assert!(matches!(other_project, FindingOutcome::Missing));
        let insufficient = FindingPatch {
            revision: 2,
            rationale: "判断できない。".to_owned(),
            impact_state: "unknown".to_owned(),
            target: target("受付内容の入力"),
            open_questions: Vec::new(),
            evidence_sequences: Vec::new(),
        };
        assert!(matches!(
            store
                .patch_finding("cis", run_id, finding.id, &insufficient)
                .await
                .expect("patch"),
            FindingOutcome::Updated(record) if record.revision == 3
        ));
        let rejected = store
            .confirm_finding("cis", run_id, finding.id, 3, "confirm-1")
            .await
            .expect("confirm");
        assert!(matches!(rejected, FindingOutcome::Rejected));
        let restored = FindingPatch {
            revision: 3,
            rationale: "受付番号の必須化は入力工程に影響する。".to_owned(),
            impact_state: "impact".to_owned(),
            target: target("受付内容の入力"),
            open_questions: vec!["後続工程への影響は未確認。".to_owned()],
            evidence_sequences: evidence.clone(),
        };
        assert!(matches!(
            store
                .patch_finding("cis", run_id, finding.id, &restored)
                .await
                .expect("patch"),
            FindingOutcome::Updated(record) if record.revision == 4
        ));
        let stale_confirm = store
            .confirm_finding("cis", run_id, finding.id, 3, "confirm-1")
            .await
            .expect("confirm");
        assert!(matches!(stale_confirm, FindingOutcome::Conflict));
        let confirmed = store
            .confirm_finding("cis", run_id, finding.id, 4, "confirm-1")
            .await
            .expect("confirm");
        assert!(matches!(confirmed, FindingOutcome::Updated(record)
            if record.review_state == "confirmed" && record.confirmed_at.is_some()));
        let resend = store
            .confirm_finding("cis", run_id, finding.id, 4, "confirm-1")
            .await
            .expect("resend");
        assert!(matches!(resend, FindingOutcome::Existing(record) if record.review_state == "confirmed"));
        let other_request = store
            .confirm_finding("cis", run_id, finding.id, 4, "confirm-2")
            .await
            .expect("conflict");
        assert!(matches!(other_request, FindingOutcome::Conflict));
        let after_confirm = store
            .patch_finding("cis", run_id, finding.id, &restored)
            .await
            .expect("confirmed");
        assert!(matches!(after_confirm, FindingOutcome::Confirmed));
        let events = store
            .events_after("cis", run_id, 0, 128)
            .await
            .expect("events")
            .expect("run");
        assert_eq!(
            events.iter().filter(|event| event.kind == "finding.updated").count(),
            3
        );
        assert_eq!(
            events.iter().filter(|event| event.kind == "finding.confirmed").count(),
            1
        );
    }

    #[tokio::test]
    async fn engine_switch_keeps_idempotent_retry() {
        let (store, _guard) = store().await;
        let (run_id, source_id) = prepare(&store, "cis", "req-1").await;
        let EnqueueOutcome::Created(first) = store
            .enqueue_with_engine("cis", run_id, "exec-1", None, &adapter(), None, false, false, None)
            .await
            .expect("enqueue")
        else {
            panic!("expected created");
        };
        // 公開 Engine 版を切り替えたあとの再送。本文は同じなので既存の実行を返す。
        let resend = store
            .enqueue_with_engine("cis", run_id, "exec-1", None, &adapter(), Some(999_999), false, false, None)
            .await
            .expect("resend");
        assert!(matches!(resend, EnqueueOutcome::Existing(record) if record.id == first.id));
        let found = store
            .find_execution_request("cis", run_id, "exec-1")
            .await
            .expect("find")
            .expect("request");
        assert_eq!(found.record.id, first.id);
        assert_eq!(found.source_ids, None);
        let changed = store
            .enqueue_with_engine("cis", run_id, "exec-1", Some(&[source_id]), &adapter(), None, false, false, None)
            .await
            .expect("conflict");
        assert!(matches!(changed, EnqueueOutcome::Conflict));
        assert!(
            store
                .find_execution_request("other", run_id, "exec-1")
                .await
                .expect("find")
                .is_none()
        );
        assert!(
            store
                .find_execution_request("cis", run_id, "exec-9")
                .await
                .expect("find")
                .is_none()
        );
    }

    #[tokio::test]
    async fn discarded_result_still_terminates_cancelled_execution() {
        let (store, _guard) = store().await;
        let (run_id, _) = prepare(&store, "cis", "req-1").await;
        let EnqueueOutcome::Created(_) = store
            .enqueue_execution("cis", run_id, "exec-1", None, &adapter())
            .await
            .expect("enqueue")
        else {
            panic!("expected created");
        };
        let claimed = store.claim_execution().await.expect("claim").expect("claimed");
        let requested = store
            .request_cancel("cis", run_id, claimed.id)
            .await
            .expect("cancel");
        assert!(matches!(requested, CancelOutcome::Requested(_)));
        // 停止要求と完成が競合し、Worker が遅れて届いた結果を捨てる。
        let output = ExecutionOutput {
            result_kind: "no_match".to_owned(),
            findings: Vec::new(),
            evidence_refs: Vec::new(),
            examined_scopes: Vec::new(),
            evidence_scopes: Vec::new(),
            open_questions: Vec::new(),
        };
        assert!(matches!(
            store
                .finalize_execution(run_id, claimed.id, &output)
                .await
                .expect("finalize"),
            FinalizeOutcome::Discarded
        ));
        store
            .settle_execution(run_id, claimed.id, None)
            .await
            .expect("settle");
        let (record, findings) = store
            .get_execution("cis", run_id, claimed.id)
            .await
            .expect("detail")
            .expect("execution");
        assert_eq!(record.status, "cancelled");
        assert_eq!(record.failure_code, None);
        assert!(record.finished_at.is_some());
        assert!(findings.is_empty());
        assert!(matches!(
            store
                .enqueue_execution("cis", run_id, "exec-2", None, &adapter())
                .await
                .expect("enqueue"),
            EnqueueOutcome::Created(_)
        ));
    }

    #[tokio::test]
    async fn worker_safety_net_settles_abandoned_cancels() {
        let (store, _guard) = store().await;
        let (run_id, _) = prepare(&store, "cis", "req-1").await;
        let EnqueueOutcome::Created(_) = store
            .enqueue_execution("cis", run_id, "exec-1", None, &adapter())
            .await
            .expect("enqueue")
        else {
            panic!("expected created");
        };
        let claimed = store.claim_execution().await.expect("claim").expect("claimed");
        let requested = store
            .request_cancel("cis", run_id, claimed.id)
            .await
            .expect("cancel");
        assert!(matches!(requested, CancelOutcome::Requested(_)));
        assert_eq!(store.settle_orphan_cancels().await.expect("settle"), 1);
        let (record, _) = store
            .get_execution("cis", run_id, claimed.id)
            .await
            .expect("detail")
            .expect("execution");
        assert_eq!(record.status, "cancelled");
        assert!(record.finished_at.is_some());
        assert_eq!(store.settle_orphan_cancels().await.expect("again"), 0);
        // 停止要求の重複は終端を返すだけ。
        let resend = store
            .request_cancel("cis", run_id, claimed.id)
            .await
            .expect("resend");
        assert!(matches!(resend, CancelOutcome::Cancelled(_)));
        let events = store
            .events_after("cis", run_id, 0, 128)
            .await
            .expect("events")
            .expect("run");
        assert_eq!(
            events.iter().filter(|event| event.kind == "execution.finished").count(),
            1
        );
    }
}
