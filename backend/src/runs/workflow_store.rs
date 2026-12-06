use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};

use super::execution_store::{FINDING_COLUMNS, FINDING_FROM, FindingRecord, finding_from_row};
use super::store::{EVENT_COLUMNS, EVENT_FROM, EventRecord, SourceRecord, append_event, event_from_row};
use super::Store;

const OPERATION_REGISTER_CONTEXT: &str = "runs.context.register";
const OPERATION_CREATE_CANDIDATE: &str = "runs.candidates.create";
const OPERATION_PUT_ASSESSMENT: &str = "runs.assessments.put";

const CONTEXT_COLUMNS: &str =
    "run_id, project_id, engine_release_id, profile_version_id, knowledge_connection_id, created_at";
const CANDIDATE_COLUMNS: &str =
    "id, run_id, kind, target_json, impact_state, rationale, revision, created_at, updated_at";
const ASSESSMENT_COLUMNS: &str =
    "id, run_id, candidate_id, process_key, state, note, revision, updated_at";
const EXTERNAL_COLUMNS: &str = "e.id, e.run_id, e.snapshot_id, s.snapshot_key, e.locator, e.excerpt, e.verified_source_id, e.content_hash, e.created_at";

pub struct ContextRecord {
    pub run_id: i64,
    pub project_id: String,
    pub engine_release_id: Option<i64>,
    pub profile_version_id: Option<i64>,
    pub knowledge_connection_id: Option<i64>,
    pub created_at: DateTime<Utc>,
}

pub struct CandidateRecord {
    pub id: i64,
    pub run_id: i64,
    pub kind: String,
    pub target: Value,
    pub impact_state: String,
    pub rationale: String,
    pub revision: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub struct AssessmentRecord {
    pub id: i64,
    pub run_id: i64,
    pub candidate_id: Option<i64>,
    pub process_key: String,
    pub state: String,
    pub note: String,
    pub revision: i32,
    pub updated_at: DateTime<Utc>,
}

pub struct ExternalEvidenceRecord {
    pub id: i64,
    pub run_id: i64,
    pub snapshot_id: i64,
    pub locator: String,
    pub excerpt: String,
    pub snapshot_key: String,
    pub verified_source_id: Option<String>,
    pub content_hash: String,
    pub created_at: DateTime<Utc>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportExecution {
    id: i64,
    status: String,
    result_kind: Option<String>,
    failure_code: Option<String>,
    adapter: String,
    adapter_version: String,
    engine_release_id: Option<i64>,
    profile_version_id: Option<i64>,
    external_snapshot_id: Option<i64>,
    source_ids: Vec<i64>,
    details: Option<Value>,
}

pub struct ReportRecord {
    pub execution: ReportExecution,
    pub outcome_only: bool,
    pub run_id: i64,
    pub objective: String,
    pub findings: Vec<FindingRecord>,
    pub evidence: Vec<EventRecord>,
    pub candidates: Vec<CandidateRecord>,
    pub assessments: Vec<AssessmentRecord>,
    pub external_evidence: Vec<ExternalEvidenceRecord>,
    pub unlinked_sources: Vec<SourceRecord>,
}

pub enum ContextOutcome {
    Created(ContextRecord),
    Existing(ContextRecord),
    Conflict,
    Missing,
    UnknownReference,
}

pub enum CandidateOutcome {
    Created(CandidateRecord),
    Existing(CandidateRecord),
    Conflict,
    Missing,
}

pub enum CandidatePatchOutcome {
    Updated(CandidateRecord),
    Conflict,
    Missing,
}

pub enum AssessmentOutcome {
    Saved(AssessmentRecord),
    Existing(AssessmentRecord),
    Conflict,
    RevisionConflict,
    Missing,
}

pub enum ReportOutcome {
    Ready(ReportRecord),
    Missing,
    Unconfirmed,
}

impl Store {
    #[cfg(test)]
    pub async fn member_roles(&self, project_id: &str) -> Result<Option<Vec<String>>, sqlx::Error> {
        self.member_roles_for(project_id, &crate::identity::subject()).await
    }

