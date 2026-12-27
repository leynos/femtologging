"""Property tests for the makeutil pin and verification invariants.

The contract tests pin finite mutations with named examples. These properties
state the general rules those examples sample: the SHA guard accepts exactly a
full lowercase commit, the smoke script accepts any formatting that normalises
to the same commands, and a script with an extra command or a named version is
rejected. Each property compares the helper against an independent model of
the rule rather than against its own output.
"""

from __future__ import annotations

import typing as typ

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from tests import makeutil_contract
from tests.makeutil_contract import _FULL_SHA
from tests.test_makeutil_ci_contract import (
    _SYNTHETIC_CONTRACT,
    _VALID_INSTALL,
    _VALID_SCRIPT,
    _VERSION_CHECK_LINE,
    _verify,
)

_LOWERCASE_COMMIT: typ.Final = st.text(
    alphabet="0123456789abcdef", min_size=40, max_size=40
)

#: A gap the shell reads as whitespace after `_executable_lines` normalises it.
_TOKEN_GAP: typ.Final = st.sampled_from((" ", "  ", "\t", " \t "))
#: The same gap spelled as a backslash-newline continuation.
_LINE_CONTINUATION: typ.Final = st.sampled_from((" \\\n  ", "  \\\n\t", " \\\n    "))
_SCRIPT_GAP: typ.Final = st.one_of(_TOKEN_GAP, _LINE_CONTINUATION)
_COMMENTS: typ.Final = st.sampled_from(("# note", "#   spaced", "# makeutil pin"))

_PARSE_COMMAND: typ.Final = (
    "python3 -c 'import json, sys; "
    'assert json.load(sys.stdin)["parse"]["status"] == "complete"\''
)

_EXTRA_COMMANDS: typ.Final = st.sampled_from((
    "true",
    "echo extra",
    "printf '%s\\n' extra",
    "makeutil --version",
))


def _reference(commit: str) -> str:
    """Return the action reference whose revision is `commit`."""
    return f"leynos/shared-actions/.github/actions/install-makeutil@{commit}"


def _version(major: int, minor: int, patch: int) -> str:
    """Return a three-component version literal."""
    return f"{major}.{minor}.{patch}"


_VERSION: typ.Final = st.builds(
    _version,
    st.integers(min_value=0, max_value=99),
    st.integers(min_value=0, max_value=99),
    st.integers(min_value=0, max_value=99),
)


@st.composite
def _uppercase_commit(draw: st.DrawFn) -> str:
    """Return a 40-character reference with one uppercase hex digit."""
    characters = list(draw(_LOWERCASE_COMMIT))
    characters[draw(st.integers(min_value=0, max_value=39))] = draw(
        st.sampled_from("ABCDEF")
    )
    return "".join(characters)


@st.composite
def _equivalent_script(draw: st.DrawFn) -> str:
    """Return the smoke script with equivalent spacing and decoration.

    The comment and blank lines are dropped by the normaliser, and each
    chosen gap collapses back to one space, so every generated script must be
    accepted as the same three commands.

    Returns
    -------
    str
        The decorated script whose normalised commands are unchanged.
    """
    set_gap = draw(_SCRIPT_GAP)
    parse_gap = draw(_SCRIPT_GAP)
    comments = draw(st.lists(_COMMENTS, max_size=2))
    blanks = draw(st.lists(st.just(""), max_size=2))
    lines = [
        *comments,
        *blanks,
        f"  set{set_gap}-euo pipefail",
        f"  {_VERSION_CHECK_LINE}",
        f"  makeutil parse Makefile |{parse_gap}{_PARSE_COMMAND}",
    ]
    return "\n".join(lines)


@st.composite
def _script_with_an_extra_command(draw: st.DrawFn) -> str:
    """Return the smoke script with one unrelated command inserted."""
    lines = _VALID_SCRIPT.splitlines()
    position = draw(st.integers(min_value=0, max_value=len(lines)))
    lines.insert(position, draw(_EXTRA_COMMANDS))
    return "\n".join(lines)


@settings(max_examples=50, deadline=None)
@given(commit=_LOWERCASE_COMMIT)
def test_the_sha_guard_accepts_a_full_lowercase_commit(commit: str) -> None:
    """Exactly 40 lowercase hex digits after `@` satisfy the guard."""
    assert _FULL_SHA.fullmatch(_reference(commit).partition("@")[2]), commit


@settings(max_examples=50, deadline=None)
@given(
    commit=st.one_of(
        _uppercase_commit(),
        st.text(alphabet="0123456789abcdef", min_size=1, max_size=39),
        st.text(alphabet="0123456789abcdef", min_size=41, max_size=45),
        st.text(alphabet="ghijklmnopqrstuvwxyz-_/", min_size=1, max_size=20),
        st.sampled_from(("main", "v1", "master", "HEAD", "8e6a325")),
    )
)
def test_the_sha_guard_rejects_anything_else(commit: str) -> None:
    """Uppercase, wrong-length, non-hex and mutable references are refused."""
    assert _FULL_SHA.fullmatch(_reference(commit).partition("@")[2]) is None, commit


@settings(max_examples=50, deadline=None)
@given(script=_equivalent_script())
def test_equivalent_script_formatting_is_accepted(script: str) -> None:
    """Spacing, continuations and comments normalise to the same commands."""
    makeutil_contract.assert_verification(
        _VALID_INSTALL, _verify(run=script), contract=_SYNTHETIC_CONTRACT
    )


@settings(max_examples=50, deadline=None)
@given(script=_script_with_an_extra_command())
def test_an_extra_command_is_rejected(script: str) -> None:
    """A command the smoke step does not name fails the exact-script rule."""
    with pytest.raises(AssertionError, match="must run exactly the checks it names"):
        makeutil_contract.assert_verification(
            _VALID_INSTALL, _verify(run=script), contract=_SYNTHETIC_CONTRACT
        )


@settings(max_examples=50, deadline=None)
@given(version=_VERSION, placement=st.sampled_from(("comment", "command")))
def test_a_named_version_is_rejected(version: str, placement: str) -> None:
    """A version literal is refused, whether commented out or in a command."""
    if placement == "comment":
        script = _VALID_SCRIPT + f"# pinned makeutil {version}\n"
        refusal = "must compare versions, never name one"
    else:
        script = _VALID_SCRIPT + f"echo makeutil {version}\n"
        refusal = "must run exactly the checks it names"
    with pytest.raises(AssertionError, match=refusal):
        makeutil_contract.assert_verification(
            _VALID_INSTALL, _verify(run=script), contract=_SYNTHETIC_CONTRACT
        )
