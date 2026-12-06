"""Implement :func:`femtologging.basicConfig`.

The function merges a :class:`BasicConfig` record with keyword arguments,
validates the result, chooses the handler layout in one place, and builds the
root handler through the ``_femtologging_rs`` builders.
"""

from __future__ import annotations

import collections.abc as cabc
import dataclasses
import logging
import sys
import typing as typ

from ._femtologging_rs import (
    ConfigBuilder,
    FemtoHandler,
    FemtoLogger,
    FileHandlerBuilder,
    FormatterBuilder,
    LoggerConfigBuilder,
    StreamHandlerBuilder,
    get_logger,
)


@dataclasses.dataclass(slots=True)
class BasicConfig:
    """Configuration parameters for basicConfig()."""

    level: str | int | None = None
    filename: str | None = None
    stream: typ.TextIO | None = None
    force: bool = False
    handlers: cabc.Iterable[FemtoHandler] | None = None
    format: str | None = None
    datefmt: str | None = None


@typ.overload
def basicConfig(config: BasicConfig, /) -> None: ...


@typ.overload
def basicConfig(config: BasicConfig, /, **kwargs: object) -> None: ...


@typ.overload
def basicConfig(**kwargs: object) -> None: ...


#: The layout the standard library's ``basicConfig`` gives a handler when
#: ``format`` is omitted. It matches the baseline. The layout has no
#: ``%(asctime)s`` field, so ``datefmt`` affects output only when the chosen
#: layout includes one.
DEFAULT_BASIC_CONFIG_FORMAT = "%(levelname)s:%(name)s:%(message)s"


def _merge_basic_config(
    config: BasicConfig | None, kwargs: dict[str, object]
) -> BasicConfig:
    """Merge a ``BasicConfig`` object with keyword argument overrides.

    Parameters
    ----------
    config
        Aggregated configuration, or ``None`` when only keyword arguments were
        supplied.
    kwargs
        Keyword arguments accepted by :func:`basicConfig`.

    Returns
    -------
    BasicConfig
        One object holding every setting, so the rest of the module reads
        fields rather than a long tuple.

    Examples
    --------
    >>> _merge_basic_config(BasicConfig(level="INFO"), {"level": "ERROR"}).level
    'INFO'
    >>> _merge_basic_config(None, {"format": "%(message)s"}).format
    '%(message)s'
    >>> _merge_basic_config(BasicConfig(force=False), {"force": True}).force
    False
    """
    has_config = config is not None
    explicit = config or BasicConfig()

    def pick(attribute: str, default: object) -> object:
        """Return ``attribute`` from ``explicit`` when set, else ``default``."""
        value = getattr(explicit, attribute)
        return default if value is None else value

    return BasicConfig(
        level=typ.cast("str | int | None", pick("level", kwargs.get("level"))),
        filename=typ.cast("str | None", pick("filename", kwargs.get("filename"))),
        stream=typ.cast("typ.TextIO | None", pick("stream", kwargs.get("stream"))),
        # A supplied ``BasicConfig`` owns every field, including ``force``:
        # its ``False`` default is a value, not an absence, so a keyword
        # ``force`` cannot switch it on.
        force=explicit.force if has_config else bool(kwargs.get("force")),
        handlers=typ.cast(
            "cabc.Iterable[FemtoHandler] | None",
            pick("handlers", kwargs.get("handlers")),
        ),
        format=typ.cast("str | None", pick("format", kwargs.get("format"))),
        datefmt=typ.cast("str | None", pick("datefmt", kwargs.get("datefmt"))),
    )