    pub async fn member_roles_for(&self, project_id: &str, subject: &str) -> Result<Option<Vec<String>>, sqlx::Error> {
        let roles: Vec<String> = sqlx::query_scalar(
            "SELECT m.role FROM project_members m JOIN projects p ON p.id = m.project_id WHERE m.project_id = $1 AND m.subject_id = $2 ORDER BY m.role",
        )
        .bind(project_id)
        .bind(subject)
        .fetch_all(self.pool())
        .await?;
        Ok(if roles.is_empty() { None } else { Some(roles) })
    }

    pub(crate) async fn external_evidence(&self, run_id: i64) -> Result<Vec<ExternalEvidenceRecord>, sqlx::Error> {
        let records = sqlx::query(&format!(
            "SELECT {EXTERNAL_COLUMNS} FROM run_external_evidence e JOIN knowledge_snapshots s ON s.id = e.snapshot_id WHERE e.run_id = $1 ORDER BY e.id"
        ))
        .bind(run_id)
        .fetch_all(self.pool())
        .await?
        .into_iter()
        .map(external_from_row)
        .collect();
        Ok(records)
    }

    pub async fn register_context(
        &self,
        project_id: &str,
        run_id: i64,
        request_id: &str,
        request_hash: &str,
        engine_release_id: Option<i64>,
        profile_version_id: Option<i64>,
        knowledge_connection_id: Option<i64>,
    ) -> Result<ContextOutcome, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let locked = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2 FOR UPDATE")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(&mut *transaction)
            .await?;
        if locked.is_none() {
            transaction.rollback().await?;
            return Ok(ContextOutcome::Missing);
        }
        if let Some((stored_hash, _)) =
            journal_entry(&mut transaction, project_id, OPERATION_REGISTER_CONTEXT, request_id).await?
        {
            transaction.rollback().await?;
            if stored_hash != request_hash {
                return Ok(ContextOutcome::Conflict);
            }
            let mut connection = self.pool().acquire().await?;
            return Ok(match context_record(&mut connection, run_id).await? {
                Some(record) => ContextOutcome::Existing(record),
                None => ContextOutcome::Conflict,
            });
        }
        let started: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM run_executions WHERE run_id = $1)")
            .bind(run_id).fetch_one(&mut *transaction).await?;
        if started || context_record(&mut transaction, run_id).await?.is_some() {
            transaction.rollback().await?;
            return Ok(ContextOutcome::Conflict);
        }
        if let Some(connection) = knowledge_connection_id {
            let mismatched: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM run_external_evidence e JOIN knowledge_snapshots s ON s.id = e.snapshot_id
                                WHERE e.run_id = $1 AND s.connection_id <> $2)",
            ).bind(run_id).bind(connection).fetch_one(&mut *transaction).await?;
            if mismatched {
                return Ok(ContextOutcome::Conflict);
            }
        }
        if !references_resolved(
            &mut transaction,
            project_id,
            engine_release_id,
            profile_version_id,
            knowledge_connection_id,
        )
        .await?
        {
            transaction.rollback().await?;
            return Ok(ContextOutcome::UnknownReference);
        }
        let row = sqlx::query(&format!(
            "INSERT INTO run_contexts (run_id, project_id, engine_release_id, profile_version_id, knowledge_connection_id) VALUES ($1, $2, $3, $4, $5) RETURNING {CONTEXT_COLUMNS}"
        ))
        .bind(run_id)
        .bind(project_id)
        .bind(engine_release_id)
        .bind(profile_version_id)
        .bind(knowledge_connection_id)
        .fetch_one(&mut *transaction)
        .await?;
        let record = context_from_row(row);
        append_event(
            &mut transaction,
            run_id,
            "run.context_registered",
            None,
            None,
            None,
            Some(&json!({
                "runId": run_id,
                "engineReleaseId": engine_release_id,
                "profileVersionId": profile_version_id,
                "knowledgeConnectionId": knowledge_connection_id,
            })),
        )
        .await?;
        record_request(
            &mut transaction,
            project_id,
            OPERATION_REGISTER_CONTEXT,
            request_id,
            request_hash,
            Some(run_id),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(ContextOutcome::Created(record))
    }

    pub async fn list_candidates(
        &self,
        project_id: &str,
        run_id: i64,
    ) -> Result<Option<Vec<CandidateRecord>>, sqlx::Error> {
        let exists = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(self.pool())
            .await?;
        if exists.is_none() {
            return Ok(None);
        }
        let rows = sqlx::query(&format!(
            "SELECT {CANDIDATE_COLUMNS} FROM run_candidates WHERE run_id = $1 ORDER BY id"
        ))
        .bind(run_id)
        .fetch_all(self.pool())
        .await?;
        Ok(Some(rows.into_iter().map(candidate_from_row).collect()))
    }

    pub async fn create_candidate(
        &self,
        project_id: &str,
        run_id: i64,
        request_id: &str,
        request_hash: &str,
        kind: &str,
        target: &Value,
        impact_state: &str,
        rationale: &str,
    ) -> Result<CandidateOutcome, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let locked = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2 FOR UPDATE")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(&mut *transaction)
            .await?;
        if locked.is_none() {
            transaction.rollback().await?;
            return Ok(CandidateOutcome::Missing);
        }
        if let Some((stored_hash, resource_id)) =
            journal_entry(&mut transaction, project_id, OPERATION_CREATE_CANDIDATE, request_id).await?
        {
            transaction.rollback().await?;
            if stored_hash != request_hash {
                return Ok(CandidateOutcome::Conflict);
            }
            let Some(candidate_id) = resource_id else {
                return Ok(CandidateOutcome::Missing);
            };
            let mut connection = self.pool().acquire().await?;
            return Ok(match candidate_record(&mut connection, run_id, candidate_id).await? {
                Some(record) => CandidateOutcome::Existing(record),
                None => CandidateOutcome::Missing,
            });
        }
        let row = sqlx::query(&format!(
            "INSERT INTO run_candidates (run_id, kind, target_json, impact_state, rationale) VALUES ($1, $2, $3, $4, $5) RETURNING {CANDIDATE_COLUMNS}"
        ))
        .bind(run_id)
        .bind(kind)
        .bind(target)
        .bind(impact_state)
        .bind(rationale)
        .fetch_one(&mut *transaction)
        .await?;
        let record = candidate_from_row(row);
        append_event(
            &mut transaction,
            run_id,
            "run.candidate_updated",
            None,
            None,
            None,
            Some(&json!({
                "candidateId": record.id,
                "kind": record.kind,
                "revision": record.revision,
            })),
        )
        .await?;
        record_request(
            &mut transaction,
            project_id,
            OPERATION_CREATE_CANDIDATE,
            request_id,
            request_hash,
            Some(record.id),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(CandidateOutcome::Created(record))
    }

    pub async fn update_candidate(
        &self,
        project_id: &str,
        run_id: i64,
        candidate_id: i64,
        revision: i32,
        target: &Value,
        impact_state: &str,
        rationale: &str,
    ) -> Result<CandidatePatchOutcome, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let locked = sqlx::query(&format!(
            "SELECT {CANDIDATE_COLUMNS} FROM run_candidates WHERE id = $1 AND run_id = $2 AND EXISTS (SELECT 1 FROM runs r WHERE r.id = run_candidates.run_id AND r.project_id = $3) FOR UPDATE"
        ))
        .bind(candidate_id)
        .bind(run_id)
        .bind(project_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(locked) = locked else {
            transaction.rollback().await?;
            return Ok(CandidatePatchOutcome::Missing);
        };
        let current = candidate_from_row(locked);
        if current.revision != revision {
            transaction.rollback().await?;
            return Ok(CandidatePatchOutcome::Conflict);
        }
        let updated = sqlx::query(&format!(
            "UPDATE run_candidates SET target_json = $4, impact_state = $5, rationale = $6, revision = revision + 1, updated_at = now() WHERE id = $1 AND run_id = $2 AND revision = $3 RETURNING {CANDIDATE_COLUMNS}"
        ))
        .bind(candidate_id)
        .bind(run_id)
        .bind(revision)
        .bind(target)
        .bind(impact_state)
        .bind(rationale)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(updated) = updated else {
            transaction.rollback().await?;
            return Ok(CandidatePatchOutcome::Conflict);
        };
        let record = candidate_from_row(updated);
        append_event(
            &mut transaction,
            run_id,
            "run.candidate_updated",
            None,
            None,
            None,
            Some(&json!({
                "candidateId": record.id,
                "kind": record.kind,
                "revision": record.revision,
            })),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(CandidatePatchOutcome::Updated(record))
    }

    pub async fn list_assessments(
        &self,
        project_id: &str,
        run_id: i64,
    ) -> Result<Option<Vec<AssessmentRecord>>, sqlx::Error> {
        let exists = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2")
            .bind(run_id).bind(project_id).fetch_optional(self.pool()).await?;
        if exists.is_none() {
            return Ok(None);
        }
        let rows = sqlx::query(&format!(
            "SELECT {ASSESSMENT_COLUMNS} FROM run_process_assessments WHERE run_id = $1 ORDER BY process_key"
        ))
        .bind(run_id).fetch_all(self.pool()).await?;
        Ok(Some(rows.into_iter().map(assessment_from_row).collect()))
    }

    pub async fn put_assessment(
        &self,
        project_id: &str,
        run_id: i64,
        process_key: &str,
        request_id: &str,
        request_hash: &str,
        revision: Option<i32>,
        candidate_id: Option<i64>,
        state: &str,
        note: &str,
    ) -> Result<AssessmentOutcome, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let locked = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2 FOR UPDATE")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(&mut *transaction)
            .await?;
        if locked.is_none() {
            transaction.rollback().await?;
            return Ok(AssessmentOutcome::Missing);
        }
        if let Some((stored_hash, resource_id)) =
            journal_entry(&mut transaction, project_id, OPERATION_PUT_ASSESSMENT, request_id).await?
        {
            transaction.rollback().await?;
            if stored_hash != request_hash {
                return Ok(AssessmentOutcome::Conflict);
            }
            let Some(assessment_id) = resource_id else {
                return Ok(AssessmentOutcome::Missing);
            };
            let mut connection = self.pool().acquire().await?;
            return Ok(match assessment_by_id(&mut connection, assessment_id).await? {
                Some(record) if record.run_id == run_id => AssessmentOutcome::Existing(record),
                Some(_) => AssessmentOutcome::Conflict,
                None => AssessmentOutcome::Missing,
            });
        }
        if let Some(candidate_id) = candidate_id {
            let owned: Option<i64> =
                sqlx::query_scalar("SELECT id FROM run_candidates WHERE run_id = $1 AND id = $2")
                    .bind(run_id)
                    .bind(candidate_id)
                    .fetch_optional(&mut *transaction)
                    .await?;
            if owned.is_none() {
                transaction.rollback().await?;
                return Ok(AssessmentOutcome::Missing);
            }
        }
        let existing = sqlx::query(&format!(
            "SELECT {ASSESSMENT_COLUMNS} FROM run_process_assessments WHERE run_id = $1 AND process_key = $2 FOR UPDATE"
        ))
        .bind(run_id)
        .bind(process_key)
        .fetch_optional(&mut *transaction)
        .await?;
        let record = match existing {
            Some(row) => {
                let current = assessment_from_row(row);
                if revision != Some(current.revision) {
                    transaction.rollback().await?;
                    return Ok(AssessmentOutcome::RevisionConflict);
                }
                let updated = sqlx::query(&format!(
                    "UPDATE run_process_assessments SET candidate_id = $3, state = $4, note = $5, revision = revision + 1, updated_at = now() WHERE run_id = $1 AND process_key = $2 RETURNING {ASSESSMENT_COLUMNS}"
                ))
                .bind(run_id)
                .bind(process_key)
                .bind(candidate_id)
                .bind(state)
                .bind(note)
                .fetch_one(&mut *transaction)
                .await?;
                assessment_from_row(updated)
            }
            None => {
                if revision.is_some() {
                    transaction.rollback().await?;
                    return Ok(AssessmentOutcome::RevisionConflict);
                }
                let inserted = sqlx::query(&format!(
                    "INSERT INTO run_process_assessments (run_id, candidate_id, process_key, state, note) VALUES ($1, $2, $3, $4, $5) RETURNING {ASSESSMENT_COLUMNS}"
                ))
                .bind(run_id)
                .bind(candidate_id)
                .bind(process_key)
                .bind(state)
                .bind(note)
                .fetch_one(&mut *transaction)
                .await?;
                assessment_from_row(inserted)
            }
        };
        append_event(
            &mut transaction,
            run_id,
            "run.assessment_updated",
            None,
            None,
            None,
            Some(&json!({
                "assessmentId": record.id,
                "processKey": record.process_key,
                "state": record.state,
                "revision": record.revision,
            })),
        )
        .await?;
        record_request(
            &mut transaction,
            project_id,
            OPERATION_PUT_ASSESSMENT,
            request_id,
            request_hash,
            Some(record.id),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(AssessmentOutcome::Saved(record))
    }

    pub async fn run_report(&self, project_id: &str, run_id: i64, execution_id: Option<i64>) -> Result<ReportOutcome, sqlx::Error> {
        // All report data must come from the same committed snapshot, including
        // the evidence later saved inside the immutable archive JSON.
        let mut snapshot = self.pool().begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *snapshot)
            .await?;
        let run = sqlx::query("SELECT id, objective FROM runs WHERE id = $1 AND project_id = $2")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(&mut *snapshot)
            .await?;
        let Some(run) = run else {
            return Ok(ReportOutcome::Missing);
        };
        let objective: String = run.get("objective");
        let execution = sqlx::query(
            "SELECT e.id, e.status, e.result_kind, e.failure_code, e.adapter, e.adapter_version, e.engine_release_id, e.profile_version_id,
             (e.request_spec_json->>'externalSnapshotId')::bigint AS external_snapshot_id,
             ARRAY(SELECT source_id FROM execution_sources WHERE execution_id = e.id ORDER BY source_id) AS source_ids,
             (SELECT evt.payload_json FROM run_events evt WHERE evt.run_id = e.run_id AND evt.kind = 'execution.finished'
                AND evt.payload_json->>'executionId' = e.id::text ORDER BY evt.sequence DESC LIMIT 1) AS details
             FROM run_executions e WHERE e.run_id = $1 AND ($2::bigint IS NULL OR e.id = $2) ORDER BY e.id DESC LIMIT 1",
        )
        .bind(run_id).bind(execution_id).fetch_optional(&mut *snapshot).await?;
        let Some(execution) = execution else {
            return Ok(if execution_id.is_some() { ReportOutcome::Missing } else { ReportOutcome::Unconfirmed });
        };
        let execution = ReportExecution {
            id: execution.get("id"), status: execution.get("status"), result_kind: execution.get("result_kind"),
            failure_code: execution.get("failure_code"), adapter: execution.get("adapter"), adapter_version: execution.get("adapter_version"),
            engine_release_id: execution.get("engine_release_id"), profile_version_id: execution.get("profile_version_id"),
            external_snapshot_id: execution.get("external_snapshot_id"), source_ids: execution.get("source_ids"),
            details: execution.get("details"),
        };
        if !matches!(execution.status.as_str(), "succeeded" | "cancelled" | "failed") {
            return Ok(ReportOutcome::Unconfirmed);
        }
        let outcome_only = execution.result_kind.as_deref() != Some("findings_proposed");
        let findings = sqlx::query(&format!(
            "SELECT {FINDING_COLUMNS} {FINDING_FROM} WHERE f.run_id = $1 AND f.execution_id = $2 ORDER BY f.id"
        ))
        .bind(run_id)
        .bind(execution.id)
        .fetch_all(&mut *snapshot)
        .await?
        .into_iter()
        .map(finding_from_row)
        .collect::<Vec<_>>();
        let allowed_partial = execution.result_kind.as_deref() == Some("insufficient_evidence")
            && findings.iter().all(|item| matches!(item.impact_state.as_str(), "unknown" | "not_examined"));
        if (outcome_only && !findings.is_empty() && !allowed_partial) || (!outcome_only &&
            (findings.is_empty() || findings.iter().any(|item| item.review_state != "confirmed"))) {
            return Ok(ReportOutcome::Unconfirmed);
        }
        let candidates = sqlx::query(&format!(
            "SELECT {CANDIDATE_COLUMNS} FROM run_candidates WHERE run_id = $1 ORDER BY id"
        ))
        .bind(run_id)
        .fetch_all(&mut *snapshot)
        .await?
        .into_iter()
        .map(candidate_from_row)
        .collect();
        let assessments = sqlx::query(&format!(
            "SELECT {ASSESSMENT_COLUMNS} FROM run_process_assessments WHERE run_id = $1 ORDER BY id"
        ))
        .bind(run_id)
        .fetch_all(&mut *snapshot)
        .await?
        .into_iter()
        .map(assessment_from_row)
        .collect();
        let sequences: Vec<i32> = findings.iter().flat_map(|finding| finding.evidence_sequences.iter().copied()).collect();
        let evidence = sqlx::query(&format!(
            "SELECT {EVENT_COLUMNS} {EVENT_FROM} WHERE e.run_id = $1 AND e.kind = 'run.evidence_added' AND e.sequence = ANY($2) ORDER BY e.sequence"
        ))
        .bind(run_id)
        .bind(&sequences)
        .fetch_all(&mut *snapshot)
        .await?
        .into_iter()
        .map(event_from_row)
        .collect();
        let external_evidence = sqlx::query(&format!(
            "SELECT {EXTERNAL_COLUMNS} FROM run_external_evidence e JOIN knowledge_snapshots s ON s.id = e.snapshot_id WHERE e.run_id = $1 AND EXISTS
             (SELECT 1 FROM execution_external_evidence x WHERE x.run_id = e.run_id AND x.evidence_id = e.id AND x.execution_id = $2)
             ORDER BY e.id"
        ))
        .bind(run_id)
        .bind(execution.id)
        .fetch_all(&mut *snapshot)
        .await?
        .into_iter()
        .map(external_from_row)
        .collect();
        let unlinked_sources = sqlx::query(
            "SELECT s.id, s.name, s.imported_at FROM local_sources s JOIN execution_sources pinned ON pinned.source_id = s.id
             WHERE s.project_id = $1 AND pinned.execution_id = $2 AND NOT EXISTS
             (SELECT 1 FROM run_events e WHERE e.run_id = $3 AND e.kind = 'run.evidence_added' AND e.source_id = s.id AND e.sequence = ANY($4))
             ORDER BY s.id DESC",
        )
        .bind(project_id)
        .bind(execution.id)
        .bind(run_id)
        .bind(&sequences)
        .fetch_all(&mut *snapshot)
        .await?
        .into_iter()
        .map(|row| SourceRecord {
            id: row.get("id"),
            name: row.get("name"),
            imported_at: row.get("imported_at"),
        })
        .collect();
        snapshot.commit().await?;
        Ok(ReportOutcome::Ready(ReportRecord {
            execution,
            outcome_only,
            run_id,
            objective,
            findings,
            evidence,
            candidates,
            assessments,
            external_evidence,
            unlinked_sources,
        }))
    }
}

