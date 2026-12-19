//! Criterion entrypoint for handler batching at the default capacity.
//!
//! This passes the default drain capacity of 64 to the shared routines in
//! `support/handler_batching.rs`. The companion `handler_batching_single`
//! entrypoint registers the same benchmark IDs with capacity 1, so a saved
//! baseline from one can be compared against the other without reading the
//! environment at runtime.
//!
//! Run with:
//!
//! ```text
//! cargo bench --manifest-path rust_extension/Cargo.toml \
//!   --no-default-features --features python,test-util \
//!   --bench handler_batching
//! ```

#![cfg(feature = "test-util")]

#[path = "support/handler_batching.rs"]
mod support;
// The preloaded, gated consumer case shares the end-to-end helpers.
#[path = "support/handler_batching_gated.rs"]
mod support_gated;
// Declared adjacent workloads: flush intervals, Unicode, isolated records, and
// explicit-flush-heavy traffic.
#[path = "support/handler_batching_handoff.rs"]
mod support_handoff;
#[path = "support/handler_batching_workloads.rs"]
mod support_workloads;

use std::io::Write;

use criterion::{Criterion, criterion_group};

/// Drain capacity under measurement for this entrypoint.
const BATCH_CAPACITY: usize = 64;

/// Register the file and stream workloads at capacity 64.
fn benchmark_handler_batching(c: &mut Criterion) {
    support::file_workloads(c, BATCH_CAPACITY);
    support::stream_workloads(c, BATCH_CAPACITY);
    support_gated::file_workloads(c, BATCH_CAPACITY);
    support_gated::stream_workloads(c, BATCH_CAPACITY);
    support_workloads::file_interval_workloads(c, BATCH_CAPACITY);
    support_workloads::declared_workloads(c, BATCH_CAPACITY);
}

criterion_group!(benches, benchmark_handler_batching);

fn main() {
    match support_handoff::maybe_run_diagnostic() {
        Ok(true) => return,
        Ok(false) => {}
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "{error}");
            std::process::exit(2);
        }
    }
    benches();
    Criterion::default().configure_from_args().final_summary();
}
