"""Load logging configuration from INI files.

This module implements :func:`fileConfig`, a compatibility layer mirroring the
behaviour of :func:`logging.config.fileConfig`. INI parsing is delegated to the
Rust extension so we benefit from the same parser on every platform. The
resulting structure is translated into a ``dictConfig`` dictionary, ensuring the
builder API remains the canonical configuration mechanism.
"""

from __future__ import annotations

import typing as typ
from os import PathLike, fsdecode, fspath
from pathlib import Path

from . import _femtologging_rs as rust
from ._placeholders import _expand_placeholders, _ExpansionBudget

if typ.TYPE_CHECKING:
    import collections.abc as cabc

_DEFAULT_SECTION = "DEFAULT"
# The limit counts Unicode code points, matching ``len(str)``. It bounds the
# placeholder scan of the raw, caller-supplied INI text, not the expanded text
# that is later parsed as a literal. It applies to the raw handler ``args`` and
# ``kwargs`` values; cumulative expansion size is tracked separately.
_MAX_HANDLER_PARAMETER_CHARS = 65_536
# One cumulative budget spans every expanded handler ``args`` and ``kwargs``
# value in a single translation. It counts literal text and every replacement
# occurrence, so a small INI that references a large ``[DEFAULT]`` value many
# times cannot exhaust memory. The unit is Unicode code points, matching
# ``len(str)`` and the raw parameter limit above.
_MAX_EXPANDED_HANDLER_ARGS_CHARS = 1_048_576
# Note: Error messages are assigned to variables before raising to satisfy
# TRY003/EM101 lint rules throughout this module.


def fileConfig(  # ruff: ignore[invalid-function-name] name mirrors stdlib logging.config.fileConfig
    fname: str | bytes | PathLike[str] | PathLike[bytes],
    defaults: cabc.Mapping[str, object] | None = None,
    *,
    disable_existing_loggers: bool = True,
    encoding: str | None = None,
) -> None:
    # ruff: ignore[docstring-extraneous-exception] ValueError, LookupError,
    # RuntimeError, FileNotFoundError, and OSError are raised by the parser,
    # decoder, and translation helpers called directly below; documenting them
    # here keeps the public contract accurate.
    """Configure logging using an INI file.

    Parameters mirror :func:`logging.config.fileConfig`, but the parsed data is
    converted into :func:`dictConfig` structures, preserving femtologging's
    builder-first design.

    Raises
    ------
    ValueError
        If a handler ``args`` or ``kwargs`` value exceeds 65,536 characters
        as written, if their cumulative expansion exceeds 1,048,576
        characters, if the encoded contents cannot be decoded, or if the
        translated configuration is otherwise invalid.
    LookupError
        If *encoding* names a codec the decoder does not recognise.
    RuntimeError
        If the file is empty, its INI syntax is invalid, or the source
        exceeds 1,048,576 bytes.
    FileNotFoundError
        If *fname* does not exist.
    OSError
        If the source is not a regular file, or the file cannot be read for
        another reason. Symlinks to regular files are followed.

    Notes
    -----
    A rejected call applies no configuration and leaves the live logger state
    unchanged.

    Examples
    --------
    >>> fileConfig("tests/data/basic_file_config.ini")

    """
    from .config import dictConfig

    path_str = _normalize_path(fname)
    sections = rust.parse_ini_file(path_str, encoding)
    config = _ini_to_dict_config(
        sections, defaults, disable_existing=disable_existing_loggers
    )
    dictConfig(config)


def _ini_to_dict_config(
    sections: list[tuple[str, list[tuple[str, str]]]],
    defaults: cabc.Mapping[str, object] | None,
    *,
    disable_existing: bool,
) -> dict[str, typ.Any]:
    """Translate parsed INI sections into a ``dictConfig``-style mapping."""
    section_map = _materialise_sections(sections)
    _reject_formatters(section_map)
    default_pool = _merge_defaults(section_map.pop(_DEFAULT_SECTION, {}), defaults)
    formatters = _parse_formatters(section_map)
    handlers = _parse_handlers(section_map, default_pool)
    loggers, root = _parse_loggers(section_map)

    cfg: dict[str, typ.Any] = {
        "version": 1,
        "disable_existing_loggers": disable_existing,
        "handlers": handlers,
        "root": root,
    }
    if formatters:
        cfg["formatters"] = formatters
    if loggers:
        cfg["loggers"] = loggers
    return cfg