async fn references_resolved(
    transaction: &mut Transaction<'_, Postgres>,
    project_id: &str,
    engine_release_id: Option<i64>,
    profile_version_id: Option<i64>,
    knowledge_connection_id: Option<i64>,
) -> Result<bool, sqlx::Error> {
    if let Some(release_id) = engine_release_id {
        let found: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM engine_releases r JOIN engines e ON e.id = r.engine_id WHERE r.id = $1 AND e.project_id = $2 AND NOT r.stage_pending)",
        )
        .bind(release_id)
        .bind(project_id)
        .fetch_one(&mut **transaction)
        .await?;
        if !found {
            return Ok(false);
        }
    }
    if let Some(version_id) = profile_version_id {
        let found: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM profile_versions v JOIN profiles p ON p.id = v.profile_id WHERE v.id = $1 AND p.project_id = $2)",
        )
        .bind(version_id)
        .bind(project_id)
        .fetch_one(&mut **transaction)
        .await?;
        if !found {
            return Ok(false);
        }
    }
    if let Some(connection_id) = knowledge_connection_id {
        let found: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM knowledge_connections WHERE id = $1 AND project_id = $2)",
        )
        .bind(connection_id)
        .bind(project_id)
        .fetch_one(&mut **transaction)
        .await?;
        if !found {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn context_record(
    connection: &mut sqlx::PgConnection,
    run_id: i64,
) -> Result<Option<ContextRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {CONTEXT_COLUMNS} FROM run_contexts WHERE run_id = $1"
    ))
    .bind(run_id)
    .fetch_optional(connection)
    .await?;
    Ok(row.map(context_from_row))
}

