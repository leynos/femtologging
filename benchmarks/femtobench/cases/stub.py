"""The dependency-free stub case the smoke command dispatches.

The stub lets the harness be exercised end to end before any adapter, sink, or
timing code exists. It imports nothing from ``femtologging``, no competitor, and
no native extension, so a smoke run that succeeds from a checkout holding only
the benchmark sources is evidence about packaging and dispatch, and evidence of
nothing about logging performance.
"""

from __future__ import annotations


def run() -> None:
    """Perform one deterministic no-op case and return normally.

    Examples
    --------
    >>> run() is None
    True
    """
