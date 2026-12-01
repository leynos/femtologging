"""Benchmark cases, one module per measured scenario.

A case owns the work a leaderboard row performs; the runner owns dispatch and
the adapters own library-specific setup. Only the stub case exists while the
harness is a skeleton, so this package deliberately carries no case registry
and no placeholder modules for scenarios that are not implemented yet.
"""