async fn candidate_record(
    connection: &mut sqlx::PgConnection,
    run_id: i64,
    candidate_id: i64,
) -> Result<Option<CandidateRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {CANDIDATE_COLUMNS} FROM run_candidates WHERE run_id = $1 AND id = $2"
    ))
    .bind(run_id)
    .bind(candidate_id)
    .fetch_optional(connection)
    .await?;
    Ok(row.map(candidate_from_row))
}

async fn assessment_by_id(
    connection: &mut sqlx::PgConnection,
    assessment_id: i64,
) -> Result<Option<AssessmentRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {ASSESSMENT_COLUMNS} FROM run_process_assessments WHERE id = $1"
    ))
    .bind(assessment_id)
    .fetch_optional(connection)
    .await?;
    Ok(row.map(assessment_from_row))
}

async fn journal_entry(
    transaction: &mut Transaction<'_, Postgres>,
    project_id: &str,
    operation: &str,
    request_id: &str,
) -> Result<Option<(String, Option<i64>)>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT request_hash, resource_id FROM request_journal WHERE subject_id = $1 AND project_id = $2 AND operation = $3 AND request_id = $4",
    )
    .bind(crate::identity::subject())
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
    project_id: &str,
    operation: &str,
    request_id: &str,
    request_hash: &str,
    resource_id: Option<i64>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO request_journal (subject_id, project_id, operation, request_id, request_hash, resource_id) VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(crate::identity::subject())
    .bind(project_id)
    .bind(operation)
    .bind(request_id)
    .bind(request_hash)
    .bind(resource_id)
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

