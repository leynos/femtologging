//! Behaviour scenarios for ordered batched handler output.
//!
//! These scenarios drive the public file-handler surface over an instrumented
//! writer. They complement the unit and property tests by exercising the whole
//! worker: queue, drain, formatting, vectored submission, flush, and close. The
//! writer records every accepted byte and every flush, so ordering and
//! flush-barrier claims are observed rather than inferred.

use std::io::{self, Seek, SeekFrom, Write};
use std::sync::mpsc;
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::Duration;

use _femtologging_rs::{
    DefaultFormatter, FemtoFileHandler, FemtoHandlerTrait, FemtoLevel, FemtoLogRecord,
    OverflowPolicy, TestConfig,
};
use rstest::fixture;
// 0.6.0 exposes the macros from the macro crate rather than re-exporting them
// at the runtime crate's root.
use rstest_bdd_macros::{given, scenario, then, when};

/// Bytes each writer call accepts when the scenario caps progress.
const SHORT_WRITE_BYTES: usize = 3;

/// How long a scenario waits for the worker to reach its startup gate.
const STARTUP_WAIT: Duration = Duration::from_secs(5);

/// One observed writer operation.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    /// Bytes accepted by a write call.
    Written(Vec<u8>),
    /// A flush call.
    Flushed,
}

/// Instrumented writer shared between the worker and the scenario.
#[derive(Clone, Default)]
struct Recorder {
    /// Accepted bytes and flush events in order.
    events: Arc<Mutex<Vec<Event>>>,
    /// Maximum bytes accepted per call; `usize::MAX` accepts everything.
    limit: Option<usize>,
}

impl Recorder {
    /// A recorder that accepts every byte offered.
    fn complete() -> Self {
        Self::default()
    }

    /// A recorder that accepts at most [`SHORT_WRITE_BYTES`] per call.
    fn short() -> Self {
        Self {
            limit: Some(SHORT_WRITE_BYTES),
            ..Self::default()
        }
    }

    /// Append one event, recovering from poisoning as the bytes remain valid.
    fn record(&self, event: Event) {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event);
    }

    /// Return the accepted bytes concatenated.
    fn text(&self) -> String {
        let events = self
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut bytes = Vec::new();
        for event in events.iter() {
            if let Event::Written(chunk) = event {
                bytes.extend_from_slice(chunk);
            }
        }
        String::from_utf8(bytes).expect("formatted output must be UTF-8")
    }

    /// Number of flush events observed.
    fn flushes(&self) -> usize {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|event| **event == Event::Flushed)
            .count()
    }
}

impl Write for Recorder {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let limit = self.limit.unwrap_or(usize::MAX);
        let accepted = limit.min(buf.len());
        if accepted == 0 && !buf.is_empty() {
            return Err(io::Error::from(io::ErrorKind::WriteZero));
        }
        let accepted_bytes = buf.get(..accepted).unwrap_or(buf);
        self.record(Event::Written(accepted_bytes.to_vec()));
        Ok(accepted)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.record(Event::Flushed);
        Ok(())
    }
}

impl Seek for Recorder {
    fn seek(&mut self, _pos: SeekFrom) -> io::Result<u64> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// Scenario state shared by the steps.
#[derive(Default)]
struct World {
    /// Instrumented writer the handler owns a clone of.
    recorder: Option<Recorder>,
    /// Handler under test, closed by the final step.
    handler: Option<FemtoFileHandler>,
    /// Expected output lines, in logging order.
    expected: Vec<String>,
    /// Startup gate held open by the scenario that needs a pending tail.
    startup_gate: Option<Arc<Barrier>>,
    /// Fires when the worker reaches that gate.
    worker_entered: Option<mpsc::Receiver<()>>,
}

impl World {
    /// Build a handler over `recorder` and keep both for later steps.
    fn with_recorder(mut self, recorder: Recorder) -> Self {
        let mut config = TestConfig::new(recorder.clone(), DefaultFormatter);
        config.capacity = 1024;
        // Periodic flushing is disabled so the scenarios observe only the
        // flushes they ask for or close performs.
        config.flush_interval = 0;
        config.overflow_policy = OverflowPolicy::Drop;
        self.handler = Some(FemtoFileHandler::with_writer_for_test(config));
        self.recorder = Some(recorder);
        self
    }

    /// Build a handler whose worker is held before its first receive.
    ///
    /// The returned receiver fires when the worker reaches the gate, so a
    /// scenario can queue records knowing none has been consumed. The gate
    /// holds two parties: the worker and the releasing scenario.
    fn with_recorder_and_startup_gate(mut self, recorder: Recorder) -> Self {
        let (entered_tx, entered_rx) = mpsc::channel();
        let gate = Arc::new(Barrier::new(2));
        let worker_gate = Arc::clone(&gate);
        let mut config = TestConfig::new(recorder.clone(), DefaultFormatter);
        config.capacity = 1024;
        config.flush_interval = 0;
        config.overflow_policy = OverflowPolicy::Drop;
        config.before_receive = Some(Arc::new(move || {
            let _ = entered_tx.send(());
            worker_gate.wait();
        }));
        self.handler = Some(FemtoFileHandler::with_writer_for_test(config));
        self.recorder = Some(recorder);
        self.startup_gate = Some(gate);
        self.worker_entered = Some(entered_rx);
        self
    }

    /// Log `message` at INFO from `core` and record the expected line.
    fn log(&mut self, message: &str) {
        let record = FemtoLogRecord::new("core", FemtoLevel::Info, message);
        self.handler
            .as_ref()
            .expect("the scenario must build a handler first")
            .handle(record)
            .expect("the queue must accept the record");
        self.expected.push(format!("core [INFO] {message}"));
    }

