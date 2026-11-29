//! Streaming renderers for exception and stack payloads.
//!
//! Every rendering function here writes to an [`ExceptionWrite`] destination
//! and propagates a [`Stopped`] signal with `?`. A stopped render visits no
//! further nodes: the sink has already appended its truncation marker, and
//! later writes would be no-ops. Group members are rendered through a
//! [`MemberWriter`] adapter, so their line prefix is applied as bytes flow
//! past rather than by copying a finished descendant string.

use crate::exception_schema::{ExceptionPayload, PayloadTruncation, StackFrame, StackTracePayload};
use crate::formatter::exception_markers::{
    format_exception_summary, format_omitted_links, push_frame_omission,
};

use super::ExceptionFormatLimits;
use super::writer::{DEPTH_TRUNCATED_MARKER, ExceptionWrite, MemberWriter, Stopped};

/// Render one exception payload and its retained links.
pub(super) fn render_exception(
    payload: &ExceptionPayload,
    depth: usize,
    limits: ExceptionFormatLimits,
    writer: &mut dyn ExceptionWrite,
) -> Result<(), Stopped> {
    render_chain(payload, depth, limits, writer)?;
    FramedPayload {
        header: "Traceback (most recent call last):\n",
        frames: &payload.frames,
        truncation: payload.truncation.as_ref(),
        tail: FrameTail::Exception(payload),
    }
    .render(writer)?;
    render_notes(&payload.notes, writer)?;
    render_exception_group(payload, depth, limits, writer)?;
    writer.write_text(&format_exception_summary(payload.truncation.as_ref()))
}

/// Render the retained cause or context, then markers for omitted links.
fn render_chain(
    payload: &ExceptionPayload,
    depth: usize,
    limits: ExceptionFormatLimits,
    writer: &mut dyn ExceptionWrite,
) -> Result<(), Stopped> {
    if let Some(link) = displayed_link(payload) {
        link.render(depth, limits, writer)?;
    }
    writer.write_text(&format_omitted_links(
        payload.truncation.as_ref(),
        payload.cause.is_some(),
        displayed_context(payload).is_some(),
    ))
}

/// A retained exception link and the separator that follows it.
enum Link<'a> {
    /// An explicit `raise ... from ...` cause.
    Cause(&'a ExceptionPayload),
    /// An implicit `__context__` link.
    Context(&'a ExceptionPayload),
}

impl Link<'_> {
    /// Return the retained predecessor payload.
    fn predecessor(&self) -> &ExceptionPayload {
        match self {
            Self::Cause(payload) | Self::Context(payload) => payload,
        }
    }

    /// Return the separator that follows the predecessor.
    fn separator(&self) -> &'static str {
        match self {
            Self::Cause(_) => {
                "\nThe above exception was the direct cause of the following exception:\n\n"
            }
            Self::Context(_) => {
                "\nDuring handling of the above exception, another exception occurred:\n\n"
            }
        }
    }

    /// Render the predecessor and its separator.
    fn render(
        self,
        depth: usize,
        limits: ExceptionFormatLimits,
        writer: &mut dyn ExceptionWrite,
    ) -> Result<(), Stopped> {
        render_predecessor(self.predecessor(), depth, limits, writer)?;
        writer.write_text(self.separator())
    }
}

/// Return the link the text formatter displays, if any.
///
/// The cause takes precedence over the context, and `__suppress_context__`
/// hides the context outright, so a retained context is displayed only when
/// neither applies.
fn displayed_link(payload: &ExceptionPayload) -> Option<Link<'_>> {
    payload
        .cause
        .as_deref()
        .map(Link::Cause)
        .or_else(|| displayed_context(payload).map(Link::Context))
}

/// Return the retained context to display, if any.
pub(super) fn displayed_context(payload: &ExceptionPayload) -> Option<&ExceptionPayload> {
    if payload.cause.is_some() || payload.suppress_context {
        return None;
    }
    payload.context.as_deref()
}

/// Render a cause or context, or the nesting marker when the edge is too deep.
fn render_predecessor(
    payload: &ExceptionPayload,
    depth: usize,
    limits: ExceptionFormatLimits,
    writer: &mut dyn ExceptionWrite,
) -> Result<(), Stopped> {
    let next_depth = depth.saturating_add(1);
    if next_depth > limits.max_depth {
        writer.write_text(DEPTH_TRUNCATED_MARKER)?;
        return writer.write_text("\n");
    }
    render_exception(payload, next_depth, limits, writer)
}

/// What follows the retained frames of a traceback or stack rendering.
enum FrameTail<'a> {
    /// The exception header line follows the frames.
    Exception(&'a ExceptionPayload),
    /// The standalone stack summary follows the frames.
    Stack,
}

/// The structural parts of a traceback or stack rendering.
struct FramedPayload<'a> {
    /// The header line that introduces the frames.
    header: &'a str,
    /// Frames ordered outermost first.
    frames: &'a [StackFrame],
    /// Omissions that occurred before the frames.
    truncation: Option<&'a PayloadTruncation>,
    /// What follows the retained frames.
    tail: FrameTail<'a>,
}

impl FramedPayload<'_> {
    /// Render the header, omitted frames, retained frames, and tail.
    fn render(&self, writer: &mut dyn ExceptionWrite) -> Result<(), Stopped> {
        writer.write_text(self.header)?;
        write_frame_omission(writer, self.truncation)?;
        for frame in self.frames {
            render_frame(frame, writer)?;
        }
        match self.tail {
            FrameTail::Exception(payload) => render_exception_header(payload, writer),
            FrameTail::Stack => writer.write_text(&format_exception_summary(self.truncation)),
        }
    }
}

