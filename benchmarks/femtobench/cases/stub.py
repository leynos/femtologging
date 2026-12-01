"""The dependency-free stub case the smoke command measures.

The stub exists so the harness can be exercised end to end before any real
adapter, sink, or timing code is written. It deliberately imports nothing from
``femtologging``, no competitor, and no native extension: a smoke run that
succeeds from a checkout containing only the benchmark sources is evidence that
packaging and dispatch work, and evidence of nothing about logging performance.

Examples
--------
>>> run()  # writes nothing; the runner owns all output
"""

from __future__ import annotations


def run() -> None:
    """Perform the stub's one deterministic no-op case and return normally.

    Returns
    -------
    None
        The stub reports by returning: the runner, not the case, decides what a
        passing run prints, so a case can never claim success on its own.

    Examples
    --------
    >>> run() is None
    True
    """