    /// Return the recorder, failing the step when no handler was built.
    fn recorder(&self) -> &Recorder {
        self.recorder
            .as_ref()
            .expect("the scenario must build a writer")
    }

    /// Close the handler and return its recorder.
    fn close(&mut self) -> Recorder {
        if let Some(handler) = self.handler.take() {
            handler.close();
        }
        self.recorder
            .clone()
            .expect("the scenario must build a writer")
    }
}

#[fixture]
fn world() -> World {
    World::default()
}

#[given("a worker with two records followed by a flush and a third record")]
fn two_records_then_flush(world: &mut World) {
    let built = std::mem::take(world).with_recorder(Recorder::complete());
    *world = built;
    world.log("first");
    world.log("second");
    assert!(
        world.handler.as_ref().expect("a handler is built").flush(),
        "the first group's flush must be acknowledged",
    );
    // Read the writer the instant the acknowledgement returns, before the
    // third record can be logged. A worker that acknowledged early and wrote
    // the group later would fail here rather than pass once close flushed
    // everything.
    let flushed_text = world
        .recorder
        .as_ref()
        .expect("the scenario must build a writer")
        .text();
    assert!(
        flushed_text.starts_with("core [INFO] first\ncore [INFO] second\n"),
        "the first group must reach the writer before its flush is acknowledged: {flushed_text:?}",
    );
    world.log("third");
}

#[when("the worker drains the ready commands")]
fn drain_ready_commands(world: &mut World) {
    let recorder = world.close();
    let text = recorder.text();
    let expected: String = world
        .expected
        .iter()
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(text, expected, "draining must preserve logging order");
}

#[then("the first two records are submitted before the flush acknowledgement")]
fn first_group_precedes_flush(world: &mut World) {
    let recorder = world.recorder();
    let text = recorder.text();
    let flush_index = text.find("core [INFO] second\n");
    assert!(
        flush_index.is_some(),
        "the flushed group must be written before the acknowledgement returns: {text:?}",
    );
    assert!(
        recorder.flushes() >= 1,
        "the explicit flush must reach the writer"
    );
}

#[then("the third record is submitted after that acknowledgement")]
fn third_record_after_flush(world: &mut World) {
    let text = world.recorder().text();
    let second = text.find("core [INFO] second\n").expect("the first group");
    let third = text.find("core [INFO] third\n").expect("the third record");
    assert!(
        third > second,
        "the record logged after the flush must follow the flushed group: {text:?}",
    );
}

#[given("a writer that accepts only part of each submitted byte sequence")]
fn short_writer(world: &mut World) {
    let built = std::mem::take(world).with_recorder(Recorder::short());
    *world = built;
}

#[when("a batch containing Unicode and empty messages is written")]
fn write_unicode_and_empty(world: &mut World) {
    world.log("unicode — café 你好");
    world.log("");
    world.log("tail");
    let recorder = world.close();
    let text = recorder.text();
    let expected: String = world
        .expected
        .iter()
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(
        text, expected,
        "a short write must retain the unwritten suffix exactly once",
    );
}

#[then("every expected byte appears exactly once in order")]
fn bytes_appear_once(world: &mut World) {
    let text = world.recorder().text();
    let expected: String = world
        .expected
        .iter()
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(text, expected);
}

#[given("a handler with accepted records waiting in its queue")]
fn queued_tail(world: &mut World) {
    let built = std::mem::take(world).with_recorder_and_startup_gate(Recorder::short());
    *world = built;
    // Wait until the worker is provably held before its first receive, so
    // every record below is queued when close begins.
    world
        .worker_entered
        .as_ref()
        .expect("the scenario must install a startup gate")
        .recv_timeout(STARTUP_WAIT)
        .expect("the worker must reach its startup gate");
    for index in 0..256 {
        world.log(&format!("queued-{index:04}"));
    }
}

#[when("the last sender closes and the writer makes progress")]
fn close_and_progress(world: &mut World) {
    let handler = Arc::new(
        world
            .handler
            .take()
            .expect("the scenario must build a handler"),
    );
    let closer = Arc::clone(&handler);
    let (started_tx, started_rx) = mpsc::channel();
    let close_thread = thread::spawn(move || {
        let _ = started_tx.send(());
        closer.close();
    });
    started_rx
        .recv_timeout(STARTUP_WAIT)
        .expect("the close call must start while the queue holds its tail");
    // Release the worker only now that close is in flight, so shutdown begins
    // with the whole burst still queued.
    world
        .startup_gate
        .as_ref()
        .expect("the scenario must install a startup gate")
        .wait();
    close_thread.join().expect("the close thread must finish");
}

#[then("all queued records are attempted before worker completion")]
fn queued_records_attempted(world: &mut World) {
    let text = world.recorder().text();
    let lines = text.lines().count();
    assert_eq!(
        lines,
        world.expected.len(),
        "every accepted record must be attempted before completion",
    );
}

#[scenario(
    path = "tests/features/handler_batching.feature",
    name = "Flush separates two groups of records"
)]
fn flush_separates_groups(world: World) {
    drop(world);
}

#[scenario(
    path = "tests/features/handler_batching.feature",
    name = "A short write retains the unwritten suffix"
)]
fn short_write_retains_suffix(world: World) {
    drop(world);
}

#[scenario(
    path = "tests/features/handler_batching.feature",
    name = "Close drains a queued tail"
)]
fn close_drains_tail(world: World) {
    drop(world);
}
