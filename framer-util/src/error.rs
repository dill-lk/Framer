//! Unified error type for FRAMER.
//!
//! Every fallible operation returns [`Result<T>`]. Errors are grouped by domain
//! so callers can match on the kind without string-parsing.

use std::fmt;

/// Convenient alias used throughout FRAMER.
pub type Result<T> = std::result::Result<T, FramerError>;

/// The single error type returned across the FRAMER crates.
#[derive(Debug, thiserror::Error)]
pub enum FramerError {
    /// I/O failure (file, socket, pipe).
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// The input data is malformed or violates the format spec.
    #[error("invalid data: {0}")]
    InvalidData(String),

    /// A feature/codec/format is recognised but not implemented yet.
    #[error("unsupported: {0}")]
    Unsupported(String),

    /// End of stream reached (often used as a control signal, not a hard error).
    #[error("end of stream")]
    Eof,

    /// A decoder/encoder needs more input before it can produce output.
    #[error("more input required")]
    NeedMoreInput,

    /// Invalid argument supplied by the caller.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    /// An error originating from a C library across the FFI boundary.
    #[error("ffi error in {lib}: code {code}")]
    Ffi {
        /// Name of the C library that produced the error.
        lib: &'static str,
        /// The numeric error code returned by the library.
        code: i64,
    },

    /// Catch-all for internal invariants that should not happen.
    #[error("internal error: {0}")]
    Internal(String),
}

impl FramerError {
    /// Helper to build an [`FramerError::InvalidData`] from any displayable value.
    pub fn invalid_data(msg: impl fmt::Display) -> Self {
        FramerError::InvalidData(msg.to_string())
    }

    /// Helper to build an [`FramerError::Unsupported`] from any displayable value.
    pub fn unsupported(msg: impl fmt::Display) -> Self {
        FramerError::Unsupported(msg.to_string())
    }

    /// Helper to build an [`FramerError::InvalidArgument`] from any displayable value.
    pub fn invalid_argument(msg: impl fmt::Display) -> Self {
        FramerError::InvalidArgument(msg.to_string())
    }

    /// True if this error represents end-of-stream (a normal control flow event).
    pub fn is_eof(&self) -> bool {
        matches!(self, FramerError::Eof)
    }
}
