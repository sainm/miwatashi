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

pub enum ConversationsError {
    Api(ApiError),
    Forbidden(String),
}

impl ConversationsError {
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::Forbidden(message.into())
    }
}

impl From<ApiError> for ConversationsError {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}

impl From<sqlx::Error> for ConversationsError {
    fn from(error: sqlx::Error) -> Self {
        Self::Api(ApiError::from(error))
    }
}

impl IntoResponse for ConversationsError {
    fn into_response(self) -> Response {
        match self {
            Self::Api(error) => error.into_response(),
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
