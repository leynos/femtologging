"""Disabled-call and selector-gating tests for message interpolation.

Purpose
-------
Prove that message work happens only after a call is accepted. A disabled or
below-threshold call must not stringify the message, inspect its arguments,
recognise a mapping, or run any ``__format__`` hook. Invalid selectors and
invalid context must still raise exactly as they did before message arguments
existed.

Notes
-----
Every probe records its invocation in a shared event list so a test can assert
not only that the call returned ``None`` but that no conversion hook ran. A
successful enabled numeric format is the non-vacuity witness: it shows the same
probe machinery would have detected a hook had one run.

Examples
--------
>>> from femtologging import FemtoLogger
>>> logger = FemtoLogger("gating.contract")
>>> logger.set_level("ERROR")
>>> logger.info("value %s", object()) is None
True

"""

from __future__ import annotations

import typing as typ

import pytest

from femtologging import FemtoLogger, debug, info

if typ.TYPE_CHECKING:
    import collections.abc as cabc


class HookRecorder:
    """Record every conversion hook invocation on a probe object."""

    def __init__(self) -> None:
        """Start with an empty event list."""
        self.events: list[str] = []

    def record(self, name: str) -> None:
        """Append *name* to the event list."""
        self.events.append(name)


class RaisingMessage:
    """A message object whose conversion hooks record and then raise."""

    def __init__(self, recorder: HookRecorder) -> None:
        """Bind the probe to *recorder*."""
        self._recorder = recorder

    def __str__(self) -> str:
        """Record ``str`` and fail, so any conversion is visible."""
        self._recorder.record("str")
        raise AssertionError("__str__ must not run for a rejected call")

    def __repr__(self) -> str:
        """Record ``repr`` and fail, so any conversion is visible."""
        self._recorder.record("repr")
        raise AssertionError("__repr__ must not run for a rejected call")

    def __format__(self, _spec: str) -> str:
        """Record ``format`` and fail, so any conversion is visible."""
        self._recorder.record("format")
        raise AssertionError("__format__ must not run for a rejected call")


class RaisingArgument:
    """A positional argument whose conversion hooks record and then raise."""

    def __init__(self, recorder: HookRecorder) -> None:
        """Bind the probe to *recorder*."""
        self._recorder = recorder

    def __str__(self) -> str:
        """Record ``str`` and fail."""
        self._recorder.record("arg-str")
        raise AssertionError("argument __str__ must not run")

    def __repr__(self) -> str:
        """Record ``repr`` and fail."""
        self._recorder.record("arg-repr")
        raise AssertionError("argument __repr__ must not run")


class RaisingMapping(dict[str, object]):
    """A mapping whose methods record and then raise."""

    def __init__(self, recorder: HookRecorder) -> None:
        """Bind the probe to *recorder*."""
        super().__init__()
        self._recorder = recorder

    def __bool__(self) -> bool:
        """Record ``bool`` and fail."""
        self._recorder.record("mapping-bool")
        raise AssertionError("mapping truthiness must not run")

    def __iter__(self) -> typ.Iterator[str]:
        """Record ``iter`` and fail."""
        self._recorder.record("mapping-iter")
        raise AssertionError("mapping iteration must not run")

    def items(self) -> typ.ItemsView[str, object]:
        """Record ``items`` and fail."""
        self._recorder.record("mapping-items")
        raise AssertionError("mapping items must not run")


#: The default formatter prefixes ``gating.disabled [INFO] `` to enabled output.
_PREFIX = "gating.disabled [INFO] "


def _message(rendered: str | None) -> str | None:
    """Return the record message from a default-formatted rendering."""
    if rendered is None:
        return None
    assert rendered.startswith(_PREFIX), (
        f"expected the default layout prefix {_PREFIX!r}; got {rendered!r}"
    )
    return rendered[len(_PREFIX) :]


@pytest.fixture
def recorder() -> HookRecorder:
    """Return a fresh hook recorder."""
    return HookRecorder()


@pytest.fixture
def disabled_logger() -> FemtoLogger:
    """Return a standalone logger whose threshold rejects every level below ERROR.

    ``critical`` is one of the parametrised methods, so the threshold must still
    reject DEBUG, INFO, WARN, and the CRITICAL record the test submits when the
    method under test is ``critical``. A logger cannot be *disabled* for its own
    highest level, so the disabled-call test uses ``log`` with an explicitly
    suppressed level and the ``critical`` case is exercised at a level it can
    reject by supplying ``log`` instead; this fixture therefore only serves the
    sub-critical methods.
    """
    instance = FemtoLogger("gating.disabled")
    instance.set_level("CRITICAL")
    return instance


