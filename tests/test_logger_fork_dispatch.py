"""Dispatch-pool process-boundary tests.

Purpose
-------
Verify that a child process created by ``fork`` rebinds inherited logger
instances to its own workers and starts the same pool for newly created
loggers.
"""

from __future__ import annotations

import gc
import os
import signal
import threading
import time
import typing as typ
import warnings

import pytest

from femtologging import _femtologging_rs as rust
from femtologging import get_logger, reset_manager

if typ.TYPE_CHECKING:
    import collections.abc as cabc

# Test-only hooks are absent from the typed stub because they exist only in
# builds compiled with `test-util`; resolve them the way the flush tests do.
arm_fork_guard_for_test = typ.cast(
    "cabc.Callable[[], None]", getattr(rust, "arm_fork_guard_for_test", None)
)
disarm_fork_guard_for_test = typ.cast(
    "cabc.Callable[[], None]", getattr(rust, "disarm_fork_guard_for_test", None)
)
fork_guard_entered_for_test = typ.cast(
    "cabc.Callable[[], bool]", getattr(rust, "fork_guard_entered_for_test", None)
)
release_fork_guard_for_test = typ.cast(
    "cabc.Callable[[], None]", getattr(rust, "release_fork_guard_for_test", None)
)
GUARD_HOOKS_AVAILABLE = (
    callable(arm_fork_guard_for_test)
    and callable(disarm_fork_guard_for_test)
    and callable(fork_guard_entered_for_test)
    and callable(release_fork_guard_for_test)
)


class _PipeHandler:
    """Write handled messages to the pipe shared with the parent."""

    def __init__(self, write_fd: int) -> None:
        """Store the pipe's write descriptor for handled messages."""
        self.write_fd = write_fd

    def handle(self, logger_name: str, _level: str, message: str) -> None:
        """Write the logger name and message to the pipe."""
        os.write(self.write_fd, f"{logger_name}:{message}\n".encode())


class _DiscardHandler:
    """Count handled messages without blocking on a shared stream."""

    def __init__(self) -> None:
        """Create a handler that discards every record."""
        self.handled = 0

    def handle(self, _logger_name: str, _level: str, _message: str) -> None:
        """Record that one message reached the handler."""
        self.handled += 1


class _Loggable(typ.Protocol):
    """The logger methods the child process exercises."""

    def info(self, message: str) -> None:
        """Log a message at INFO level."""

    def flush_handlers(self) -> bool:
        """Flush the logger's handlers and report whether that succeeded."""


def _run_child_process(
    parent_logger: _Loggable,
    handler: _PipeHandler,
    read_fd: int,
    write_fd: int,
) -> None:
    """Log through inherited and new loggers, then report flush results."""
    os.close(read_fd)
    try:
        # The inherited logger must rebind its state, and construction must use
        # the same child pool when it creates another logger.
        parent_logger.info("inherited logger delivered")
        inherited_flushed = parent_logger.flush_handlers()
        child_logger = get_logger("fork.child")
        child_logger.add_handler(handler)
        child_logger.info("new logger delivered")
        new_logger_flushed = child_logger.flush_handlers()
        os.write(
            write_fd,
            f"flush:{inherited_flushed}:{new_logger_flushed}\n".encode(),
        )
        os._exit(0 if inherited_flushed and new_logger_flushed else 1)
    except (OSError, RuntimeError, TypeError, ValueError) as error:
        os.write(write_fd, f"error:{error!r}\n".encode())
        os._exit(1)


@pytest.fixture(autouse=True)
def _clean_registry() -> cabc.Iterator[None]:
    """Start and end the fork test with an empty registry."""
    reset_manager()
    yield
    reset_manager()
    gc.collect()


def _fork_with_checked_warning() -> int:
    """Fork and verify any warning names CPython's multi-threaded fork risk."""
    # CPython warns only when multiple Python-managed threads are active; its
    # warning condition does not reliably count the dispatcher's Rust workers.
    # Capture the optional warning so a Python-threaded test runner stays quiet,
    # while checking any warning is the expected consequence of this fork.
    with warnings.catch_warnings(record=True) as fork_warnings:
        warnings.simplefilter("always", DeprecationWarning)
        child_pid = os.fork()
    # Keep assertion failures in the parent; children must reach their explicit
    # exit paths rather than unwind through the inherited test runner.
    if child_pid > 0:
        assert all(
            warning.category is DeprecationWarning
            and "multi-threaded, use of fork() may lead to deadlocks"
            in str(warning.message)
            for warning in fork_warnings
        ), "any fork warning must be CPython's multi-threaded fork warning"
    return child_pid


