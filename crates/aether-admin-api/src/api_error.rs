//! 已经构建好 `Response<Body>` 的错误。
//!
//! `http::Response<Body>` 约 128 字节，直接放进 `Result` 会让每个返回槽都这么大；
//! 只 box 错误路径，既让 handler 辅助函数保持轻量，又满足 axum 的 `IntoResponse` 约定。
//!
//! `From<GatewayError>` 不在这里：本 crate 不认识网关错误，那个转换由 app 侧实现。

use axum::body::Body;
use axum::http::{Response, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use serde::Serialize;

/// 错误路径已经携带了它的 HTTP 应答。
#[derive(Debug)]
pub struct ApiError(Box<Response<Body>>);

impl ApiError {
    /// 以状态码和响应体构造，体按 JSON 编码。
    pub fn new<T: Serialize>(status: StatusCode, body: T) -> Self {
        Self(Box::new((status, Json(body)).into_response()))
    }

    /// 取出内部的响应。
    pub fn into_inner(self) -> Response<Body> {
        *self.0
    }

    /// 读取状态码，不消费自身。
    pub fn status(&self) -> StatusCode {
        self.0.status()
    }
}

impl From<Response<Body>> for ApiError {
    fn from(response: Response<Body>) -> Self {
        Self(Box::new(response))
    }
}

impl From<ApiError> for Response<Body> {
    fn from(error: ApiError) -> Self {
        error.into_inner()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response<Body> {
        self.into_inner()
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{header::CONTENT_TYPE, StatusCode};
    use serde_json::json;

    use super::ApiError;

    #[test]
    fn new_keeps_status_and_encodes_json() {
        let error = ApiError::new(StatusCode::CONFLICT, json!({ "detail": "x" }));

        assert_eq!(error.status(), StatusCode::CONFLICT);
        let response = error.into_inner();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert_eq!(
            response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("application/json")
        );
    }
}
