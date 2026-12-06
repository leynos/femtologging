r"""Expand ``%(name)s`` placeholders in INI handler parameters.

The scanner is a single forward pass rather than a backtracking regular
expression. An unanchored ``%\\(([^)]+)\\)s`` search restarts at every ``%(``
because its name group also accepts nested openers, so text holding many
unterminated openers rescans overlapping suffixes and costs quadratic time.
This module keeps the same leftmost, non-overlapping substitution semantics
while bounding the work to one pass over the input.

Expansion is also bounded by a cumulative output budget. A small configuration
can reference a large default many times, so the expander reserves each
literal segment and each replacement before copying it and joins a field only
after that field fits the budget still remaining. An over-budget field
therefore raises ``ValueError`` before its expanded text is materialized.
"""

from __future__ import annotations

import typing as typ
from functools import partial

if typ.TYPE_CHECKING:
    import collections.abc as cabc

_OPEN_MARKER = "%("
_CLOSE_MARKER = ")"
_PLACEHOLDER_SUFFIX = "s"


class _ExpansionBudget:
    """Cumulative output allowance shared across one INI translation.

    Placeholder expansion can grow a short parameter into a large string when
    a replacement value is referenced repeatedly. One budget spans every
    handler ``args`` and ``kwargs`` value in a translation, so the total
    growth is observable before any replacement text is joined.

    Parameters
    ----------
    limit
        Maximum number of Unicode code points the translation may produce.

    Examples
    --------
    >>> budget = _ExpansionBudget(5)
    >>> budget.reserve(2, handler_id="h", field="args")
    >>> budget.reserve(3, handler_id="h", field="args")
    >>> budget.reserve(1, handler_id="h", field="args")
    Traceback (most recent call last):
    ...
    ValueError: handler 'h' args expansion needs 6 characters; the cumulative limit is 5

    """

    def __init__(self, limit: int) -> None:
        """Initialise the budget with *limit* code points."""
        self._limit = limit
        self._used = 0

    def reserve_for(self, *, handler_id: str, field: str) -> cabc.Callable[[int], None]:
        """Return a reserver bound to one handler field.

        Parameters
        ----------
        handler_id
            Handler whose field is being expanded; named in errors.
        field
            ``"args"`` or ``"kwargs"``; named in errors.

        Returns
        -------
        collections.abc.Callable[[int], None]
            A callable reserving a number of code points and raising
            ``ValueError`` when the shared budget would be exceeded.

        Examples
        --------
        >>> budget = _ExpansionBudget(3)
        >>> reserve = budget.reserve_for(handler_id="h", field="args")
        >>> reserve(2), reserve(1)
        (None, None)

        """
        return partial(self.reserve, handler_id=handler_id, field=field)

    def reserve(self, length: int, *, handler_id: str, field: str) -> None:
        """Reserve *length* code points for one handler field.

        Parameters
        ----------
        length
            Number of code points about to be appended to the output.
        handler_id
            Handler whose field is being expanded; named in the error.
        field
            ``"args"`` or ``"kwargs"``; named in the error.

        Raises
        ------
        ValueError
            If the reservation would exceed the cumulative limit. The message
            names the limit, the handler, and the field, but never echoes
            configuration values.

        """
        remaining = self._limit - self._used
        if length <= remaining:
            self._used += length
            return
        attempted = self._used + length
        msg = (
            f"handler {handler_id!r} {field} expansion needs {attempted} "
            f"characters; the cumulative limit is {self._limit}"
        )
        raise ValueError(msg)


def _assemble_parts(parts: list[str]) -> str:
    """Join accepted expansion parts into the final string.

    Kept as a named seam so tests can prove the budget rejects an oversized
    result before any join allocates it.

    Parameters
    ----------
    parts
        Literal segments and replacements already accepted by the budget.

    Returns
    -------
    str
        Concatenation of *parts*.

    Examples
    --------
    >>> _assemble_parts(["a", "bc"])
    'abc'

    """
    return "".join(parts)


