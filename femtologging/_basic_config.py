"""Basic configuration for femtologging."""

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


#: The format the standard library's ``basicConfig`` gives a handler when
#: ``format`` is omitted but ``datefmt`` is supplied. It matches the baseline so
#: that a date format has a field to apply to.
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
    """
    explicit = config or BasicConfig()

    def pick(attribute: str, default: object) -> object:
        """Return ``attribute`` from ``explicit`` when set, else ``default``."""
        value = getattr(explicit, attribute)
        return default if value is None else value

    return BasicConfig(
        level=typ.cast("str | int | None", pick("level", kwargs.get("level"))),
        filename=typ.cast("str | None", pick("filename", kwargs.get("filename"))),
        stream=typ.cast("typ.TextIO | None", pick("stream", kwargs.get("stream"))),
        force=bool(explicit.force or kwargs.get("force")),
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

    Parameters mirror ``logging.basicConfig`` but currently only a subset is
    supported. ``config`` may be a :class:`BasicConfig` instance; if provided,
    its values take precedence over individual parameters. ``level`` may be a
    string or numeric value understood by the standard :mod:`logging` module.
    ``filename`` configures a :class:`FemtoFileHandler`; otherwise a
    :class:`FemtoStreamHandler` targeting ``stderr`` is installed. ``stream``
    may be ``sys.stdout`` to redirect output. ``force`` removes any existing
    handlers from the root logger before applying the new configuration.
    ``handlers`` allows attaching pre-constructed handlers directly.

    Parameters
    ----------
    config : BasicConfig, optional
        Aggregated configuration for ``basicConfig``. When provided, its
        attributes override keyword arguments.
    **kwargs : object
        Supported keys mirror the dataclass fields: ``level``, ``filename``,
        ``stream``, ``force``, ``handlers``, ``format``, and ``datefmt``.
    level : str or int, optional
        Logging level. Accepts case-insensitive "TRACE", "DEBUG", "INFO",
        "WARN", "WARNING", "ERROR", and "CRITICAL". "WARN" and "WARNING" are
        equivalent.
    filename : str, optional
        File to write logs to.
    stream : typ.TextIO, optional
        ``sys.stdout`` or ``sys.stderr``.
    force : bool, default False
        Remove any existing handlers before configuring.
    handlers : cabc.Iterable[FemtoHandler], optional
        Pre-constructed handlers to attach.
    format : str, optional
        A ``%``-style layout for the handler this function builds, such as
        ``"%(levelname)s %(name)s: %(message)s"``. Only the ``%`` style is
        supported, with ``s``, ``d``, and ``f`` fields.
    datefmt : str, optional
        A ``strftime`` format for the ``%(asctime)s`` field. Supplying it
        without ``format`` selects the standard library's ``basicConfig``
        layout, ``"%(levelname)s:%(name)s:%(message)s"``, so the date has a
        field to apply to.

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
    ``format`` and ``datefmt`` configure the handler this function builds. A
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


def _validate_formatting(config: BasicConfig) -> None:
    """Validate the formatting arguments and their combinations."""
    for name in ("format", "datefmt"):
        value = getattr(config, name)
        if value is not None and not isinstance(value, str):
            msg = f"`{name}` must be a string, got {type(value)!r}"
            raise TypeError(msg)

    has_formatting = config.format is not None or config.datefmt is not None
    if has_formatting and config.handlers is not None:
        # A caller-supplied handler already owns its output layout, and a built
        # handler is the only one this function can give a formatter to.
        msg = "Cannot specify `format` or `datefmt` with `handlers`"
        raise ValueError(msg)


def _validate_basic_config_params(config: BasicConfig) -> None:
    """Validate ``basicConfig`` parameters."""
    handlers, filename, stream = config.handlers, config.filename, config.stream
    if handlers is not None and not isinstance(handlers, cabc.Iterable):
        msg = "`handlers` must be an iterable of FemtoHandler"
        raise TypeError(msg)

    if filename is not None and stream is not None:
        msg = "Cannot specify both `filename` and `stream`"
        raise ValueError(msg)

    if _has_conflicting_handler_params(handlers, filename, stream):
        msg = "Cannot specify `handlers` with `filename` or `stream`"
        raise ValueError(msg)

    if stream not in {None, sys.stdout, sys.stderr}:
        msg = (
            f"stream must be sys.stdout or sys.stderr, got {type(stream)!r}: {stream!r}"
        )
        raise ValueError(msg)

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

    ``datefmt`` alone selects the standard library's ``basicConfig`` layout, so
    the date format has an ``asctime`` field to apply to. Without either
    argument the handler keeps femtologging's default rendering.

    Returns
    -------
    FormatterBuilder or None
        The formatter to attach, or ``None`` when the caller asked for no
        layout change.
    """
    if config.format is None and config.datefmt is None:
        return None
    formatter = FormatterBuilder()
    formatter = formatter.with_format(config.format or DEFAULT_BASIC_CONFIG_FORMAT)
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
