"""Contracts for Makefile targets outside the lint-tier pipeline."""

from __future__ import annotations

import tomllib

from tests.make_contract_helpers import (
    recipe_tokens,
    repo_root,
    sole_recipe_rule,
    text_sequence,
)

type Tokens = tuple[str, ...]

_MARKDOWN_FILES: Tokens = (
    "git",
    "ls-files",
    "-z",
    "--cached",
    "--others",
    "--exclude-standard",
    "*.md",
    "|",
    "xargs",
    "-0",
    "-r",
)


def _commands(target: str) -> tuple[Tokens, ...]:
    """Return non-comment recipe commands parsed for *target*."""
    return tuple(
        tuple(token for token in command if token.strip())
        for command in recipe_tokens(target)
        if command
    )


def _prerequisites(target: str) -> Tokens:
    """Return parsed prerequisites for the Makefile *target*."""
    rule = sole_recipe_rule(target)
    return text_sequence(rule.get("prerequisites"), subject=f"{target} prerequisites")


def test_typecheck_recipe_uses_the_project_extension_environment() -> None:
    """`typecheck` must direct the pinned ty tool at the built project venv."""
    assert _prerequisites("typecheck") == ("check-build-tools", "build"), (
        "typecheck must check the build tools, then build the extension, "
        "before static analysis"
    )
    assert _commands("typecheck") == (("$(TY)", "check", "--python", ".venv"),), (
        "typecheck must preserve its complete ty invocation"
    )


def test_default_collection_skips_the_api_boundary_suite() -> None:
    """Only `check-api-boundary` may collect the release-wheel boundary suite."""
    pyproject = repo_root() / "pyproject.toml"
    project = tomllib.loads(pyproject.read_text(encoding="utf-8"))
    addopts = project["tool"]["pytest"]["ini_options"]["addopts"]
    assert "--ignore=tests/test_release_api_boundary.py" in addopts, (
        "default pytest collection must leave the release-wheel build to "
        "`make check-api-boundary`"
    )


def test_markdownlint_recipe_requires_spelling_and_scans_repository_markdown() -> None:
    """`markdownlint` must run spelling first and scan only repository Markdown."""
    assert _prerequisites("markdownlint") == ("spelling",), (
        "markdownlint must enforce spelling before Markdown structure"
    )
    assert _commands("markdownlint") == ((*_MARKDOWN_FILES, "$(MDLINT)", "--"),), (
        "markdownlint must lint tracked and non-ignored Markdown files only"
    )


def test_the_phony_list_declares_the_new_spelling_targets() -> None:
    """Both new targets must be phony, or a file of the same name shadows them."""
    lines = (repo_root() / "Makefile").read_text("utf-8").splitlines()
    start = next(i for i, line in enumerate(lines) if line.startswith(".PHONY:"))
    # The list is continued across lines; collect it until a line without the
    # continuation backslash.
    parts: list[str] = []
    for line in lines[start:]:
        parts.append(line)
        if not line.rstrip().endswith("\\"):
            break
    phony = " ".join(parts)
    assert "spelling-config" in phony, phony
    assert "spelling-check" in phony, phony
