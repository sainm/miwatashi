use axum::{
    body::Bytes,
    extract::{FromRequest, Request},
};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::registry::hash;
use crate::runs::ApiError;

#[cfg(test)]
pub const SUBJECT_ID: &str = "local-user";
pub const READ_ROLES: [&str; 5] = ["reader", "investigator", "author", "reviewer", "admin"];
pub const INVESTIGATOR_ROLES: [&str; 1] = ["investigator"];
pub const AUTHOR_ROLES: [&str; 1] = ["author"];
pub const REVIEWER_ROLES: [&str; 1] = ["reviewer"];
pub const ADMIN_ROLES: [&str; 1] = ["admin"];

pub struct JsonBody<T>(pub T);

impl<T, S> FromRequest<S> for JsonBody<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let bytes = Bytes::from_request(request, state)
            .await
            .map_err(|_| invalid_input("リクエストの形式が不正です。"))?;
        let value = serde_json::from_slice(&bytes).map_err(|_| invalid_input("リクエストの形式が不正です。"))?;
        Ok(Self(value))
    }
}

pub fn invalid_input(message: impl Into<String>) -> ApiError {
    ApiError::bad_request(message).with_code("invalid_input")
}

pub fn not_found(message: impl Into<String>) -> ApiError {
    ApiError::not_found(message).with_code("not_found")
}

pub fn request_conflict(message: impl Into<String>) -> ApiError {
    ApiError::conflict(message).with_code("request_conflict")
}

pub fn revision_conflict() -> ApiError {
    ApiError::conflict("対象が更新されました。最新の内容を確認してください。").with_code("revision_conflict")
}

pub fn invalid_transition(message: impl Into<String>) -> ApiError {
    ApiError::unprocessable(message).with_code("invalid_transition")
}

pub fn validate_identifier(value: &str, label: &str) -> Result<(), ApiError> {
    let valid = !value.is_empty()
        && value.len() <= 100
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if valid {
        Ok(())
    } else {
        Err(invalid_input(format!(
            "{label} は 1～100 バイトの英数字、_、- で指定してください。"
        )))
    }
}

pub fn parse_id(value: &str, label: &str) -> Result<i64, ApiError> {
    match value.parse::<i64>() {
        Ok(parsed) if parsed > 0 => Ok(parsed),
        _ => Err(invalid_input(format!("{label} は正の整数で指定してください。"))),
    }
}

pub fn validate_positive(value: i64, label: &str) -> Result<(), ApiError> {
    if value > 0 {
        Ok(())
    } else {
        Err(invalid_input(format!("{label} は正の整数で指定してください。")))
    }
}

pub fn validate_revision(revision: i32) -> Result<(), ApiError> {
    if revision > 0 {
        Ok(())
    } else {
        Err(invalid_input("revision は正の整数で指定してください。"))
    }
}

pub fn validate_required_text(value: &str, max: usize, label: &str) -> Result<(), ApiError> {
    if value.trim().is_empty() {
        return Err(invalid_input(format!("{label} を指定してください。")));
    }
    validate_optional_text(Some(value), max, label)
}

pub fn validate_optional_text(value: Option<&str>, max: usize, label: &str) -> Result<(), ApiError> {
    match value {
        Some(text) if text.chars().count() > max => {
            Err(invalid_input(format!("{label} は {max} 文字以内で指定してください。")))
        }
        _ => Ok(()),
    }
}

pub fn validate_choice(value: &str, allowed: &[&str], label: &str) -> Result<(), ApiError> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        Err(invalid_input(format!("{label} は {} のいずれかで指定してください。", allowed.join("、"))))
    }
}

pub fn validate_object(value: &Value, label: &str) -> Result<(), ApiError> {
    if value.is_object() {
        Ok(())
    } else {
        Err(invalid_input(format!("{label} はオブジェクトで指定してください。")))
    }
}

pub fn validate_language(value: &str) -> Result<(), ApiError> {
    let mut segments = value.split('-');
    let primary = segments.next().unwrap_or_default();
    let primary_ok = primary.len() == 2 && primary.bytes().all(|byte| byte.is_ascii_lowercase());
    let rest_ok = segments.all(|segment| {
        (2..=8).contains(&segment.len()) && segment.bytes().all(|byte| byte.is_ascii_alphanumeric())
    });
    if primary_ok && rest_ok {
        Ok(())
    } else {
        Err(invalid_input("language は ja、ja-JP のような形式で指定してください。"))
    }
}

pub fn permitted(roles: &[String], accepted: &[&str]) -> bool {
    roles.iter().any(|role| role == "admin") || roles.iter().any(|role| accepted.contains(&role.as_str()))
}

pub async fn authorize_run(state: &crate::runs::AppState, project_id: &str, accepted: &[&str]) -> Result<(), ApiError> {
    let Some(roles) = state.store.member_roles_for(project_id, &crate::identity::subject()).await? else {
        return Err(not_found("プロジェクトが見つかりません。"));
    };
    if permitted(&roles, accepted) {
        Ok(())
    } else {
        Err(ApiError::forbidden("この操作を行う権限がありません。"))
    }
}

pub fn content_hash(value: &Value) -> String {
    hash::content_hash(value)
}

pub fn canonical(value: &Value) -> String {
    hash::canonical(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn language_accepts_tag_forms() {
        assert!(validate_language("ja").is_ok());
        assert!(validate_language("ja-JP").is_ok());
        assert!(validate_language("en-US-x1").is_ok());
        assert!(validate_language("JA").is_err());
        assert!(validate_language("japanese").is_err());
        assert!(validate_language("ja-J").is_err());
    }

    #[test]
    fn admin_satisfies_every_role_set() {
        let roles = vec!["admin".to_owned()];
        assert!(permitted(&roles, &INVESTIGATOR_ROLES));
        assert!(permitted(&roles, &AUTHOR_ROLES));
        let reader = vec!["reader".to_owned()];
        assert!(!permitted(&reader, &INVESTIGATOR_ROLES));
        assert!(permitted(&reader, &READ_ROLES));
    }

    #[test]
    fn required_text_rejects_blank_and_overlong_values() {
        assert!(validate_required_text("  ", 10, "件名").is_err());
        assert!(validate_required_text("件名", 10, "件名").is_ok());
        assert!(validate_required_text("あいうえおかきくけこさ", 10, "件名").is_err());
        assert!(validate_optional_text(None, 10, "メモ").is_ok());
    }

    #[test]
    fn choice_and_object_validation() {
        assert!(validate_choice("impact", &["impact", "no_impact"], "impactState").is_ok());
        assert!(validate_choice("other", &["impact", "no_impact"], "impactState").is_err());
        assert!(validate_object(&json!({ "a": 1 }), "target").is_ok());
        assert!(validate_object(&json!([1, 2]), "target").is_err());
    }
}
