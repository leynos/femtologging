"""Generated Unicode and length evidence for message interpolation.

Purpose
-------
Prove the retained-text contract against generated input rather than a handful
of hand-picked strings. Both byte limits are exercised around their exact
boundaries, and the three interpolation paths (percent, brace, and non-string
no-argument) share the same assertions on emitted bytes, marker placement, and
counter deltas.

Notes
-----
The oracle here is deliberately simple: it encodes the test text to UTF-8 and
computes the expected prefix. Production must *not* copy that strategy, because
encoding the whole result would allocate a second full-size buffer for an
oversized message. The tests use a scalar-order oracle for lone-surrogate cases
so an ignored tail surrogate cannot make the oracle itself raise.

Examples
--------
>>> from femtologging import FemtoLogger
>>> logger = FemtoLogger("properties.contract")
>>> logger.set_level("INFO")
>>> logger.info("%s", "a" * 70_000).endswith("...")
True

"""

from __future__ import annotations

import collections

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from femtologging import FemtoLogger
from tests.message_interpolation_support import MESSAGE_LIMIT_BYTES

_PREFIX = "properties.contract [INFO] "


def record_message(rendered: str | None) -> str | None:
    """Return the record message from a default-formatted rendering.

    Returns
    -------
    str | None
        The text after the ``properties.contract [INFO] `` prefix, or ``None``.
    """
    if rendered is None:
        return None
    assert rendered.startswith(_PREFIX), (
        f"expected the default layout prefix {_PREFIX!r}; got {rendered!r}"
    )
    return rendered[len(_PREFIX) :]


MARKER = "..."
MARKER_BYTES = len(MARKER.encode("utf-8"))

# Scalars spanning each UTF-8 width, so generated text reaches every branch of
# the prefix walk.
TEXT_ALPHABET = st.sampled_from(["a", "z", " ", "é", "ß", "€", "→", "😀", "\U0001f9d1"])


def _expected_oracle(text: str, limit: int) -> str:
    """Return the design's expected retained text for *text*.

    The oracle encodes the whole text once; production must not, because that
    is exactly the full-buffer allocation the bounded reader avoids.

    Returns
    -------
    str
        The retained text the design requires for *text* at *limit* bytes.
    """
    encoded = text.encode("utf-8")
    if len(encoded) <= limit:
        return text
    capacity = limit - MARKER_BYTES
    cut = min(capacity, len(encoded))
    while cut > 0 and (encoded[cut] & 0xC0) == 0x80:
        cut -= 1
    return encoded[:cut].decode("utf-8") + MARKER


@pytest.fixture(scope="module")
def logger() -> FemtoLogger:
    """Return a shared enabled standalone logger.

    A module-scoped logger keeps the counter deltas comparable across calls in
    one generated case without rebuilding the logger for every example.

    Returns
    -------
    FemtoLogger
        A shared logger enabled for INFO and above.
    """
    instance = FemtoLogger("properties.contract")
    instance.set_level("INFO")
    return instance


@settings(max_examples=80, deadline=None)
@given(
    text=st.text(alphabet=TEXT_ALPHABET, min_size=0, max_size=200),
    pad=st.integers(min_value=-8, max_value=8),
)
def test_percent_output_respects_limit_and_marker(
    logger: FemtoLogger, text: str, pad: int
) -> None:
    """Percent output is valid UTF-8 within the limit, with the longest prefix."""
    # Position the input around the exact limit by padding with an ASCII char.
    filler = "x" * max(0, MESSAGE_LIMIT_BYTES - len(text.encode("utf-8")) + pad)
    payload = filler + text
    truncations_before = logger.get_message_truncations()
    rendered = record_message(logger.info("%s", payload))
    assert rendered is not None, "rendered is not None should hold"
    encoded = rendered.encode("utf-8")
    assert len(encoded) <= MESSAGE_LIMIT_BYTES, (
        "len(encoded) <= MESSAGE_LIMIT_BYTES should hold"
    )
    expected = _expected_oracle(payload, MESSAGE_LIMIT_BYTES)
    assert rendered == expected, "rendered == expected should hold"
    truncated = len(payload.encode("utf-8")) > MESSAGE_LIMIT_BYTES
    delta = logger.get_message_truncations() - truncations_before
    assert delta == int(truncated), "delta == int(truncated) should hold"


