"""Contract tests for the Python lint gate's tiers in the Makefile.

`make lint` delegates to `lint-python`, which must run every tier in order:
Ruff, the `interrogate` docstring-coverage gate, PyPy-backed Pylint, the
df12-python-lints house rules, the `ambrleaks` snapshot scanner, and the
Skylos dead-code gate. Each tier's runtime and pinned
revision is load-bearing — the df12 checkers and Skylos deliberately run on a
newer interpreter than the project's 3.12 baseline — so this module pins the
whole recipe shape rather than trusting that a tier is still wired in.

The Skylos command itself is the installed `df12-skylos` command, tested in
df12-python-lints; here it is only asserted to be present and last.
"""

from __future__ import annotations

import tomllib
import typing as typ
from pathlib import Path

import pytest

from tests.make_contract_helpers import recipe_tokens, variable_tokens

# The tier commands, in the order `lint-python` must run them.
_LINT_TIER_COMMANDS: typ.Final = (
    ("$(RUFF)", "check"),
    ("$(MAKE)", "--no-print-directory", "interrogate"),
    ("$(PYLINT)", "$(PYLINT_TARGETS)"),
    ("$(DF12_PYLINT)", "$(PYLINT_TARGETS)"),
    ("$(AMBRLEAKS)", "tests", "femtologging/unittests"),
)
_SKYLOS_COMMAND: typ.Final = ("$(SKYLOS)", "check", "--repository", ".")

_RUFF_TOKENS: typ.Final = ("uvx", "ruff==$(RUFF_VERSION)")
_TY_TOKENS: typ.Final = (
    "$(UV_ENV)",
    "uv",
    "tool",
    "run",
    "--from",
    "ty==$(TY_VERSION)",
    "ty",
)
_PYLINT_TOKENS: typ.Final = (
    "$(UV_ENV)",
    "uv",
    "tool",
    "run",
    "--managed-python",
    "--python",
    "$(PYLINT_PYTHON)",
    "--from",
    "pylint==$(PYLINT_VERSION)",
    "pylint",
    "--jobs=0",
)
_DF12_PYLINT_TOKENS: typ.Final = (
    "$(UV_ENV)",
    "uv",
    "tool",
    "run",
    "--python",
    "$(DF12_PYTHON)",
    "--from",
    "pylint==$(PYLINT_VERSION)",
    "--with",
    "$(DF12_PYTHON_LINTS)",
    "pylint",
    "--jobs=0",
    "--disable=all",
    "--load-plugins=df12_python_lints",
    "--enable=$(DF12_PYLINT_MESSAGES)",
)
# Docstring coverage is enforced at 100% over every Python tree the repository
# owns; the `interrogate` target is covered by `tests/test_interrogate_target.py`.
_INTERROGATE_TOKENS: typ.Final = (
    "$(UV_ENV)",
    "uv",
    "tool",
    "run",
    "--from",
    "interrogate==$(INTERROGATE_VERSION)",
    "interrogate",
)
_INTERROGATE_FLAG_TOKENS: typ.Final = (
    "-vv",
    "--fail-under",
    "100",
    "--ignore-regex",
    "$(INTERROGATE_IGNORE_REGEX)",
)
# The pattern skips every definition named `basicConfig`; it exists for the
# overload stubs, and Ruff still requires the implementation's docstring. It
# must not widen into a general escape hatch.
_INTERROGATE_IGNORE_REGEX_TOKENS: typ.Final = ("^basicConfig$$",)
_AMBRLEAKS_TOKENS: typ.Final = (
    "$(UV_ENV)",
    "uv",
    "tool",
    "run",
    "--python",
    "$(DF12_PYTHON)",
    "--from",
    "$(DF12_PYTHON_LINTS)",
    "ambrleaks",
)
# The benchmark entries are source-only on purpose: preparing competitors
# creates `benchmarks/.venv`, which must never become Pylint input.
_PYLINT_TARGET_TOKENS: typ.Final = (
    "femtologging",
    "tests",
    "scripts",
    "benchmarks/__init__.py",
    "benchmarks/femtobench",
)
_DF12_PYLINT_MESSAGE_TOKENS: typ.Final = (
    "R9101,C9102,R9103,R9104,C9105,C9106,C9107,R9108,R9109,R9110,R9111,R9112,C9112",
)
# The df12 checkers and Skylos parse source with their own runtime AST, so they
# must lead the project's 3.12 syntax baseline rather than match it.
_DF12_PYTHON_TOKENS: typ.Final = ("3.14",)
# A bare `pypy` follows whatever uv resolves next, which changed the parsed
# grammar underneath the gate with no commit in this repository.
_PYLINT_PYTHON_TOKENS: typ.Final = ("pypy@3.12",)

