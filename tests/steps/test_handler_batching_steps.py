"""Step definitions for ordered batched handler output.

The scenarios exercise the public file-handler surface, so they observe the
contract a caller depends on — ordered persisted lines, an acknowledged flush,
and a close that drains accepted records — rather than the worker's private
batch controls.
"""

from __future__ import annotations

import typing as typ
from pathlib import Path

from pytest_bdd import given, parsers, scenarios, then, when

from femtologging import FemtoFileHandler

if typ.TYPE_CHECKING:
    import collections.abc as cabc

FEATURES = Path(__file__).resolve().parents[1] / "features"

scenarios(str(FEATURES / "handler_batching.feature"))

BURST_SIZE = 512

type Logged = list[tuple[str, str]]


class _Run(typ.NamedTuple):
    """The log file, its handler, and the records logged through it."""

    path: Path
    handler: FemtoFileHandler
    records: Logged


# Larger than one record so the worker can group a burst; each scenario either
# flushes explicitly or closes, which makes the accepted records visible.
_FLUSH_INTERVAL = 64


def _build_handler(path: Path) -> FemtoFileHandler:
    """Build a handler that batches a burst before flushing."""
    return FemtoFileHandler(
        str(path),
        capacity=BURST_SIZE * 2,
        flush_interval=_FLUSH_INTERVAL,
        policy="block",
    )


def _log(handler: FemtoFileHandler, messages: cabc.Iterable[str]) -> Logged:
    """Log each message at INFO from ``core`` and return the pairs."""
    logged: Logged = []
    for message in messages:
        handler.handle("core", "INFO", message)
        logged.append(("INFO", message))
    return logged


def _expected_lines(records: Logged) -> list[str]:
    """Render the lines the default formatter produces for ``records``."""
    return [f"core [{level}] {message}" for level, message in records]


def _persisted_lines(path: Path) -> list[str]:
    """Read the handler's output file as lines."""
    return path.read_text(encoding="utf-8").splitlines()


@given(
    parsers.parse(
        "a file handler with two records followed by a flush and a third record"
    ),
    target_fixture="run",
)
def given_two_records_flush_then_third(tmp_path: Path) -> _Run:
    """Log two records, flush, then log a third without flushing."""
    path = tmp_path / "batching-groups.log"
    handler = _build_handler(path)
    records = _log(handler, ["first", "second"])
    assert handler.flush() is True, "the first group's flush must be acknowledged"
    # Read the file the instant the acknowledgement returns, before the third
    # record is logged. A worker that acknowledged early and wrote the group
    # only at close would fail here rather than pass once close flushed it.
    assert _persisted_lines(path) == _expected_lines(records), (
        "the first group must reach the file before its flush is acknowledged"
    )
    records.extend(_log(handler, ["third"]))
    return _Run(path, handler, records)


@when("the handler drains the ready commands")
def when_handler_drains(run: _Run) -> None:
    """Close the handler so every accepted record is drained and written."""
    run.handler.close()


@then("the file holds both flushed records before the third is written")
def then_flushed_records_precede_the_third(run: _Run) -> None:
    """Assert the persisted lines keep logging order across the flush split."""
    lines = _persisted_lines(run.path)
    assert lines == _expected_lines(run.records), (
        f"output must preserve logging order across the flush, got {lines!r}"
    )


@given("a file handler accepting a burst of records", target_fixture="run")
def given_a_burst(tmp_path: Path) -> _Run:
    """Log a burst large enough that one drain collects several records."""
    path = tmp_path / "batching-burst.log"
    handler = _build_handler(path)
    records = _log(handler, [f"burst-{index:04d}" for index in range(BURST_SIZE)])
    return _Run(path, handler, records)


@when("the handler flushes")
def when_handler_flushes(run: _Run) -> None:
    """Flush and require the acknowledgement."""
    assert run.handler.flush() is True, "the burst flush must be acknowledged"


@then("every record appears exactly once in order")
def then_every_record_appears_once(run: _Run) -> None:
    """Assert no record was duplicated, lost, or reordered by batching."""
    lines = _persisted_lines(run.path)
    assert lines == _expected_lines(run.records), (
        "a batched burst must reproduce every record exactly once in order"
    )


@given(
    "a file handler with accepted records waiting in its queue", target_fixture="run"
)
def given_queued_records(tmp_path: Path) -> _Run:
    """Accept records without flushing, leaving them for close to drain."""
    path = tmp_path / "batching-close.log"
    handler = _build_handler(path)
    records = _log(handler, [f"queued-{index:04d}" for index in range(BURST_SIZE)])
    return _Run(path, handler, records)


@when("the last sender closes")
def when_last_sender_closes(run: _Run) -> None:
    """Close the handler, which is the last holder of the worker queue.

    Every record was accepted while the worker was busy, so whichever record
    the worker had not yet drained is pending when close begins. The worker
    keeps draining after close, which is what the following step observes.
    """
    run.handler.close()


@then("all accepted records are written before close returns")
def then_all_accepted_records_written(run: _Run) -> None:
    """Assert close drained the queue rather than abandoning its tail."""
    lines = _persisted_lines(run.path)
    assert lines == _expected_lines(run.records), (
        "close must write every accepted record before returning"
    )