@pytest.mark.skipif(not hasattr(os, "fork"), reason="fork is only available on POSIX")
def test_a_child_process_rebinds_inherited_and_new_loggers() -> None:
    """A child must not reuse its parent's queues after their workers vanish."""
    # Creating this logger initializes the parent's shared pool before the fork.
    parent_logger = get_logger("fork.parent")
    read_fd, write_fd = os.pipe()
    handler = _PipeHandler(write_fd)
    parent_logger.add_handler(handler)
    child_pid = _fork_with_checked_warning()

    if child_pid == 0:
        try:
            _run_child_process(parent_logger, handler, read_fd, write_fd)
        finally:
            os._exit(1)

    os.close(write_fd)
    try:
        waited_pid, wait_status = os.waitpid(child_pid, 0)
        output = bytearray()
        while chunk := os.read(read_fd, 4096):
            output.extend(chunk)
    finally:
        os.close(read_fd)

    assert waited_pid == child_pid, "the expected child process must be reaped"
    assert os.waitstatus_to_exitcode(wait_status) == 0, output.decode(errors="replace")
    assert b"fork.parent:inherited logger delivered\n" in output, (
        "a logger inherited from the parent must rebind to the child's worker"
    )
    assert b"fork.child:new logger delivered\n" in output, (
        "a logger constructed in the child must use the child's worker"
    )
    assert b"flush:True:True\n" in output, "the child's workers must answer flush"


class _ActiveDispatcher:
    """Parent threads that keep the process dispatch path busy."""

    def __init__(self, logger: _Loggable) -> None:
        """Create one logging thread per readiness signal."""
        self._logger = logger
        self._stop = threading.Event()
        self._entered = [threading.Event(), threading.Event()]
        self._threads = [
            threading.Thread(target=self._log_until_stopped, args=(ready,), daemon=True)
            for ready in self._entered
        ]

    def start(self) -> None:
        """Start both threads and require each to enter its dispatch loop."""
        for thread in self._threads:
            thread.start()
        for ready in self._entered:
            assert ready.wait(timeout=5), (
                "a logging thread must enter its dispatch loop before the fork"
            )

    def stop(self) -> None:
        """Ask every started thread to finish and wait for it."""
        self._stop.set()
        for thread in self._threads:
            if thread.is_alive():
                thread.join(timeout=5)

    def _log_until_stopped(self, ready: threading.Event) -> None:
        """Keep dispatching until stopped, signalling after the first record."""
        first_iteration = True
        while not self._stop.is_set():
            self._logger.info("active")
            self._logger.flush_handlers()
            if first_iteration:
                ready.set()
                first_iteration = False


def _run_active_child(logger: _Loggable, attempt: int, write_fd: int) -> None:
    """Rebind the inherited logger and deliver one record from the child."""
    signal.alarm(10)
    logger.info(f"inherited {attempt}")
    child_logger = get_logger("fork.active.child")
    child_logger.add_handler(_PipeHandler(write_fd))
    child_logger.info(f"child {attempt} delivered")
    flushed = child_logger.flush_handlers()
    os._exit(0 if flushed else 1)


def _fork_until_children_progress(logger: _Loggable, write_fd: int) -> None:
    """Fork repeatedly while the parent dispatches, requiring child progress."""
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", DeprecationWarning)
        for attempt in range(10):
            child_pid = os.fork()
            if child_pid == 0:
                try:
                    _run_active_child(logger, attempt, write_fd)
                except BaseException:  # ruff: ignore[blind-except] - the child must exit, not unwind
                    os._exit(1)
            _, status = os.waitpid(child_pid, 0)
            exit_code = os.waitstatus_to_exitcode(status)
            assert exit_code == 0, (
                f"child {attempt} did not log and flush after the fork: "
                f"exit {exit_code}"
            )


def _read_until_writers_close(read_fd: int) -> bytes:
    """Read the pipe until every child's descriptor has closed."""
    output = bytearray()
    while chunk := os.read(read_fd, 4096):
        output.extend(chunk)
    return bytes(output)


def _assert_every_child_delivered(delivered: bytes) -> None:
    """Require one delivered record from each forked child."""
    output = delivered.decode(errors="replace")
    for attempt in range(10):
        assert f"fork.active.child:child {attempt} delivered" in output, (
            f"child {attempt} must deliver its record to its own handler"
        )


