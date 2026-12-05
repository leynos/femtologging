"""Read the repository's workflow files as parsed YAML mappings.

Shared by the contracts that assert on a workflow's steps.
"""

from __future__ import annotations

import typing as typ

import yaml

from tests.make_contract_helpers import repo_root

#: A parsed workflow document. YAML is dynamically shaped, so `typing.Any` is
#: the honest value type at this boundary: every reader below narrows each
#: value with `isinstance` before using it, and nothing beyond this module sees
#: the unnarrowed form.
type Document = dict[str, typ.Any]

WORKFLOWS_DIRECTORY: typ.Final = ".github/workflows"


class WorkflowReadError(AssertionError):
    """Report a workflow the contract could not read, naming the file."""


def parse_document(name: str, text: str) -> Document:
    """Parse one workflow's text into a mapping.

    Parameters
    ----------
    name
        The file name, used to say which workflow failed.
    text
        The workflow's source.

    Returns
    -------
    dict[str, typing.Any]
        The parsed document.

    Raises
    ------
    WorkflowReadError
        If the text is not YAML or does not parse to a mapping, so a broken
        workflow fails the contract loudly instead of dropping out of it.
    """
    try:
        document = yaml.safe_load(text)
    except yaml.YAMLError as error:
        message = f"{name} is not valid YAML: {error}"
        raise WorkflowReadError(message) from error
    if not isinstance(document, dict):
        message = f"{name} does not parse to a mapping"
        raise WorkflowReadError(message)
    return document


def load_documents(
    directory: str = WORKFLOWS_DIRECTORY,
) -> dict[str, Document]:
    """Read and parse every workflow under a directory, keyed by file name.

    Parameters
    ----------
    directory
        The workflow directory, relative to the repository root.

    Returns
    -------
    dict[str, dict[str, typing.Any]]
        File name to parsed document.

    Raises
    ------
    WorkflowReadError
        If the directory or a file cannot be read, a file is not a workflow
        mapping, or no workflow is found at all.
    """
    root = repo_root() / directory
    try:
        found = {
            path.name: parse_document(path.name, path.read_text(encoding="utf-8"))
            for path in sorted(root.iterdir())
            if path.suffix.lower() in {".yml", ".yaml"}
        }
    except OSError as error:
        message = f"cannot read workflows under {root}: {error}"
        raise WorkflowReadError(message) from error
    if not found:
        message = f"no workflow parsed under {root}"
        raise WorkflowReadError(message)
    return found
