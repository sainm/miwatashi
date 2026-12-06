use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};

use super::store::append_event;
use super::Store;

const OPERATION_CREATE_ARCHIVE: &str = "runs.archives.create";
const OPERATION_CREATE_SUBMISSION: &str = "runs.reviews.submit";
const OPERATION_DECIDE_SUBMISSION: &str = "runs.reviews.decide";

const ARCHIVE_COLUMNS: &str =
    "id, run_id, revision, report_json, content_hash, archived_by, archived_at";
const SUBMISSION_COLUMNS: &str = "s.id, s.run_id, s.archive_id, s.request_id, s.reason, s.state, s.submitted_by, s.reviewer_id, s.decision_comment, s.created_at, s.decided_at";
const SUBMISSION_RETURN: &str = "id, run_id, archive_id, request_id, reason, state, submitted_by, reviewer_id, decision_comment, created_at, decided_at";
const OPEN_REVIEW_INDEX: &str = "one_open_review_per_archive";
const SUBMISSION_REQUEST_UNIQUE: &str = "run_review_submissions_run_id_request_id_key";

pub struct ArchiveRecord {
    pub id: i64,
    pub run_id: i64,
    pub revision: i32,
    pub report: Value,
    pub content_hash: String,
    pub archived_by: String,
    pub archived_at: DateTime<Utc>,
}

pub struct SubmissionRecord {
    pub id: i64,
    pub run_id: i64,
    pub archive_id: i64,
    pub reason: String,
    pub state: String,
    pub submitted_by: String,
    pub reviewer_id: Option<String>,
    pub decision_comment: Option<String>,
    pub created_at: DateTime<Utc>,
    pub decided_at: Option<DateTime<Utc>>,
}

pub enum ArchiveOutcome {
    Created(ArchiveRecord),
    Existing(ArchiveRecord),
    Conflict,
    RevisionConflict,
    ExecutionChanged,
    Missing,
}

pub enum SubmissionOutcome {
    Created(SubmissionRecord),
    Existing(SubmissionRecord),
    Conflict,
    Open,
    Ineligible,
    Missing,
}

pub enum DecisionOutcome {
    Decided(SubmissionRecord),
    Existing(SubmissionRecord),
    Conflict,
    Missing,
    InvalidTransition,
    IncompleteEvidence,
}

impl Store {
    pub async fn list_archives(
        &self,
        project_id: &str,
        run_id: i64,
    ) -> Result<Option<Vec<ArchiveRecord>>, sqlx::Error> {
        let exists = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(self.pool())
            .await?;
        if exists.is_none() {
            return Ok(None);
        }
        let rows = sqlx::query(&format!(
            "SELECT {ARCHIVE_COLUMNS} FROM run_archives WHERE run_id = $1 ORDER BY revision"
        ))
        .bind(run_id)
        .fetch_all(self.pool())
        .await?;
        Ok(Some(rows.into_iter().map(archive_from_row).collect()))
    }

    pub async fn replay_archive(
        &self, project_id: &str, run_id: i64, request_id: &str, request_hash: &str,
    ) -> Result<Option<ArchiveOutcome>, sqlx::Error> {
        let mut tx = self.pool().begin().await?;
        let entry = journal_entry(&mut tx, project_id, OPERATION_CREATE_ARCHIVE, request_id).await?;
        let Some((stored_hash, archive_id)) = entry else { return Ok(None); };
        if stored_hash != request_hash { return Ok(Some(ArchiveOutcome::Conflict)); }
        let Some(id) = archive_id else { return Ok(Some(ArchiveOutcome::Conflict)); };
        let archive = archive_record(&mut tx, run_id, id).await?;
        Ok(Some(archive.map(ArchiveOutcome::Existing).unwrap_or(ArchiveOutcome::Conflict)))
    }

