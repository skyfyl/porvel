use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Debug, Serialize)]
pub struct ResponseMeta {
    pub request_id: String,
}

#[derive(Debug, Serialize)]
pub struct ApiErrorBody {
    pub code: String,
    pub message: String,
    pub details: Value,
}

#[derive(Debug, Serialize)]
pub struct ApiResponse<T: Serialize> {
    pub data: Option<T>,
    pub meta: ResponseMeta,
    pub error: Option<ApiErrorBody>,
}

impl<T: Serialize> ApiResponse<T> {
    pub fn ok(data: T) -> Json<Self> {
        Json(Self {
            data: Some(data),
            meta: ResponseMeta {
                request_id: format!("req_{}", Uuid::new_v4().simple()),
            },
            error: None,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{message}")]
    Api {
        status: StatusCode,
        code: String,
        message: String,
        details: Value,
    },
    #[error("Internal server error: {0}")]
    Internal(#[from] anyhow::Error),
    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),
}

impl AppError {
    pub fn bad_request(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Api {
            status: StatusCode::BAD_REQUEST,
            code: code.into(),
            message: message.into(),
            details: json!({}),
        }
    }

    pub fn unauthorized(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Api {
            status: StatusCode::UNAUTHORIZED,
            code: code.into(),
            message: message.into(),
            details: json!({}),
        }
    }

    pub fn forbidden(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Api {
            status: StatusCode::FORBIDDEN,
            code: code.into(),
            message: message.into(),
            details: json!({}),
        }
    }

    pub fn not_found(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Api {
            status: StatusCode::NOT_FOUND,
            code: code.into(),
            message: message.into(),
            details: json!({}),
        }
    }

    pub fn conflict(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Api {
            status: StatusCode::CONFLICT,
            code: code.into(),
            message: message.into(),
            details: json!({}),
        }
    }

    pub fn unprocessable(
        code: impl Into<String>,
        message: impl Into<String>,
        details: Value,
    ) -> Self {
        Self::Api {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code: code.into(),
            message: message.into(),
            details,
        }
    }

    pub fn bad_gateway(
        code: impl Into<String>,
        message: impl Into<String>,
        details: Value,
    ) -> Self {
        Self::Api {
            status: StatusCode::BAD_GATEWAY,
            code: code.into(),
            message: message.into(),
            details,
        }
    }

    pub fn service_unavailable(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Api {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: code.into(),
            message: message.into(),
            details: json!({}),
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::Api {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "INTERNAL_ERROR".to_string(),
            message: message.into(),
            details: json!({}),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let req_id = format!("req_{}", Uuid::new_v4().simple());
        match self {
            AppError::Api {
                status,
                code,
                message,
                details,
            } => {
                let body = ApiResponse::<Value> {
                    data: None,
                    meta: ResponseMeta { request_id: req_id },
                    error: Some(ApiErrorBody {
                        code,
                        message,
                        details,
                    }),
                };
                (status, Json(body)).into_response()
            }
            AppError::Internal(err) => {
                tracing::error!(error = %err, "internal error");
                let body = ApiResponse::<Value> {
                    data: None,
                    meta: ResponseMeta { request_id: req_id },
                    error: Some(ApiErrorBody {
                        code: "INTERNAL_ERROR".to_string(),
                        message: "内部服务错误".to_string(),
                        details: json!({}),
                    }),
                };
                (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response()
            }
            AppError::Db(err) => {
                tracing::error!(error = %err, "database error");
                let body = ApiResponse::<Value> {
                    data: None,
                    meta: ResponseMeta { request_id: req_id },
                    error: Some(ApiErrorBody {
                        code: "DATABASE_ERROR".to_string(),
                        message: "数据库操作失败".to_string(),
                        details: json!({}),
                    }),
                };
                (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response()
            }
        }
    }
}

pub type AppResult<T> = Result<T, AppError>;
