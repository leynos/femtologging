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

import collections
import collections.abc as cabc
import typing as typ

import pytest

from femtologging import FemtoLogger, debug, info


class HookRecorder:
    """Record every conversion hook invocation on a probe object."""

    def __init__(self) -> None:
        """Start with an empty event list."""
        self.events: list[str] = []


class RaisingMessage:
    """A message object whose conversion hooks record and then raise."""

    def __init__(self, recorder: HookRecorder) -> None:
        """Bind the probe to *recorder*."""
        self._recorder = recorder

    def __str__(self) -> str:
        """Record ``str`` and fail, so any conversion is visible."""
        self._recorder.events.append("str")
        message = "__str__ must not run for a rejected call"
        raise AssertionError(message)

    def __repr__(self) -> str:
        """Record ``repr`` and fail, so any conversion is visible."""
        self._recorder.events.append("repr")
        message = "__repr__ must not run for a rejected call"
        raise AssertionError(message)

    def __format__(self, _spec: str) -> str:
        """Record ``format`` and fail, so any conversion is visible."""
        self._recorder.events.append("format")
        message = "__format__ must not run for a rejected call"
        raise AssertionError(message)


class RaisingArgument:
    """A positional argument whose conversion hooks record and then raise."""

    def __init__(self, recorder: HookRecorder) -> None:
        """Bind the probe to *recorder*."""
        self._recorder = recorder

    def __str__(self) -> str:
        """Record ``str`` and fail."""
        self._recorder.events.append("arg-str")
        message = "argument __str__ must not run"
        raise AssertionError(message)

    def __repr__(self) -> str:
        """Record ``repr`` and fail."""
        self._recorder.events.append("arg-repr")
        message = "argument __repr__ must not run"
        raise AssertionError(message)


class RaisingMapping(collections.UserDict[str, object]):
    """A mapping whose methods record and then raise.

    ``UserDict`` registers as a ``collections.abc.Mapping``, which is what the
    boundary's mapping detection asks, while letting the probe override
    truthiness and iteration without subclassing ``dict``.
    """

    def __init__(self, recorder: HookRecorder) -> None:
        """Bind the probe to *recorder*."""
        super().__init__()
        self._recorder = recorder

    def __bool__(self) -> bool:
        """Record ``bool`` and fail."""
        self._recorder.events.append("mapping-bool")
        message = "mapping truthiness must not run"
        raise AssertionError(message)

    def __iter__(self) -> cabc.Iterator[str]:
        """Record ``iter`` and fail."""
        self._recorder.events.append("mapping-iter")
        message = "mapping iteration must not run"
        raise AssertionError(message)

    def items(self) -> cabc.ItemsView[str, object]:
        """Record ``items`` and fail."""
        self._recorder.events.append("mapping-items")
        message = "mapping items must not run"
        raise AssertionError(message)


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

    Returns
    -------
    FemtoLogger
        A standalone logger whose threshold is ``CRITICAL``.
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
    assert rendered is None, "rendered is None should hold"
    assert recorder.events == [], (
        f"{method} ran conversion hooks while disabled: {recorder.events}"
    )
    if method == "log":
        assert disabled_logger.log("INFO", "%s", mapping) is None, (
            'disabled_logger.log("INFO", "%s", mapping) is None should hold'
        )
    else:
        assert call("%s", mapping) is None, 'call("%s", mapping) is None should hold'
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
    assert debug(RaisingMessage(recorder), name="gating.module") is None, (
        'debug(RaisingMessage(recorder), name="gating.mo... should hold'
    )
    assert recorder.events == [], (
        f"a rejected module call converted its message: {recorder.events}"
    )
    enabled = info(RaisingMessage(recorder), name="gating.module")
    assert enabled is not None, "enabled is not None should hold"
    assert "str" in recorder.events, (
        "the enabled helper must convert, proving the probe detects hooks"
    )


def test_invalid_selector_raises_even_when_disabled(
    disabled_logger: FemtoLogger, recorder: HookRecorder
) -> None:
    """A bad string selector is a ``ValueError`` before the level gate."""
    # The stub narrows message_style to the two supported literals; this cast
    # records that the test deliberately supplies a value outside that set.
    bad_style = typ.cast("typ.Literal['%', '{']", "!")
    with pytest.raises(ValueError, match=r"message_style"):
        disabled_logger.info("value %s", 1, message_style=bad_style)
    assert recorder.events == [], "recorder.events == [] should hold"


