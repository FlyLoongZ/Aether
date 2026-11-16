//! The "the handler already built the response" error.
//!
//! A copy of `apps/aether-gateway/src/error.rs::ApiError`, same shape and same
//! reason: `Response<Body>` is about 128 bytes, so keeping it directly in a
//! `Result` makes every return slot that large, and boxing only the error path
//! keeps the handler helpers cheap while still satisfying axum's `IntoResponse`
//! contract.
//!
//! Not a port: the type carries no state and nothing about the process. The app
//! keeps its own copy because the handlers that return one are on both sides of
//! the boundary. `aether-public-auth` mirrors it for the same reason.

use axum::body::Body;
use axum::http::{Response, StatusCode};
use axum::response::IntoResponse;

/// An error path that already carries its HTTP answer.
#[derive(Debug)]
pub struct ApiError(Box<Response<Body>>);

impl ApiError {
    pub fn into_inner(self) -> Response<Body> {
        *self.0
    }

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