/// Render the exception header line (module, type, and message).
fn render_exception_header(
    payload: &ExceptionPayload,
    writer: &mut dyn ExceptionWrite,
) -> Result<(), Stopped> {
    if let Some(module) = payload.module.as_ref() {
        writeln!(
            writer,
            "{}.{}: {}",
            module, payload.type_name, payload.message
        )
    } else {
        writeln!(writer, "{}: {}", payload.type_name, payload.message)
    }
}

/// Render exception notes as indented lines.
fn render_notes(notes: &[String], writer: &mut dyn ExceptionWrite) -> Result<(), Stopped> {
    for note in notes {
        writeln!(writer, "  {note}")?;
    }
    Ok(())
}

/// Render exception groups, mounting one member adapter per retained child.
fn render_exception_group(
    payload: &ExceptionPayload,
    depth: usize,
    limits: ExceptionFormatLimits,
    writer: &mut dyn ExceptionWrite,
) -> Result<(), Stopped> {
    let omitted = payload
        .truncation
        .map_or(0, |marker| marker.exceptions_omitted);
    let is_lower_bound = payload
        .truncation
        .is_some_and(|marker| marker.exceptions_omitted_is_lower_bound);
    if payload.exceptions.is_empty() && omitted == 0 {
        return Ok(());
    }

    writer.write_text("  |\n")?;
    let next_depth = depth.saturating_add(1);
    for (index, member) in payload.exceptions.iter().enumerate() {
        write!(writer, "  +---- [{}] ", index + 1)?;
        let mut member_writer = MemberWriter::new(&mut *writer);
        if next_depth > limits.max_depth {
            // The marker stands in for the member's whole rendering, so it
            // keeps the same prefix as the rendering's first line.
            member_writer.write_text(DEPTH_TRUNCATED_MARKER)?;
        } else {
            render_exception(member, next_depth, limits, &mut member_writer)?;
        }
        member_writer.finish()?;
    }
    write_group_omission(writer, omitted, is_lower_bound)?;
    Ok(())
}

/// Write the tail marker for group members that were dropped.
///
/// An unmeasured tail proves a minimum rather than a remainder, so the
/// qualifier is part of the marker whenever the count is a lower bound.
fn write_group_omission(
    writer: &mut dyn ExceptionWrite,
    omitted: u32,
    is_lower_bound: bool,
) -> Result<(), Stopped> {
    if omitted == 0 {
        return Ok(());
    }
    let qualifier = if is_lower_bound { "at least " } else { "" };
    writeln!(writer, "  ... and {qualifier}{omitted} more exceptions ...")
}

/// Render a standalone stack payload.
pub(super) fn render_stack(
    payload: &StackTracePayload,
    writer: &mut dyn ExceptionWrite,
) -> Result<(), Stopped> {
    FramedPayload {
        header: "Stack (most recent call last):\n",
        frames: &payload.frames,
        truncation: payload.truncation.as_ref(),
        tail: FrameTail::Stack,
    }
    .render(writer)
}

/// Render the frame-omission marker, if capture dropped frames.
fn write_frame_omission(
    writer: &mut dyn ExceptionWrite,
    truncation: Option<&PayloadTruncation>,
) -> Result<(), Stopped> {
    let mut marker = String::new();
    push_frame_omission(&mut marker, truncation);
    writer.write_text(&marker)
}

/// Render one stack frame, including its source line and column underline.
pub(super) fn render_frame(
    frame: &StackFrame,
    writer: &mut dyn ExceptionWrite,
) -> Result<(), Stopped> {
    writeln!(
        writer,
        "  File \"{}\", line {}, in {}",
        frame.filename, frame.lineno, frame.function
    )?;

    let Some(source) = frame.source_line.as_deref() else {
        return Ok(());
    };
    let trimmed = source.trim_start();
    let trimmed_end = trimmed.trim_end();
    if trimmed_end.is_empty() {
        return Ok(());
    }

    writeln!(writer, "    {trimmed_end}")?;
    let Some((col_start, underline_len)) =
        column_underline_span(source, trimmed, frame.colno, frame.end_colno)
    else {
        return Ok(());
    };
    writer.write_text("    ")?;
    writer.write_repeated(b' ', col_start)?;
    writer.write_repeated(b'^', underline_len)?;
    writer.write_text("\n")
}

/// Compute the indentation and width of a Python 3.11+ column underline.
///
/// `trimmed_source` is `source.trim_start()`, so the difference in byte length
/// is the indentation the underline must account for. A span that ends before
/// it starts still gets one caret, matching Python's marker for a zero-width
/// range.
fn column_underline_span(
    source: &str,
    trimmed_source: &str,
    colno: Option<u32>,
    end_colno: Option<u32>,
) -> Option<(usize, usize)> {
    let (colno, end_colno) = colno.zip(end_colno)?;

    let leading_trimmed = source.len() - trimmed_source.len();
    let col_start = (colno.saturating_sub(1) as usize).saturating_sub(leading_trimmed);
    let col_end = (end_colno.saturating_sub(1) as usize).saturating_sub(leading_trimmed);
    let underline_len = col_end.saturating_sub(col_start).max(1);

    Some((col_start, underline_len))
}