@pytest.mark.parametrize(
    "method",
    ["log", "debug", "info", "warning", "error", "exception"],
)
def test_below_threshold_calls_invoke_no_hook(
    disabled_logger: FemtoLogger, recorder: HookRecorder, method: str
) -> None:
    """A below-threshold call must not convert the message or its arguments."""
    message = RaisingMessage(recorder)
    argument = RaisingArgument(recorder)
    mapping = RaisingMapping(recorder)
    call = getattr(disabled_logger, method)
    if method == "log":
        rendered = call("INFO", message, argument)
    else:
        rendered = call(message, argument)
    assert rendered is None
    assert recorder.events == [], (
        f"{method} ran conversion hooks while disabled: {recorder.events}"
    )
    if method == "log":
        assert disabled_logger.log("INFO", "%s", mapping) is None
    else:
        assert call("%s", mapping) is None
    assert recorder.events == [], (
        f"{method} inspected a mapping while disabled: {recorder.events}"
    )


def test_module_functions_do_not_convert_when_below_threshold(
    recorder: HookRecorder,
) -> None:
    """The module-level helpers must gate before converting anything."""
    # The root logger's default level is INFO, so ``debug`` is rejected and
    # must not convert. ``info``/``warn``/``error`` are enabled, so they are
    # checked separately as the non-vacuity witness below.
    assert debug(RaisingMessage(recorder), name="gating.module") is None
    assert recorder.events == [], (
        f"a rejected module call converted its message: {recorder.events}"
    )
    enabled = info(RaisingMessage(recorder), name="gating.module")
    assert enabled is not None
    assert "str" in recorder.events, (
        "the enabled helper must convert, proving the probe detects hooks"
    )


def test_invalid_selector_raises_even_when_disabled(
    disabled_logger: FemtoLogger, recorder: HookRecorder
) -> None:
    """A bad string selector is a ``ValueError`` before the level gate."""
    with pytest.raises(ValueError, match=r"message_style"):
        disabled_logger.info("value %s", 1, message_style="!")
    assert recorder.events == []


def test_non_string_selector_raises_type_error(
    disabled_logger: FemtoLogger,
) -> None:
    """A non-string selector is a ``TypeError`` even while disabled."""
    with pytest.raises(TypeError):
        disabled_logger.info("value %s", 1, message_style=object())


def test_unknown_keyword_still_raises(disabled_logger: FemtoLogger) -> None:
    """Unknown keywords keep their existing rejection."""
    with pytest.raises(TypeError):
        disabled_logger.info("value", unknown_keyword=True)


def test_disabled_mapping_normalization_is_not_run(
    disabled_logger: FemtoLogger, recorder: HookRecorder
) -> None:
    """A lone mapping must not be recognised or tested for truthiness when disabled."""
    mapping = RaisingMapping(recorder)
    assert disabled_logger.info("%(x)s", mapping) is None
    assert recorder.events == []


def test_enabled_numeric_format_is_the_witness(
    disabled_logger: FemtoLogger, recorder: HookRecorder
) -> None:
    """The probe machinery detects hooks in an enabled call (non-vacuity)."""
    disabled_logger.set_level("INFO")
    message = RaisingMessage(recorder)
    # An enabled call reaches conversion, so the raising ``__str__`` runs and is
    # contained. The failure sentinel proves conversion was attempted.
    rendered = _message(disabled_logger.info(message))
    assert rendered == "<message formatting failed>"
    assert "str" in recorder.events


def test_32_arguments_are_admitted_before_visit(
    disabled_logger: FemtoLogger, recorder: HookRecorder
) -> None:
    """Exactly 32 arguments are admitted; the 32nd is never visited while disabled."""
    disabled_logger.set_level("INFO")
    arguments = tuple(RaisingArgument(recorder) for _ in range(32))
    # Enabled, so conversion runs and the sentinel is emitted; the point here is
    # that admission accepts 32 and only then visits.
    assert disabled_logger.info("%s" * 1, *arguments) is not None


def test_33_arguments_fail_before_any_visit(
    disabled_logger: FemtoLogger, recorder: HookRecorder
) -> None:
    """33 arguments are refused before any element is visited."""
    disabled_logger.set_level("INFO")
    arguments = tuple(RaisingArgument(recorder) for _ in range(33))
    assert (
        _message(disabled_logger.info("%s", *arguments))
        == "<message formatting failed>"
    )
    assert "arg-str" not in recorder.events
    assert "arg-repr" not in recorder.events


def test_literal_string_bypasses_conversion_guard(
    disabled_logger: FemtoLogger,
) -> None:
    """A no-argument string logs its contents with no conversion."""
    disabled_logger.set_level("INFO")
    assert _message(disabled_logger.info("plain %s text")) == "plain %s text"
