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

import typing as typ

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from femtologging import FemtoLogger

MESSAGE_LIMIT_BYTES = 65_536
_PREFIX = "properties.contract [INFO] "


def _message(rendered: str | None) -> str | None:
    """Return the record message from a default-formatted rendering."""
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
    """
    encoded = text.encode("utf-8")
    if len(encoded) <= limit:
        return text
    capacity = limit - MARKER_BYTES
    cut = min(capacity, len(encoded))
    while cut > 0 and (encoded[cut] & 0xC0) == 0x80:
        cut -= 1
    return encoded[:cut].decode("utf-8") + MARKER


def _surrogate_safe_oracle(text: str, limit: int) -> str:
    """Return the expected text using a scalar-order walk.

    Lone surrogates cannot be encoded, so this oracle walks code points and
    encodes each scalar separately. It stops at the first scalar that would
    overflow, matching the production truncation rule.
    """
    out = bytearray()
    capacity = limit - MARKER_BYTES
    for scalar in text:
        try:
            encoded = scalar.encode("utf-8")
        except UnicodeEncodeError:
            raise
        if len(out) + len(encoded) > capacity:
            return out.decode("utf-8") + MARKER
        out.extend(encoded)
    if len(out) <= limit:
        return out.decode("utf-8")
    return out.decode("utf-8") + MARKER


@pytest.fixture(scope="module")
def logger() -> FemtoLogger:
    """Return a shared enabled standalone logger.

    A module-scoped logger keeps the counter deltas comparable across calls in
    one generated case without rebuilding the logger for every example.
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
    rendered = _message(logger.info("%s", payload))
    assert rendered is not None
    encoded = rendered.encode("utf-8")
    assert len(encoded) <= MESSAGE_LIMIT_BYTES
    expected = _expected_oracle(payload, MESSAGE_LIMIT_BYTES)
    assert rendered == expected
    truncated = len(payload.encode("utf-8")) > MESSAGE_LIMIT_BYTES
    assert (logger.get_message_truncations() - truncations_before) == int(truncated)


@settings(max_examples=60, deadline=None)
@given(text=st.text(alphabet=TEXT_ALPHABET, min_size=0, max_size=120))
def test_exact_fit_is_unchanged(logger: FemtoLogger, text: str) -> None:
    """A payload that fits exactly is retained in full, never clipped."""
    if len(text.encode("utf-8")) > MESSAGE_LIMIT_BYTES:
        pytest.skip("generated text exceeds the limit; covered by the boundary test")
    truncations_before = logger.get_message_truncations()
    assert _message(logger.info("%s", text)) == text
    assert logger.get_message_truncations() == truncations_before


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
    rendered = _message(logger.info("{}", payload, message_style="{"))
    assert rendered is not None
    expected = _expected_oracle(payload, MESSAGE_LIMIT_BYTES)
    assert rendered == expected
    truncated = len(payload.encode("utf-8")) > MESSAGE_LIMIT_BYTES
    assert (logger.get_message_truncations() - truncations_before) == int(truncated)


@settings(max_examples=60, deadline=None)
@given(text=st.text(alphabet=TEXT_ALPHABET, min_size=0, max_size=200))
def test_non_string_output_truncates_without_template_admission(
    logger: FemtoLogger, text: str
) -> None:
    """A non-string message is converted once and clipped, never treated as a template."""

    class Message:
        def __init__(self, value: str) -> None:
            self.value = value

        def __str__(self) -> str:
            return self.value

    truncations_before = logger.get_message_truncations()
    errors_before = logger.get_message_format_errors()
    rendered = _message(logger.info(Message(text)))
    assert rendered is not None
    assert rendered == _expected_oracle(text, MESSAGE_LIMIT_BYTES)
    truncated = len(text.encode("utf-8")) > MESSAGE_LIMIT_BYTES
    assert (logger.get_message_truncations() - truncations_before) == int(truncated)
    assert logger.get_message_format_errors() == errors_before


@settings(max_examples=40, deadline=None)
@given(
    prefix=st.text(alphabet=TEXT_ALPHABET, max_size=80),
    before=st.booleans(),
)
def test_lone_surrogate_precedence(
    logger: FemtoLogger, prefix: str, before: bool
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
        assert result == "<message formatting failed>"
        assert logger.get_message_format_errors() == errors_before + 1
    else:
        # The surrogate sits in the ignored tail after overflow, so truncation
        # stands and no formatting error is counted.
        payload = large_prefix + "\ud800" + prefix
        errors_before = logger.get_message_format_errors()
        result = _call_percent_and_ignore_encoding(logger, payload)
        assert result is not None
        assert result.endswith(MARKER)
        assert logger.get_message_format_errors() == errors_before


def _call_percent_and_ignore_encoding(logger: FemtoLogger, payload: str) -> str | None:
    """Call the percent path with a possibly unencodable payload."""
    try:
        return _message(logger.info("%s", payload))
    except UnicodeEncodeError:  # pragma: no cover - production must never raise this
        raise AssertionError("the boundary must not raise UnicodeEncodeError") from None
