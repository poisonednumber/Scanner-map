use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

/// What the browser is told. Internal failures are logged in full and described in general.
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    message: String,
}
pub type ApiResult<T> = Result<Json<T>, ApiError>;

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
    pub fn not_found(what: &str) -> Self {
        Self::new(StatusCode::NOT_FOUND, format!("That {what} doesn't exist any more."))
    }
    /// An outside service said no; its reason helps the admin fix it.
    pub fn upstream(e: &anyhow::Error) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, format!("{e:#}"))
    }
}

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        let e: anyhow::Error = e.into();
        tracing::error!("Request failed: {e:#}");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong here. Settings > Health has the details.")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(serde_json::json!({ "error": self.message }))).into_response()
    }
}
