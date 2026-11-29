//! Isolated high-cardinality tests for tracing target resolution.

use pyo3::prelude::*;
use serial_test::serial;
use std::sync::{Arc, OnceLock};
use tracing::callsite::{Callsite, Identifier};
use tracing::field::FieldSet;
use tracing::{Dispatch, Event, Level, Metadata, metadata::Kind};
use tracing_subscriber::prelude::*;

use super::FemtoTracingLayer;
use crate::handler::FemtoHandlerTrait;
use crate::logger::worker_count_for_test;
use crate::manager::{self, MAX_LOGGERS, named_logger_count_for_test};
use crate::test_utils::collecting_handler::CollectingHandler;
use crate::test_utils::logging_test_helpers::run_isolated_child;

/// Callsite metadata used to emit an event with a runtime-selected target.
struct DynamicTargetCallsite {
    /// Metadata associated with this unique callsite.
    metadata: OnceLock<&'static Metadata<'static>>,
}

impl Callsite for DynamicTargetCallsite {
    fn set_interest(&self, _interest: tracing::subscriber::Interest) {}

    fn metadata(&self) -> &Metadata<'_> {
        let Some(metadata) = self.metadata.get() else {
            panic!("callsite metadata should be initialized before dispatch");
        };
        metadata
    }
}

/// Build static tracing metadata around a caller-selected target.
fn metadata_for_target(target: String) -> &'static Metadata<'static> {
    // Tracing metadata is static by contract. This helper runs in a short-lived
    // child process, so leaking one target and callsite per event is bounded by
    // this test process and reclaimed when it exits.
    let target_name = Box::leak(target.into_boxed_str());
    let callsite = Box::leak(Box::new(DynamicTargetCallsite {
        metadata: OnceLock::new(),
    }));
    let fields = FieldSet::new(&[], Identifier(callsite));
    let metadata = Box::leak(Box::new(Metadata::new(
        "cardinality_event",
        target_name,
        Level::INFO,
        None,
        None,
        None,
        fields,
        Kind::EVENT,
    )));
    assert!(
        callsite.metadata.set(metadata).is_ok(),
        "each dynamic callsite receives metadata once",
    );
    metadata
}

fn emit_target(dispatch: &Dispatch, target: &str, disable_propagation: bool) -> PyResult<()> {
    let metadata = metadata_for_target(target.to_owned());
    if !dispatch.enabled(metadata) {
        return Err(pyo3::exceptions::PyRuntimeError::new_err(format!(
            "the subscriber should enable target {target:?}"
        )));
    }
    if disable_propagation {
        Python::attach(|py| -> PyResult<()> {
            manager::get_logger(py, target)?
                .borrow(py)
                .set_propagate(false);
            Ok(())
        })?;
    }
    let values = metadata.fields().value_set_all(&[]);
    dispatch.event(&Event::new(metadata, &values));
    Ok(())
}

fn dispatch_valid_targets(dispatch: &Dispatch) -> PyResult<()> {
    for index in 0..MAX_LOGGERS {
        emit_target(dispatch, &format!("tracing-bridge-{index}"), true)?;
    }
    Ok(())
}

fn dispatch_overflow_targets(dispatch: &Dispatch) -> PyResult<()> {
    for index in 0..3 {
        emit_target(dispatch, &format!("tracing-bridge-overflow-{index}"), false)?;
    }
    Ok(())
}

fn create_root_logger() -> PyResult<(Py<crate::FemtoLogger>, Arc<CollectingHandler>, usize)> {
    Python::attach(|py| {
        let root = manager::get_logger(py, "root")?;
        let handler = Arc::new(CollectingHandler::default());
        root.borrow(py)
            .add_handler(handler.clone() as Arc<dyn FemtoHandlerTrait>)?;
        let initial_worker_count = worker_count_for_test();
        if initial_worker_count == 0 {
            return Err(pyo3::exceptions::PyRuntimeError::new_err(
                "resolving root starts the pool",
            ));
        }
        Ok((root, handler, initial_worker_count))
    })
}