@settings(max_examples=60, deadline=None)
@given(text=st.text(alphabet=TEXT_ALPHABET, min_size=0, max_size=120))
def test_exact_fit_is_unchanged(logger: FemtoLogger, text: str) -> None:
    """A payload that fits exactly is retained in full, never clipped."""
    if len(text.encode("utf-8")) > MESSAGE_LIMIT_BYTES:
        pytest.skip("generated text exceeds the limit; covered by the boundary test")
    truncations_before = logger.get_message_truncations()
    assert record_message(logger.info("%s", text)) == text, (
        'record_message(logger.info("%s", text)) == text should hold'
    )
    assert logger.get_message_truncations() == truncations_before, (
        "logger.get_message_truncations() == truncations... should hold"
    )


@settings(max_examples=80, deadline=None)
@given(
    text=st.text(alphabet=TEXT_ALPHABET, min_size=0, max_size=200),
    pad=st.integers(min_value=-8, max_value=8),
)
def test_brace_output_respects_limit_and_marker(
    logger: FemtoLogger, text: str, pad: int
) -> None:
    """Brace interpolation obeys the same retained-text contract."""
    filler = "x" * max(0, MESSAGE_LIMIT_BYTES - len(text.encode("utf-8")) + pad)
    payload = filler + text
    truncations_before = logger.get_message_truncations()
    rendered = record_message(logger.info("{}", payload, message_style="{"))
    assert rendered is not None, "rendered is not None should hold"
    expected = _expected_oracle(payload, MESSAGE_LIMIT_BYTES)
    assert rendered == expected, "rendered == expected should hold"
    truncated = len(payload.encode("utf-8")) > MESSAGE_LIMIT_BYTES
    delta = logger.get_message_truncations() - truncations_before
    assert delta == int(truncated), "delta == int(truncated) should hold"


@settings(max_examples=60, deadline=None)
@given(text=st.text(alphabet=TEXT_ALPHABET, min_size=0, max_size=200))
def test_non_string_output_truncates_without_template_admission(
    logger: FemtoLogger, text: str
) -> None:
    """A non-string message is converted once and clipped, not treated as a template."""

    class Message:
        """A non-string message wrapping generated text."""

        def __init__(self, value: str) -> None:
            """Store the text this message renders."""
            self.value = value

        def __str__(self) -> str:
            """Return the stored text; empty input still converts once."""
            if not self.value:
                return ""
            return self.value

    truncations_before = logger.get_message_truncations()
    errors_before = logger.get_message_format_errors()
    rendered = record_message(logger.info(Message(text)))
    assert rendered is not None, "rendered is not None should hold"
    assert rendered == _expected_oracle(text, MESSAGE_LIMIT_BYTES), (
        "rendered == _expected_oracle(text, MESSAGE_LIMI... should hold"
    )
    truncated = len(text.encode("utf-8")) > MESSAGE_LIMIT_BYTES
    assert (logger.get_message_truncations() - truncations_before) == int(truncated), (
        "(logger.get_message_truncations() - truncations... should hold"
    )
    assert logger.get_message_format_errors() == errors_before, (
        "logger.get_message_format_errors() == errors_be... should hold"
    )


@settings(max_examples=40, deadline=None)
@given(
    prefix=st.text(alphabet=TEXT_ALPHABET, max_size=80),
    before=st.booleans(),
)
def test_lone_surrogate_precedence(
    logger: FemtoLogger, prefix: str, *, before: bool
) -> None:
    """An unencodable scalar before overflow fails; one after is ignored.

    A lone surrogate cannot be encoded. Its position relative to the first
    over-budget scalar decides whether the call fails or truncates, and the
    result is the same regardless of how the reader chunks its input.
    """
    large_prefix = "a" * (MESSAGE_LIMIT_BYTES + 10)
    if before:
        # The surrogate appears before the over-budget prefix, so it is encoded
        # first and fails the conversion.
        payload = "\ud800" + large_prefix
        errors_before = logger.get_message_format_errors()
        result = _call_percent_and_ignore_encoding(logger, payload)
        assert result == "<message formatting failed>", (
            'result == "<message formatting failed>" should hold'
        )
        assert logger.get_message_format_errors() == errors_before + 1, (
            "logger.get_message_format_errors() == errors_be... should hold"
        )
    else:
        # The surrogate sits in the ignored tail after overflow, so truncation
        # stands and no formatting error is counted.
        payload = large_prefix + "\ud800" + prefix
        errors_before = logger.get_message_format_errors()
        result = _call_percent_and_ignore_encoding(logger, payload)
        assert result is not None, "result is not None should hold"
        assert result.endswith(MARKER), "result.endswith(MARKER) should hold"
        assert logger.get_message_format_errors() == errors_before, (
            "logger.get_message_format_errors() == errors_be... should hold"
        )


