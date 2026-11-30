//! Shared scaffolding for tracing bridge regression tests.
//!
//! The helpers attach a collecting handler, run a closure inside a registry
//! subscriber that uses [`FemtoTracingLayer`], flush the logger, and expose the
//! collected records. They touch the process-global manager, so every test that
//! calls them is marked `#[serial]` in its own module.

use std::sync::Arc;

use pyo3::Python;
use tracing_subscriber::prelude::*;

use super::FemtoTracingLayer;
use crate::handler::FemtoHandlerTrait;
use crate::log_record::FemtoLogRecord;
use crate::manager;
use crate::test_utils::collecting_handler::CollectingHandler;

/// Run one bridged event against a fresh collecting handler.
pub(crate) fn run_bridged_event_test<F>(
    logger_name: &str,
    emit: F,
) -> pyo3::PyResult<Vec<FemtoLogRecord>>
where
    F: FnOnce(),
{
    manager::reset_manager();
    let handler = Arc::new(CollectingHandler::default());
    Python::attach(|py| -> pyo3::PyResult<()> {
        let logger = manager::get_logger(py, logger_name)?;
        logger.borrow(py).clear_handlers();
        logger
            .borrow(py)
            .add_handler(handler.clone() as Arc<dyn FemtoHandlerTrait>)?;
        Ok(())
    })?;

    let subscriber = tracing_subscriber::registry().with(FemtoTracingLayer);
    tracing::subscriber::with_default(subscriber, emit);

    Python::attach(|py| -> pyo3::PyResult<()> {
        let logger = manager::get_logger(py, logger_name)?;
        assert!(
            logger.borrow(py).flush_handlers(),
            "flush should drain the queue"
        );
        Ok(())
    })?;
    Ok(handler.collected())
}

/// Borrow the single record a bridge test expects.
pub(crate) fn only_record(records: &[FemtoLogRecord]) -> &FemtoLogRecord {
    let [record] = records else {
        panic!("the bridge should collect exactly one record");
    };
    record
}

/// Return how many records final context admission dropped for `logger_name`.
pub(crate) fn context_dropped(logger_name: &str) -> u64 {
    Python::attach(|py| {
        manager::get_logger(py, logger_name)
            .expect("logger should exist")
            .borrow(py)
            .get_context_dropped()
    })
}