@pytest.mark.skipif(not hasattr(os, "fork"), reason="fork is only available on POSIX")
def test_a_child_progresses_while_the_parent_is_dispatching() -> None:
    """A fork during active dispatch must not strand the child's lookup path.

    The pool and each logger's shard are published with a lock-free `ArcSwap`.
    A read/write lock could be inherited in a locked state when another thread
    held it at ``fork``; this test waits for two parent logging threads to
    enter their dispatch loops, forks ten times while they keep dispatching,
    and requires every child to rebind, deliver its own record, and flush
    inside an alarm window. The parent loop calls ``flush_handlers``, which
    detaches the interpreter, so a Python caller can overlap ``fork`` while
    inside the detached barrier. This test holds no publication guard across
    the fork; ``test_a_child_progresses_while_a_parent_holds_a_shard_guard``
    parks a caller after its ``ArcSwap`` load returns, with the guard alive,
    and forks there. Neither test forces a fork inside the load or store
    operation itself.
    """
    logger = get_logger("fork.active")
    logger.add_handler(_DiscardHandler())
    dispatcher = _ActiveDispatcher(logger)
    read_fd, write_fd = os.pipe()
    delivered = b""
    try:
        dispatcher.start()
        _fork_until_children_progress(logger, write_fd)
        os.close(write_fd)
        write_fd = -1
        delivered = _read_until_writers_close(read_fd)
    finally:
        dispatcher.stop()
        if write_fd >= 0:
            os.close(write_fd)
        os.close(read_fd)
    _assert_every_child_delivered(delivered)


def _wait_until_guard_entered() -> None:
    """Wait for a dispatch thread to park after its shard load returns."""
    deadline = time.monotonic() + 5
    while not fork_guard_entered_for_test():
        assert time.monotonic() < deadline, (
            "a dispatch thread must park after its shard load returns"
        )
        time.sleep(0.01)


def _run_guard_child(logger: _Loggable, write_fd: int) -> None:
    """Disarm the inherited hook and prove a child lookup progresses."""
    signal.alarm(10)
    disarm_fork_guard_for_test()
    logger.info("child after guard")
    child_logger = get_logger("fork.guard.child")
    child_logger.add_handler(_PipeHandler(write_fd))
    child_logger.info("guard child delivered")
    flushed = child_logger.flush_handlers()
    os._exit(0 if flushed else 1)


@pytest.mark.skipif(not hasattr(os, "fork"), reason="fork is only available on POSIX")
def test_a_child_progresses_while_a_parent_holds_a_shard_guard() -> None:
    """A fork while a parent holds an ArcSwap guard must not strand the child.

    The hook parks a dispatch caller after the shard's ``ArcSwap`` load returns
    and while its guard is alive, detaching the interpreter so the main thread
    can fork. The child disarms the hook (atomic-only, so it never touches the
    inherited release mutex) and must rebind, deliver a record and flush; a
    child blocked by inherited publication state fails its alarm. This exercises
    a fork while a publication guard is held, not a fork inside the load or
    store operation itself; that case is audited in ADR-0007 rather than
    tested here.
    """
    if not GUARD_HOOKS_AVAILABLE:
        pytest.skip("the shard-guard hook requires the test-util feature")
    logger = get_logger("fork.guard")
    logger.add_handler(_DiscardHandler())
    logger.info("warm")
    assert logger.flush_handlers(), "the warm-up flush must succeed"
    read_fd, write_fd = os.pipe()
    delivered = b""
    holder = threading.Thread(target=lambda: logger.info("hold the guard"), daemon=True)
    holder_started = False
    try:
        arm_fork_guard_for_test()
        holder.start()
        holder_started = True
        _wait_until_guard_entered()
        child_pid = _fork_with_checked_warning()
        if child_pid == 0:
            try:
                _run_guard_child(logger, write_fd)
            except BaseException:  # ruff: ignore[blind-except] - the child must exit, not unwind
                os._exit(1)
        _, status = os.waitpid(child_pid, 0)
        assert os.waitstatus_to_exitcode(status) == 0, (
            "the child must progress while the parent holds a shard guard"
        )
    finally:
        # Disarm first so no later caller parks, then wake any caller that did.
        disarm_fork_guard_for_test()
        release_fork_guard_for_test()
        if holder_started:
            holder.join(timeout=5)
        os.close(write_fd)
        delivered = _read_until_writers_close(read_fd)
        os.close(read_fd)
    assert not holder_started or not holder.is_alive(), (
        "the parent caller must leave the shard load"
    )
    assert b"fork.guard.child:guard child delivered" in delivered, (
        "the child must deliver its record after the guarded fork"
    )
