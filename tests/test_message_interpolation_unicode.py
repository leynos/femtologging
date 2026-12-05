"""Unicode boundary and surrogate-precedence witnesses.

Purpose
-------
The bounded output reader walks code points in scalar order. These tests pin
what happens when a lone surrogate meets the 65,536-byte output boundary: an
unencodable scalar encountered before any overflow fails the conversion, while
one in the ignored tail cannot turn truncation into failure. The witnesses
compare production against a scalar-order oracle at several boundary-relative
positions, and a generated property covers arbitrary prefixes.

Notes
-----
The oracle encodes each scalar separately and stops at the first scalar that
does not fit, which is the rule the design specifies. Production must reach the
same decision without encoding the whole result.

Examples
--------
>>> _scalar_order_expectation("plain", 65_536)
'plain'

"""

from __future__ import annotations

import typing as typ

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from tests.message_interpolation_support import (
    MESSAGE_LIMIT_BYTES,
    make_logger,
    record_message,
)

if typ.TYPE_CHECKING:
    from femtologging import FemtoLogger

MARKER = "..."
TEXT_ALPHABET = st.sampled_from(["a", "z", " ", "é", "ß", "€", "→", "😀"])


@pytest.fixture(scope="module")
def logger() -> FemtoLogger:
    """Return an enabled standalone logger for this suite.

    Returns
    -------
    FemtoLogger
        A standalone logger enabled for INFO and above.
    """
    return make_logger("message.contract")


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
    errors_before = logger.get_message_format_errors()
    truncations_before = logger.get_message_truncations()
    if before:
        # The generated prefix is read first, then the surrogate, then the
        # over-budget text: the surrogate is encountered before any overflow, so
        # the call fails and the generated text genuinely contributes.
        payload = prefix + "\ud800" + large_prefix
        assert _scalar_order_expectation(payload, MESSAGE_LIMIT_BYTES) is None, (
            "the oracle must agree the surrogate precedes any overflow"
        )
        result = _call_percent_and_ignore_encoding(logger, payload)
        assert result == "<message formatting failed>", (
            'result == "<message formatting failed>" should hold'
        )
        assert logger.get_message_format_errors() == errors_before + 1, (
            "a pre-overflow surrogate must count exactly one formatting error"
        )
        assert logger.get_message_truncations() == truncations_before, (
            "a failed conversion must not count as truncation"
        )
    else:
        # The generated prefix comes first; a valid scalar overflows, and the
        # surrogate after it is in the ignored tail, so truncation stands.
        payload = prefix + large_prefix + "b" + "\ud800"
        expected = _scalar_order_expectation(payload, MESSAGE_LIMIT_BYTES)
        assert expected is not None, (
            "the oracle must agree the overflow precedes the surrogate"
        )
        result = _call_percent_and_ignore_encoding(logger, payload)
        assert result == expected, (
            "production must match the scalar-order oracle exactly"
        )
        assert logger.get_message_truncations() == truncations_before + 1, (
            "a clipped result must count exactly one truncation"
        )
        assert logger.get_message_format_errors() == errors_before, (
            "the ignored tail surrogate must not count as a formatting error"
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


def test_surrogate_precedence_across_boundary_positions(logger: FemtoLogger) -> None:
    """A surrogate's position relative to the boundary decides the outcome.

    The output reader is scalar-at-a-time in production, so the decision must be
    a function of scalar order alone. A scalar-order oracle — encode each scalar
    until one does not fit — is compared against production for surrogates
    placed at the start, inside, exactly at, and just past the first over-budget
    position.
    """
    limit = MESSAGE_LIMIT_BYTES
    positions = [0, 1, 10, limit - 1, limit, limit + 1]
    for position in positions:
        prefix = "a" * position
        suffix = "a" * max(0, limit + 5 - position)
        payload = prefix + "\ud800" + suffix
        expected = _scalar_order_expectation(payload, limit)
        errors_before = logger.get_message_format_errors()
        rendered = record_message(logger.info("%s", payload))
        if expected is None:
            assert rendered == "<message formatting failed>", (
                f"position {position}: a pre-overflow surrogate must fail"
            )
            assert logger.get_message_format_errors() == errors_before + 1, (
                "logger.get_message_format_errors() == errors_be... should hold"
            )
        else:
            assert rendered == expected, (
                f"position {position}: production disagreed with the "
                "scalar-order oracle"
            )
            assert logger.get_message_format_errors() == errors_before, (
                "logger.get_message_format_errors() == errors_be... should hold"
            )


def _encode_scalar(scalar: str) -> bytes | None:
    """Return the scalar's UTF-8 bytes, or ``None`` when it cannot be encoded.

    Returns
    -------
    bytes or None
        The encoded scalar, or ``None`` for an unencodable code point such as a
        lone surrogate.
    """
    try:
        return scalar.encode("utf-8")
    except UnicodeEncodeError:
        return None


def _trim_to_capacity(kept: bytearray, capacity: int) -> str:
    """Return the longest scalar-aligned prefix of *kept* within *capacity*.

    Returns
    -------
    str
        A valid UTF-8 prefix whose byte length is at most ``capacity``.
    """
    cut = min(len(kept), capacity)
    # `cut` may equal `len(kept)`, which is already a boundary; only a cut
    # inside the buffer can land on a continuation byte.
    while 0 < cut < len(kept) and (kept[cut] & 0xC0) == 0x80:
        cut -= 1
    return kept[:cut].decode("utf-8")


def _scalar_order_expectation(payload: str, limit: int) -> str | None:
    """Return the expected text, or ``None`` when the call must fail.

    Scalars are encoded in order and retained while they fit the *full* limit.
    An unencodable scalar before any overflow fails the call. The first valid
    scalar that does not fit establishes truncation: the retained prefix is
    trimmed to leave room for the marker, and the remaining tail is ignored.

    Returns
    -------
    str or None
        The expected retained text, or ``None`` for the failure sentinel.
    """
    capacity = limit - len(MARKER.encode("utf-8"))
    kept = bytearray()
    for scalar in payload:
        encoded = _encode_scalar(scalar)
        if encoded is None:
            return None
        if len(kept) + len(encoded) > limit:
            return _trim_to_capacity(kept, capacity) + MARKER
        kept.extend(encoded)
    return kept.decode("utf-8")


def test_multibyte_scalar_then_surrogate_at_the_boundary(logger: FemtoLogger) -> None:
    """A multibyte overflow followed by a surrogate truncates, not fails.

    The emoji is the first scalar that does not fit, so overflow is established
    before the surrogate in the tail; the surrogate must be ignored and the
    retained prefix must end on a scalar boundary.
    """
    errors_before = logger.get_message_format_errors()
    truncations_before = logger.get_message_truncations()
    payload = "a" * (MESSAGE_LIMIT_BYTES - 3) + "\U0001f600" + "\ud800"
    expected = _scalar_order_expectation(payload, MESSAGE_LIMIT_BYTES)
    assert expected == "a" * (MESSAGE_LIMIT_BYTES - 3) + MARKER, (
        "the oracle must report the longest prefix plus the marker"
    )
    message = record_message(logger.info("%s", payload))
    assert message == expected, "production must agree with the scalar-order oracle"
    assert message is not None, "the call must succeed with a clipped message"
    assert message.endswith(MARKER), "the overflow must be clipped"
    assert len(message.encode("utf-8")) <= MESSAGE_LIMIT_BYTES, (
        "the clipped message must fit the limit"
    )
    assert message[:-3].encode("utf-8").decode("utf-8") == message[:-3], (
        "the retained prefix must be valid UTF-8"
    )
    assert logger.get_message_format_errors() == errors_before, (
        "the ignored tail surrogate must not count as a formatting error"
    )
    assert logger.get_message_truncations() == truncations_before + 1, (
        "logger.get_message_truncations() == truncations... should hold"
    )


#: One representative scalar for each UTF-8 width the contract covers.
WIDTH_CORE = ["a", "é", "€", "😀"]


@settings(max_examples=40, deadline=None, derandomize=True)
@given(
    core=st.permutations(WIDTH_CORE),
    padding=st.text(alphabet=TEXT_ALPHABET, min_size=0, max_size=40),
)
def test_generated_boundary_cases_exercise_every_utf8_width(
    logger: FemtoLogger, core: list[str], padding: str
) -> None:
    """Every generated boundary call exercises all four scalar widths.

    Each case draws a permutation of one representative scalar per UTF-8 width
    plus generated padding, renders it through the message boundary, and
    requires the rendered text to contain all four widths. The claim therefore
    holds for every generated case, in the same test and process, rather than
    depending on an aggregate or on another test's order.
    """
    payload = "".join(core) + padding
    rendered = record_message(logger.info("%s", payload))
    assert rendered is not None, "every generated payload must be emitted"
    widths = {len(scalar.encode("utf-8")) for scalar in rendered}
    assert {1, 2, 3, 4} <= widths, (
        f"generated boundary case exercised widths {sorted(widths)}"
    )
