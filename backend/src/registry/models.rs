use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::store::{
    EngineRecord, ProfileRecord, ProfileVersionRecord, ProjectMemberRecord, ProjectRecord, ReleaseRecord,
    SettingsRecord, ValidationRecord,
};

pub fn timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[derive(Serialize)]
pub struct ProjectBody {
    pub id: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
    pub revision: i32,
    pub roles: Vec<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

impl From<ProjectRecord> for ProjectBody {
    fn from(record: ProjectRecord) -> Self {
        Self {
            id: record.id,
            display_name: record.display_name,
            revision: record.revision,
            roles: record.roles,
            created_at: timestamp(record.created_at),
            updated_at: timestamp(record.updated_at),
        }
    }
}

#[derive(Serialize)]
pub struct SettingsBody {
    #[serde(rename = "projectId")]
    pub project_id: String,
    #[serde(rename = "engineReleaseId")]
    pub engine_release_id: Option<i64>,
    #[serde(rename = "profileVersionId")]
    pub profile_version_id: Option<i64>,
    #[serde(rename = "knowledgeConnectionId")]
    pub knowledge_connection_id: Option<i64>,
    pub revision: i32,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

impl From<SettingsRecord> for SettingsBody {
    fn from(record: SettingsRecord) -> Self {
        Self {
            project_id: record.project_id,
            engine_release_id: record.engine_release_id,
            profile_version_id: record.profile_version_id,
            knowledge_connection_id: record.knowledge_connection_id,
            revision: record.revision,
            updated_at: timestamp(record.updated_at),
        }
    }
}

#[derive(Serialize)]
pub struct ValidationBody {
    pub id: i64,
    #[serde(rename = "engineId")]
    pub engine_id: i64,
    pub revision: i32,
    #[serde(rename = "contentHash")]
    pub content_hash: String,
    pub result: String,
    pub detail: Value,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

impl From<ValidationRecord> for ValidationBody {
    fn from(record: ValidationRecord) -> Self {
        Self {
            id: record.id,
            engine_id: record.engine_id,
            revision: record.revision,
            content_hash: record.content_hash,
            result: record.result,
            detail: record.detail,
            created_at: timestamp(record.created_at),
        }
    }
}

#[derive(Serialize)]
pub struct EngineBody {
    pub id: i64,
    #[serde(rename = "projectId")]
    pub project_id: String,
    pub name: String,
    pub draft: Value,
    pub revision: i32,
    #[serde(rename = "latestValidation", skip_serializing_if = "Option::is_none")]
    pub latest_validation: Option<ValidationBody>,
    #[serde(rename = "latestReleaseId")]
    pub latest_release_id: Option<i64>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

impl From<EngineRecord> for EngineBody {
    fn from(record: EngineRecord) -> Self {
        Self {
            id: record.id,
            project_id: record.project_id,
            name: record.name,
            draft: record.draft,
            revision: record.revision,
            latest_validation: record.latest_validation.map(ValidationBody::from),
            latest_release_id: record.latest_release_id,
            created_at: timestamp(record.created_at),
            updated_at: timestamp(record.updated_at),
        }
    }
}

#[derive(Serialize)]
pub struct ReleaseBody {
    pub id: i64,
    #[serde(rename = "engineId")]
    pub engine_id: i64,
    #[serde(rename = "releaseNo")]
    pub release_no: i32,
    pub revision: i32,
    #[serde(rename = "contentHash")]
    pub content_hash: String,
    pub content: Value,
    pub budget: Value,
    #[serde(rename = "assetVersionIds")]
    pub asset_version_ids: Vec<i64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub candidate: bool,
    #[serde(rename = "qualityGate", skip_serializing_if = "Option::is_none")]
    pub quality_gate: Option<Value>,
    #[serde(rename = "qualityPolicy", skip_serializing_if = "Option::is_none")]
    pub quality_policy: Option<super::quality_gate::PublicPolicy>,
    #[serde(rename = "publishedAt")]
    pub published_at: String,
}

impl From<ReleaseRecord> for ReleaseBody {
    fn from(record: ReleaseRecord) -> Self {
        Self {
            id: record.id,
            engine_id: record.engine_id,
            release_no: record.release_no,
            revision: record.revision,
            content_hash: record.content_hash,
            content: record.content,
            budget: record.budget,
            asset_version_ids: record.asset_version_ids,
            candidate: record.candidate,
            quality_gate: record.quality_gate,
            quality_policy: record.quality_policy.map(|policy| policy.public),
            published_at: timestamp(record.published_at),
        }
    }
}

#[derive(Serialize)]
pub struct ProjectMemberBody {
    #[serde(rename = "projectId")]
    pub project_id: String,
    #[serde(rename = "subjectId")]
    pub subject_id: String,
    pub role: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
}

impl From<ProjectMemberRecord> for ProjectMemberBody {
    fn from(record: ProjectMemberRecord) -> Self {
        Self {
            project_id: record.project_id,
            subject_id: record.subject_id,
            role: record.role,
            display_name: record.display_name,
        }
    }
}

#[derive(Serialize)]
pub struct ProfileBody {
    pub id: i64,
    #[serde(rename = "projectId")]
    pub project_id: String,
    pub key: String,
    pub name: String,
    #[serde(rename = "latestVersionId")]
    pub latest_version_id: Option<i64>,
}

impl From<ProfileRecord> for ProfileBody {
    fn from(record: ProfileRecord) -> Self {
        Self {
            id: record.id,
            project_id: record.project_id,
            key: record.key,
            name: record.name,
            latest_version_id: record.latest_version_id,
        }
    }
}

#[derive(Serialize)]
pub struct ProfileVersionBody {
    pub id: i64,
    #[serde(rename = "profileId")]
    pub profile_id: i64,
    #[serde(rename = "versionNo")]
    pub version_no: i32,
    pub content: Value,
    #[serde(rename = "contentHash")]
    pub content_hash: String,
    #[serde(rename = "publishedAt")]
    pub published_at: String,
}

impl From<ProfileVersionRecord> for ProfileVersionBody {
    fn from(record: ProfileVersionRecord) -> Self {
        Self {
            id: record.id,
            profile_id: record.profile_id,
            version_no: record.version_no,
            content: record.content,
            content_hash: record.content_hash,
            published_at: timestamp(record.published_at),
        }
    }
}

#[derive(Deserialize)]
pub struct CreateProjectRequest {
    #[serde(rename = "projectId")]
    pub project_id: String,
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
}

#[derive(Deserialize)]
pub struct UpdateProjectRequest {
    pub revision: i32,
    #[serde(rename = "displayName")]
    pub display_name: String,
}

#[derive(Deserialize)]
pub struct UpdateSettingsRequest {
    pub revision: i32,
    #[serde(rename = "engineReleaseId", default, deserialize_with = "nullable_field")]
    pub engine_release_id: Option<Option<i64>>,
    #[serde(rename = "profileVersionId", default, deserialize_with = "nullable_field")]
    pub profile_version_id: Option<Option<i64>>,
    #[serde(rename = "knowledgeConnectionId", default, deserialize_with = "nullable_field")]
    pub knowledge_connection_id: Option<Option<i64>>,
}

#[derive(Deserialize)]
pub struct CreateEngineRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub name: String,
    pub draft: Value,
}

#[derive(Deserialize)]
pub struct UpdateEngineRequest {
    pub revision: i32,
    pub draft: Value,
}

#[derive(Deserialize)]
pub struct ValidateRevisionRequest {
    pub revision: i32,
}

#[derive(Deserialize)]
pub struct CreateReleaseRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub revision: i32,
    #[serde(rename = "assetVersionIds", default)]
    pub asset_version_ids: Vec<i64>,
    #[serde(rename = "stageForEvaluation", default)]
    pub stage_for_evaluation: bool,
    #[serde(rename = "qualityPolicy", default)]
    pub quality_policy: Option<StagePolicyInput>,
    #[serde(default)]
    pub promote: Option<PromoteCandidate>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StagePolicyInput {
    pub required_case_version_ids: Vec<i64>,
    pub max_latency_ms: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PromoteCandidate {
    pub candidate_release_id: i64,
    pub eval_run_id: i64,
    pub max_latency_ms: u64,
    pub reviewed_case_version_ids: Vec<i64>,
}

#[derive(Deserialize)]
pub struct AddProjectMemberRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "subjectId")]
    pub subject_id: String,
    pub role: String,
}

#[derive(Deserialize)]
pub struct CreateProfileRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub key: String,
    pub name: String,
}

