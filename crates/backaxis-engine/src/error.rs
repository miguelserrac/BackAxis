//! Error kinds of the engine. The server maps each kind to the HTTP status of the public API.

use std::fmt;

use serde_json::Value;

/// One validation error, shaped as the API reports it (`type`, `loc`, `msg`, `input`, `ctx`).
#[derive(Debug, Clone, PartialEq)]
pub struct FieldError {
    pub kind: String,
    pub loc: Vec<Value>,
    pub msg: String,
    pub input: Value,
    pub ctx: Option<Value>,
}

#[derive(Debug, Clone)]
pub enum Error {
    /// Invalid request or parameters.
    Value(String),
    /// Market data could not be obtained; `offline` when there is no connection.
    Data { msg: String, offline: bool },
    /// The job was cancelled.
    Cancelled { job_id: String },
    /// A request or spec that does not match its schema.
    Validation { model: String, errors: Vec<FieldError> },
    /// Anything unexpected.
    Internal(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn value(msg: impl Into<String>) -> Self {
        Error::Value(msg.into())
    }

    pub fn data(msg: impl Into<String>) -> Self {
        Error::Data { msg: msg.into(), offline: false }
    }

    pub fn is_offline(&self) -> bool {
        matches!(self, Error::Data { offline: true, .. })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Value(m) | Error::Data { msg: m, .. } | Error::Internal(m) => f.write_str(m),
            Error::Cancelled { .. } => f.write_str(&crate::i18n::tr("Operation cancelled", &[])),
            Error::Validation { model, errors } => {
                let n = errors.len();
                write!(f, "{n} validation error{} for {model}", if n == 1 { "" } else { "s" })?;
                for e in errors {
                    let loc: Vec<String> =
                        e.loc.iter().map(|p| p.as_str().map_or_else(|| p.to_string(), str::to_string)).collect();
                    if loc.is_empty() {
                        write!(f, "\n  {}", e.msg)?;
                    } else {
                        write!(f, "\n{}\n  {}", loc.join("."), e.msg)?;
                    }
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for Error {}
