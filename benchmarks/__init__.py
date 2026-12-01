"""Benchmark harness sources for the femtologging comparison suite.

The ``benchmarks`` tree is repository tooling, not part of the published
``femtologging`` distribution: it is deliberately absent from the Maturin
wheel's ``python-packages`` list and has no runtime dependencies of its own.
Keeping it importable from a checkout is what lets a contributor run the smoke
command at the repository root before any comparison results exist.
"""
