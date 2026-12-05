use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

use super::store::{ConnectionRecord, EvidenceRecord, SnapshotRecord, SubmissionRecord};

pub fn timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[derive(Serialize)]
pub struct ConnectionBody {
    pub id: i64,
    #[serde(rename = "projectId")]
    pub project_id: String,
    pub kind: String,
    #[serde(rename = "refKey")]
    pub ref_key: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
    pub state: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

impl From<ConnectionRecord> for ConnectionBody {
    fn from(record: ConnectionRecord) -> Self {
        Self {
            id: record.id,
            project_id: record.project_id,
            kind: record.kind,
            ref_key: record.ref_key,
            display_name: record.display_name,
            state: record.state,
            created_at: timestamp(record.created_at),
            updated_at: timestamp(record.updated_at),
        }
    }
}

#[derive(Serialize)]
pub struct SnapshotBody {
    pub id: i64,
    #[serde(rename = "connectionId")]
    pub connection_id: i64,
    #[serde(rename = "snapshotKey")]
    pub snapshot_key: String,
    #[serde(rename = "capturedAt")]
    pub captured_at: String,
}

impl From<SnapshotRecord> for SnapshotBody {
    fn from(record: SnapshotRecord) -> Self {
        Self {
            id: record.id,
            connection_id: record.connection_id,
            snapshot_key: record.snapshot_key,
            captured_at: timestamp(record.captured_at),
        }
    }
}

#[derive(Serialize)]
pub struct EvidenceBody {
    pub id: i64,
    #[serde(rename = "runId")]
    pub run_id: i64,
    #[serde(rename = "snapshotId")]
    pub snapshot_id: i64,
    pub locator: String,
    pub excerpt: String,
    #[serde(rename = "verifiedSourceId")]
    pub verified_source_id: Option<String>,
    #[serde(rename = "contentHash")]
    pub content_hash: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

impl From<EvidenceRecord> for EvidenceBody {
    fn from(record: EvidenceRecord) -> Self {
        Self {
            id: record.id,
            run_id: record.run_id,
            snapshot_id: record.snapshot_id,
            locator: record.locator,
            excerpt: record.excerpt,
            verified_source_id: record.verified_source_id,
            content_hash: record.content_hash,
            created_at: timestamp(record.created_at),
        }
    }
}

#[derive(Serialize)]
pub struct SubmissionBody {
    pub id: i64,
    #[serde(rename = "projectId")]
    pub project_id: String,
    #[serde(rename = "runId")]
    pub run_id: Option<i64>,
    pub state: String,
    pub reason: String,
    #[serde(rename = "decisionComment")]
    pub decision_comment: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "decidedAt")]
    pub decided_at: Option<String>,
}

impl From<SubmissionRecord> for SubmissionBody {
    fn from(record: SubmissionRecord) -> Self {
        Self {
            id: record.id,
            project_id: record.project_id,
            run_id: record.run_id,
            state: record.state,
            reason: record.reason,
            decision_comment: record.decision_comment,
            created_at: timestamp(record.created_at),
            decided_at: record.decided_at.map(timestamp),
        }
    }
}

#[derive(Deserialize)]
pub struct CreateConnectionRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub kind: String,
    #[serde(rename = "refKey")]
    pub ref_key: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
}

#[derive(Deserialize)]
pub struct CreateSnapshotRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "snapshotKey")]
    pub snapshot_key: String,
}

#[derive(Deserialize)]
pub struct AddEvidenceRequest {
    #[serde(rename = "snapshotId")]
    pub snapshot_id: i64,
    pub locator: String,
    pub excerpt: String,
    pub verification: Option<EvidenceVerification>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceVerification {
    pub connection_id: i64,
    pub source_id: String,
    pub lookup: EvidenceLookup,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EvidenceLookup {
    Search { query: String },
    Graph { trace: super::graph::TraceRequest },
}


#[derive(Deserialize)]
pub struct CreateSubmissionRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "runId")]
    pub run_id: Option<i64>,
    pub reason: String,
}

#[derive(Deserialize)]
pub struct DecideSubmissionRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub decision: String,
    pub comment: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_fields_default_to_none() {
        let submission: CreateSubmissionRequest =
            serde_json::from_str(r#"{"requestId":"s-1","reason":"理由"}"#).expect("submission");
        assert_eq!(submission.run_id, None);
        let linked: CreateSubmissionRequest =
            serde_json::from_str(r#"{"requestId":"s-1","reason":"理由","runId":7}"#).expect("linked");
        assert_eq!(linked.run_id, Some(7));
        let decision: DecideSubmissionRequest =
            serde_json::from_str(r#"{"requestId":"d-1","decision":"approved"}"#).expect("decision");
        assert_eq!(decision.comment, None);
        let commented: DecideSubmissionRequest =
            serde_json::from_str(r#"{"requestId":"d-1","decision":"returned","comment":"差戻し"}"#).expect("comment");
        assert_eq!(commented.comment.as_deref(), Some("差戻し"));
    }
}
