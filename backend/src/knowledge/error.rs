use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::runs::ApiError;

#[derive(Serialize)]
struct ErrorBody {
    error: String,
    code: Option<String>,
}

pub enum KnowledgeError {
    Api(ApiError),
    Forbidden(String),
    SourceUnavailable(&'static str),
}

impl KnowledgeError {
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::Forbidden(message.into())
    }
}

impl From<ApiError> for KnowledgeError {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}

impl From<sqlx::Error> for KnowledgeError {
    fn from(error: sqlx::Error) -> Self {
        Self::Api(ApiError::from(error))
    }
}

impl IntoResponse for KnowledgeError {
    fn into_response(self) -> Response {
        match self {
            Self::Api(error) => error.into_response(),
            Self::SourceUnavailable(code) => (
                StatusCode::SERVICE_UNAVAILABLE,
                [(axum::http::header::CACHE_CONTROL, "no-store")],
                Json(ErrorBody {
                    error: match code {
                        "mcp_unconfigured" => "接続先が未設定のため、外部根拠を保存していません。",
                        "mcp_timeout" => "接続先の応答が時間切れのため、外部根拠を保存していません。",
                        "mcp_busy" => "接続先が混み合っているため、外部根拠を保存していません。",
                        _ => "接続先で根拠を確認できなかったため保存していません。",
                    }.to_owned(),
                    code: Some("external_call_failed".to_owned()),
                }),
            ).into_response(),
            Self::Forbidden(message) => (
                StatusCode::FORBIDDEN,
                Json(ErrorBody {
                    error: message,
                    code: Some("permission_denied".to_owned()),
                }),
            )
                .into_response(),
        }
    }
}
