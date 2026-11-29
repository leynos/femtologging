//! Python module registration for feature-gated bindings.
//!
//! This module consolidates all Python-specific class and function
//! registrations, keeping the main `lib.rs` cleaner and reducing
//! scattered `#[cfg(feature = "python")]` annotations.

use pyo3::{Bound, PyResult, prelude::*, wrap_pyfunction};

use crate::{
    ConfigBuilder, FemtoHTTPHandler, FemtoSocketHandler, FileHandlerBuilder, FilterBuildErrorPy,
    FormatterBuilder, HTTPHandlerBuilder, LevelFilterBuilder, LoggerConfigBuilder,
    LoggerMutationBuilder, NameFilterBuilder, PythonCallbackFilterBuilder,
    RotatingFileHandlerBuilder, RuntimeConfigBuilder, SocketHandlerBuilder, StreamHandlerBuilder,
    TimedRotatingFileHandlerBuilder,
    handlers::{
        common::PyOverflowPolicy,
        rotating::{HandlerOptions, PyRotatingFileHandler, ROTATION_VALIDATION_MSG},
        socket_builder::BackoffOverrides,
        timed_rotating::{
            PyTimedRotatingFileHandler, TIMED_ROTATION_VALIDATION_MSG, TimedHandlerOptions,
        },
    },
};

/// Register Python-only builders and errors with the module.
///
/// The helper collects registrations in one place, keeping conditional
/// compilation tidy. It is invoked by [`_femtologging_rs`] during
/// initialisation.
pub(crate) fn add_python_bindings(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    // Group type registrations to keep future additions concise.
    for (name, ty) in [
        (
            "StreamHandlerBuilder",
            py.get_type::<StreamHandlerBuilder>(),
        ),
        ("OverflowPolicy", py.get_type::<PyOverflowPolicy>()),
        (
            "SocketHandlerBuilder",
            py.get_type::<SocketHandlerBuilder>(),
        ),
        ("FileHandlerBuilder", py.get_type::<FileHandlerBuilder>()),
        ("HTTPHandlerBuilder", py.get_type::<HTTPHandlerBuilder>()),
        (
            "RotatingFileHandlerBuilder",
            py.get_type::<RotatingFileHandlerBuilder>(),
        ),
        (
            "TimedRotatingFileHandlerBuilder",
            py.get_type::<TimedRotatingFileHandlerBuilder>(),
        ),
        ("LevelFilterBuilder", py.get_type::<LevelFilterBuilder>()),
        ("NameFilterBuilder", py.get_type::<NameFilterBuilder>()),
        (
            "PythonCallbackFilterBuilder",
            py.get_type::<PythonCallbackFilterBuilder>(),
        ),
        ("FilterBuildError", py.get_type::<FilterBuildErrorPy>()),
        ("ConfigBuilder", py.get_type::<ConfigBuilder>()),
        ("LoggerConfigBuilder", py.get_type::<LoggerConfigBuilder>()),
        (
            "RuntimeConfigBuilder",
            py.get_type::<RuntimeConfigBuilder>(),
        ),
        (
            "LoggerMutationBuilder",
            py.get_type::<LoggerMutationBuilder>(),
        ),
        ("FormatterBuilder", py.get_type::<FormatterBuilder>()),
    ] {
        m.add(name, ty)?;
    }
    Ok(())
}

/// Register Python-only classes with the module.
pub(crate) fn register_python_classes(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<FemtoSocketHandler>()?;
    m.add_class::<FemtoHTTPHandler>()?;
    m.add_class::<PyRotatingFileHandler>()?;
    m.add_class::<PyTimedRotatingFileHandler>()?;
    m.add_class::<HandlerOptions>()?;
    m.add_class::<TimedHandlerOptions>()?;
    m.add_class::<BackoffOverrides>()?;
    m.add("ROTATION_VALIDATION_MSG", ROTATION_VALIDATION_MSG)?;
    m.add(
        "TIMED_ROTATION_VALIDATION_MSG",
        TIMED_ROTATION_VALIDATION_MSG,
    )?;
    Ok(())
}

