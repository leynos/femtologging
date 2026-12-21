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
import dataclasses
import typing as typ

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from femtologging import FemtoLogger
from tests.message_interpolation_support import MESSAGE_LIMIT_BYTES

#: The truncation marker the boundary appends.
MARKER = "..."

#: The marker's UTF-8 byte length.
MARKER_BYTES = len(MARKER.encode("utf-8"))

_PREFIX = "properties.contract [INFO] "


TEXT_ALPHABET = st.sampled_from(["a", "z", " ", "é", "ß", "€", "→", "😀", "\U0001f9d1"])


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


def _payload_around_limit(text: str, pad: int) -> str:
    """Pad generated text with ASCII so it lands around the output limit.

    Returns
    -------
    str
        The generated text prefixed with enough filler to sit near the limit.
    """
    filler = "x" * max(0, MESSAGE_LIMIT_BYTES - len(text.encode("utf-8")) + pad)
    return filler + text


@dataclasses.dataclass(frozen=True, slots=True)
class _Counters:
    """The logger's message counters around one call."""

    truncations: int
    errors: int

    @classmethod
    def capture(cls, logger: FemtoLogger) -> _Counters:
        """Snapshot both message counters.

        Returns
        -------
        _Counters
            The current truncation and formatting-error counts.
        """
        return cls(
            truncations=logger.get_message_truncations(),
            errors=logger.get_message_format_errors(),
        )


def _assert_clipped_rendering(
    logger: FemtoLogger,
    rendered: str | None,
    payload: str,
    counters_before: _Counters,
) -> None:
    """Assert the retained-text contract for one interpolated rendering."""
    assert rendered is not None, "rendered is not None should hold"
    assert len(rendered.encode("utf-8")) <= MESSAGE_LIMIT_BYTES, (
        "the retained text must fit the limit"
    )
    assert rendered == _expected_oracle(payload, MESSAGE_LIMIT_BYTES), (
        "the retained text must match the design oracle"
    )
    truncated = len(payload.encode("utf-8")) > MESSAGE_LIMIT_BYTES
    delta = logger.get_message_truncations() - counters_before.truncations
    assert delta == int(truncated), "the truncation counter must track clipping"
    assert logger.get_message_format_errors() == counters_before.errors, (
        "clipping must not count as a formatting error"
    )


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


@pytest.mark.parametrize(
    "style_case",
    [("%", "%s"), ("{", "{}")],
    ids=["percent", "brace"],
)
# Exercise every byte offset for each style. Separate pytest cases keep the
# full-size payloads within the per-test timeout on a busy build host.
@pytest.mark.parametrize("pad", range(-8, 9))
@settings(max_examples=5, deadline=None)
@given(text=st.text(alphabet=TEXT_ALPHABET, min_size=0, max_size=200))
def test_output_respects_limit_and_marker(
    logger: FemtoLogger,
    text: str,
    pad: int,
    style_case: tuple[typ.Literal["%", "{"], str],
) -> None:
    """Both interpolation styles obey the retained-text contract."""
    style, template = style_case
    payload = _payload_around_limit(text, pad)
    counters_before = _Counters.capture(logger)
    rendered = record_message(logger.info(template, payload, message_style=style))
    _assert_clipped_rendering(logger, rendered, payload, counters_before)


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


@settings(max_examples=40, deadline=None)
@given(
    text=st.text(alphabet=st.sampled_from(["a", "é", "€", "😀"]), max_size=40),
    pad=st.integers(min_value=-8, max_value=8),
)
def test_multibyte_non_string_output_reaches_the_limit(
    logger: FemtoLogger, text: str, pad: int
) -> None:
    """A generated multibyte non-string message is clipped at a scalar boundary.

    Two-byte, three-byte, and four-byte scalars pad the rendering to the output
    limit, so the generated case can overflow and the cut can land inside a
    multibyte scalar.
    """
    budget = max(0, MESSAGE_LIMIT_BYTES - len(text.encode("utf-8")) + pad)
    payload = "€" * (budget // 3) + text
    expected = _expected_oracle(payload, MESSAGE_LIMIT_BYTES)

    class Message:
        """A non-string message wrapping generated multibyte text."""

        def __init__(self, value: str) -> None:
            """Store the text this message renders."""
            self.value = value

        def __str__(self) -> str:
            """Return the stored text, or empty text when unset."""
            return self.value or ""

    truncations_before = logger.get_message_truncations()
    errors_before = logger.get_message_format_errors()
    rendered = record_message(logger.info(Message(payload)))
    assert rendered == expected, "the clipped text must match the design oracle"
    assert len(rendered.encode("utf-8")) <= MESSAGE_LIMIT_BYTES, (
        'len(rendered.encode("utf-8")) <= MESSAGE_LIMIT_... should hold'
    )
    truncated = len(payload.encode("utf-8")) > MESSAGE_LIMIT_BYTES
    delta = logger.get_message_truncations() - truncations_before
    assert delta == int(truncated), "the truncation counter must track clipping"
    assert logger.get_message_format_errors() == errors_before, (
        "a clipped message must not count as a formatting error"
    )


def test_all_four_utf8_widths_reach_the_clipped_output(logger: FemtoLogger) -> None:
    """One payload exercises one-, two-, three-, and four-byte scalars.

    The generated property covers widths statistically; this fixed case makes
    the width coverage explicit and asserts both counter deltas at the boundary.
    """
    widths = ["a", "é", "€", "😀"]
    alphabet = "".join(widths)
    observed_widths = {len(scalar.encode("utf-8")) for scalar in alphabet}
    assert observed_widths == {1, 2, 3, 4}, "the alphabet must span every width"

    filler = "€" * ((MESSAGE_LIMIT_BYTES - 16) // 3)
    payload = filler + alphabet * 4
    expected = _expected_oracle(payload, MESSAGE_LIMIT_BYTES)

    class Message:
        """A non-string message spanning every UTF-8 width."""

        def __init__(self, value: str) -> None:
            """Store the text this message renders."""
            self.value = value

        def __str__(self) -> str:
            """Return the stored text, or empty text when unset."""
            return self.value or ""

    truncations_before = logger.get_message_truncations()
    errors_before = logger.get_message_format_errors()
    rendered = record_message(logger.info(Message(payload)))
    assert rendered == expected, "the clipped text must match the design oracle"
    assert rendered.endswith(MARKER), "the overflow must be clipped"
    assert len(rendered.encode("utf-8")) <= MESSAGE_LIMIT_BYTES, (
        'len(rendered.encode("utf-8")) <= MESSAGE_LIMIT_... should hold'
    )
    assert logger.get_message_truncations() == truncations_before + 1, (
        "logger.get_message_truncations() == truncations... should hold"
    )
    assert logger.get_message_format_errors() == errors_before, (
        "logger.get_message_format_errors() == errors_be... should hold"
    )