def _call_percent_and_ignore_encoding(logger: FemtoLogger, payload: str) -> str | None:
    """Call the percent path with a possibly unencodable payload.

    Production contains a lone surrogate rather than raising, so any
    ``UnicodeEncodeError`` escaping the boundary is a regression. Letting it
    propagate fails the test, and the traceback names the offending call.

    Returns
    -------
    str | None
        The record message, or ``None`` when the call was rejected.
    """
    return record_message(logger.info("%s", payload))


def test_mapping_truthiness_is_checked_twice_in_order(logger: FemtoLogger) -> None:
    """The mapping is recognised and tested before conversion, then tested again.

    The standard library converts the message only after it has selected the
    operand, and tests the selected operand again before applying ``%``. A
    mapping whose *first* truthiness call answers ``True`` and whose *second*
    answers ``False`` therefore leaves the template unchanged.
    """
    calls: list[str] = []

    class FlippingMapping(collections.UserDict[str, object]):
        """Answer the first truthiness test true and the second false."""

        def __bool__(self) -> bool:
            """Record the check and answer true only the first time."""
            calls.append("bool")
            return len(calls) == 1

    mapping = FlippingMapping(field="value")

    class Message:
        """A template whose conversion records its own position."""

        def __str__(self) -> str:
            """Record the conversion and return a mapping template."""
            calls.append("str")
            return "%(field)s"

    assert record_message(logger.info(Message(), mapping)) == "%(field)s", (
        "record_message(logger.info(Message(), mapping))... should hold"
    )
    assert calls == ["bool", "str", "bool"], (
        f"normalization order was {calls}, expected operand selection, then "
        "conversion, then the second truthiness test"
    )


def test_non_string_output_boundary_is_reached(logger: FemtoLogger) -> None:
    """A generated non-string message reaches and clips at the output limit."""

    class Message:
        """A non-string message wrapping generated text."""

        def __init__(self, value: str) -> None:
            """Store the text this message renders."""
            self.value = value

        def __str__(self) -> str:
            """Return the stored text, or an empty string when unset."""
            return self.value or ""

    exact = "a" * MESSAGE_LIMIT_BYTES
    assert record_message(logger.info(Message(exact))) == exact, (
        "an exactly fitting non-string message must be retained in full"
    )
    clipped = record_message(logger.info(Message(exact + "a")))
    assert clipped is not None, "a non-string message must still be emitted"
    assert clipped.endswith("..."), "the overflow must be truncated"
    assert len(clipped.encode("utf-8")) == MESSAGE_LIMIT_BYTES, (
        'len(clipped.encode("utf-8")) == MESSAGE_LIMIT_B... should hold'
    )


def test_lone_surrogate_exactly_at_the_output_boundary(logger: FemtoLogger) -> None:
    """A surrogate at the first over-budget position decides failure versus clip.

    With 65,536 ASCII scalars already retained, the next scalar is the first
    over-budget position. A valid scalar there establishes truncation and the
    tail is ignored; a lone surrogate there is an unencodable scalar encountered
    before any overflow, so the call fails instead.
    """
    exact = "a" * MESSAGE_LIMIT_BYTES

    # A surrogate exactly at the boundary: no valid scalar has overflowed, so
    # the unencodable scalar is an ordinary formatting failure.
    errors_before = logger.get_message_format_errors()
    assert record_message(logger.info("%s", exact + "\ud800")) == (
        "<message formatting failed>"
    ), "a surrogate at the boundary must fail the conversion"
    assert logger.get_message_format_errors() == errors_before + 1, (
        "logger.get_message_format_errors() == errors_be... should hold"
    )

    # A valid scalar at the boundary establishes truncation; the surrogate that
    # follows it is in the ignored tail and cannot turn truncation into failure.
    errors_before = logger.get_message_format_errors()
    truncations_before = logger.get_message_truncations()
    message = record_message(logger.info("%s", exact + "b\ud800"))
    assert message is not None, "the call must succeed with a clipped message"
    assert message.endswith("..."), "the overflow must be clipped"
    assert len(message.encode("utf-8")) == MESSAGE_LIMIT_BYTES, (
        'len(message.encode("utf-8")) == MESSAGE_LIMIT_B... should hold'
    )
    assert logger.get_message_format_errors() == errors_before, (
        "the ignored tail surrogate must not count as a formatting error"
    )
    assert logger.get_message_truncations() == truncations_before + 1, (
        "logger.get_message_truncations() == truncations... should hold"
    )
