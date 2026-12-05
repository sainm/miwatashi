use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Deserializer, Serialize};

use super::store::{MessageRecord, PreferencesRecord, ThreadRecord};

pub fn timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[derive(Serialize)]
pub struct ThreadBody {
    pub id: i64,
    #[serde(rename = "projectId")]
    pub project_id: String,
    pub title: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

impl From<ThreadRecord> for ThreadBody {
    fn from(record: ThreadRecord) -> Self {
        Self {
            id: record.id,
            project_id: record.project_id,
            title: record.title,
            created_at: timestamp(record.created_at),
            updated_at: timestamp(record.updated_at),
        }
    }
}

#[derive(Serialize)]
pub struct MessageBody {
    pub id: i64,
    #[serde(rename = "threadId")]
    pub thread_id: i64,
    pub role: String,
    pub mode: String,
    pub text: String,
    pub status: String,
    #[serde(rename = "runIds")]
    pub run_ids: Vec<i64>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

impl From<MessageRecord> for MessageBody {
    fn from(record: MessageRecord) -> Self {
        Self {
            id: record.id,
            thread_id: record.thread_id,
            role: record.role,
            mode: record.mode,
            text: record.text,
            status: record.status,
            run_ids: record.run_ids,
            created_at: timestamp(record.created_at),
        }
    }
}

#[derive(Serialize)]
pub struct PreferencesBody {
    #[serde(rename = "subjectId")]
    pub subject_id: String,
    pub density: String,
    pub language: String,
    #[serde(rename = "displayName")]
    pub display_name: Option<String>,
    pub revision: i32,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

impl From<PreferencesRecord> for PreferencesBody {
    fn from(record: PreferencesRecord) -> Self {
        Self {
            subject_id: record.subject_id,
            density: record.density,
            language: record.language,
            display_name: record.display_name,
            revision: record.revision,
            updated_at: timestamp(record.updated_at),
        }
    }
}

#[derive(Deserialize)]
pub struct CreateThreadRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub title: String,
}

#[derive(Deserialize)]
pub struct CreateMessageRequest {
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub text: String,
    pub mode: String,
}

#[derive(Deserialize)]
pub struct UpdatePreferencesRequest {
    pub revision: i32,
    pub density: String,
    pub language: String,
    #[serde(rename = "displayName", default, deserialize_with = "nullable_field")]
    pub display_name: Option<Option<String>>,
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
    fn preferences_request_distinguishes_absent_from_null() {
        let absent: UpdatePreferencesRequest =
            serde_json::from_str(r#"{"revision":1,"density":"compact","language":"ja"}"#).expect("absent");
        assert_eq!(absent.revision, 1);
        assert_eq!(absent.display_name, None);
        let cleared: UpdatePreferencesRequest =
            serde_json::from_str(r#"{"revision":2,"density":"compact","language":"ja","displayName":null}"#)
                .expect("null");
        assert_eq!(cleared.display_name, Some(None));
        let named: UpdatePreferencesRequest = serde_json::from_str(
            r#"{"revision":3,"density":"comfortable","language":"ja-JP","displayName":"表示名"}"#,
        )
        .expect("named");
        assert_eq!(named.display_name, Some(Some("表示名".to_owned())));
    }

    #[test]
    fn message_request_requires_every_documented_field() {
        let body: CreateMessageRequest =
            serde_json::from_str(r#"{"requestId":"m-1","text":"本文","mode":"investigation"}"#).expect("body");
        assert_eq!(body.request_id, "m-1");
        assert_eq!(body.mode, "investigation");
        assert!(serde_json::from_str::<CreateMessageRequest>(r#"{"requestId":"m-1","text":"本文"}"#).is_err());
    }
}
