//! Criterion entrypoint for the capacity-one handler batching baseline.
//!
//! This passes a drain capacity of 1 to the shared routines in
//! `support/handler_batching.rs`, reproducing the per-record behaviour against
//! which `handler_batching` is compared. Benchmark IDs match the batched
//! entrypoint exactly, so Criterion can compare saved baselines across the two
//! targets.
//!
//! Run with:
//!
//! ```text
//! cargo bench --manifest-path rust_extension/Cargo.toml \
//!   --no-default-features --features python,test-util \
//!   --bench handler_batching_single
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
const BATCH_CAPACITY: usize = 1;

/// Register the file and stream workloads at capacity 1.
fn benchmark_handler_batching_single(c: &mut Criterion) {
    support::file_workloads(c, BATCH_CAPACITY);
    support::stream_workloads(c, BATCH_CAPACITY);
    support_gated::file_workloads(c, BATCH_CAPACITY);
    support_gated::stream_workloads(c, BATCH_CAPACITY);
    support_workloads::file_interval_workloads(c, BATCH_CAPACITY);
    support_workloads::declared_workloads(c, BATCH_CAPACITY);
}

criterion_group!(benches, benchmark_handler_batching_single);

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
