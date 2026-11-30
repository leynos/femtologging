r"""Tests for the raw handler parameter limit enforced before expansion.

`file_config._check_parameter_size` rejects a raw ``args`` or ``kwargs``
value longer than 65,536 Unicode code points before the placeholder scanner
sees it. These tests pin the exact boundary, the code-point unit, the
diagnostic shape, and that the value is never echoed back.
"""

from __future__ import annotations

import pytest

from femtologging.file_config import (
    _MAX_HANDLER_PARAMETER_CHARS,
    _check_parameter_size,
    _ini_to_dict_config,
)


def _config_sections(
    *,
    args: str | None = None,
    kwargs: str | None = None,
) -> list[tuple[str, list[tuple[str, str]]]]:
    """Return parsed INI pairs for a root logger with one StreamHandler."""
    handler_entries: list[tuple[str, str]] = [
        ("class", "femtologging.StreamHandler"),
    ]
    if args is not None:
        handler_entries.append(("args", args))
    if kwargs is not None:
        handler_entries.append(("kwargs", kwargs))
    return [
        ("loggers", [("keys", "root")]),
        ("handlers", [("keys", "h")]),
        ("handler_h", handler_entries),
        ("logger_root", [("handlers", "h")]),
    ]


def test_check_parameter_size_counts_code_points_not_bytes() -> None:
    """A non-ASCII value is measured in code points, not encoded bytes."""
    accepted = "é" * _MAX_HANDLER_PARAMETER_CHARS
    _check_parameter_size("h", "args", accepted)

    rejected = "é" * (_MAX_HANDLER_PARAMETER_CHARS + 1)
    with pytest.raises(ValueError, match="characters; the limit is") as raised:
        _check_parameter_size("h", "args", rejected)

    message = str(raised.value)
    assert str(len(rejected)) in message, "the diagnostic must report code points"
    assert rejected not in message, "the value must not be echoed"


@pytest.mark.parametrize("field", ["args", "kwargs"])
def test_check_parameter_size_accepts_exactly_the_limit(field: str) -> None:
    """A raw value at the limit is accepted."""
    _check_parameter_size("h", field, "x" * _MAX_HANDLER_PARAMETER_CHARS)


@pytest.mark.parametrize("field", ["args", "kwargs"])
def test_check_parameter_size_rejects_one_code_point_over_the_limit(
    field: str,
) -> None:
    """One code point over the limit raises without echoing the value."""
    # The sentinel occupies part of the budget so the total is exactly one
    # code point over the limit while remaining identifiable in the message.
    value = "MARKER" + "x" * (_MAX_HANDLER_PARAMETER_CHARS - len("MARKER") + 1)

    with pytest.raises(ValueError, match="characters; the limit is") as raised:
        _check_parameter_size("h", field, value)

    message = str(raised.value)
    assert f"handler 'h' {field} has {len(value)} characters" in message, (
        "the diagnostic must name the handler, field and actual length"
    )
    assert f"the limit is {_MAX_HANDLER_PARAMETER_CHARS}" in message, (
        "the diagnostic must state the configured limit"
    )
    assert "MARKER" not in message, "the value must not be echoed"


def test_check_parameter_size_rejects_a_megabyte_without_echoing_it() -> None:
    """An approximately one-megabyte value is rejected without echo."""
    value = "MARKER" + "x" * (1024 * 1024)

    with pytest.raises(ValueError, match="characters; the limit is") as raised:
        _check_parameter_size("h", "args", value)

    message = str(raised.value)
    assert str(len(value)) in message, "the diagnostic must state the actual length"
    assert "MARKER" not in message, "the value must not be echoed"


@pytest.mark.parametrize("field", ["args", "kwargs"])
def test_ini_to_dict_config_accepts_a_parameter_at_the_limit(field: str) -> None:
    """Translation accepts a raw parameter of exactly the allowed size."""
    value = "x" * _MAX_HANDLER_PARAMETER_CHARS
    sections = (
        _config_sections(args=value)
        if field == "args"
        else _config_sections(kwargs=value)
    )

    config = _ini_to_dict_config(sections, None, disable_existing=True)

    assert config["handlers"]["h"][field] == value, (
        "a value at the limit must survive translation unchanged"
    )


@pytest.mark.parametrize("field", ["args", "kwargs"])
def test_ini_to_dict_config_rejects_a_parameter_over_the_limit(field: str) -> None:
    """Translation rejects one code point more with a full diagnostic."""
    value = "x" * (_MAX_HANDLER_PARAMETER_CHARS + 1)
    sections = (
        _config_sections(args=value)
        if field == "args"
        else _config_sections(kwargs=value)
    )

    with pytest.raises(ValueError, match="characters; the limit is") as raised:
        _ini_to_dict_config(sections, None, disable_existing=True)

    message = str(raised.value)
    assert f"handler 'h' {field} has {len(value)} characters" in message, (
        "the diagnostic must name the handler, field and actual length"
    )
    assert f"the limit is {_MAX_HANDLER_PARAMETER_CHARS}" in message, (
        "the diagnostic must state the configured limit"
    )
    assert value not in message, "the oversized value must not be echoed"


def test_ini_to_dict_config_rejects_an_oversized_megabyte_parameter() -> None:
    """A one-megabyte raw value is rejected with the usual diagnostic."""
    value = "MARKER" + "x" * (1024 * 1024)
    sections = _config_sections(args=value)

    with pytest.raises(ValueError, match="characters; the limit is") as raised:
        _ini_to_dict_config(sections, None, disable_existing=True)

    message = str(raised.value)
    assert "handler 'h' args" in message, (
        "the diagnostic must name the handler and field"
    )
    assert str(len(value)) in message, "the diagnostic must state the actual length"
    assert "MARKER" not in message, "the value must not be echoed"


def test_ini_to_dict_config_checks_size_before_placeholder_names() -> None:
    """An oversized value with an unknown placeholder reports the size error."""
    value = "%(missing)s" + "x" * _MAX_HANDLER_PARAMETER_CHARS
    sections = _config_sections(kwargs=value)

    with pytest.raises(ValueError, match="characters; the limit is") as raised:
        _ini_to_dict_config(sections, None, disable_existing=True)

    assert "unknown placeholder" not in str(raised.value), (
        "the size error must take precedence over placeholder names"
    )
