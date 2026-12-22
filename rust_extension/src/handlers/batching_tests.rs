//! Tests for the shared receive-and-drain helper and its configuration.
//!
//! The helper must return everything already queued, in order, up to the
//! configured bound, and must never wait for a command that has not arrived
//! yet. The unused-capacity case is the one that matters most under light
//! traffic: a single record must proceed while its sender stays alive, which
//! the barrier test shows without sleeping.

use std::sync::{Arc, Barrier};
use std::thread;

use super::*;
use crate::sync::bounded;

/// Reject zero-capacity batch configs at construction time.
#[test]
fn batch_config_rejects_zero_capacity() {
    assert_eq!(BatchConfig::new(0), Err(BatchConfigError::ZeroCapacity));
}

/// Preserve the configured capacity when construction succeeds.
#[test]
fn batch_config_accepts_positive_capacity() {
    let config = BatchConfig::new(3).expect("positive capacity should succeed");
    assert_eq!(config.capacity(), 3);
}

/// The default batch capacity matches the shared constant.
#[test]
fn batch_config_default_uses_shared_capacity() {
    assert_eq!(BatchConfig::default().capacity(), DEFAULT_BATCH_CAPACITY);
}

/// The helper's raw-capacity guard rejects zero without panicking.
///
/// `BatchConfig::new(0)` already fails, so this drives `recv_batch` through a
/// config that could only become zero if a future caller built one by hand.
/// The helper must still report the error rather than loop on an empty batch.
#[test]
fn recv_batch_rejects_zero_capacity() {
    let (_tx, rx) = bounded::<u8>(1);
    let zero = ZeroCapacityConfig;
    assert!(matches!(
        recv_batch(&rx, zero.into()),
        Err(BatchStartError::ZeroCapacity)
    ));
}

/// A config value that reaches the helper's guard with a zero capacity.
struct ZeroCapacityConfig;

impl From<ZeroCapacityConfig> for BatchConfig {
    fn from(_: ZeroCapacityConfig) -> Self {
        // The fields are private to this module, so building a zero config
        // here is the only way past the constructor.
        Self { capacity: 0 }
    }
}

/// Drain additional queued commands until the requested capacity is reached.
#[test]
fn recv_batch_collects_up_to_capacity() {
    let (tx, rx) = bounded(4);
    tx.send(1).expect("first command queued");
    tx.send(2).expect("second command queued");
    tx.send(3).expect("third command queued");

    let batch = recv_batch(&rx, BatchConfig::new(2).expect("non-zero")).expect("batch received");
    assert_eq!(batch, vec![1, 2]);

    let remainder =
        recv_batch(&rx, BatchConfig::new(2).expect("non-zero")).expect("batch received");
    assert_eq!(remainder, vec![3]);
}

/// A capacity larger than the queue returns exactly what is queued.
#[test]
fn recv_batch_returns_short_batch_when_queue_runs_dry() {
    let (tx, rx) = bounded(8);
    tx.send(1).expect("command queued");
    tx.send(2).expect("command queued");

    let batch = recv_batch(&rx, BatchConfig::new(64).expect("non-zero")).expect("batch received");
    assert_eq!(batch, vec![1, 2]);
}

/// Report disconnection when no command can be received.
#[test]
fn recv_batch_reports_disconnection_when_empty() {
    let (tx, rx) = bounded::<u8>(1);
    drop(tx);
    assert!(matches!(
        recv_batch(&rx, BatchConfig::new(1).expect("non-zero")),
        Err(BatchStartError::Disconnected)
    ));
}

/// Return the queued commands when the channel closes after the first one.
#[test]
fn recv_batch_returns_drained_commands_when_channel_closes() {
    let (tx, rx) = bounded(4);
    tx.send(7).expect("command queued");
    tx.send(8).expect("command queued");
    drop(tx);

    let batch = recv_batch(&rx, BatchConfig::new(4).expect("non-zero")).expect("batch received");
    assert_eq!(batch, vec![7, 8]);
}

/// A single available command proceeds while its sender stays connected.
///
/// The sender is held open across the drain and the assertion, so a helper
/// that waited for the batch to fill would block instead of returning one item.
#[test]
fn recv_batch_returns_one_of() {
    let (tx, rx) = bounded(4);
    tx.send(11).expect("command queued");

    let batch = recv_batch(&rx, BatchConfig::new(4).expect("non-zero")).expect("batch received");
    assert_eq!(batch, vec![11]);
    drop(tx);
}

/// A command queued after the drain started is left for the next batch.
#[test]
fn recv_batch_leaves_late_commands_for_the_next_batch() {
    let (tx, rx) = bounded(4);
    let drain_started = Arc::new(Barrier::new(2));
    let release_late_sender = Arc::new(Barrier::new(2));

    let sender_progress = Arc::clone(&drain_started);
    let sender_release = Arc::clone(&release_late_sender);
    let sender = thread::spawn(move || {
        // Queue the first command, then wait until the drain has certainly
        // begun before adding the second.
        tx.send(1).expect("first command queued");
        sender_progress.wait();
        sender_release.wait();
        tx.send(2).expect("second command queued");
        tx
    });

    drain_started.wait();
    let batch = recv_batch(&rx, BatchConfig::new(4).expect("non-zero"))
        .expect("the first batch must start on the queued command");
    assert_eq!(batch, vec![1]);

    release_late_sender.wait();
    let _tx = sender.join().expect("sender thread panicked");
    let next =
        recv_batch(&rx, BatchConfig::new(4).expect("non-zero")).expect("next batch received");
    assert_eq!(next, vec![2]);
}