# ruff: ignore[invalid-function-name] name mirrors stdlib logging.basicConfig
def basicConfig(config: BasicConfig | None = None, /, **kwargs: object) -> None:
    # ruff: ignore[docstring-extraneous-exception] ValueError is raised by
    # _validate_basic_config_params, called directly below; documenting it
    # here keeps the public contract accurate.
    """Configure the root logger using the builder API.

    Parameters mirror ``logging.basicConfig`` within a subset. ``config`` may
    be a :class:`BasicConfig`; when given, its set fields win over keyword
    arguments. ``filename`` configures a file handler, otherwise a stream
    handler on ``stderr`` is installed, and ``stream`` may select ``stdout``.
    ``force`` clears existing root handlers first, and ``handlers`` attaches
    pre-built ones instead. ``format`` and ``datefmt`` choose the layout of the
    handler this function builds.

    Parameters
    ----------
    config : BasicConfig, optional
        Aggregated configuration. Its set fields override keyword arguments;
        ``force`` is always taken from the object when one is supplied.
    **kwargs : object
        ``level``, ``filename``, ``stream``, ``force``, ``handlers``,
        ``format``, and ``datefmt``.

    Raises
    ------
    TypeError
        If an unsupported keyword argument is supplied, if ``format`` or
        ``datefmt`` is not a string, or if ``handlers`` is not iterable.
    ValueError
        If ``filename``, ``stream``, and ``handlers`` are combined in an
        unsupported way, if ``stream`` is neither ``sys.stdout`` nor
        ``sys.stderr``, or if ``format`` or ``datefmt`` is combined with
        ``handlers``.

    Notes
    -----
    ``format`` and ``datefmt`` configure the handler this function builds.
    ``datefmt`` affects output only when the chosen layout includes
    ``%(asctime)s``, and an empty ``format`` selects message-only output. A
    caller-supplied ``handlers`` list is left untouched, because a built
    handler is the only one this function can give a formatter to, so combining
    them is refused rather than silently ignored.

    Examples
    --------
        Using a dataclass::

            cfg = BasicConfig(level="INFO")
            basicConfig(cfg)

        Using individual parameters::

            basicConfig(level="INFO")

        Choosing the layout::

            basicConfig(format="%(levelname)s %(name)s: %(message)s")

    """
    allowed = {"level", "filename", "stream", "force", "handlers", "format", "datefmt"}
    unknown = set(kwargs) - allowed
    if unknown:
        name = next(iter(unknown))
        msg = f"basicConfig() got an unexpected keyword argument {name!r}"
        raise TypeError(msg)

    merged = _merge_basic_config(config, kwargs)

    _validate_basic_config_params(merged)

    root = get_logger("root")
    if merged.force:
        root.clear_handlers()

    _configure_handlers(root, merged)

    _set_logger_level(root, merged.level)


def _has_conflicting_handler_params(
    handlers: cabc.Iterable[FemtoHandler] | None,
    filename: str | None,
    stream: typ.TextIO | None,
) -> bool:
    """Check if handlers conflict with filename or stream parameters."""
    return handlers is not None and (filename is not None or stream is not None)


def _require_optional_string(value: object, name: str) -> None:
    """Raise ``TypeError`` unless ``value`` is a string or ``None``."""
    if value is not None and not isinstance(value, str):
        msg = f"`{name}` must be a string, got {type(value)!r}"
        raise TypeError(msg)


def _has_formatting(config: BasicConfig) -> bool:
    """Return whether ``config`` supplies a layout or a date format."""
    return config.format is not None or config.datefmt is not None


def _reject_formatting_with_handlers(config: BasicConfig) -> None:
    """Raise ``ValueError`` when formatting meets caller-supplied handlers."""
    if _has_formatting(config) and config.handlers is not None:
        # A caller-supplied handler already owns its output layout, and a built
        # handler is the only one this function can give a formatter to.
        msg = "Cannot specify `format` or `datefmt` with `handlers`"
        raise ValueError(msg)


def _validate_formatting(config: BasicConfig) -> None:
    """Validate the formatting arguments and their combinations."""
    _require_optional_string(config.format, "format")
    _require_optional_string(config.datefmt, "datefmt")
    _reject_formatting_with_handlers(config)


def _require_handler_iterable(handlers: object) -> None:
    """Raise ``TypeError`` unless ``handlers`` is ``None`` or iterable."""
    if handlers is not None and not isinstance(handlers, cabc.Iterable):
        msg = "`handlers` must be an iterable of FemtoHandler"
        raise TypeError(msg)


def _reject_conflicting_handler_params(config: BasicConfig) -> None:
    """Raise ``ValueError`` when the handler arguments cannot be combined."""
    handlers, filename, stream = config.handlers, config.filename, config.stream
    if filename is not None and stream is not None:
        msg = "Cannot specify both `filename` and `stream`"
        raise ValueError(msg)

    if _has_conflicting_handler_params(handlers, filename, stream):
        msg = "Cannot specify `handlers` with `filename` or `stream`"
        raise ValueError(msg)


