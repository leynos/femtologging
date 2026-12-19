//! Compile-pass coverage for the const `BatchConfig` surface.
//!
//! `BatchConfig::new` and `BatchConfig::capacity` are used from constant
//! context, which is where the worker configurations need them. This fixture
//! stops compiling if either loses its `const` qualifier, so the guarantee
//! cannot regress silently. The type is `test-util`-gated, so the fixture runs
//! only in builds that expose it.

use _femtologging_rs::BatchConfig;

/// A drain bound established in constant position.
const BATCH: BatchConfig = match BatchConfig::new(64) {
    Ok(config) => config,
    Err(_) => panic!("64 is a non-zero capacity"),
};

/// The capacity is readable from constant position too.
const CAPACITY: usize = BATCH.capacity();

fn main() {
    assert_eq!(CAPACITY, 64);
}
