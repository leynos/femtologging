//! Handler builders and associated traits.
//!
//! Provides a minimal builder API for constructing handlers in a
//! type‑safe manner. Each builder implements [`HandlerBuilderTrait`]
//! which returns a boxed [`FemtoHandlerTrait`] ready for registration
//! with a logger.

use std::io;

use pyo3::create_exception;
use thiserror::Error;

use crate::handler::FemtoHandlerTrait;

// EP-M2 prototype: only the contract tests call this helper until integration.
#[cfg(test)]
pub(crate) mod batch_io;
pub(crate) mod batching;
mod builder_macros;
pub(crate) mod common;
pub mod file;
pub mod file_builder;
mod formatter_id;
pub mod http_builder;
pub mod rotating;
pub mod rotating_builder;
pub mod socket_builder;
pub mod stream_builder;
pub(crate) mod telemetry;
#[cfg(test)]
pub mod test_helpers;
pub mod timed_rotating;
pub mod timed_rotating_builder;

pub use file_builder::FileHandlerBuilder;
pub use formatter_id::FormatterId;
pub use http_builder::HTTPHandlerBuilder;
pub use rotating::FemtoRotatingFileHandler;
#[cfg(feature = "python")]
pub use rotating::HandlerOptions;
pub use rotating_builder::RotatingFileHandlerBuilder;
pub use socket_builder::SocketHandlerBuilder;
pub use stream_builder::StreamHandlerBuilder;
pub use timed_rotating::FemtoTimedRotatingFileHandler;
#[cfg(feature = "python")]
pub use timed_rotating::{TIMED_ROTATION_VALIDATION_MSG, TimedHandlerOptions};
pub use timed_rotating_builder::TimedRotatingFileHandlerBuilder;

// Define module-level Python exceptions for explicit handling on the Python side.
create_exception!(
    _femtologging_rs,
    HandlerConfigError,
    pyo3::exceptions::PyException,
    "Raised when a handler is configured with invalid options, such as a zero capacity."
);
create_exception!(
    _femtologging_rs,
    HandlerIOError,
    pyo3::exceptions::PyException,
    "Raised when a handler cannot be created because an underlying I/O operation failed."
);

/// Errors that may occur while building a handler.
#[derive(Debug, Error)]
pub enum HandlerBuildError {
    /// Invalid user supplied configuration.
    #[error("invalid handler configuration: {0}")]
    InvalidConfig(String),
    /// Underlying I/O error whilst creating the handler.
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl From<HandlerBuildError> for pyo3::PyErr {
    fn from(err: HandlerBuildError) -> Self {
        match err {
            HandlerBuildError::InvalidConfig(msg) => HandlerConfigError::new_err(msg),
            HandlerBuildError::Io(ioe) => HandlerIOError::new_err(ioe.to_string()),
        }
    }
}

/// Trait implemented by all handler builders.
///
/// Builders return boxed [`FemtoHandlerTrait`] objects so the caller can
/// register them without knowing the concrete handler type.
pub trait HandlerBuilderTrait: Send + Sync {
    /// The concrete handler type that `build_inner` produces.
    type Handler: FemtoHandlerTrait;

    /// Construct the handler from the builder's settings, keeping its concrete type.
    ///
    /// # Errors
    ///
    /// Returns [`HandlerBuildError`] when the configuration is invalid or an I/O
    /// setup step fails.
    fn build_inner(&self) -> Result<Self::Handler, HandlerBuildError>;

    /// Build the handler instance, returning a boxed trait object.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`HandlerBuilderTrait::build_inner`], propagated
    /// from the concrete handler construction.
    fn build(&self) -> Result<Box<dyn FemtoHandlerTrait>, HandlerBuildError> {
        let handler = self.build_inner()?;
        Ok(Box::new(handler))
    }
}