/// Reports how many stream-handler calls are blocked in a wait.
///
/// The shutdown regression tests release a gated formatter only once the
/// native call has entered its wait, so they do not depend on elapsed time.
/// The function exists only when the extension is built with `test-util`.
#[cfg(feature = "test-util")]
#[pyfunction]
#[pyo3(name = "_stream_waiter_count")]
fn stream_waiter_count_for_test() -> usize {
    crate::stream_handler::waiting_count()
}

/// Register Python-only functions with the module.
pub(crate) fn register_python_functions(m: &Bound<'_, PyModule>) -> PyResult<()> {
    register_configuration_functions(m)?;
    #[cfg(feature = "test-util")]
    {
        register_flush_wait_functions(m)?;
        #[cfg(not(loom))]
        register_fork_guard_test_functions(m)?;
        register_gil_release_test_functions(m)?;
        register_rotation_test_functions(m)?;
    }
    register_dispatch_functions(m)?;
    Ok(())
}

/// Register Python-only classes, builder bindings, and functions.
///
/// One helper per registration phase keeps the module initialiser a short,
/// ordered list of steps, matching the order the bindings have always been
/// exposed in.
pub(crate) fn register_python_bindings(m: &Bound<'_, PyModule>) -> PyResult<()> {
    register_python_classes(m)?;
    add_python_bindings(m)?;
    register_python_functions(m)?;
    Ok(())
}

/// Register the configuration and rotation-control entry points.
fn register_configuration_functions(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(crate::file_config::parse_ini_file, m)?)?;
    Ok(())
}

/// Register the test-only entry points that Python fixtures drive.
#[cfg(feature = "test-util")]
fn register_flush_wait_functions(m: &Bound<'_, PyModule>) -> PyResult<()> {
    use crate::handlers::rotating::{
        clear_rotating_fresh_failure_for_test, force_rotating_fresh_failure_for_test,
    };
    use crate::logger::flush_test::{
        cancel_flush_wait_for_test, drain_flush_signals_for_test, wait_for_flush_entry_for_test,
    };
    m.add_function(wrap_pyfunction!(force_rotating_fresh_failure_for_test, m)?)?;
    m.add_function(wrap_pyfunction!(clear_rotating_fresh_failure_for_test, m)?)?;
    m.add_function(wrap_pyfunction!(wait_for_flush_entry_for_test, m)?)?;
    m.add_function(wrap_pyfunction!(cancel_flush_wait_for_test, m)?)?;
    m.add_function(wrap_pyfunction!(drain_flush_signals_for_test, m)?)?;
    Ok(())
}

/// Register the test-only shard-guard fork hooks.
#[cfg(all(feature = "test-util", not(loom)))]
fn register_fork_guard_test_functions(m: &Bound<'_, PyModule>) -> PyResult<()> {
    use crate::logger::fork_guard_test::{
        arm_fork_guard_for_test, disarm_fork_guard_for_test, fork_guard_entered_for_test,
        release_fork_guard_for_test,
    };
    m.add_function(wrap_pyfunction!(arm_fork_guard_for_test, m)?)?;
    m.add_function(wrap_pyfunction!(fork_guard_entered_for_test, m)?)?;
    m.add_function(wrap_pyfunction!(release_fork_guard_for_test, m)?)?;
    m.add_function(wrap_pyfunction!(disarm_fork_guard_for_test, m)?)?;
    Ok(())
}

