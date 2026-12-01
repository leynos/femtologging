//! Test-only module wiring for the crate root.
//!
//! The crate root declares the production modules and the public re-exports.
//! The integration-shaped unit tests live in top-level `src/*_tests.rs` files,
//! and declaring them here keeps the crate root within the repository's
//! 400-line limit. `#[path]` is required because a module declared from this
//! file would otherwise be looked up under `src/test_modules/`; each path is
//! relative to `src/`, where the test files live.

#[path = "test_utils/mod.rs"]
pub(crate) mod test_utils;
#[cfg(feature = "python")]
#[path = "traceback_capture_argument_repr_tests.rs"]
mod traceback_capture_argument_repr_tests;
#[cfg(feature = "python")]
#[path = "traceback_capture_budget_tests.rs"]
mod traceback_capture_budget_tests;
#[cfg(feature = "python")]
#[path = "traceback_capture_container_tests.rs"]
mod traceback_capture_container_tests;
#[cfg(feature = "python")]
#[path = "traceback_capture_containment_tests.rs"]
mod traceback_capture_containment_tests;
#[cfg(feature = "python")]
#[path = "traceback_capture_frame_tests.rs"]
mod traceback_capture_frame_tests;
#[cfg(feature = "python")]
#[path = "traceback_capture_graceful_degradation_tests.rs"]
mod traceback_capture_graceful_degradation_tests;
#[cfg(feature = "python")]
#[path = "traceback_capture_group_scan_tests.rs"]
mod traceback_capture_group_scan_tests;
#[cfg(feature = "python")]
#[path = "traceback_capture_group_tests.rs"]
mod traceback_capture_group_tests;
#[cfg(feature = "python")]
#[path = "traceback_capture_limits_tests.rs"]
mod traceback_capture_limits_tests;
#[cfg(feature = "python")]
#[path = "traceback_capture_note_tests.rs"]
mod traceback_capture_note_tests;
#[path = "traceback_capture_property_tests.rs"]
mod traceback_capture_property_tests;
#[cfg(feature = "python")]
#[path = "traceback_capture_stack_limits_tests.rs"]
mod traceback_capture_stack_limits_tests;
#[cfg(feature = "python")]
#[path = "traceback_capture_tests.rs"]
mod traceback_capture_tests;