    pub async fn create_archive(
        &self,
        project_id: &str,
        run_id: i64,
        request_id: &str,
        request_hash: &str,
        revision: Option<i32>,
        report: &Value,
        content_hash: &str,
    ) -> Result<ArchiveOutcome, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let locked = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2 FOR UPDATE")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(&mut *transaction)
            .await?;
        if locked.is_none() {
            transaction.rollback().await?;
            return Ok(ArchiveOutcome::Missing);
        }
        if let Some((stored_hash, resource_id)) =
            journal_entry(&mut transaction, project_id, OPERATION_CREATE_ARCHIVE, request_id).await?
        {
            transaction.rollback().await?;
            if stored_hash != request_hash {
                return Ok(ArchiveOutcome::Conflict);
            }
            let Some(archive_id) = resource_id else {
                return Ok(ArchiveOutcome::Conflict);
            };
            let mut connection = self.pool().acquire().await?;
            return Ok(match archive_record(&mut connection, run_id, archive_id).await? {
                Some(record) => ArchiveOutcome::Existing(record),
                None => ArchiveOutcome::Conflict,
            });
        }
        let execution: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM run_executions WHERE run_id = $1 ORDER BY id DESC LIMIT 1",
        ).bind(run_id).fetch_optional(&mut *transaction).await?;
        if execution.is_none() || execution != report["execution"]["id"].as_i64() {
            return Ok(ArchiveOutcome::ExecutionChanged);
        }
        let next_revision: i32 =
            sqlx::query_scalar("SELECT COALESCE(MAX(revision), 0) + 1 FROM run_archives WHERE run_id = $1")
                .bind(run_id)
                .fetch_one(&mut *transaction)
                .await?;
        if let Some(expected) = revision {
            if expected != next_revision {
                transaction.rollback().await?;
                return Ok(ArchiveOutcome::RevisionConflict);
            }
        }
        let row = sqlx::query(&format!(
            "INSERT INTO run_archives (run_id, revision, report_json, content_hash, archived_by) VALUES ($1, $2, $3, $4, $5) RETURNING {ARCHIVE_COLUMNS}"
        ))
        .bind(run_id)
        .bind(next_revision)
        .bind(report)
        .bind(content_hash)
        .bind(crate::identity::subject())
        .fetch_one(&mut *transaction)
        .await?;
        let record = archive_from_row(row);
        append_event(
            &mut transaction,
            run_id,
            "run.archived",
            None,
            None,
            None,
            Some(&json!({
                "archiveId": record.id,
                "revision": record.revision,
                "contentHash": record.content_hash,
            })),
        )
        .await?;
        record_request(
            &mut transaction,
            project_id,
            OPERATION_CREATE_ARCHIVE,
            request_id,
            request_hash,
            Some(record.id),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(ArchiveOutcome::Created(record))
    }

    pub async fn list_review_submissions(
        &self,
        project_id: &str,
        state: Option<&str>,
    ) -> Result<Vec<SubmissionRecord>, sqlx::Error> {
        let rows = match state {
            Some(state) => {
                sqlx::query(&format!(
                    "SELECT {SUBMISSION_COLUMNS} FROM run_review_submissions s JOIN runs r ON r.id = s.run_id WHERE r.project_id = $1 AND s.state = $2 ORDER BY s.id DESC"
                ))
                .bind(project_id)
                .bind(state)
                .fetch_all(self.pool())
                .await?
            }
            None => {
                sqlx::query(&format!(
                    "SELECT {SUBMISSION_COLUMNS} FROM run_review_submissions s JOIN runs r ON r.id = s.run_id WHERE r.project_id = $1 ORDER BY s.id DESC"
                ))
                .bind(project_id)
                .fetch_all(self.pool())
                .await?
            }
        };
        Ok(rows.into_iter().map(submission_from_row).collect())
    }

    pub async fn create_review_submission(
        &self,
        project_id: &str,
        run_id: i64,
        request_id: &str,
        request_hash: &str,
        archive_id: i64,
        reason: &str,
    ) -> Result<SubmissionOutcome, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        let locked = sqlx::query("SELECT id FROM runs WHERE id = $1 AND project_id = $2 FOR UPDATE")
            .bind(run_id)
            .bind(project_id)
            .fetch_optional(&mut *transaction)
            .await?;
        if locked.is_none() {
            transaction.rollback().await?;
            return Ok(SubmissionOutcome::Missing);
        }
        if let Some((stored_hash, resource_id)) =
            journal_entry(&mut transaction, project_id, OPERATION_CREATE_SUBMISSION, request_id).await?
        {
            transaction.rollback().await?;
            if stored_hash != request_hash {
                return Ok(SubmissionOutcome::Conflict);
            }
            let Some(submission_id) = resource_id else {
                return Ok(SubmissionOutcome::Conflict);
            };
            let mut connection = self.pool().acquire().await?;
            return Ok(match submission_record(&mut connection, submission_id).await? {
                Some(record) => SubmissionOutcome::Existing(record),
                None => SubmissionOutcome::Conflict,
            });
        }
        let archive: Option<Value> = sqlx::query_scalar("SELECT report_json FROM run_archives WHERE id = $1 AND run_id = $2")
            .bind(archive_id)
            .bind(run_id)
            .fetch_optional(&mut *transaction)
            .await?;
        let Some(archive) = archive else {
            transaction.rollback().await?;
            return Ok(SubmissionOutcome::Missing);
        };
        if !has_archived_evidence(&archive, run_id) {
            return Ok(SubmissionOutcome::Ineligible);
        }
        let open: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM run_review_submissions WHERE archive_id = $1 AND state IN ('submitted', 'approved'))",
        )
        .bind(archive_id)
        .fetch_one(&mut *transaction)
        .await?;
        if open {
            transaction.rollback().await?;
            return Ok(SubmissionOutcome::Open);
        }
        let inserted = sqlx::query(&format!(
            "INSERT INTO run_review_submissions (run_id, archive_id, request_id, reason, state, submitted_by) VALUES ($1, $2, $3, $4, 'submitted', $5) RETURNING {SUBMISSION_RETURN}"
        ))
        .bind(run_id)
        .bind(archive_id)
        .bind(request_id)
        .bind(reason)
        .bind(crate::identity::subject())
        .fetch_one(&mut *transaction)
        .await;
        let row = match inserted {
            Ok(row) => row,
            Err(sqlx::Error::Database(error)) if error.constraint() == Some(OPEN_REVIEW_INDEX) => {
                transaction.rollback().await?;
                return Ok(SubmissionOutcome::Open);
            }
            Err(sqlx::Error::Database(error)) if error.constraint() == Some(SUBMISSION_REQUEST_UNIQUE) => {
                transaction.rollback().await?;
                return Ok(SubmissionOutcome::Conflict);
            }
            Err(error) => return Err(error),
        };
        let record = submission_from_row(row);
        append_event(
            &mut transaction,
            run_id,
            "run.review_submitted",
            None,
            None,
            None,
            Some(&json!({
                "submissionId": record.id,
                "archiveId": record.archive_id,
                "state": record.state,
            })),
        )
        .await?;
        record_request(
            &mut transaction,
            project_id,
            OPERATION_CREATE_SUBMISSION,
            request_id,
            request_hash,
            Some(record.id),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(SubmissionOutcome::Created(record))
    }

    pub async fn decide_review_submission(
        &self,
        project_id: &str,
        run_id: i64,
        submission_id: i64,
        request_id: &str,
        request_hash: &str,
        decision: &str,
        comment: Option<&str>,
    ) -> Result<DecisionOutcome, sqlx::Error> {
        let mut transaction = self.pool().begin().await?;
        if let Some((stored_hash, resource_id)) =
            journal_entry(&mut transaction, project_id, OPERATION_DECIDE_SUBMISSION, request_id).await?
        {
            transaction.rollback().await?;
            if stored_hash != request_hash {
                return Ok(DecisionOutcome::Conflict);
            }
            let Some(recorded_id) = resource_id else {
                return Ok(DecisionOutcome::Missing);
            };
            let mut connection = self.pool().acquire().await?;
            return Ok(match submission_record(&mut connection, recorded_id).await? {
                Some(record) => DecisionOutcome::Existing(record),
                None => DecisionOutcome::Missing,
            });
        }
        let locked = sqlx::query(&format!(
            "SELECT {SUBMISSION_COLUMNS} FROM run_review_submissions s JOIN runs r ON r.id = s.run_id WHERE s.id = $1 AND s.run_id = $2 AND r.project_id = $3 FOR UPDATE OF s"
        ))
        .bind(submission_id)
        .bind(run_id)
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
        if decision == "approved" {
            let archived: Option<Value> = sqlx::query_scalar(
                "SELECT report_json FROM run_archives WHERE id = $1 AND run_id = $2"
            )
            .bind(current.archive_id)
            .bind(run_id)
            .fetch_optional(&mut *transaction)
            .await?;
            if !archived.as_ref().is_some_and(|report| has_archived_evidence(report, run_id)) {
                transaction.rollback().await?;
                return Ok(DecisionOutcome::IncompleteEvidence);
            }
        }
        let updated = sqlx::query(&format!(
            "UPDATE run_review_submissions SET state = $2, reviewer_id = $3, decision_comment = $4, decided_at = now() WHERE id = $1 AND state = 'submitted' RETURNING {SUBMISSION_RETURN}"
        ))
        .bind(submission_id)
        .bind(decision)
        .bind(crate::identity::subject())
        .bind(comment)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(row) = updated else {
            transaction.rollback().await?;
            return Ok(DecisionOutcome::InvalidTransition);
        };
        let record = submission_from_row(row);
        append_event(
            &mut transaction,
            run_id,
            "run.review_decided",
            None,
            None,
            None,
            Some(&json!({
                "submissionId": record.id,
                "archiveId": record.archive_id,
                "state": record.state,
            })),
        )
        .await?;
        record_request(
            &mut transaction,
            project_id,
            OPERATION_DECIDE_SUBMISSION,
            request_id,
            request_hash,
            Some(record.id),
        )
        .await?;
        transaction.commit().await?;
        self.signal();
        Ok(DecisionOutcome::Decided(record))
    }
}