def _validate_handler_choice(config: BasicConfig) -> None:
    """Validate the arguments that choose or supply a handler."""
    _require_handler_iterable(config.handlers)
    _reject_conflicting_handler_params(config)


def _validate_stream(stream: typ.TextIO | None) -> None:
    """Validate that ``stream`` is one of the two supported streams."""
    if stream not in {None, sys.stdout, sys.stderr}:
        msg = (
            f"stream must be sys.stdout or sys.stderr, got {type(stream)!r}: {stream!r}"
        )
        raise ValueError(msg)


def _validate_basic_config_params(config: BasicConfig) -> None:
    """Validate ``basicConfig`` parameters."""
    _validate_handler_choice(config)
    _validate_stream(config.stream)
    _validate_formatting(config)


def _configure_handlers(root: FemtoLogger, config: BasicConfig) -> None:
    """Attach or build handlers for the root logger."""
    if config.handlers is not None:
        for handler in config.handlers:
            root.add_handler(handler)
        return
    # The builder recreates the root logger via the manager, so the
    # configuration it applies also affects the `root` instance passed in
    # here even though we do not thread it explicitly.
    _build_and_configure_handler(config)


def _build_and_configure_handler(config: BasicConfig) -> None:
    """Build a handler via the builder API and install it."""
    builder = ConfigBuilder()

    handler_id = "basic_config_handler"
    builder.with_handler(handler_id, _create_handler_builder(config))

    logger_cfg = LoggerConfigBuilder().with_handlers([handler_id])
    builder.with_root_logger(logger_cfg)

    builder.build_and_init()


def _formatter_for(config: BasicConfig) -> FormatterBuilder | None:
    """Return the formatter ``config`` asks for, or ``None`` when it asks for none.

    An omitted ``format`` with a supplied ``datefmt`` selects the standard
    library's ``basicConfig`` layout. That layout has no ``%(asctime)s``
    field, so the date format affects output only when a caller-supplied
    ``format`` includes one. An empty ``format`` selects message-only output,
    matching the standard library's ``Formatter``. Without either argument,
    the handler keeps femtologging's default rendering.

    Returns
    -------
    FormatterBuilder or None
        The formatter to attach, or ``None`` when the caller asked for no
        layout change.

    Examples
    --------
    >>> _formatter_for(BasicConfig(format="%(message)s")).as_dict()["format"]
    '%(message)s'
    >>> _formatter_for(BasicConfig(format="")).as_dict()["format"]
    '%(message)s'
    >>> _formatter_for(BasicConfig(datefmt="%Y")).as_dict()["format"]
    '%(levelname)s:%(name)s:%(message)s'
    """
    if config.format is None and config.datefmt is None:
        return None
    # The standard library's ``Formatter`` treats an empty format as
    # ``%(message)s``; mirroring that keeps message-only output intact.
    layout = (
        DEFAULT_BASIC_CONFIG_FORMAT
        if config.format is None
        else config.format or "%(message)s"
    )
    formatter = FormatterBuilder().with_format(layout)
    if config.datefmt is not None:
        formatter = formatter.with_datefmt(config.datefmt)
    return formatter


def _create_handler_builder(
    config: BasicConfig,
) -> FileHandlerBuilder | StreamHandlerBuilder:
    """Create a handler builder for ``basicConfig``."""
    if config.filename is not None:
        handler: FileHandlerBuilder | StreamHandlerBuilder = FileHandlerBuilder(
            config.filename
        )
    elif config.stream is sys.stdout:
        handler = StreamHandlerBuilder.stdout()
    else:
        handler = StreamHandlerBuilder.stderr()
    formatter = _formatter_for(config)
    return handler if formatter is None else handler.with_formatter(formatter)


def _set_logger_level(root: FemtoLogger, level: str | int | None) -> None:
    """Set the root logger level if provided."""
    if level is not None:
        lvl = logging.getLevelName(level) if isinstance(level, int) else level
        root.set_level(lvl)
