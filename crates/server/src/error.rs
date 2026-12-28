use aedes_domain::access::ErrorBody;
use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("not signed in")]
    Unauthenticated,
    #[error("wrong email or password")]
    InvalidCredentials,
    #[error("wrong code")]
    InvalidCode,
    #[error("second factor required")]
    SecondFactorRequired,
    #[error("no organization selected")]
    NoOrganization,
    #[error("not allowed")]
    Forbidden,
    #[error("too many attempts")]
    TooManyAttempts,
    #[error("already enrolled")]
    AlreadyEnrolled,
    #[error("not found")]
    NotFound,
    #[error("invalid link")]
    InvalidLink,
    #[error("invalid input: {0}")]
    Invalid(&'static str),
    #[error("conflict: {0}")]
    Conflict(&'static str),
    #[error("link for another account")]
    OtherAccount,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("internal: {0}")]
    Internal(&'static str),
}

pub type Result<T> = std::result::Result<T, ApiError>;

impl ApiError {
    fn parts(&self) -> (StatusCode, &'static str) {
        match self {
            Self::Unauthenticated => (StatusCode::UNAUTHORIZED, "unauthenticated"),
            Self::InvalidCredentials => (StatusCode::UNAUTHORIZED, "invalid_credentials"),
            Self::InvalidCode => (StatusCode::UNAUTHORIZED, "invalid_code"),
            Self::SecondFactorRequired => (StatusCode::FORBIDDEN, "second_factor_required"),
            Self::NoOrganization => (StatusCode::FORBIDDEN, "no_organization"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
            Self::TooManyAttempts => (StatusCode::TOO_MANY_REQUESTS, "too_many_attempts"),
            Self::AlreadyEnrolled => (StatusCode::CONFLICT, "already_enrolled"),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Self::InvalidLink => (StatusCode::NOT_FOUND, "invalid_link"),
            Self::Invalid(code) => (StatusCode::UNPROCESSABLE_ENTITY, code),
            Self::Conflict(code) => (StatusCode::CONFLICT, code),
            Self::OtherAccount => (StatusCode::FORBIDDEN, "other_account"),
            Self::Database(_) | Self::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        }
    }
}

/// Turns a duplicate into something a person can fix; other failures stay as they are.
pub fn taken(code: &'static str) -> impl Fn(sqlx::Error) -> ApiError {
    move |error| match &error {
        sqlx::Error::Database(e) if e.is_unique_violation() => ApiError::Conflict(code),
        _ => ApiError::Database(error),
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code) = self.parts();
        if status.is_server_error() {
            tracing::error!(error = %self, "request failed");
        }
        (status, Json(ErrorBody { code: code.to_owned() })).into_response()
    }
}
