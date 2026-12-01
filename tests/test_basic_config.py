"""Unit tests validating basicConfig behaviour outside BDD scenarios."""

from __future__ import annotations

import re
import typing as typ

import pytest

from femtologging import (
    BasicConfig,
    StreamHandlerBuilder,
    basicConfig,
    get_logger,
    reset_manager,
)
from tests.helpers import require_identity_hooks
from tests.reentrant_finalizer_support import (
    BASIC_CONFIG_MARKER,
    BASIC_CONFIG_SCENARIO,
    run_reentrant_finalizer_script,
)

if typ.TYPE_CHECKING:
    from pathlib import Path

# Levels emitted by every case, ordered from most to least verbose so the
# expected sets below read as prefixes of this sequence.
PROBED_LEVELS = ("DEBUG", "INFO", "WARNING", "ERROR")


@pytest.mark.parametrize("force", [True, False])
@pytest.mark.parametrize(
    ("level", "expected_msgs"),
    [
        ("DEBUG", {"debug", "info", "warning", "error"}),
        ("INFO", {"info", "warning", "error"}),
        ("WARNING", {"warning", "error"}),
        ("ERROR", {"error"}),
    ],
)
def test_basic_config_emits_expected_records(
    *,
    force: bool,
    level: str,
    expected_msgs: set[str],
) -> None:
    """Verify that ``basicConfig`` honours level and force combinations."""
    require_identity_hooks()
    reset_manager()
    basicConfig(level=level, force=force)
    logger = get_logger("root")

    handlers = logger.handler_identities_for_test()
    assert len(handlers) == 1, (
        f"basicConfig(level={level!r}, force={force}) must install exactly one "
        f"root handler, but the root logger holds {len(handlers)}"
    )

    records = {
        probed.lower(): logger.log(probed, probed.lower()) for probed in PROBED_LEVELS
    }
    emitted = {name for name, record in records.items() if record is not None}
    assert emitted == expected_msgs, (
        f"basicConfig(level={level!r}, force={force}) must emit exactly "
        f"{sorted(expected_msgs)}, but emitted {sorted(emitted)}"
    )


def test_basic_config_fields_are_readable_and_assignable() -> None:
    """Verify declared ``BasicConfig`` fields remain usable on a slotted instance."""
    cfg = BasicConfig(level="INFO")
    assert cfg.level == "INFO", (
        f"BasicConfig.level must round-trip through the constructor, got {cfg.level!r}"
    )

    cfg.level = "DEBUG"
    cfg.filename = "/var/log/app.log"
    cfg.stream = None
    cfg.force = True
    cfg.handlers = None
    cfg.format = "%(message)s"
    cfg.datefmt = "%Y"

    assert cfg.level == "DEBUG", (
        f"BasicConfig.level must be assignable, got {cfg.level!r}"
    )
    assert cfg.filename == "/var/log/app.log", (
        f"BasicConfig.filename must be assignable, got {cfg.filename!r}"
    )
    assert cfg.stream is None, (
        f"BasicConfig.stream must be assignable, got {cfg.stream!r}"
    )
    assert cfg.force is True, f"BasicConfig.force must be assignable, got {cfg.force!r}"
    assert cfg.handlers is None, (
        f"BasicConfig.handlers must be assignable, got {cfg.handlers!r}"
    )
    assert cfg.format == "%(message)s", (
        f"BasicConfig.format must be assignable, got {cfg.format!r}"
    )
    assert cfg.datefmt == "%Y", (
        f"BasicConfig.datefmt must be assignable, got {cfg.datefmt!r}"
    )


def test_basic_config_rejects_unknown_attribute() -> None:
    """Verify assigning an undeclared field raises AttributeError."""
    cfg = BasicConfig(level="INFO")
    misspelled_attribute = "filenam"

    with pytest.raises(AttributeError, match="filenam"):
        setattr(cfg, misspelled_attribute, "/var/log/app.log")


@pytest.mark.timeout(20)
def test_basic_config_force_runs_a_handler_finalizer_after_releasing_locks() -> None:
    """``basicConfig(force=True)`` may destroy a handler whose finalizer logs.

    The child prints its marker only after the re-entrant ``info`` call inside
    ``__del__`` returns, so a deadlock fails by timeout rather than passing as
    a process that simply exited.
    """
    run_reentrant_finalizer_script(BASIC_CONFIG_SCENARIO, BASIC_CONFIG_MARKER)


def _configured_output(tmp_path: Path, **kwargs: object) -> str:
    """Run ``basicConfig`` into a file and return what the handler wrote."""
    require_identity_hooks()
    reset_manager()
    log_path = tmp_path / "configured.log"
    basicConfig(filename=str(log_path), **kwargs)
    root = get_logger("root")
    root.info("configured")
    assert root.flush_handlers(), "the configured handler did not flush"
    return log_path.read_text(encoding="utf-8")


def test_basic_config_format_chooses_the_layout(tmp_path: Path) -> None:
    """``format`` gives the built handler the caller's layout."""
    written = _configured_output(tmp_path, format="%(levelname)s %(name)s: %(message)s")
    assert written == "INFO root: configured\n", (
        f"the format argument did not choose the layout, got {written!r}"
    )


def test_basic_config_datefmt_applies_to_asctime(tmp_path: Path) -> None:
    """``datefmt`` formats the ``%(asctime)s`` field of the given layout."""
    written = _configured_output(
        tmp_path, format="%(asctime)s %(message)s", datefmt="%Y-%m"
    )
    assert re.fullmatch(r"\d{4}-\d{2} configured\n", written), (
        f"datefmt did not format asctime, got {written!r}"
    )


def test_basic_config_datefmt_alone_selects_the_stdlib_layout(tmp_path: Path) -> None:
    """A date format with no layout uses the standard library's default layout."""
    written = _configured_output(tmp_path, datefmt="%Y")
    assert written == "INFO:root:configured\n", (
        f"datefmt alone did not select the stdlib layout, got {written!r}"
    )


def test_basic_config_without_formatting_keeps_the_default_rendering(
    tmp_path: Path,
) -> None:
    """Omitting both arguments leaves femtologging's own rendering alone."""
    written = _configured_output(tmp_path)
    assert written == "root [INFO] configured\n", (
        f"the default rendering changed, got {written!r}"
    )


def test_basic_config_rejects_formatting_with_handlers() -> None:
    """A caller-supplied handler owns its layout, so the pair is refused."""
    reset_manager()
    handler = StreamHandlerBuilder.stderr().build()
    with pytest.raises(ValueError, match="`format` or `datefmt` with `handlers`"):
        basicConfig(handlers=[handler], format="%(message)s")
    handler.close()


@pytest.mark.parametrize("argument", ["format", "datefmt"])
def test_basic_config_rejects_a_non_string_formatting_argument(
    argument: str,
) -> None:
    """A non-string formatting argument is a ``TypeError``, not a silent ignore."""
    reset_manager()
    with pytest.raises(TypeError, match=rf"`{argument}` must be a string"):
        basicConfig(**{argument: 7})
