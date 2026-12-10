//! Generated ordering evidence for the stream flush barrier.
//!
//! Bounded command sequences mix records and explicit flushes; the worker's
//! writer and acknowledgement event trace is compared with a sequential model
//! of the same commands. The scripted writer and its helpers live beside the
//! failure tests in `worker_batching_error_tests.rs`.

use proptest::prelude::*;

use super::worker_batching_error_tests::{Event, ScriptedWriter, record, written_bytes};
use super::*;
use crate::formatter::DefaultFormatter;
use crate::sync::bounded;

/// One generated command in the barrier model.
#[derive(Clone, Copy, Debug)]
enum Generated {
    /// A record with a distinguishable message.
    Record(usize),
    /// An explicit flush with its own acknowledgement.
    Flush,
}

/// Generate a bounded sequence of records and flushes.
fn command_sequence() -> impl Strategy<Value = Vec<Generated>> {
    proptest::collection::vec(
        proptest::prop_oneof![
            (0usize..8).prop_map(Generated::Record),
            proptest::prelude::Just(Generated::Flush),
        ],
        0..12,
    )
}

proptest! {
    /// Every acknowledged flush follows the submission of the records queued
    /// before it, and no later record is written before that acknowledgement.
    ///
    /// The writer polls the acknowledgement channels at every write and flush
    /// boundary, so each acknowledgement appears in the trace at the first
    /// boundary after the worker sent it. The model records the byte position
    /// at which every flush and every acknowledgement must occur; comparing
    /// the trace with the model catches an acknowledgement that moved ahead of
    /// a preceding record or a later record that overtook it.
    #[test]
    fn acknowledgement_barrier_matches_the_sequential_model(sequence in command_sequence()) {
        let mut writer = ScriptedWriter::new(Vec::new());
        let mut commands = Vec::new();
        for command in &sequence {
            match command {
                Generated::Record(index) => commands.push(record(&format!("r{index}"))),
                Generated::Flush => {
                    let (ack_tx, ack_rx) = bounded(1);
                    writer.register_ack(ack_rx);
                    commands.push(StreamCommand::Flush(ack_tx, None));
                }
            }
        }

        handle_command_batch(&mut writer, &DefaultFormatter, commands);
        // Observe acknowledgements sent after the last write or flush.
        writer.poll_acks();

        let mut expected = String::new();
        let mut expected_ack_positions = Vec::new();
        let mut has_pending_records = false;
        for command in &sequence {
            match command {
                Generated::Record(index) => {
                    expected.push_str(&format!("core [INFO] r{index}\n"));
                    has_pending_records = true;
                }
                Generated::Flush => {
                    expected_ack_positions.push(expected.len());
                    has_pending_records = false;
                }
            }
        }
        let mut expected_flush_positions = expected_ack_positions.clone();
        if has_pending_records {
            expected_flush_positions.push(expected.len());
        }

        let events = writer.events();
        prop_assert_eq!(written_bytes(&events), expected);

        let mut position = 0usize;
        let mut ack_positions = Vec::new();
        let mut flush_positions = Vec::new();
        for event in &events {
            match event {
                Event::Write(bytes) => position += bytes.len(),
                Event::Flush => flush_positions.push(position),
                Event::Ack(is_ok) => {
                    prop_assert!(*is_ok, "every flush must acknowledge success");
                    ack_positions.push(position);
                }
            }
        }
        prop_assert_eq!(&flush_positions, &expected_flush_positions);
        prop_assert_eq!(&ack_positions, &expected_ack_positions);
        prop_assert_eq!(
            ack_positions.len(),
            sequence
                .iter()
                .filter(|command| matches!(command, Generated::Flush))
                .count(),
            "every flush command must be acknowledged",
        );
    }
}
