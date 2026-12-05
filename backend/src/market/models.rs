use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::store::{MarketPackageRecord, MarketReleaseRecord, MarketSubmissionRecord, PluginGrantRecord};

pub fn timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn optional_timestamp(value: Option<DateTime<Utc>>) -> Option<String> {
    value.map(timestamp)
}

#[derive(Serialize)]
pub struct MarketPackageBody {
    pub id: i64,
    #[serde(rename = "projectId")]
    pub project_id: String,
    pub name: String,
    pub category: String,
    pub semver: String,
    pub draft: Value,
    pub revision: i32,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

impl From<MarketPackageRecord> for MarketPackageBody {
    fn from(record: MarketPackageRecord) -> Self {
        Self {
            id: record.id,
            project_id: record.project_id,
            name: record.name,
            category: record.category,
            semver: record.semver,
            draft: record.draft,
            revision: record.revision,
            created_at: timestamp(record.created_at),
            updated_at: timestamp(record.updated_at),
        }
    }
}

#[derive(Serialize)]
pub struct MarketSubmissionBody {
    pub id: i64,
    #[serde(rename = "packageId")]
    pub package_id: i64,
    pub revision: i32,
    #[serde(rename = "contentHash")]
    pub content_hash: String,
    pub state: String,
    #[serde(rename = "submittedBy")]
    pub submitted_by: String,
    #[serde(rename = "reviewerId")]
    pub reviewer_id: Option<String>,
    pub comment: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "decidedAt")]
    pub decided_at: Option<String>,
}

impl From<MarketSubmissionRecord> for MarketSubmissionBody {
    fn from(record: MarketSubmissionRecord) -> Self {
        Self {
            id: record.id,
            package_id: record.package_id,
            revision: record.revision,
            content_hash: record.content_hash,
            state: record.state,
            submitted_by: record.submitted_by,
            reviewer_id: record.reviewer_id,
            comment: record.comment,
            created_at: timestamp(record.created_at),
            decided_at: optional_timestamp(record.decided_at),
        }
    }
}

#[derive(Serialize)]
pub struct MarketReleaseBody {
    pub id: i64,
    #[serde(rename = "packageId")]
    pub package_id: i64,
    #[serde(rename = "releaseNo")]
    pub release_no: i32,
    #[serde(rename = "contentHash")]
    pub content_hash: String,
    pub content: Value,
    #[serde(rename = "assetVersionIds")]
    pub asset_version_ids: Vec<i64>,
    #[serde(rename = "publishedAt")]
    pub published_at: String,
}

impl From<MarketReleaseRecord> for MarketReleaseBody {
    fn from(record: MarketReleaseRecord) -> Self {
        Self {
            id: record.id,
            package_id: record.package_id,
            release_no: record.release_no,
            content_hash: record.content_hash,
            content: record.content,
            asset_version_ids: record.asset_version_ids,
            published_at: timestamp(record.published_at),
        }
    }
}

#[derive(Serialize)]
pub struct PluginGrantBody {
    pub id: i64,
    #[serde(rename = "projectId")]
    pub project_id: String,
    #[serde(rename = "marketReleaseId")]
    pub market_release_id: i64,
    pub state: String,
    pub consent: Value,
    pub revision: i32,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

impl From<PluginGrantRecord> for PluginGrantBody {
    fn from(record: PluginGrantRecord) -> Self {
        Self {
            id: record.id,
            project_id: record.project_id,
            market_release_id: record.market_release_id,
            state: record.state,
            consent: record.consent,
            revision: record.revision,
            created_at: timestamp(record.created_at),
            updated_at: timestamp(record.updated_at),
        }
    }
}

#[derive(Deserialize)]
pub struct CreateMarketPackageRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub name: String,
    pub category: String,
    pub semver: String,
    pub draft: Value,
}

#[derive(Deserialize)]
pub struct CreateMarketSubmissionRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub revision: i32,
}

#[derive(Deserialize)]
pub struct DecideMarketSubmissionRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub decision: String,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Deserialize)]
pub struct MarketReleaseQuery {
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub q: Option<String>,
}

#[derive(Deserialize)]
pub struct CreatePluginGrantRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "marketReleaseId")]
    pub market_release_id: i64,
    pub consent: Value,
}

#[derive(Deserialize)]
pub struct UpdatePluginGrantRequest {
    pub revision: i32,
    pub state: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_comment_is_optional() {
        let request: DecideMarketSubmissionRequest =
            serde_json::from_str(r#"{"requestId":"r-1","decision":"approved"}"#).expect("body");
        assert_eq!(request.decision, "approved");
        assert!(request.comment.is_none());
        let commented: DecideMarketSubmissionRequest =
            serde_json::from_str(r#"{"requestId":"r-1","decision":"returned","comment":"要修正"}"#).expect("body");
        assert_eq!(commented.comment.as_deref(), Some("要修正"));
    }

    #[test]
    fn release_query_accepts_missing_filters() {
        let query: MarketReleaseQuery = serde_json::from_str("{}").expect("query");
        assert!(query.category.is_none());
        assert!(query.q.is_none());
    }
}
