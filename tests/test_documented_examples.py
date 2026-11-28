"""Run published Python examples whose effects need checking from outside."""

from __future__ import annotations

import typing as typ

from tests.documentation_examples import documented_example, run_example

if typ.TYPE_CHECKING:
    from pathlib import Path


def test_user_guide_flush_example_writes_before_closing(tmp_path: Path) -> None:
    """The published flush example drains its attached file handler."""
    result = run_example(documented_example("flush-handlers-usage"), tmp_path)

    assert result.returncode == 0, f"the published example failed:\n{result.stderr}"
    output = (tmp_path / "service.log").read_text(encoding="utf-8")
    assert "shutting down" in output, "the published example did not flush its record"


#: Appended to ``guide-shutdown`` to drive its failure branch. A Python handler
#: whose ``flush()`` returns ``False`` makes ``root.flush_handlers()`` report a
#: failure, and a stand-in for the example's ``handler`` records what had been
#: written to standard error when ``close()`` was reached.
SHUTDOWN_FAILURE_PROBE = """

import io


class _FailingFlush:
    def handle(self, logger, level, message):
        pass

    def flush(self):
        return False


class _CloseRecorder:
    def __init__(self, stream):
        self.stream = stream
        self.stderr_at_close = None

    def close(self):
        self.stderr_at_close = self.stream.getvalue()


captured = io.StringIO()
failing = _FailingFlush()
root.add_handler(failing)
handler = _CloseRecorder(captured)
sys.stderr = captured
try:
    shut_down_logging()
finally:
    sys.stderr = sys.__stderr__
    root.remove_handler(failing)
print(repr(handler.stderr_at_close))
"""


def test_user_guide_shutdown_example_runs_silently(tmp_path: Path) -> None:
    """Repeating the published shutdown, as ``atexit`` does, reports nothing.

    The example closes its handler early and again at exit. A closed handler
    left attached would fail the second flush and print a warning that no
    record was lost.
    """
    result = run_example(documented_example("guide-shutdown"), tmp_path)

    assert result.returncode == 0, f"the published example failed:\n{result.stderr}"
    assert not result.stderr, f"a clean shutdown warned:\n{result.stderr}"


def test_user_guide_shutdown_example_warns_before_closing(tmp_path: Path) -> None:
    """A failed flush is reported on standard error before the handler closes."""
    result = run_example(
        documented_example("guide-shutdown"), tmp_path, probe=SHUTDOWN_FAILURE_PROBE
    )

    assert result.returncode == 0, f"the probed example failed:\n{result.stderr}"
    expected = repr("logging flush did not finish; records may be lost\n")
    assert result.stdout.strip() == expected, (
        f"close() saw {result.stdout.strip()} on stderr, not the flush warning"
    )
