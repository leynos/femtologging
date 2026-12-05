//! Tests for the Python message interpolation boundary.
//!
//! Accounting tests are native and run in every lane that compiles tests. The
//! Python-facing tests live behind the `python` feature because they need an
//! interpreter.

#[path = "accounting.rs"]
mod accounting;

#[cfg(feature = "python")]
#[path = "guards.rs"]
mod guards;

#[path = "properties.rs"]
mod properties;

#[path = "generated_coverage.rs"]
mod generated_coverage;

#[cfg(feature = "python")]
#[path = "chunking.rs"]
mod chunking;

#[path = "behaviour.rs"]
mod behaviour;

#[path = "snapshots.rs"]
mod snapshots;

#[cfg(feature = "python")]
#[path = "fatal.rs"]
mod fatal;