fn context_from_row(row: PgRow) -> ContextRecord {
    ContextRecord {
        run_id: row.get("run_id"),
        project_id: row.get("project_id"),
        engine_release_id: row.get("engine_release_id"),
        profile_version_id: row.get("profile_version_id"),
        knowledge_connection_id: row.get("knowledge_connection_id"),
        created_at: row.get("created_at"),
    }
}

fn candidate_from_row(row: PgRow) -> CandidateRecord {
    CandidateRecord {
        id: row.get("id"),
        run_id: row.get("run_id"),
        kind: row.get("kind"),
        target: row.get("target_json"),
        impact_state: row.get("impact_state"),
        rationale: row.get("rationale"),
        revision: row.get("revision"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

fn assessment_from_row(row: PgRow) -> AssessmentRecord {
    AssessmentRecord {
        id: row.get("id"),
        run_id: row.get("run_id"),
        candidate_id: row.get("candidate_id"),
        process_key: row.get("process_key"),
        state: row.get("state"),
        note: row.get("note"),
        revision: row.get("revision"),
        updated_at: row.get("updated_at"),
    }
}

fn external_from_row(row: PgRow) -> ExternalEvidenceRecord {
    ExternalEvidenceRecord {
        id: row.get("id"),
        run_id: row.get("run_id"),
        snapshot_id: row.get("snapshot_id"),
        locator: row.get("locator"),
        excerpt: row.get("excerpt"),
        snapshot_key: row.get("snapshot_key"),
        verified_source_id: row.get("verified_source_id"),
        content_hash: row.get("content_hash"),
        created_at: row.get("created_at"),
    }
}