def _materialise_sections(
    sections: list[tuple[str, list[tuple[str, str]]]],
) -> dict[str, dict[str, str]]:
    """Flatten ordered (section, entries) pairs, letting later duplicates win."""
    result: dict[str, dict[str, str]] = {}
    for name, entries in sections:
        mapping = result.setdefault(name, {})
        for key, value in entries:
            mapping[key] = value
    return result


def _reject_formatters(sections: dict[str, dict[str, str]]) -> None:
    """Reject a non-empty ``[formatters]`` section; customisation is unsupported."""
    fmt_section = sections.pop("formatters", None)
    if not fmt_section:
        return
    msg = "formatters are not supported"
    raise ValueError(msg)


def _merge_defaults(
    ini_defaults: cabc.Mapping[str, str],
    user_defaults: cabc.Mapping[str, object] | None,
) -> dict[str, str]:
    """Merge defaults, with the INI ``[DEFAULT]`` section overriding *user_defaults*."""
    merged: dict[str, str] = {}
    if user_defaults:
        for key, value in user_defaults.items():
            merged[str(key)] = str(value)
    merged |= ini_defaults
    return merged


def _parse_formatters(
    sections: dict[str, dict[str, str]],
) -> dict[str, dict[str, str]]:
    """Parse ``formatter_*`` sections, rejecting options other than format/datefmt."""
    fmt_section = sections.get("formatters")
    if not fmt_section:
        return {}
    formatter_ids = _split_csv(fmt_section.get("keys"))
    formatters: dict[str, dict[str, str]] = {}
    for fid in formatter_ids:
        section = _require_section(sections, f"formatter_{fid}")
        if unknown := set(section) - {"format", "datefmt"}:
            msg = f"formatter {fid!r} has unsupported options: {sorted(unknown)!r}"
            raise ValueError(msg)
        config: dict[str, str] = {}
        if (fmt := section.get("format")) is not None:
            config["format"] = fmt
        if (datefmt := section.get("datefmt")) is not None:
            config["datefmt"] = datefmt
        formatters[fid] = config
    return formatters


def _check_unsupported_handler_options(section: dict[str, str]) -> None:
    """Check for handler options that are in allowed set but not supported."""
    if "formatter" in section:
        msg = "handler formatters are not supported"
        raise ValueError(msg)
    if "level" in section:
        msg = "handler level is not supported; use logger levels instead"
        raise ValueError(msg)


def _validate_handler_options(hid: str, section: dict[str, str]) -> None:
    """Reject unknown handler options, a missing ``class``, or unsupported ones."""
    allowed = {"class", "args", "kwargs", "formatter", "level"}
    if unknown := set(section) - allowed:
        msg = f"handler {hid!r} has unsupported options: {sorted(unknown)!r}"
        raise ValueError(msg)
    if "class" not in section:
        msg = f"handler {hid!r} missing class"
        raise ValueError(msg)
    _check_unsupported_handler_options(section)


def _check_parameter_size(handler_id: str, field: str, value: str) -> None:
    """Reject a raw handler parameter longer than the configured limit.

    The check runs before expansion, so an oversized value never reaches the
    scanner or ``dictConfig``. The value is omitted from the error because it
    may be arbitrarily large.

    Raises
    ------
    ValueError
        If *value* holds more than ``_MAX_HANDLER_PARAMETER_CHARS`` code
        points.

    """
    length = len(value)
    if length <= _MAX_HANDLER_PARAMETER_CHARS:
        return
    msg = (
        f"handler {handler_id!r} {field} has {length} characters; "
        f"the limit is {_MAX_HANDLER_PARAMETER_CHARS}"
    )
    raise ValueError(msg)


def _build_handler_config(
    handler_id: str,
    section: dict[str, str],
    defaults: cabc.Mapping[str, str],
    budget: _ExpansionBudget,
) -> dict[str, typ.Any]:
    """Build a handler config, expanding ``%(name)s`` placeholders in args/kwargs."""
    args = section.get("args") or "()"
    _check_parameter_size(handler_id, "args", args)
    cfg: dict[str, typ.Any] = {
        "class": section["class"],
        "args": _expand_placeholders(
            args,
            defaults,
            budget.reserve_for(handler_id=handler_id, field="args"),
        ),
    }
    if (kwargs_raw := section.get("kwargs")) is not None:
        _check_parameter_size(handler_id, "kwargs", kwargs_raw)
        cfg["kwargs"] = _expand_placeholders(
            kwargs_raw,
            defaults,
            budget.reserve_for(handler_id=handler_id, field="kwargs"),
        )
    if formatter := section.get("formatter"):
        cfg["formatter"] = formatter
    return cfg