def test_non_string_selector_raises_type_error(
    disabled_logger: FemtoLogger,
) -> None:
    """A non-string selector is a ``TypeError`` even while disabled."""
    non_string = typ.cast("typ.Literal['%', '{']", object())
    with pytest.raises(TypeError):
        disabled_logger.info("value %s", 1, message_style=non_string)


def test_unknown_keyword_still_raises(disabled_logger: FemtoLogger) -> None:
    """Unknown keywords keep their existing rejection."""
    unknown_keyword_call = typ.cast(
        "collections.abc.Callable[..., str | None]", disabled_logger.info
    )
    with pytest.raises(TypeError):
        unknown_keyword_call("value", unknown_keyword=True)


def test_disabled_mapping_normalization_is_not_run(
    disabled_logger: FemtoLogger, recorder: HookRecorder
) -> None:
    """A lone mapping must not be recognised or tested for truthiness when disabled."""
    mapping = RaisingMapping(recorder)
    assert disabled_logger.info("%(x)s", mapping) is None, (
        'disabled_logger.info("%(x)s", mapping) is None should hold'
    )
    assert recorder.events == [], "recorder.events == [] should hold"


def test_enabled_numeric_format_is_the_witness(
    disabled_logger: FemtoLogger, recorder: HookRecorder
) -> None:
    """The probe machinery detects hooks in an enabled call (non-vacuity)."""
    disabled_logger.set_level("INFO")
    message = RaisingMessage(recorder)
    # An enabled call reaches conversion, so the raising ``__str__`` runs and is
    # contained. The failure sentinel proves conversion was attempted.
    rendered = _message(disabled_logger.info(message))
    assert rendered == "<message formatting failed>", (
        'rendered == "<message formatting failed>" should hold'
    )
    assert "str" in recorder.events, '"str" in recorder.events should hold'


def test_32_arguments_are_admitted_and_interpolated(
    disabled_logger: FemtoLogger,
) -> None:
    """Exactly 32 plain arguments interpolate in order, in both styles."""
    disabled_logger.set_level("INFO")
    arguments = tuple(range(32))
    expected = " ".join(str(value) for value in arguments)
    errors_before = disabled_logger.get_message_format_errors()

    percent = _message(disabled_logger.info(" ".join(["%s"] * 32), *arguments))
    assert percent == expected, (
        f"percent interpolation should render {expected!r}, got {percent!r}"
    )
    assert "<message formatting failed>" not in percent, (
        "a successful 32-argument call must not emit the failure sentinel"
    )

    brace = _message(
        disabled_logger.info(" ".join(["{}"] * 32), *arguments, message_style="{")
    )
    assert brace == expected, (
        f"brace interpolation should render {expected!r}, got {brace!r}"
    )
    assert disabled_logger.get_message_format_errors() == errors_before, (
        "successful 32-argument calls must not count formatting errors"
    )


def test_33_arguments_fail_before_any_visit(
    disabled_logger: FemtoLogger, recorder: HookRecorder
) -> None:
    """33 arguments are refused before any element is visited."""
    disabled_logger.set_level("INFO")
    arguments = tuple(RaisingArgument(recorder) for _ in range(33))
    assert (
        _message(disabled_logger.info("%s", *arguments))
        == "<message formatting failed>"
    ), '_message(disabled_logger.info("%s", *arguments)... should hold'
    assert "arg-str" not in recorder.events, (
        '"arg-str" not in recorder.events should hold'
    )
    assert "arg-repr" not in recorder.events, (
        '"arg-repr" not in recorder.events should hold'
    )


def test_literal_string_bypasses_conversion_guard(
    disabled_logger: FemtoLogger,
) -> None:
    """A no-argument string logs its contents with no conversion."""
    disabled_logger.set_level("INFO")
    assert _message(disabled_logger.info("plain %s text")) == "plain %s text", (
        '_message(disabled_logger.info("plain %s text"))... should hold'
    )
