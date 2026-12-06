use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::store::{
    AssetRecord, AssetReleaseRecord, AssetSuggestionRecord, AssetTrialRecord, AssetValidationRecord,
};

pub fn timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn optional_timestamp(value: Option<DateTime<Utc>>) -> Option<String> {
    value.map(timestamp)
}

#[derive(Serialize)]
pub struct AssetBody {
    pub id: i64,
    #[serde(rename = "projectId")]
    pub project_id: String,
    pub kind: String,
    pub name: String,
    pub draft: Value,
    pub revision: i32,
    #[serde(rename = "latestReleaseId")]
    pub latest_release_id: Option<i64>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

impl From<AssetRecord> for AssetBody {
    fn from(record: AssetRecord) -> Self {
        Self {
            id: record.id,
            project_id: record.project_id,
            kind: record.kind,
            name: record.name,
            draft: record.draft,
            revision: record.revision,
            latest_release_id: record.latest_release_id,
            created_at: timestamp(record.created_at),
            updated_at: timestamp(record.updated_at),
        }
    }
}

#[derive(Serialize)]
pub struct AssetValidationBody {
    pub id: i64,
    #[serde(rename = "assetId")]
    pub asset_id: i64,
    pub revision: i32,
    #[serde(rename = "contentHash")]
    pub content_hash: String,
    pub result: String,
    pub detail: Value,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

impl From<AssetValidationRecord> for AssetValidationBody {
    fn from(record: AssetValidationRecord) -> Self {
        Self {
            id: record.id,
            asset_id: record.asset_id,
            revision: record.revision,
            content_hash: record.content_hash,
            result: record.result,
            detail: record.detail,
            created_at: timestamp(record.created_at),
        }
    }
}

#[derive(Serialize)]
pub struct AssetTrialBody {
    pub id: i64,
    #[serde(rename = "assetId")]
    pub asset_id: i64,
    pub revision: i32,
    #[serde(rename = "contentHash")]
    pub content_hash: String,
    #[serde(rename = "runtimeProfile")]
    pub runtime_profile: String,
    pub result: String,
    pub detail: Value,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

impl From<AssetTrialRecord> for AssetTrialBody {
    fn from(record: AssetTrialRecord) -> Self {
        Self {
            id: record.id,
            asset_id: record.asset_id,
            revision: record.revision,
            content_hash: record.content_hash,
            runtime_profile: record.runtime_profile,
            result: record.result,
            detail: record.detail,
            created_at: timestamp(record.created_at),
        }
    }
}

#[derive(Serialize)]
pub struct AssetReleaseBody {
    pub id: i64,
    #[serde(rename = "assetId")]
    pub asset_id: i64,
    #[serde(rename = "releaseNo")]
    pub release_no: i32,
    pub revision: i32,
    #[serde(rename = "contentHash")]
    pub content_hash: String,
    pub content: Value,
    #[serde(rename = "dependencyIds")]
    pub dependency_ids: Vec<i64>,
    #[serde(rename = "publishedAt")]
    pub published_at: String,
}

impl From<AssetReleaseRecord> for AssetReleaseBody {
    fn from(record: AssetReleaseRecord) -> Self {
        Self {
            id: record.id,
            asset_id: record.asset_id,
            release_no: record.release_no,
            revision: record.revision,
            content_hash: record.content_hash,
            content: record.content,
            dependency_ids: record.dependency_ids,
            published_at: timestamp(record.published_at),
        }
    }
}

#[derive(Serialize)]
pub struct AssetSuggestionBody {
    pub id: i64,
    #[serde(rename = "assetId")]
    pub asset_id: i64,
    #[serde(rename = "baseRevision")]
    pub base_revision: i32,
    pub state: String,
    pub proposal: Option<Value>,
    #[serde(rename = "failureCode")]
    pub failure_code: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "finishedAt")]
    pub finished_at: Option<String>,
}

impl From<AssetSuggestionRecord> for AssetSuggestionBody {
    fn from(record: AssetSuggestionRecord) -> Self {
        Self {
            id: record.id,
            asset_id: record.asset_id,
            base_revision: record.base_revision,
            state: record.state,
            proposal: record.proposal,
            failure_code: record.failure_code,
            created_at: timestamp(record.created_at),
            finished_at: optional_timestamp(record.finished_at),
        }
    }
}

#[derive(Deserialize)]
pub struct AssetListQuery {
    pub kind: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateAssetRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub kind: String,
    pub name: String,
    pub draft: Value,
}

#[derive(Deserialize)]
pub struct UpdateAssetRequest {
    pub revision: i32,
    pub draft: Value,
}

#[derive(Deserialize)]
pub struct ValidateAssetRequest {
    pub revision: i32,
}

#[derive(Deserialize)]
pub struct TrialAssetRequest {
    pub revision: i32,
    #[serde(rename = "runtimeProfile")]
    pub runtime_profile: String,
    pub input: String,
    #[serde(rename = "includeReadOnlyMcp", default)]
    pub include_read_only_mcp: bool,
}

#[derive(Deserialize)]
pub struct CreateAssetReleaseRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub revision: i32,
    #[serde(rename = "dependencyIds", default)]
    pub dependency_ids: Vec<i64>,
}

#[derive(Deserialize)]
pub struct SuggestAssetRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "baseRevision")]
    pub base_revision: i32,
    pub instruction: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_request_defaults_dependencies() {
        let request: CreateAssetReleaseRequest =
            serde_json::from_str(r#"{"requestId":"r-1","revision":1}"#).expect("body");
        assert!(request.dependency_ids.is_empty());
        let explicit: CreateAssetReleaseRequest =
            serde_json::from_str(r#"{"requestId":"r-1","revision":1,"dependencyIds":[3]}"#).expect("body");
        assert_eq!(explicit.dependency_ids, vec![3]);
    }
}
