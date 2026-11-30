"""Overflow policy factory helpers exposed by the Rust extension.

A policy decides what a file handler does when its queue is full:

- ``OverflowPolicy.drop()`` discards the record and raises an exception. This
  is the default, and the only policy under which ``handle()`` never waits for
  queue capacity. A direct ``handle()`` call on any file handler, including
  both rotating wrappers, raises ``RuntimeError("Handler error: ...")`` when
  the queue is full, the send timed out, or the handler is closed. An invalid
  level raises ``ValueError`` before the record reaches the queue. Logger-path
  dispatch waits on the shared worker instead and does not raise these
  failures to the caller.
- ``OverflowPolicy.block()`` waits until the worker makes room. The wait is
  unbounded: nothing cancels it, so a worker that has stopped draining parks
  the caller for as long as that lasts.
- ``OverflowPolicy.timeout(ms)`` waits for up to ``ms`` milliseconds and then
  gives up and drops the record, raising the same ``RuntimeError`` as
  ``drop()``.

The Python file-handler bindings release the interpreter lock for the duration
of every such wait, so another Python thread keeps running while one thread is
parked. The full contract, including what ``close()`` does to a call that is
already blocked and the separate waits in ``flush()`` and ``close()``, is
documented under "Concurrency and the GIL for file handlers" in
``docs/users-guide.md``.
"""

from __future__ import annotations

from ._femtologging_rs import OverflowPolicy

__all__ = ["OverflowPolicy"]
