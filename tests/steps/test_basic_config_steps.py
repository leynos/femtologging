"""BDD steps exercising basicConfig wiring and behaviour."""

from __future__ import annotations

import sys
from contextlib import closing
from pathlib import Path

import pytest
from pytest_bdd import given, parsers, scenarios, then, when

from femtologging import FemtoFileHandler, FemtoStreamHandler, basicConfig, get_logger
from tests.helpers import require_identity_hooks

FEATURES = Path(__file__).resolve().parents[1] / "features"

scenarios(str(FEATURES / "basic_config.feature"))


@pytest.fixture
def basic_config_log() -> dict[str, str]:
    """Hold the text the layout scenarios' handler wrote."""
    return {}


@given("root logger has a handler")
def root_has_handler() -> None:
    """Attach a stderr stream handler to the root logger."""
    handler = FemtoStreamHandler.stderr()
    get_logger("root").add_handler(handler)


@when(
    parsers.re(
        r'I call basicConfig with level "(?P<level>[^"]+)"'
        r"(?: and force (?P<force>true))?"
    )
)
def call_basic_config(level: str, force: str | None) -> None:
    """Call basicConfig with the given level and optional force flag."""
    basicConfig(level=level, force=force is not None)


@then(parsers.parse("root logger has {count:d} handler"))
def root_handler_count(count: int) -> None:
    """Assert the root logger holds exactly count handlers."""
    require_identity_hooks()
    handlers = get_logger("root").handler_identities_for_test()
    assert len(handlers) == count, (
        f"basicConfig must leave the root logger with {count} handler(s), "
        f"found {len(handlers)}"
    )


def _assert_basic_config_handler_conflict(
    handler: str, tmp_path: Path, **config_kwargs: object
) -> None:
    """Assert that basicConfig raises when handlers conflict with filename/stream."""
    with (
        closing(_make_handler(handler, tmp_path)) as h,
        pytest.raises(
            ValueError, match="Cannot specify `handlers` with `filename` or `stream`"
        ),
    ):
        basicConfig(handlers=[h], **config_kwargs)


@then(
    parsers.parse(
        'calling basicConfig with filename "{filename}" and stream stdout fails'
    )
)
def basic_config_invalid(filename: str, tmp_path: Path) -> None:
    """Assert basicConfig rejects both filename and stream being given."""
    with pytest.raises(ValueError, match="Cannot specify both `filename` and `stream`"):
        basicConfig(filename=str(tmp_path / filename), stream=sys.stdout)


@then(
    parsers.parse(
        'calling basicConfig with handler "{handler}" and stream stdout fails'
    )
)
def basic_config_handler_stream_invalid(handler: str, tmp_path: Path) -> None:
    """Assert basicConfig rejects handlers combined with a stream argument."""
    _assert_basic_config_handler_conflict(handler, tmp_path, stream=sys.stdout)


@then(
    parsers.parse(
        'calling basicConfig with handler "{handler}" and filename "{filename}" fails'
    )
)
def basic_config_handler_filename_invalid(
    handler: str, filename: str, tmp_path: Path
) -> None:
    """Assert basicConfig rejects handlers combined with a filename argument."""
    _assert_basic_config_handler_conflict(
        handler, tmp_path, filename=str(tmp_path / filename)
    )


@when(
    parsers.re(
        r"I call basicConfig with (?P<argument>format|datefmt)"
        r' "(?P<value>[^"]*)"'
    )
)
def call_basic_config_with_layout(
    argument: str,
    value: str,
    tmp_path: Path,
    basic_config_log: dict[str, str],
) -> None:
    """Configure one layout argument, log the fixed message, and capture the file."""
    log_path = tmp_path / "configured.log"
    basicConfig(filename=str(log_path), **{argument: value})
    root = get_logger("root")
    assert root.info("configured") is not None, "the message must be emitted"
    assert root.flush_handlers(), "the configured handler did not flush"
    basic_config_log["text"] = log_path.read_text(encoding="utf-8")


@then(parsers.parse('the basicConfig log reads "{expected}"'))
def basic_config_log_reads(expected: str, basic_config_log: dict[str, str]) -> None:
    """Assert the configured log holds exactly the expected line."""
    expected_text = f"{expected}\n"
    assert basic_config_log["text"] == expected_text, (
        f"the configured layout wrote {basic_config_log['text']!r}, "
        f"expected {expected_text!r}"
    )


def _make_handler(name: str, tmp_path: Path) -> FemtoStreamHandler | FemtoFileHandler:
    """Build a stream or file handler named by kind, rejecting unknown names."""
    match name:
        case "stream_handler":
            return FemtoStreamHandler.stderr()
        case "file_handler":
            return FemtoFileHandler(str(tmp_path / "dummy.log"))
        case _:
            msg = f"unknown handler {name}"
            raise ValueError(msg)
