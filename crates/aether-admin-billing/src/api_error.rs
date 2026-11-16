//! "This failure already built its response."
//!
//! A narrowed copy of the app's `crate::ApiError`: four request parsers here build
//! a `Response<Body>` on the way out and hand it back as an error, so the call site
//! can `return Ok(response.into())` without re-deriving the status.
//! `From<GatewayError>`, `status()`, `into_inner()` and a `cfg(test)` `into_body()`
//! are absent because nothing here has a call site for them: `GatewayError` cannot
//! be named in this crate and no handler reads the status back. `IntoResponse` is
//! kept, since a `?` inside a `Response`-returning helper would reach for it.
//! The response is boxed because `http::Response<Body>` is about 128 bytes; inline,
//! every `Result` slot in those parsers would be that large.

use axum::body::Body;
use axum::http::Response;
use axum::response::IntoResponse;

/// An error that is already an HTTP response.
#[derive(Debug)]
pub struct ApiError(Box<Response<Body>>);

impl ApiError {
    /// Consume the wrapper and hand back the response it carries.
    pub fn into_inner(self) -> Response<Body> {
        *self.0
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
