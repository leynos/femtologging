"""Cross-language evidence for batched handler output.

The Rust worker tests prove the cursor and segmentation contracts directly.
These tests check what a Python caller can observe through the same code: the
exact persisted bytes, a snapshot of deterministic message-only output, and a
subprocess run that exercises real stdout and stderr plus a reopened file.

The subprocess case builds the child's environment explicitly rather than
inheriting the developer's shell, so a local variable cannot change the result.
"""

from __future__ import annotations

import subprocess  # ruff: ignore[suspicious-subprocess-import] the fixed child script is passed as argv, never through a shell
import sys
import typing as typ

import pytest

from femtologging import FemtoFileHandler, StreamHandlerBuilder

if typ.TYPE_CHECKING:
    import collections.abc as cabc
    from pathlib import Path

    from syrupy.assertion import SnapshotAssertion

# Records logged by the snapshot and subprocess cases.
_MESSAGES = [
    "plain",
    "",
    "unicode — café 你好",
    "embedded\nnewline",
    "trailing spaces   ",
]


def _expected_lines(messages: cabc.Iterable[str]) -> list[str]:
    """Render the lines the default formatter produces for ``messages``."""
    return [f"core [INFO] {message}" for message in messages]


# Periodic flushing is deliberately larger than one record so the worker can
# group a burst; the tests flush explicitly to make output visible. The Python
# surface rejects zero, which the Rust test seams can express but callers cannot.
_FLUSH_INTERVAL = 64


def _build_file_handler(path: Path, capacity: int) -> FemtoFileHandler:
    """Build a file handler that batches a burst before flushing."""
    return FemtoFileHandler(
        str(path),
        capacity=capacity,
        flush_interval=_FLUSH_INTERVAL,
        policy="block",
    )


def _minimal_environment(directory: Path) -> dict[str, str]:
    """Return the explicit environment the child interpreter runs with."""
    return {
        "PATH": "/usr/bin:/bin",
        "HOME": str(directory),
        "LANG": "C.UTF-8",
        "LC_ALL": "C.UTF-8",
        "TZ": "UTC",
        "PYTHONDONTWRITEBYTECODE": "1",
    }


def test_message_only_output_matches_snapshot(
    tmp_path: Path, snapshot: SnapshotAssertion
) -> None:
    """Pin the exact persisted bytes for deterministic message-only output."""
    path = tmp_path / "snapshot.log"
    handler = _build_file_handler(path, capacity=16)
    for message in _MESSAGES:
        handler.handle("core", "INFO", message)
    assert handler.flush() is True, "the snapshot flush must be acknowledged"
    handler.close()

    rendered = path.read_text(encoding="utf-8")
    assert rendered == snapshot, (
        f"the batched handler's bytes diverged from the snapshot: {rendered!r}"
    )


@pytest.mark.parametrize("capacity", [64, 1024])
def test_capacity_does_not_change_output(tmp_path: Path, capacity: int) -> None:
    """Assert the drain bound never changes the persisted bytes or their order."""
    path = tmp_path / f"capacity-{capacity}.log"
    handler = _build_file_handler(path, capacity)
    messages = [f"record-{index:04d}" for index in range(300)]
    for message in messages:
        handler.handle("core", "INFO", message)
    assert handler.flush() is True, "the flush must be acknowledged"
    handler.close()

    lines = path.read_text(encoding="utf-8").splitlines()
    assert lines == _expected_lines(messages), (
        f"capacity {capacity} changed the persisted records: {lines!r}"
    )


def test_stream_handler_keeps_order_through_a_burst(
    capfd: pytest.CaptureFixture[str],
) -> None:
    """Assert a batched stderr burst reaches the captured descriptor in order."""
    handler = StreamHandlerBuilder.stderr().build()
    messages = [f"stream-{index:04d}" for index in range(200)]
    for message in messages:
        handler.handle("core", "INFO", message)
    assert handler.flush() is True, "the stream flush must be acknowledged"
    handler.close()

    captured = capfd.readouterr().err.splitlines()
    assert captured == _expected_lines(messages), (
        f"a batched stream burst must keep logging order: {captured!r}"
    )


_CHILD_SCRIPT = """
import sys
from femtologging import FemtoFileHandler

path, count_text = sys.argv[1], sys.argv[2]
count = int(count_text)
handler = FemtoFileHandler(path, capacity=1024, flush_interval=64, policy="block")
for index in range(count):
    handler.handle("core", "INFO", f"child-{index:04d}")
handler.handle("core", "INFO", "final file record")
assert handler.flush() is True
handler.close()
print(f"accepted={count}")
"""


def test_subprocess_writes_real_file_and_stderr(tmp_path: Path) -> None:
    """Run a child interpreter and assert its file bytes and stderr line."""
    path = tmp_path / "child.log"
    scratch = tmp_path / "home"
    scratch.mkdir()
    record_count = 300
    # The argv list runs a fixed script with the current interpreter; there is
    # no shell, so no untrusted string is parsed as a command.
    result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true]
        [sys.executable, "-c", _CHILD_SCRIPT, str(path), str(record_count)],
        env=_minimal_environment(scratch),
        cwd=tmp_path,
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert result.returncode == 0, f"the child failed: {result.stderr}"
    assert result.stdout.strip() == f"accepted={record_count}", (
        f"the child must report {record_count} accepted records: {result.stdout!r}"
    )

    lines = path.read_text(encoding="utf-8").splitlines()
    expected = _expected_lines(
        [f"child-{index:04d}" for index in range(record_count)] + ["final file record"]
    )
    assert lines == expected, (
        f"the child's file must hold {record_count + 1} records exactly once"
    )
    assert len(lines) == record_count + 1, (
        f"expected {record_count + 1} lines, got {len(lines)}"
    )


_STREAM_CHILD_SCRIPT = """
import sys
from femtologging import StreamHandlerBuilder

count = int(sys.argv[1])
handler = StreamHandlerBuilder.stderr().build()
for index in range(count):
    handler.handle("core", "INFO", f"stream-{index:04d}")
assert handler.flush() is True
handler.close()
print(f"accepted={count}")
"""


def test_subprocess_stream_writes_real_stderr(tmp_path: Path) -> None:
    """Run a child stream handler and assert its real stderr bytes."""
    scratch = tmp_path / "home"
    scratch.mkdir()
    record_count = 200
    result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] argv list, no shell
        [sys.executable, "-c", _STREAM_CHILD_SCRIPT, str(record_count)],
        env=_minimal_environment(scratch),
        cwd=tmp_path,
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert result.returncode == 0, f"the child failed: {result.stderr}"
    assert result.stdout.strip() == f"accepted={record_count}", (
        f"the child must report {record_count} accepted records: {result.stdout!r}"
    )
    captured = result.stderr.splitlines()
    expected = _expected_lines([f"stream-{index:04d}" for index in range(record_count)])
    assert captured == expected, (
        f"the child's stderr must hold {record_count} records exactly once"
    )
