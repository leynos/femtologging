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


@typ.overload
def basicConfig(config: BasicConfig, /) -> None: ...


@typ.overload
def basicConfig(config: BasicConfig, /, **kwargs: object) -> None: ...


@typ.overload
def basicConfig(**kwargs: object) -> None: ...


def _resolve_basic_config_params(
    config: BasicConfig | None,
    kwargs: dict[str, object],
) -> tuple[
    str | int | None,
    str | None,
    typ.TextIO | None,
    bool,
    cabc.Iterable[FemtoHandler] | None,
]:
    """Merge a ``BasicConfig`` object with keyword argument overrides."""
    if config is None:
        return (
            typ.cast("str | int | None", kwargs.get("level")),
            typ.cast("str | None", kwargs.get("filename")),
            typ.cast("typ.TextIO | None", kwargs.get("stream")),
            bool(kwargs.get("force")),
            typ.cast("cabc.Iterable[FemtoHandler] | None", kwargs.get("handlers")),
        )
    return (
        config.level
        if config.level is not None
        else typ.cast("str | int | None", kwargs.get("level")),
        config.filename
        if config.filename is not None
        else typ.cast("str | None", kwargs.get("filename")),
        config.stream
        if config.stream is not None
        else typ.cast("typ.TextIO | None", kwargs.get("stream")),
        bool(config.force),
        config.handlers
        if config.handlers is not None
        else typ.cast("cabc.Iterable[FemtoHandler] | None", kwargs.get("handlers")),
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
        ``stream``, ``force``, and ``handlers``.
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

    Raises
    ------
    TypeError
        If an unsupported keyword argument is supplied, or if ``handlers``
        is not iterable.
    ValueError
        If ``filename``, ``stream``, and ``handlers`` are combined in an
        unsupported way, or if ``stream`` is neither ``sys.stdout`` nor
        ``sys.stderr``.

    Notes
    -----
    ``format`` and ``datefmt`` are not supported by ``basicConfig()`` yet.
    Configure a handler with a formatter directly when custom output is needed.

    Examples
    --------
        Using a dataclass::

            cfg = BasicConfig(level="INFO")
            basicConfig(cfg)

        Using individual parameters::

            basicConfig(level="INFO")

    """
    allowed = {"level", "filename", "stream", "force", "handlers"}
    unknown = set(kwargs) - allowed
    if unknown:
        name = next(iter(unknown))
        msg = f"basicConfig() got an unexpected keyword argument {name!r}"
        raise TypeError(msg)

    level, filename, stream, force, handlers = _resolve_basic_config_params(
        config, kwargs
    )

    _validate_basic_config_params(filename, stream, handlers)

    root = get_logger("root")
    if force:
        root.clear_handlers()

    _configure_handlers(root, handlers, filename, stream)

    _set_logger_level(root, level)


def _has_conflicting_handler_params(
    handlers: cabc.Iterable[FemtoHandler] | None,
    filename: str | None,
    stream: typ.TextIO | None,
) -> bool:
    """Check if handlers conflict with filename or stream parameters."""
    return handlers is not None and (filename is not None or stream is not None)


def _validate_basic_config_params(
    filename: str | None,
    stream: typ.TextIO | None,
    handlers: cabc.Iterable[FemtoHandler] | None,
) -> None:
    """Validate ``basicConfig`` parameters."""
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


def _configure_handlers(
    root: FemtoLogger,
    handlers: cabc.Iterable[FemtoHandler] | None,
    filename: str | None,
    stream: typ.TextIO | None,
) -> None:
    """Attach or build handlers for the root logger."""
    if handlers is not None:
        for h in handlers:
            root.add_handler(h)
    else:
        # The builder recreates the root logger via the manager, so the
        # configuration it applies also affects the `root` instance passed in
        # here even though we do not thread it explicitly.
        _build_and_configure_handler(filename, stream)


def _build_and_configure_handler(
    filename: str | None,
    stream: typ.TextIO | None,
) -> None:
    """Build a handler via the builder API and install it."""
    builder = ConfigBuilder()

    handler_id = "basic_config_handler"
    handler = _create_handler_builder(filename, stream)
    builder.with_handler(handler_id, handler)

    logger_cfg = LoggerConfigBuilder().with_handlers([handler_id])
    builder.with_root_logger(logger_cfg)

    builder.build_and_init()


def _create_handler_builder(
    filename: str | None,
    stream: typ.TextIO | None,
) -> FileHandlerBuilder | StreamHandlerBuilder:
    """Create a handler builder for ``basicConfig``."""
    if filename is not None:
        return FileHandlerBuilder(filename)
    if stream is sys.stdout:
        return StreamHandlerBuilder.stdout()
    return StreamHandlerBuilder.stderr()


def _set_logger_level(root: FemtoLogger, level: str | int | None) -> None:
    """Set the root logger level if provided."""
    if level is not None:
        lvl = logging.getLevelName(level) if isinstance(level, int) else level
        root.set_level(lvl)