def _parse_handlers(
    sections: dict[str, dict[str, str]],
    defaults: cabc.Mapping[str, str],
) -> dict[str, dict[str, typ.Any]]:
    """Parse ``[handlers]`` and its ``handler_*`` sections into handler configs.

    One expansion budget spans every handler in the section, including the
    implicit ``"()"`` default for an omitted ``args`` value and a handler ID
    listed more than once. The budget therefore bounds the whole translation
    rather than a single field.

    Returns
    -------
    dict[str, dict[str, Any]]
        Handler configurations keyed by handler ID.
    """
    handler_section = sections.get("handlers")
    handler_ids = _split_csv(handler_section.get("keys")) if handler_section else []
    budget = _ExpansionBudget(_MAX_EXPANDED_HANDLER_ARGS_CHARS)
    handlers: dict[str, dict[str, typ.Any]] = {}
    for hid in handler_ids:
        section = _require_section(sections, f"handler_{hid}")
        _validate_handler_options(hid, section)
        handlers[hid] = _build_handler_config(hid, section, defaults, budget)
    return handlers


def _validate_logger_options(lid: str, section: dict[str, str]) -> None:
    """Reject any logger option outside the supported set."""
    allowed = {"level", "handlers", "qualname", "propagate"}
    if unknown := set(section) - allowed:
        msg = f"logger {lid!r} has unsupported options: {sorted(unknown)!r}"
        raise ValueError(msg)


def _build_logger_config(section: dict[str, str], qualname: str) -> dict[str, typ.Any]:
    """Build a logger config, omitting ``propagate`` for the root logger."""
    config: dict[str, typ.Any] = {}
    if section.get("level") is not None:
        config["level"] = section["level"]
    if section.get("handlers") is not None:
        config["handlers"] = _split_csv(section.get("handlers"))
    if section.get("propagate") is not None and qualname != "root":
        config["propagate"] = _parse_bool(section["propagate"])
    return config


def _parse_loggers(
    sections: dict[str, dict[str, str]],
) -> tuple[dict[str, dict[str, typ.Any]], dict[str, typ.Any]]:
    """Parse ``[loggers]`` and its sections, requiring exactly one ``root`` logger."""
    logger_section = sections.get("loggers")
    logger_ids = _split_csv(logger_section.get("keys")) if logger_section else []
    loggers: dict[str, dict[str, typ.Any]] = {}
    root_cfg: dict[str, typ.Any] | None = None
    for lid in logger_ids:
        section = _require_section(sections, f"logger_{lid}")
        _validate_logger_options(lid, section)
        qualname = section.get("qualname") or lid
        config = _build_logger_config(section, qualname)
        if qualname == "root":
            root_cfg = config
        else:
            loggers[qualname] = config
    if root_cfg is None:
        msg = "root logger configuration is required"
        raise ValueError(msg)
    root_cfg.setdefault("handlers", [])
    return loggers, root_cfg


def _split_csv(raw: str | None) -> list[str]:
    """Split a comma-separated value into stripped, non-empty tokens."""
    if not raw:
        return []
    return [value.strip() for value in raw.split(",") if value.strip()]


def _normalize_path(
    fname: str | bytes | PathLike[str] | PathLike[bytes],
) -> str:
    """Return a normalized string path for ``pathlib`` and the Rust parser.

    Accepts ``str``, ``bytes``, or any ``os.PathLike`` instance.

    Returns
    -------
    str
        A string path suitable for downstream parsing.

    """
    path_like = fname if isinstance(fname, (str, bytes)) else fspath(fname)
    if isinstance(path_like, bytes):
        path_like = fsdecode(path_like)
    return str(Path(path_like))


def _require_section(
    sections: dict[str, dict[str, str]],
    name: str,
) -> dict[str, str]:
    """Return the named section, rejecting a reference to a missing one."""
    if name not in sections:
        msg = f"section [{name}] is missing"
        raise ValueError(msg)
    return sections[name]


def _parse_bool(raw: str | None) -> bool:
    """Parse a stdlib-style boolean token, rejecting anything not recognised."""
    if raw is None:
        return False
    value = raw.strip().lower()
    true_values = {"1", "true", "yes", "on", "t", "y"}
    false_values = {"0", "false", "no", "off", "f", "n"}
    if value in true_values:
        return True
    if value in false_values:
        return False
    supported = "', '".join(sorted(true_values | false_values))
    msg = f"invalid boolean value {raw!r}; supported values are: '{supported}'"
    raise ValueError(msg)


__all__ = ["fileConfig"]