/// Return the logger names of every record the handler has collected.
fn collected_logger_names(handler: &CollectingHandler) -> Vec<String> {
    handler
        .collected()
        .iter()
        .map(|record| record.logger().to_owned())
        .collect()
}

/// Report whether `name` still resolves to the logger `expected` points at.
fn is_registered_as(py: Python<'_>, name: &str, expected: &Py<crate::FemtoLogger>) -> bool {
    manager::get_logger(py, name).is_ok_and(|logger| logger.is(expected))
}

/// Everything the post-saturation assertion needs to inspect.
///
/// The inputs are grouped so the assertion takes one argument and its panic
/// location still points at the test line.
struct SaturatedState<'py> {
    /// Interpreter handle used for every logger lookup.
    py: Python<'py>,
    /// The root logger that must receive the overflow.
    root: &'py Py<crate::FemtoLogger>,
    /// The first bounded logger, whose identity must survive saturation.
    first: &'py Py<crate::FemtoLogger>,
    /// Handler collecting the records root received.
    handler: &'py CollectingHandler,
    /// Worker count observed before saturation, which must not change.
    initial_worker_count: usize,
}

/// Assert that root received the overflow and the registry stayed bounded.
#[track_caller]
fn assert_saturated_state(state: &SaturatedState<'_>) {
    let SaturatedState {
        py,
        root,
        first,
        handler,
        initial_worker_count,
    } = *state;
    assert!(
        root.borrow(py).flush_handlers(),
        "root should drain its queue",
    );
    assert_eq!(
        collected_logger_names(handler),
        vec!["root"; 3],
        "events beyond the cap must reach the existing root logger",
    );
    assert!(
        is_registered_as(py, "tracing-bridge-0", first),
        "existing logger identity must survive saturation",
    );
    assert!(
        is_registered_as(py, "root", root),
        "root identity must survive saturation",
    );
    assert_eq!(
        named_logger_count_for_test(),
        MAX_LOGGERS,
        "the named logger registry must stay at its cap",
    );
    assert_eq!(
        worker_count_for_test(),
        initial_worker_count,
        "the dispatch worker count must not track target cardinality",
    );
}

#[test]
fn tracing_target_resolution_keeps_cardinality_bounded() {
    run_isolated_child("tracing_target_saturation_child")
        .expect("the isolated tracing test should start");
}

// The registry this child saturates is process-global, so it must not overlap
// another ignored test that resets or saturates it. The heavy workflow's
// ignored lanes run with default test threads, and a previous child in the same
// process leaves the registry full, so the test resets it before measuring.
#[serial]
#[test]
#[ignore = "run in a fresh process because the manager is process-global"]
fn tracing_target_saturation_child() {
    // A direct `--ignored` run shares this process with its siblings; the
    // fresh-process parent already starts with an empty registry.
    manager::reset_manager();
    let subscriber = tracing_subscriber::registry().with(FemtoTracingLayer);
    let dispatch = Dispatch::new(subscriber);
    let (root, handler, initial_worker_count) =
        create_root_logger().expect("root logger setup should succeed");

    dispatch_valid_targets(&dispatch).expect("valid tracing targets should dispatch");

    assert_eq!(
        named_logger_count_for_test(),
        MAX_LOGGERS,
        "valid tracing targets should fill, but not exceed, the cap",
    );
    assert_eq!(
        worker_count_for_test(),
        initial_worker_count,
        "dispatch worker count must not track target count",
    );

    let first = Python::attach(|py| {
        manager::get_logger(py, "tracing-bridge-0").expect("first logger remains")
    });
    dispatch_overflow_targets(&dispatch).expect("overflow tracing targets should dispatch");
    Python::attach(|py| {
        assert_saturated_state(&SaturatedState {
            py,
            root: &root,
            first: &first,
            handler: &handler,
            initial_worker_count,
        });
    });
}