# Pins with no CI counterpart to sync against; assert they stay pinned at all.
_PINNED_REVISIONS: typ.Final = (
    ("PYLINT_VERSION", "4.0.7"),
    ("DF12_PYTHON_LINTS_REF", "390ab091270cc3f70ac013deee8ed16f5180d802"),
    ("INTERROGATE_VERSION", "1.7.0"),
)


def test_lint_python_runs_every_tier_in_order() -> None:
    """`lint-python` must run every lint tier, Skylos last."""
    commands = recipe_tokens("lint-python")

    assert len(commands) == len(_LINT_TIER_COMMANDS) + 1, (
        "Lint tier contract must run exactly the five tiers plus the Skylos gate"
    )
    assert commands[: len(_LINT_TIER_COMMANDS)] == _LINT_TIER_COMMANDS, (
        "Lint tier contract must run Ruff, interrogate, Pylint, "
        "df12-python-lints, and ambrleaks in that order"
    )
    assert commands[-1] == _SKYLOS_COMMAND, (
        "Lint tier contract must finish with the Skylos production dead-code gate"
    )


@pytest.mark.parametrize(
    ("variable_name", "expected_tokens"),
    [
        ("RUFF", _RUFF_TOKENS),
        ("TY", _TY_TOKENS),
        ("INTERROGATE", _INTERROGATE_TOKENS),
        ("PYLINT", _PYLINT_TOKENS),
        ("DF12_PYLINT", _DF12_PYLINT_TOKENS),
        ("AMBRLEAKS", _AMBRLEAKS_TOKENS),
    ],
)
def test_tier_commands_consume_their_pinned_versions(
    variable_name: str, expected_tokens: tuple[str, ...]
) -> None:
    """Each tier command must interpolate its pinned version variable."""
    assert variable_tokens(variable_name) == expected_tokens, (
        f"Lint tier contract must keep {variable_name} interpolating its "
        f"pinned version and runtime"
    )


@pytest.mark.parametrize(
    ("variable_name", "expected_tokens"),
    [
        ("PYLINT_TARGETS", _PYLINT_TARGET_TOKENS),
        ("INTERROGATE_FLAGS", _INTERROGATE_FLAG_TOKENS),
        ("INTERROGATE_IGNORE_REGEX", _INTERROGATE_IGNORE_REGEX_TOKENS),
        ("DF12_PYLINT_MESSAGES", _DF12_PYLINT_MESSAGE_TOKENS),
        ("DF12_PYTHON", _DF12_PYTHON_TOKENS),
        ("PYLINT_PYTHON", _PYLINT_PYTHON_TOKENS),
    ],
)
def test_tier_configuration_variables_stay_pinned(
    variable_name: str, expected_tokens: tuple[str, ...]
) -> None:
    """Tier targets, message set, and runtimes must not drift silently."""
    assert variable_tokens(variable_name) == expected_tokens, (
        f"Lint tier contract must preserve {variable_name}"
    )


@pytest.mark.parametrize(("variable_name", "expected_revision"), _PINNED_REVISIONS)
def test_tier_revisions_are_pinned(variable_name: str, expected_revision: str) -> None:
    """Pylint and df12-python-lints must stay pinned to reviewed revisions."""
    assert variable_tokens(variable_name) == (expected_revision,), (
        f"Lint tier contract must pin {variable_name}; an unpinned tier would "
        f"change lint behaviour with no repository change"
    )