/// Older archives may omit execution metadata, but every frozen finding must
/// name the same positive execution ID. Never infer a scope from live state.
fn report_execution_id(report: &Value, findings: &[Value]) -> Option<i64> {
    let id = if report["execution"].is_null() {
        findings.first()?["executionId"].as_i64()?
    } else {
        report["execution"]["id"].as_i64()?
    };
    (id > 0 && findings.iter().all(|finding| finding["executionId"].as_i64() == Some(id))).then_some(id)
}

fn has_archived_evidence(report: &Value, run_id: i64) -> bool {
    if report["runId"].as_i64() != Some(run_id) || report["outcomeOnly"] == true {
        return false;
    }
    let Some(findings) = report["findings"].as_array() else {
        return false;
    };
    if report_execution_id(report, findings).is_none() || findings.is_empty() {
        return false;
    }
    let positive = |value: &Value| value.as_i64().is_some_and(|id| id > 0);
    let text = |value: &Value| value.as_str().is_some_and(|value| !value.trim().is_empty());
    let saved: std::collections::HashSet<i64> = report["evidence"].as_array().into_iter().flatten()
        .filter(|event| {
            if event["kind"] != "run.evidence_added" || !text(&event["text"]) {
                return false;
            }
            let source = &event["source"];
            let external = &event["payload"];
            (positive(&source["id"]) && positive(&source["line"]) && text(&source["name"]))
                || (positive(&external["externalEvidenceId"]) && positive(&external["snapshotId"])
                    && text(&external["snapshotKey"]) && text(&external["verifiedSourceId"])
                    && text(&external["locator"]))
        })
        .filter_map(|event| event["sequence"].as_i64().filter(|sequence| *sequence > 0))
        .collect();
    findings.iter().all(|finding|
        finding["runId"].as_i64() == Some(run_id) && finding["reviewState"] == "confirmed"
            && finding["evidenceSequences"].as_array().is_some_and(|sequences|
                !sequences.is_empty()
                    && sequences.iter().all(|sequence| sequence.as_i64().is_some_and(|seq| saved.contains(&seq)))))
}

