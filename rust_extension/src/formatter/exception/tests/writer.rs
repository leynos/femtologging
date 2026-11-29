//! Direct tests for the bounded writer and the group-member adapter.
//!
//! These cases pin the adapter's `finish` rules and the `str::lines`-style
//! treatment of carriage returns. The full formatter tests then rely on the
//! same primitives without restating every boundary.

use rstest::rstest;

use super::super::ExceptionFormatLimits;
use super::super::writer::{BoundedWriter, ExceptionWrite, MemberWriter};

/// Render `text` through one member adapter and finish it.
///
/// The returned text includes the member prefix on every line, matching the
/// `+---- [N] ` slot layout the formatter uses.
fn render_member(text: &str) -> String {
    let mut sink = BoundedWriter::new(ExceptionFormatLimits::default());
    {
        let mut member = MemberWriter::new(&mut sink);
        member
            .write_text(text)
            .expect("test text fits the default budget");
        member.finish().expect("test text fits the default budget");
    }
    sink.into_string()
}

#[rstest]
#[case("", "", "an empty member produces no output")]
#[case("\n", "  |     \n", "a standalone newline is one prefixed empty line")]
#[case(
    "x\n\n",
    "  |     x\n  |     \n",
    "a trailing blank line keeps its prefix"
)]
#[case("x\r", "  |     x\r\n", "a trailing carriage return is content")]
#[case("x\r\n", "  |     x\n", "a final CRLF is one terminated line")]
#[case("abc", "  |     abc\n", "an unterminated final line gains one")]
#[case("abc\n", "  |     abc\n", "a terminated final line gains none")]
#[case(
    "a\n\n",
    "  |     a\n  |     \n",
    "an empty final line keeps its prefix"
)]
#[case("a\r", "  |     a\r\n", "a carriage return held at finish is content")]
#[case(
    "a\r\rb",
    "  |     a\r\rb\n",
    "consecutive carriage returns are content"
)]
#[case(
    "a\u{2028}b",
    "  |     a\u{2028}b\n",
    "a Unicode line separator is content"
)]
#[case(
    "a\n\nb",
    "  |     a\n  |     \n  |     b\n",
    "an empty interior line keeps its prefix"
)]
#[case(
    "a\rb",
    "  |     a\rb\n",
    "a lone carriage return before content is kept"
)]
fn member_adapter_finishes_with_the_expected_layout(
    #[case] input: &str,
    #[case] expected: &str,
    #[case] description: &str,
) {
    assert_eq!(render_member(input), expected, "{description}");
}

#[test]
fn a_crlf_pair_split_across_fragments_keeps_the_line_boundary() {
    let mut sink = BoundedWriter::new(ExceptionFormatLimits::default());
    {
        let mut member = MemberWriter::new(&mut sink);
        member.write_text("a\r").expect("fragment fits");
        member.write_text("\nb").expect("fragment fits");
        member.finish().expect("fragment fits");
    }

    assert_eq!(sink.into_string(), "  |     a\n  |     b\n");
}
