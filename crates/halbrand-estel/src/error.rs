use thiserror::Error;

pub type EstelResult<T> = Result<T, EstelError>;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EstelError {
    #[error("{detail}")]
    EmptyInput { detail: String },

    #[error("{detail}")]
    InvalidParameter { detail: String },
}

pub(crate) fn invalid<T>(detail: impl Into<String>) -> EstelResult<T> {
    Err(EstelError::InvalidParameter {
        detail: detail.into(),
    })
}

pub(crate) fn empty<T>(detail: impl Into<String>) -> EstelResult<T> {
    Err(EstelError::EmptyInput {
        detail: detail.into(),
    })
}