#[cfg(test)]
mod eligibility_tests {
    use super::*;

    fn example() -> Value {
        json!({
            "runId": 6, "execution": { "id": 9 }, "outcomeOnly": false,
            "findings": [{"runId":6, "executionId":9, "reviewState":"confirmed", "evidenceSequences":[4]}],
            "evidence": [{"sequence":4, "kind":"run.evidence_added", "text":"原文",
                          "source":{"id":101, "name":"design.md", "line":7}}]
        })
    }

    #[test]
    fn formal_review_requires_historical_quote_and_provenance() {
        let mut report = example();
        assert!(has_archived_evidence(&report, 6));
        assert!(!has_archived_evidence(&report, 7));
        report["evidence"][0]["text"] = json!("  ");
        assert!(!has_archived_evidence(&report, 6));
        let mut report = example();
        report["evidence"][0]["source"] = Value::Null;
        assert!(!has_archived_evidence(&report, 6));
        report["evidence"][0]["payload"] = json!({
            "externalEvidenceId":12, "snapshotId":7, "snapshotKey":"fixed-v1",
            "verifiedSourceId":"design.md", "locator":"design.md#L7"
        });
        assert!(has_archived_evidence(&report, 6));
        report["evidence"][0]["payload"]["verifiedSourceId"] = Value::Null;
        assert!(!has_archived_evidence(&report, 6));
    }

