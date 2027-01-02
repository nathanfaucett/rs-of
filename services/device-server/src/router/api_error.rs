use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};
use data_node::PairingError;
use of_model::idp::contract::{error_code::ErrorCode, error_response::ErrorResponse};

/// A refused or failed Device operation.
pub enum ApiError {
    Response(ErrorResponse),
    Nodes(PairingError),
}

impl From<ErrorResponse> for ApiError {
    fn from(error: ErrorResponse) -> Self {
        Self::Response(error)
    }
}

impl From<PairingError> for ApiError {
    fn from(error: PairingError) -> Self {
        Self::Nodes(error)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code, reason) = match self {
            Self::Response(error) => return error.into_response(),
            Self::Nodes(PairingError::NotFound) => (
                StatusCode::NOT_FOUND,
                ErrorCode::NotFound,
                "No such device or waiting invitation",
            ),
            Self::Nodes(PairingError::AlreadyMember) => (
                StatusCode::CONFLICT,
                ErrorCode::InvalidRequest,
                "This device is already in the group",
            ),
            Self::Nodes(PairingError::ServicesNode) => (
                StatusCode::CONFLICT,
                ErrorCode::InvalidRequest,
                "The services use this device. It cannot be limited or removed",
            ),
            Self::Nodes(PairingError::TooManyInvitations) => (
                StatusCode::CONFLICT,
                ErrorCode::InvalidRequest,
                "Too many open invitations",
            ),
            Self::Nodes(PairingError::Incomplete) => (
                StatusCode::CONFLICT,
                ErrorCode::InvalidRequest,
                "Pairing incomplete. Create a new invitation.",
            ),
            Self::Nodes(PairingError::Unavailable(error)) => {
                log::warn!("The Node is unavailable: {error}");
                return ErrorResponse::new(ErrorCode::TemporarilyUnavailable).into_response();
            }
            Self::Nodes(PairingError::Storage(error)) => {
                log::error!("Node group change failed: {error}");
                return ErrorResponse::new(ErrorCode::ServerError).into_response();
            }
        };
        let body = ErrorResponse::new(code).with_description(reason);
        (status, axum::Json(body)).into_response()
    }
}