#[derive(Deserialize)]
pub struct CreateProfileVersionRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub content: Value,
}

fn nullable_field<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_request_distinguishes_absent_from_null() {
        let absent: UpdateSettingsRequest = serde_json::from_str(r#"{"revision":3}"#).expect("absent");
        assert_eq!(absent.revision, 3);
        assert_eq!(absent.engine_release_id, None);
        assert_eq!(absent.profile_version_id, None);
        assert_eq!(absent.knowledge_connection_id, None);
        let cleared: UpdateSettingsRequest =
            serde_json::from_str(r#"{"revision":4,"engineReleaseId":null,"profileVersionId":12}"#).expect("null");
        assert_eq!(cleared.engine_release_id, Some(None));
        assert_eq!(cleared.profile_version_id, Some(Some(12)));
        assert_eq!(cleared.knowledge_connection_id, None);
    }

    #[test]
    fn release_request_defaults_asset_versions() {
        let request: CreateReleaseRequest = serde_json::from_str(r#"{"requestId":"r-1","revision":1}"#).expect("body");
        assert!(request.asset_version_ids.is_empty());
        let explicit: CreateReleaseRequest =
            serde_json::from_str(r#"{"requestId":"r-1","revision":1,"assetVersionIds":[3,4]}"#).expect("body");
        assert_eq!(explicit.asset_version_ids, vec![3, 4]);
    }

    #[test]
    fn member_request_reads_camel_case_fields() {
        let request: AddProjectMemberRequest =
            serde_json::from_str(r#"{"requestId":"r-1","subjectId":"local-user","role":"reviewer"}"#).expect("body");
        assert_eq!(request.request_id, "r-1");
        assert_eq!(request.subject_id, "local-user");
        assert_eq!(request.role, "reviewer");
    }

    #[test]
    fn profile_request_reads_key_and_name() {
        let request: CreateProfileRequest =
            serde_json::from_str(r#"{"requestId":"r-1","key":"cis","name":"CIS 接続"}"#).expect("body");
        assert_eq!(request.key, "cis");
        assert_eq!(request.name, "CIS 接続");
    }

    #[test]
    fn profile_version_request_reads_content() {
        let request: CreateProfileVersionRequest =
            serde_json::from_str(r#"{"requestId":"r-1","content":{"endpoint":"https://example.test"}}"#).expect("body");
        assert_eq!(request.request_id, "r-1");
        assert_eq!(request.content["endpoint"], "https://example.test");
    }
}
