use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::store::{CaseRecord, CaseVersionRecord, EvalRunRecord, ResultRecord};

pub fn timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[derive(Serialize)]
pub struct EvalCaseBody {
    pub id: i64,
    #[serde(rename = "projectId")]
    pub project_id: String,
    pub key: String,
    #[serde(rename = "latestVersionId")]
    pub latest_version_id: Option<i64>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

impl From<CaseRecord> for EvalCaseBody {
    fn from(record: CaseRecord) -> Self {
        Self {
            id: record.id,
            project_id: record.project_id,
            key: record.key,
            latest_version_id: record.latest_version_id,
            created_at: timestamp(record.created_at),
        }
    }
}

#[derive(Serialize)]
pub struct EvalCaseVersionBody {
    pub id: i64,
    #[serde(rename = "caseId")]
    pub case_id: i64,
    #[serde(rename = "versionNo")]
    pub version_no: i32,
    pub objective: String,
    pub expected: Value,
    #[serde(rename = "contentHash")]
    pub content_hash: String,
    #[serde(rename = "publishedAt")]
    pub published_at: String,
}

impl From<CaseVersionRecord> for EvalCaseVersionBody {
    fn from(record: CaseVersionRecord) -> Self {
        Self {
            id: record.id,
            case_id: record.case_id,
            version_no: record.version_no,
            objective: record.objective,
            expected: record.expected,
            content_hash: record.content_hash,
            published_at: timestamp(record.published_at),
        }
    }
}

#[derive(Serialize)]
pub struct EvalRunBody {
    #[serde(rename = "caseVersionIds")]
    pub case_version_ids: Vec<i64>,
    #[serde(rename = "sourceMode")]
    pub source_mode: String,
    #[serde(rename = "sourceIds")]
    pub source_ids: Vec<i64>,
    pub id: i64,
    #[serde(rename = "projectId")]
    pub project_id: String,
    #[serde(rename = "baselineReleaseId")]
    pub baseline_release_id: i64,
    #[serde(rename = "comparisonReleaseId")]
    pub comparison_release_id: i64,
    #[serde(rename = "runtimeProfile")]
    pub runtime_profile: String,
    pub state: String,
    #[serde(rename = "failureCode")]
    pub failure_code: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "finishedAt")]
    pub finished_at: Option<String>,
}

impl From<EvalRunRecord> for EvalRunBody {
    fn from(record: EvalRunRecord) -> Self {
        Self {
            case_version_ids: record.case_version_ids,
            source_mode: record.source_mode,
            source_ids: record.source_ids,
            id: record.id,
            project_id: record.project_id,
            baseline_release_id: record.baseline_release_id,
            comparison_release_id: record.comparison_release_id,
            runtime_profile: record.runtime_profile,
            state: record.state,
            failure_code: record.failure_code,
            created_at: timestamp(record.created_at),
            finished_at: record.finished_at.map(timestamp),
        }
    }
}

#[derive(Serialize)]
pub struct EvalResultBody {
    pub id: i64,
    #[serde(rename = "evalRunId")]
    pub eval_run_id: i64,
    #[serde(rename = "caseVersionId")]
    pub case_version_id: i64,
    pub side: String,
    pub status: String,
    pub detail: Value,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

impl From<ResultRecord> for EvalResultBody {
    fn from(record: ResultRecord) -> Self {
        Self {
            id: record.id,
            eval_run_id: record.eval_run_id,
            case_version_id: record.case_version_id,
            side: record.side,
            status: record.status,
            detail: record.detail,
            created_at: timestamp(record.created_at),
        }
    }
}

#[derive(Serialize)]
pub struct EvalRunDetailBody {
    #[serde(rename = "evalRun")]
    pub eval_run: EvalRunBody,
    pub results: Vec<EvalResultBody>,
}

#[derive(Deserialize)]
pub struct CreateEvalCaseRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub key: String,
}

#[derive(Deserialize)]
pub struct CreateEvalCaseVersionRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub objective: String,
    pub expected: Value,
}

#[derive(Deserialize)]
pub struct CreateEvalRunRequest {
    #[serde(rename = "sourceMode")]
    pub source_mode: Option<String>,
    #[serde(rename = "sourceIds")]
    pub source_ids: Option<Vec<i64>>,
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "baselineReleaseId")]
    pub baseline_release_id: i64,
    #[serde(rename = "comparisonReleaseId")]
    pub comparison_release_id: i64,
    #[serde(rename = "runtimeProfile")]
    pub runtime_profile: String,
    #[serde(rename = "caseVersionIds", default)]
    pub case_version_ids: Vec<i64>,
}

#[derive(Deserialize)]
pub struct ReplayEvalRunRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eval_run_request_defaults_case_versions() {
        let request: CreateEvalRunRequest = serde_json::from_str(
            r#"{"requestId":"r-1","baselineReleaseId":3,"comparisonReleaseId":4,"runtimeProfile":"codex"}"#,
        )
        .expect("body");
        assert!(request.case_version_ids.is_empty());
        let explicit: CreateEvalRunRequest = serde_json::from_str(
            r#"{"requestId":"r-1","baselineReleaseId":3,"comparisonReleaseId":4,"runtimeProfile":"codex","caseVersionIds":[7,8]}"#,
        )
        .expect("body");
        assert_eq!(explicit.case_version_ids, vec![7, 8]);
    }
}