def test_pylint_reports_unparseable_modules() -> None:
    """The Pylint tier must fail on a module its interpreter cannot parse.

    Disabling `syntax-error` let every module the managed PyPy could not parse
    pass with no messages at all, so those modules were never linted.
    """
    pyproject = Path(__file__).resolve().parents[1] / "pyproject.toml"
    config = tomllib.loads(pyproject.read_text(encoding="utf-8"))
    disabled = config["tool"]["pylint"]["messages control"]["disable"]

    assert "syntax-error" not in disabled, (
        "pyproject.toml must not disable syntax-error: a module PyPy cannot "
        f"parse would then be skipped silently; disable={disabled!r}"
    )


def _exempts_d103(selector: str) -> bool:
    """Return whether a Ruff selector suppresses `undocumented-public-function`."""
    normalized = selector.upper()
    if normalized in {"ALL", "UNDOCUMENTED-PUBLIC-FUNCTION"}:
        return True
    # Ruff accepts prefixes, so `D`, `D1` and `D10` all cover D103.
    return normalized.startswith("D") and "D103".startswith(normalized)


_STEP_DECORATORS: typ.Final = (
    "pytest_bdd.given",
    "pytest_bdd.when",
    "pytest_bdd.then",
)


def _ignored_step_decorators(patterns: list[str]) -> list[str]:
    """Return configured decorators that would exempt steps from D103."""
    normalized = {pattern.removeprefix("@").lower() for pattern in patterns}
    return [
        decorator for decorator in _STEP_DECORATORS if decorator.lower() in normalized
    ]


def _ruff_ignore_lists(ruff: dict[str, object]) -> list[list[str]]:
    """Return every Ruff ignore list across current and deprecated scopes.

    Ruff 0.16.4 still merges deprecated top-level `[tool.ruff]` ignore settings
    into `[tool.ruff.lint]` when the nested table leaves them unset, so both
    scopes must be inspected for an exemption that Ruff would still apply.

    Returns
    -------
        Every ignore list configured in either scope.
    """
    lint = typ.cast("dict[str, object]", ruff["lint"])
    per_file = [
        ignores
        for scope in (ruff, lint)
        for key in ("per-file-ignores", "extend-per-file-ignores")
        for ignores in typ.cast("dict[str, list[str]]", scope.get(key, {})).values()
    ]
    global_ignores = [
        typ.cast("list[str]", scope.get(key, []))
        for scope in (ruff, lint)
        for key in ("ignore", "extend-ignore")
    ]
    return [*per_file, *global_ignores]


def test_ruff_ignore_lists_include_deprecated_top_level_scope() -> None:
    """Deprecated top-level ignores must be inspected as Ruff still applies them."""
    ignore_lists = _ruff_ignore_lists({
        "ignore": ["D103"],
        "lint": {
            "per-file-ignores": {"tests/steps/*.py": ["assert"]},
        },
    })

    assert ["D103"] in ignore_lists, (
        "the deprecated top-level ignore must still be inspected"
    )
    assert ["assert"] in ignore_lists, "nested per-file ignores must still be inspected"


def test_ruff_requires_docstrings_in_step_modules() -> None:
    """Ruff must not exempt pytest-bdd step modules from D103.

    `interrogate` requires a docstring on every step, fixture and helper, so a
    Ruff exemption would let the two gates disagree about what "documented"
    means.
    """
    pyproject = Path(__file__).resolve().parents[1] / "pyproject.toml"
    config = tomllib.loads(pyproject.read_text(encoding="utf-8"))
    ruff = config["tool"]["ruff"]
    lint = ruff["lint"]

    scopes = (ruff, lint)
    exempting_lists = _ruff_ignore_lists(ruff)
    for exempting_list in exempting_lists:
        offenders = [selector for selector in exempting_list if _exempts_d103(selector)]
        assert not offenders, (
            "Ruff must not exempt any path or the rule set from "
            f"undocumented-public-function (D103): {offenders!r}; interrogate "
            "requires those docstrings, so the two gates would contradict "
            "each other"
        )

    assert "D" in lint["select"], (
        "Ruff must select the D docstring rules so D103 applies to steps"
    )

    ignored_step_decorators = _ignored_step_decorators([
        pattern
        for scope in scopes
        for pattern in scope.get("pydocstyle", {}).get("ignore-decorators", [])
    ])
    assert not ignored_step_decorators, (
        "Ruff must not ignore pytest-bdd step decorators when checking for "
        f"docstrings: {ignored_step_decorators!r}; steps must still require "
        "D103 docstrings"
    )