def _iter_placeholders(
    value: str,
    find: cabc.Callable[[str, int], int] | None = None,
) -> cabc.Iterator[tuple[int, int, str]]:
    """Yield ``(start, end, name)`` for each ``%(name)s`` placeholder.

    Invariant: the cursor only ever moves forward. Each candidate pairs the
    earliest ``%(`` at or after the cursor with the first ``)`` after it, and a
    rejected candidate resumes just after its own closer, so no suffix is
    rescanned and malformed input costs linear time.

    Parameters
    ----------
    value
        Text to scan.
    find
        Optional ``(substring, start)`` search seam for tests; production
        callers must leave it unset.

    Yields
    ------
    tuple[int, int, str]
        Start offset, exclusive end offset, and name, in left-to-right order.

    Examples
    --------
    >>> list(_iter_placeholders("a=%(x)s b=%(y)s"))
    [(2, 7, 'x'), (10, 15, 'y')]
    >>> list(_iter_placeholders("%(unterminated")), list(_iter_placeholders("%()s"))
    ([], [])

    """
    search = value.find if find is None else find
    cursor = 0
    while True:
        start = search(_OPEN_MARKER, cursor)
        if start < 0:
            return
        closer = search(_CLOSE_MARKER, start + len(_OPEN_MARKER))
        if closer < 0:
            return
        name = value[start + len(_OPEN_MARKER) : closer]
        if not name or not value.startswith(_PLACEHOLDER_SUFFIX, closer + 1):
            cursor = closer + 1
            continue
        end = closer + len(_CLOSE_MARKER) + len(_PLACEHOLDER_SUFFIX)
        yield start, end, name
        cursor = end


def _expand_placeholders(
    value: str,
    defaults: cabc.Mapping[str, str],
    reserve: cabc.Callable[[int], None],
) -> str:
    """Expand ``%(name)s`` placeholders, rejecting names absent from *defaults*.

    Expansion is one pass over *value*: replacements are appended literally
    and never rescanned, so a default that itself contains a placeholder
    yields it verbatim, and ``%%`` has no special meaning. Every appended
    segment is reserved through *reserve* before it is copied, and the parts
    are joined only once the whole field fits the remaining budget.

    Parameters
    ----------
    value
        Raw handler ``args`` or ``kwargs`` text from the INI file.
    defaults
        Values eligible to replace placeholders.
    reserve
        Callable that charges one field's output against the translation's
        shared budget and raises ``ValueError`` when it would overflow.

    Returns
    -------
    str
        *value* with every recognised placeholder replaced.

    Raises
    ------
    ValueError
        If a placeholder names a key absent from *defaults*. The message
        quotes the original *value*, not a partially expanded form.
    ValueError
        If the expansion would exceed the shared budget. The message names
        the limit, handler, and field without echoing configuration values.

    Examples
    --------
    >>> budget = _ExpansionBudget(100)
    >>> reserve = budget.reserve_for(handler_id="h", field="args")
    >>> _expand_placeholders("%(dir)s/app.log", {"dir": "/var/log"}, reserve)
    '/var/log/app.log'
    >>> _expand_placeholders("%(dir)s", {"dir": "%(name)s"}, reserve)
    '%(name)s'

    """
    parts: list[str] = []
    cursor = 0
    if _OPEN_MARKER not in value:
        reserve(len(value))
        return value
    for start, end, key in _iter_placeholders(value):
        if key not in defaults:
            msg = f"unknown placeholder {key!r} in {value!r}"
            raise ValueError(msg)
        literal_length = start - cursor
        reserve(literal_length)
        parts.append(value[cursor:start])
        replacement = defaults[key]
        reserve(len(replacement))
        parts.append(replacement)
        cursor = end
    trailing_length = len(value) - cursor
    reserve(trailing_length)
    parts.append(value[cursor:])
    return _assemble_parts(parts)