/// Register the test-only GIL-release observation hooks.
#[cfg(feature = "test-util")]
fn register_gil_release_test_functions(m: &Bound<'_, PyModule>) -> PyResult<()> {
    use crate::gil_release_test::{
        gil_release_observations_for_test, note_python_thread_ran_for_test,
        reset_gil_release_observations_for_test, wait_for_wait_in_flight_for_test,
    };
    m.add_function(wrap_pyfunction!(note_python_thread_ran_for_test, m)?)?;
    m.add_function(wrap_pyfunction!(gil_release_observations_for_test, m)?)?;
    m.add_function(wrap_pyfunction!(
        reset_gil_release_observations_for_test,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(wait_for_wait_in_flight_for_test, m)?)?;
    Ok(())
}

/// Register the test-only timed-rotation control hooks.
#[cfg(feature = "test-util")]
fn register_rotation_test_functions(m: &Bound<'_, PyModule>) -> PyResult<()> {
    use crate::handlers::timed_rotating::{
        clear_timed_rotation_test_times_for_test, set_timed_rotation_test_times_for_test,
    };
    m.add_function(wrap_pyfunction!(set_timed_rotation_test_times_for_test, m)?)?;
    m.add_function(wrap_pyfunction!(
        clear_timed_rotation_test_times_for_test,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(stream_waiter_count_for_test, m)?)?;
    Ok(())
}

/// Register the frame filter and module-level convenience entry points.
fn register_dispatch_functions(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(crate::frame_filter_py::filter_frames, m)?)?;
    m.add_function(wrap_pyfunction!(
        crate::frame_filter_py::get_logging_infrastructure_patterns,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(crate::convenience_functions::py_debug, m)?)?;
    m.add_function(wrap_pyfunction!(crate::convenience_functions::py_info, m)?)?;
    m.add_function(wrap_pyfunction!(crate::convenience_functions::py_warn, m)?)?;
    m.add_function(wrap_pyfunction!(crate::convenience_functions::py_error, m)?)?;
    m.add_function(wrap_pyfunction!(
        crate::convenience_functions::py_validate_log_context,
        m
    )?)?;
    Ok(())
}

/// Register log-compat functions when both python and log-compat features
/// are enabled.
#[cfg(feature = "log-compat")]
pub(crate) fn register_log_compat_functions(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(crate::log_compat::setup_rust_logging, m)?)?;
    register_log_compat_test_functions(m)?;
    Ok(())
}

/// Register the log-compat hooks that only a `test-util` build compiles.
#[cfg(all(feature = "log-compat", feature = "test-util"))]
fn register_log_compat_test_functions(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(crate::log_compat::rust_log_enabled, m)?)?;
    m.add_function(wrap_pyfunction!(crate::log_compat::rust_log_max_level, m)?)?;
    m.add_function(wrap_pyfunction!(crate::log_compat::emit_rust_log, m)?)?;
    m.add_function(wrap_pyfunction!(
        crate::log_compat::install_test_global_rust_logger,
        m
    )?)?;
    Ok(())
}

/// Without `test-util` there are no log-compat test hooks to register.
#[cfg(all(feature = "log-compat", not(feature = "test-util")))]
fn register_log_compat_test_functions(_m: &Bound<'_, PyModule>) -> PyResult<()> {
    Ok(())
}

/// Register tracing-compat functions when both python and tracing-compat
/// features are enabled.
#[cfg(feature = "tracing-compat")]
pub(crate) fn register_tracing_compat_functions(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(
        crate::tracing_compat::python::setup_rust_tracing,
        m
    )?)?;
    register_tracing_compat_test_functions(m)?;
    Ok(())
}

