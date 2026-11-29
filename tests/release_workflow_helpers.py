"""Test helpers for the checked-in release workflow scripts."""

from __future__ import annotations

import os
import re
import shlex
import shutil
import subprocess  # ruff: ignore[suspicious-subprocess-import] the tests execute checked-in workflow scripts
import sys
import typing as typ

import yaml

from tests.make_contract_helpers import (
    mapping,
    objects,
    repo_root,
    sole_workflow_step,
    workflow_job,
)

if typ.TYPE_CHECKING:
    import collections.abc as cabc
    from pathlib import Path

ROOT = repo_root()


def step_script(workflow: str, job_name: str, step_name: str) -> str:
    """Return the shell script from one named workflow step."""
    step = sole_workflow_step(workflow, job_name, step_name)
    script = step.get("run")
    if not isinstance(script, str):
        message = f"{workflow} {job_name}/{step_name} has no run script"
        raise TypeError(message)
    return script


def _is_literal_environment_entry(key: object, value: object) -> bool:
    """Return whether one environment entry has a literal string value."""
    if not isinstance(key, str):
        return False
    if not isinstance(value, str):
        return False
    return "${{" not in value


def step_environment(workflow: str, job_name: str, step_name: str) -> dict[str, str]:
    """Merge literal job and step environment values for one shell step."""
    job = workflow_job(workflow, job_name)
    step = sole_workflow_step(workflow, job_name, step_name)
    result: dict[str, str] = {}
    for source in (job.get("env", {}), step.get("env", {})):
        if isinstance(source, dict):
            entries = {
                key: value
                for key, value in source.items()
                if _is_literal_environment_entry(key, value)
            }
            result.update(typ.cast("dict[str, str]", entries))
    return result


def workflow_environment_mappings(workflow: str) -> list[dict[str, object]]:
    """Collect the workflow, job, and step environment mappings.

    Parameters
    ----------
    workflow : str
        Repository-relative path to the parsed workflow document.

    Returns
    -------
    list[dict[str, object]]
        All environment mappings, including empty mappings at unset levels.

    Examples
    --------
    >>> isinstance(workflow_environment_mappings(".github/workflows/ci.yml"), list)
    True
    """
    document = mapping(
        yaml.safe_load((ROOT / workflow).read_text(encoding="utf-8")),
        subject=workflow,
    )
    jobs = mapping(document.get("jobs"), subject=f"{workflow} jobs")
    job_documents = [
        mapping(job, subject=f"{workflow} {name} job") for name, job in jobs.items()
    ]
    step_documents: list[dict[str, object]] = []
    for job_document in job_documents:
        step_documents.extend(
            objects(job_document.get("steps", []), subject="workflow steps")
        )
    levels = [document, *job_documents, *step_documents]
    return [
        mapping(level.get("env", {}), subject=f"{workflow} environment")
        for level in levels
    ]


def run_bash(
    script: str,
    cwd: Path,
    environment: cabc.Mapping[str, str] | None = None,
    *,
    timeout: float = 30,
) -> subprocess.CompletedProcess[str]:
    """Run an extracted workflow script in a bounded Bash subprocess."""
    env = dict(os.environ)
    for name in ("BASH_ENV", "GH_TOKEN", "GITHUB_TOKEN", "GITHUB_OUTPUT"):
        env.pop(name, None)
    env.pop("BASH_FUNC_gh%%", None)
    env.update(environment or {})
    bash_path = shutil.which("bash")
    if bash_path is None:
        message = "Bash is required to exercise the release workflow scripts"
        raise FileNotFoundError(message)
    return subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] Bash executes the checked-in workflow script
        [bash_path, "--noprofile", "--norc", "-c", script],
        capture_output=True,
        check=False,
        cwd=cwd,
        env=env,
        text=True,
        timeout=timeout,
    )


def copy_release_scripts(directory: Path) -> Path:
    """Copy the release helpers into a scratch workspace for workflow steps."""
    scripts = directory / "scripts"
    scripts.mkdir(parents=True, exist_ok=True)
    for name in (
        "release_asset_errors.py",
        "release_asset_io.py",
        "release_asset_plan.py",
        "release_assets.py",
        "release_assets_cli.py",
        "release_version.py",
        "fetch_pypi_index.sh",
        "create_draft_release.sh",
    ):
        source = ROOT / "scripts" / name
        target = scripts / name
        shutil.copy2(source, target)
    return scripts


def workflow_command_environment(
    step: tuple[str, str, str],
    directory: Path,
    overrides: cabc.Mapping[str, str] | None = None,
) -> dict[str, str]:
    """Prepare a named step's literal environment with isolated output paths."""
    copy_release_scripts(directory)
    return {
        **step_environment(*step),
        "GITHUB_OUTPUT": str(directory / "github-output"),
        **(overrides or {}),
    }


def output_values(path: Path) -> dict[str, str]:
    """Read ``name=value`` lines written to a GitHub Actions output file."""
    if not path.exists():
        return {}
    return dict(
        line.split("=", maxsplit=1)
        for line in path.read_text(encoding="utf-8").splitlines()
    )


def write_argument_recorder(directory: Path, name: str, body: str) -> Path:
    """Create an executable Python tool with a checked-in caller-supplied body."""
    directory.mkdir(parents=True, exist_ok=True)
    executable = directory / name
    executable.write_text(f"#!{sys.executable}\n{body}", encoding="utf-8")
    executable.chmod(0o755)
    return executable


# The release workflow pins CPython 3.12 because its job installs it, but the
# test lanes run several interpreters. Match only a command at the start of a
# line so heredoc content is left untouched.
_PYTHON_COMMAND = re.compile(r"(?m)^([ \t]*)(python3(?:\.\d+)?)(?=[ \t])")


def _find_python_command(script: str) -> re.Match[str]:
    """Return the first line-leading Python 3 command in *script*.

    Returns
    -------
    re.Match[str]
        The match whose second group is the command word.

    Raises
    ------
    ValueError
        If *script* has no Python 3 interpreter command.
    """
    match = _PYTHON_COMMAND.search(script)
    if match is None:
        message = "The step script has no Python 3 interpreter command"
        raise ValueError(message)
    return match


def python_interpreter_command(script: str) -> str:
    r"""Return the Python 3 command a checked-in step script invokes.

    The release job and the test lanes name the interpreter in the workflow
    step rather than in the test. Reading the name from the script keeps test
    doubles aligned with the checked-in command.

    Returns
    -------
    str
        The command word, for example ``python3.12``.

    Examples
    --------
    >>> python_interpreter_command("python3.12 -V\n")
    'python3.12'
    """
    return _find_python_command(script).group(2)


def with_running_interpreter(script: str) -> str:
    """Run a checked-in step with the interpreter running the tests.

    The release job installs CPython 3.12 for the sdist verification, but the
    coverage lanes also run 3.13 and 3.14. Rewriting only the interpreter
    command keeps the checked-in archive checks under test on every lane.

    Returns
    -------
    str
        *script* with its Python 3 command replaced by the quoted
        ``sys.executable``.

    Examples
    --------
    >>> script = '''set -euo pipefail
    ... python3.12 - <<'PY'
    ... '''
    >>> with_running_interpreter(script).splitlines()[1].endswith(" - <<'PY'")
    True
    """
    match = _find_python_command(script)
    start, end = match.span()
    replacement = f"{match.group(1)}{shlex.quote(sys.executable)}"
    return f"{script[:start]}{replacement}{script[end:]}"
