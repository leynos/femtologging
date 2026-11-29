"""Unit tests for the release workflow test helpers.

The helpers extract checked-in workflow scripts and prepare the environment a
subprocess needs. These tests pin the interpreter rewrite's quoting and
line-selection rules independently of the end-to-end sdist verification test.
"""

from __future__ import annotations

import shlex
import sys
import typing as typ

import pytest

from tests.release_workflow_helpers import (
    python_interpreter_command,
    run_bash,
    with_running_interpreter,
)

if typ.TYPE_CHECKING:
    from pathlib import Path

_LANE_INTERPRETER = "/opt/lane/bin/python3.14"


def _quoted(interpreter: str) -> str:
    """Return the shell-quoted form of *interpreter*."""
    return shlex.quote(interpreter)


@pytest.mark.parametrize("command", ["python3.12", "python3"])
def test_replaces_a_line_initial_python_command(
    command: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    """A Python 3 command at the start of a line is replaced."""
    monkeypatch.setattr(sys, "executable", _LANE_INTERPRETER)

    rewritten = with_running_interpreter(f"{command} -V\n")

    assert rewritten == f"{_quoted(_LANE_INTERPRETER)} -V\n", (
        "A line-initial Python 3 command must be replaced."
    )


def test_keeps_the_indentation_before_the_command(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """Indented commands keep their leading whitespace."""
    monkeypatch.setattr(sys, "executable", _LANE_INTERPRETER)

    rewritten = with_running_interpreter("    python3.12 -V\n")

    assert rewritten == f"    {_quoted(_LANE_INTERPRETER)} -V\n", (
        "The command's leading whitespace must be preserved."
    )


def test_leaves_later_lines_unchanged(monkeypatch: pytest.MonkeyPatch) -> None:
    """Only the command line changes; heredoc content stays verbatim."""
    monkeypatch.setattr(sys, "executable", _LANE_INTERPRETER)
    script = "python3.12 - <<'PY'\npython3.12 sample\nPY\n"

    rewritten = with_running_interpreter(script)

    assert rewritten.splitlines() == [
        f"{_quoted(_LANE_INTERPRETER)} - <<'PY'",
        "python3.12 sample",
        "PY",
    ], "Only the first line-leading command may be rewritten."


def test_rejects_a_script_without_a_python_command() -> None:
    """A script with no Python 3 command cannot be rewritten."""
    with pytest.raises(ValueError, match="no Python 3 interpreter command"):
        with_running_interpreter("echo hello\n")


@pytest.mark.parametrize("command", ["python3.12", "python3"])
def test_reports_the_interpreter_command_name(command: str) -> None:
    """The command word is read from the step script."""
    assert python_interpreter_command(f"{command} -V\n") == command, (
        "The helper must return the command word it found."
    )


def test_command_lookup_rejects_a_script_without_a_python_command() -> None:
    """A script with no Python 3 command cannot name one."""
    with pytest.raises(ValueError, match="no Python 3 interpreter command"):
        python_interpreter_command("echo hello\n")


def test_quotes_an_interpreter_path_with_shell_metacharacters(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """A path with ``$``, a backtick, and a quote reaches the command literally."""
    interpreter = tmp_path / "py$test`quote'name"
    interpreter.write_text("#!/bin/sh\nprintf '%s\\n' \"$0\"\n", encoding="utf-8")
    interpreter.chmod(0o755)
    monkeypatch.setattr(sys, "executable", str(interpreter))
    script = with_running_interpreter("python3.12 -V\n")

    result = run_bash(script, tmp_path)

    assert result.returncode == 0, result.stderr
    assert result.stdout == f"{interpreter}\n", (
        "The shell must pass the quoted interpreter path unchanged."
    )
