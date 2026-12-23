//! The body of every error answer of both services: a machine-readable
//! `code`, a message for people and, when a run is refused, the issues.

use crate::data::model::ModelIssue;
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: ErrorCode,
    pub message: String,
    /// Why a setup cannot run, with `not_runnable`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issues: Option<Vec<ModelIssue>>,
    /// What uses the entity, with `in_use` and `used_by_fields`, as
    /// `object 'board/patch'`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub users: Option<Vec<String>>,
}

impl ErrorBody {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            issues: None,
            users: None,
        }
    }
}

/// What went wrong, for clients to branch on; the HTTP status is coarser.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// 400: a body, path or query that does not parse, or a value the
    /// request may not have, such as a name already taken.
    InvalidRequest,
    /// 404: no such project, entity, job, result or route.
    NotFound,
    /// 405: the route takes another method.
    MethodNotAllowed,
    /// 409: an entity still used by others cannot be deleted.
    InUse,
    /// 409: a parameter that fields or other parameters use: deleting it
    /// with `inline` puts its value in their place.
    UsedByFields,
    /// 409: a built-in material or signal cannot be deleted, or a built-in
    /// material changed in kind.
    Builtin,
    /// 409: the project is open, so it cannot be opened again or deleted.
    ProjectOpen,
    /// 409: the setup cannot run; `issues` says why.
    NotRunnable,
    /// 409: the model has not been built, or lacks what was asked of it.
    NoModel,
    /// 409: the job has not ended yet.
    JobNotEnded,
    /// 409: the job has ended already.
    JobEnded,
    /// 409: the job cannot be combined: it has no results, or it is a
    /// combination itself.
    NotCombinable,
    /// 422: a value the request needs has none, such as a signal whose
    /// expression does not evaluate.
    NoValue,
    /// 422: the project or setup asks for something not supported yet.
    Unsupported,
    /// 501: no solver of the job service takes the setup.
    NoSolver,
    /// 500: the server failed, for example to read or write a file.
    Internal,
}

impl ErrorCode {
    /// The HTTP status answered with this code.
    pub fn status(self) -> u16 {
        match self {
            ErrorCode::InvalidRequest => 400,
            ErrorCode::NotFound => 404,
            ErrorCode::MethodNotAllowed => 405,
            ErrorCode::InUse
            | ErrorCode::UsedByFields
            | ErrorCode::Builtin
            | ErrorCode::ProjectOpen
            | ErrorCode::NotRunnable
            | ErrorCode::NoModel
            | ErrorCode::JobNotEnded
            | ErrorCode::JobEnded
            | ErrorCode::NotCombinable => 409,
            ErrorCode::NoValue | ErrorCode::Unsupported => 422,
            ErrorCode::Internal => 500,
            ErrorCode::NoSolver => 501,
        }
    }

    /// The code a bare HTTP status stands for, for errors raised before a
    /// handler runs, such as a body that does not parse.
    pub fn of_status(status: u16) -> Self {
        match status {
            404 => ErrorCode::NotFound,
            405 => ErrorCode::MethodNotAllowed,
            501 => ErrorCode::NoSolver,
            400..=499 => ErrorCode::InvalidRequest,
            _ => ErrorCode::Internal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_statuses_agree() {
        for code in [
            ErrorCode::InvalidRequest,
            ErrorCode::NotFound,
            ErrorCode::MethodNotAllowed,
            ErrorCode::NoSolver,
            ErrorCode::Internal,
        ] {
            assert_eq!(ErrorCode::of_status(code.status()), code);
        }
        let body = serde_json::to_value(ErrorBody::new(ErrorCode::InUse, "used")).unwrap();
        assert_eq!(
            body,
            serde_json::json!({ "code": "in_use", "message": "used" })
        );
    }
}
