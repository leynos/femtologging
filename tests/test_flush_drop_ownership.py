"""Public-path coverage for flush drop-count ownership.

A stream handler whose output pipe is full blocks its worker. Records that
cannot enter the full command queue are dropped and counted, and a
``flush_handlers()`` call that cannot enqueue its flush marker must hand that
count back rather than losing it. The next flush the worker accepts reports the
restored count exactly once; a later flush must not report it again.
"""

from __future__ import annotations

import pathlib
import subprocess  # ruff: ignore[suspicious-subprocess-import] a fresh interpreter isolates install-once global logger state
import sys
import tempfile
import threading
import time

import pytest

#: The worker's report for a flush marker carrying one restored drop.
DROP_REPORT = "FemtoStreamHandler: 1 log records dropped since the last report"

#: Sentinel the child writes once its refused flush has returned.
READY_SENTINEL = "PROBE: ready"

#: The probe blocks its own stdout so the handler worker stalls mid-write.
#:
#: The first record exceeds a pipe buffer, so the worker blocks while writing
#: it and the capacity-one queue stays full. Records dropped during the wait
#: are counted; the flush then cannot enqueue its marker and must restore the
#: pending count. Draining stdout lets the worker finish, and the next
#: accepted flush reports the restored count.
FLUSH_REFUSAL_PROBE = """
import os
import sys
import time

import femtologging
from femtologging import (
    ConfigBuilder,
    LoggerConfigBuilder,
    StreamHandlerBuilder,
    get_logger,
)

femtologging.setup_rust_logging()

(
    ConfigBuilder()
    .with_handler("pipe", StreamHandlerBuilder.stdout().with_capacity(1))
    .with_logger("app", LoggerConfigBuilder().with_handlers(["pipe"]))
    .with_root_logger(LoggerConfigBuilder())
    .build_and_init()
)
log = get_logger("app")

log.info("A" * 300_000)
time.sleep(0.5)
log.info("b")
log.info("c")
time.sleep(5.2)
log.info("d")
log.info("e")
refused = log.flush_handlers()
os.write(2, f"PROBE: flush1={refused}\\n".encode())
os.write(2, b"PROBE: ready\\n")
sys.stdin.readline()
time.sleep(0.3)
accepted = log.flush_handlers()
again = log.flush_handlers()
os.write(2, f"PROBE: flush2={accepted} flush3={again}\\n".encode())
"""


def _drain_stdout(process: subprocess.Popen[bytes]) -> threading.Thread:
    """Read the child's stdout until EOF so its worker can finish writing."""

    def drain() -> None:
        """Read until end of file, discarding the drained bytes."""
        while process.stdout is not None and process.stdout.read(65536):
            pass

    thread = threading.Thread(target=drain, daemon=True)
    thread.start()
    return thread


def _await_ready(process: subprocess.Popen[bytes], stderr_path: str) -> None:
    """Wait until the child reports that its refused flush has returned."""
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        if READY_SENTINEL.encode() in pathlib.Path(stderr_path).read_bytes():
            return
        if process.poll() is not None:
            return
        time.sleep(0.1)


def _wait_for_probe(
    process: subprocess.Popen[bytes],
    stderr_path: str,
) -> tuple[int, str]:
    """Release the probe after its refused flush and collect its report."""
    try:
        _await_ready(process, stderr_path)
        drainer = _drain_stdout(process)
        try:
            assert process.stdin is not None, "the probe must accept its release line"
            process.stdin.write(b"\n")
            process.stdin.flush()
        except BrokenPipeError:
            pass
        returncode = process.wait(timeout=30)
        drainer.join(timeout=10)
        return returncode, pathlib.Path(stderr_path).read_bytes().decode(
            errors="replace"
        )
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=10)


def _run_flush_refusal_probe() -> tuple[int, str]:
    """Run the probe and return its exit status and standard error."""
    with tempfile.NamedTemporaryFile(delete=False, mode="w+b") as stderr_file:
        stderr_path = stderr_file.name
        try:
            with subprocess.Popen(  # ruff: ignore[subprocess-without-shell-equals-true] fixed interpreter path and inline script
                [sys.executable, "-I", "-c", FLUSH_REFUSAL_PROBE],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=stderr_file,
            ) as process:
                return _wait_for_probe(process, stderr_path)
        finally:
            pathlib.Path(stderr_path).unlink()


@pytest.mark.timeout(90)
def test_a_refused_flush_restores_its_drop_count_exactly_once() -> None:
    """A refused flush count is reported by the next accepted flush once."""
    returncode, stderr_text = _run_flush_refusal_probe()
    assert returncode == 0, (
        f"the flush probe failed: rc={returncode}, stderr={stderr_text!r}"
    )

    before, separator, after = stderr_text.partition(READY_SENTINEL)
    assert separator, f"the probe never reached its refused flush: {stderr_text!r}"
    assert "PROBE: flush1=False" in before, (
        "a full queue must refuse the flush rather than reporting success; "
        f"stderr={stderr_text!r}"
    )
    assert "PROBE: flush2=True flush3=True" in after, (
        f"the drained queue must accept both later flushes; stderr={stderr_text!r}"
    )
    assert after.count(DROP_REPORT) == 1, (
        "the next accepted flush must report the restored count exactly once, "
        f"and the later flush must not repeat it; stderr={stderr_text!r}"
    )