    #[test]
    fn formal_review_allows_complete_old_archive_but_refuses_empty_or_mixed_execution() {
        let mut report = example();
        let mut outcome = report.clone();
        outcome["outcomeOnly"] = json!(true);
        assert!(!has_archived_evidence(&outcome, 6));
        report.as_object_mut().unwrap().remove("execution");
        assert!(has_archived_evidence(&report, 6), "old archive with exact frozen citations");
        let mut mixed = report.clone();
        mixed["findings"].as_array_mut().unwrap().push(json!({
            "runId":6, "executionId":7, "reviewState":"confirmed", "evidenceSequences":[4]
        }));
        assert!(!has_archived_evidence(&mixed, 6));
        report["findings"][0]["evidenceSequences"] = json!([]);
        assert!(!has_archived_evidence(&report, 6));
        let mut missing = example();
        missing["findings"][0]["executionId"] = Value::Null;
        assert!(!has_archived_evidence(&missing, 6));
        missing = example();
        missing["findings"][0]["reviewState"] = json!("draft");
        assert!(!has_archived_evidence(&missing, 6));
    }
}

async fn archive_record(
    connection: &mut sqlx::PgConnection,
    run_id: i64,
    archive_id: i64,
) -> Result<Option<ArchiveRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {ARCHIVE_COLUMNS} FROM run_archives WHERE id = $1 AND run_id = $2"
    ))
    .bind(archive_id)
    .bind(run_id)
    .fetch_optional(connection)
    .await?;
    Ok(row.map(archive_from_row))
}

async fn submission_record(
    connection: &mut sqlx::PgConnection,
    submission_id: i64,
) -> Result<Option<SubmissionRecord>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "SELECT {SUBMISSION_COLUMNS} FROM run_review_submissions s WHERE s.id = $1"
    ))
    .bind(submission_id)
    .fetch_optional(connection)
    .await?;
    Ok(row.map(submission_from_row))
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

fn archive_from_row(row: PgRow) -> ArchiveRecord {
    ArchiveRecord {
        id: row.get("id"),
        run_id: row.get("run_id"),
        revision: row.get("revision"),
        report: row.get("report_json"),
        content_hash: row.get("content_hash"),
        archived_by: row.get("archived_by"),
        archived_at: row.get("archived_at"),
    }
}

fn submission_from_row(row: PgRow) -> SubmissionRecord {
    SubmissionRecord {
        id: row.get("id"),
        run_id: row.get("run_id"),
        archive_id: row.get("archive_id"),
        reason: row.get("reason"),
        state: row.get("state"),
        submitted_by: row.get("submitted_by"),
        reviewer_id: row.get("reviewer_id"),
        decision_comment: row.get("decision_comment"),
        created_at: row.get("created_at"),
        decided_at: row.get("decided_at"),
    }
}
