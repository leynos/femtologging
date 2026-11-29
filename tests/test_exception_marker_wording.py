"""Tests for the lower-bound wording of exception omission markers.

The marker contract distinguishes an exact count from a minimum the capture
could only prove. These cases pin both kinds of wording in the Python
formatter, independently of the stdlib adapter that consumes them.
"""

from __future__ import annotations

from femtologging._payload_formatting import (
    _format_exception_summary,
    _format_group_omissions,
)


def test_a_lower_bound_group_count_is_rendered_as_at_least() -> None:
    """An unmeasured group tail should not present its count as exact."""
    assert _format_group_omissions({
        "exceptions_omitted": 2,
        "exceptions_omitted_is_lower_bound": True,
    }) == ["  ... and at least 2 more exceptions ..."], (
        "a lower-bound group count must carry the qualifier"
    )


def test_an_exact_group_count_keeps_its_exact_wording() -> None:
    """A measured count should not gain the qualifier."""
    assert _format_group_omissions({"exceptions_omitted": 3}) == [
        "  ... and 3 more exceptions ..."
    ], "an exact group count must not claim a minimum"


def test_note_omissions_are_rendered_as_a_minimum() -> None:
    """The note scan can prove a drop without measuring it."""
    summary = _format_exception_summary({"notes_omitted": 4})

    assert summary is not None, "a note omission must produce a summary"
    assert "at least 4 notes omitted" in summary, (
        "note omissions are always a lower bound"
    )