/// Register the tracing-compat hooks that only a `test-util` build compiles.
#[cfg(all(feature = "tracing-compat", feature = "test-util"))]
fn register_tracing_compat_test_functions(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(
        crate::tracing_compat::python::emit_rust_tracing_event,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(
        crate::tracing_compat::python::emit_rust_tracing_structured_event,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(
        crate::tracing_compat::python::emit_rust_tracing_span_event,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(
        crate::tracing_compat::python::install_test_global_tracing_subscriber,
        m
    )?)?;
    Ok(())
}

/// Without `test-util` there are no tracing-compat test hooks to register.
#[cfg(all(feature = "tracing-compat", not(feature = "test-util")))]
fn register_tracing_compat_test_functions(_m: &Bound<'_, PyModule>) -> PyResult<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Ensure Python-only bindings register expected types.

    use super::*;
    use pyo3::{
        Python,
        types::{PyModule, PyType},
    };
    use rstest::{fixture, rstest};

    /// Function pointer used to register one Python extension module's types.
    type RegisterFn = for<'py> fn(&Bound<'py, PyModule>) -> PyResult<()>;

    /// Expected type names and validation messages for one registration case.
    #[derive(Clone, Copy)]
    struct ModuleRegistrationCase {
        /// Python module name passed to the registration function.
        module_name: &'static str,
        /// Registration function exercised by this case.
        register_fn: RegisterFn,
        /// Type names that must be visible after registration.
        type_names: &'static [&'static str],
        /// Optional expected rotation-validation error text.
        expected_rotation_validation_msg: Option<&'static str>,
        /// Optional expected timed-rotation validation error text.
        expected_timed_rotation_validation_msg: Option<&'static str>,
    }

    #[fixture]
    fn bindings_registration_case() -> ModuleRegistrationCase {
        ModuleRegistrationCase {
            module_name: "test",
            register_fn: add_python_bindings,
            type_names: &[
                "StreamHandlerBuilder",
                "SocketHandlerBuilder",
                "OverflowPolicy",
                "FileHandlerBuilder",
                "HTTPHandlerBuilder",
                "RotatingFileHandlerBuilder",
                "TimedRotatingFileHandlerBuilder",
                "LevelFilterBuilder",
                "NameFilterBuilder",
                "PythonCallbackFilterBuilder",
                "FilterBuildError",
                "ConfigBuilder",
                "LoggerConfigBuilder",
                "RuntimeConfigBuilder",
                "LoggerMutationBuilder",
                "FormatterBuilder",
            ],
            expected_rotation_validation_msg: None,
            expected_timed_rotation_validation_msg: None,
        }
    }

    #[fixture]
    fn rotating_registration_case() -> ModuleRegistrationCase {
        ModuleRegistrationCase {
            module_name: "_femtologging_rs",
            register_fn: register_python_classes,
            type_names: &[
                "FemtoSocketHandler",
                "FemtoHTTPHandler",
                "FemtoRotatingFileHandler",
                "FemtoTimedRotatingFileHandler",
                "HandlerOptions",
                "TimedHandlerOptions",
                "BackoffConfig",
            ],
            expected_rotation_validation_msg: Some(ROTATION_VALIDATION_MSG),
            expected_timed_rotation_validation_msg: Some(TIMED_ROTATION_VALIDATION_MSG),
        }
    }

    fn assert_string_attr(
        module: &Bound<'_, PyModule>,
        attr_name: &str,
        expected: &str,
    ) -> PyResult<()> {
        let attr = module.getattr(attr_name)?;
        let value: &str = attr.extract()?;
        assert_eq!(value, expected);
        Ok(())
    }

    #[rstest]
    #[case::bindings(bindings_registration_case())]
    #[case::rotating(rotating_registration_case())]
    fn module_registers_expected_bindings(#[case] case_data: ModuleRegistrationCase) {
        Python::attach(|py| {
            let module =
                PyModule::new(py, case_data.module_name).expect("failed to create test module");
            (case_data.register_fn)(&module).expect("failed to register python bindings");
            for name in case_data.type_names {
                let attr = module
                    .getattr(name)
                    .expect("expected attribute not found on module");
                attr.cast::<PyType>()
                    .expect("attribute is not a Python type");
            }
            if let Some(expected) = case_data.expected_rotation_validation_msg {
                assert_string_attr(&module, "ROTATION_VALIDATION_MSG", expected)
                    .expect("rotation validation message must match");
            }
            if let Some(expected) = case_data.expected_timed_rotation_validation_msg {
                assert_string_attr(&module, "TIMED_ROTATION_VALIDATION_MSG", expected)
                    .expect("timed rotation validation message must match");
            }
        });
    }
}
