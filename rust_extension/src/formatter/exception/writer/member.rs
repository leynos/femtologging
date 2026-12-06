//! The group-member adapter that applies line prefixes as bytes flow past.
//!
//! Every line receives the prefix, including the first. The adapter holds a
//! carriage return across fragments so split CRLF pairs are handled exactly as
//! `str::lines()` handles them. It scans the input in bounded chunks, so once
//! the sink's budget stops the output an enclosing adapter stops without
//! scanning the remaining suffix of the message. Each enclosing adapter still
//! scans the chunks it receives while the sink accepts them.

use super::{ExceptionWrite, Stopped};

/// Prefix applied to every line of an exception-group member after the first.
///
/// The first line follows the `+---- [N] ` slot marker on the same line, so it
/// must not receive this prefix.
pub(in crate::formatter::exception) const MEMBER_PREFIX: &str = "  |     ";

/// Number of bytes scanned and forwarded by one member-adapter chunk.
///
/// A long newline-free message is offered to the destination in chunks of this
/// size, so once the sink's budget stops the output, an enclosing adapter stops
/// without scanning the message's remaining suffix.
pub(in crate::formatter::exception) const CONTENT_CHUNK_BYTES: usize = 1_024;

/// A group-member adapter that prefixes every line of a member's rendering.
///
/// The adapter copies `str::lines` semantics one fragment at a time: a carriage
/// return is held until the next fragment decides whether it begins a CRLF
/// terminator (and is dropped) or is ordinary content, and other Unicode line
/// separators are left untouched. Holding state across fragments matters
/// because formatted arguments and frame fields arrive in arbitrary chunks.
///
/// Every line receives the prefix, including the first. The first line follows
/// the `+---- [N] ` slot marker on the same physical line, so the result reads
/// `+---- [N]   |     <first line>`.
pub(in crate::formatter::exception) struct MemberWriter<'a> {
    /// The destination receiving this member's transformed output.
    parent: &'a mut dyn ExceptionWrite,
    /// Whether the next byte begins a line of this member's rendering.
    at_line_start: bool,
    /// A carriage return held until the next fragment resolves CRLF.
    pending_cr: bool,
    /// Test-only count of bytes scanned by this adapter.
    #[cfg(test)]
    scanned_bytes: usize,
}

impl<'a> MemberWriter<'a> {
    /// Wrap `parent` as the destination for one exception-group member.
    pub(in crate::formatter::exception) fn new(parent: &'a mut dyn ExceptionWrite) -> Self {
        Self {
            parent,
            at_line_start: true,
            pending_cr: false,
            #[cfg(test)]
            scanned_bytes: 0,
        }
    }

    /// Return the bytes scanned by this adapter, for the bounded-work regression.
    #[cfg(test)]
    pub(in crate::formatter::exception) fn scanned_bytes(&self) -> usize {
        self.scanned_bytes
    }

    /// Finish the member, terminating an unterminated final line.
    ///
    /// A held carriage return is content when the member ends, so it is flushed
    /// before the final line feed. A member that never wrote anything produces
    /// no output, and a member that already ended a line gains no extra line.
    ///
    /// # Errors
    ///
    /// Returns [`Stopped`] once the underlying byte budget is spent.
    pub(in crate::formatter::exception) fn finish(&mut self) -> Result<(), Stopped> {
        self.flush_held_cr()?;
        if !self.at_line_start {
            self.at_line_start = true;
            self.parent.write_text("\n")?;
        }
        Ok(())
    }

    /// Write ordinary content, resolving a carriage return held before it.
    ///
    /// An empty segment is left alone: it precedes a CR or LF terminator, and
    /// whether the held carriage return is content depends on that terminator.
    fn write_content(&mut self, text: &str) -> Result<(), Stopped> {
        if text.is_empty() {
            return Ok(());
        }
        self.flush_held_cr()?;
        self.write_content_fragment(text)
    }

    /// Flush a held carriage return as ordinary content.
    fn flush_held_cr(&mut self) -> Result<(), Stopped> {
        if self.pending_cr {
            self.pending_cr = false;
            self.write_content_fragment("\r")?;
        }
        Ok(())
    }

    /// Resolve a carriage return held from the previous fragment.
    ///
    /// A fragment that starts with LF completes a CRLF terminator, so the held
    /// carriage return is dropped and the rest of the fragment is returned.
    /// Any other fragment makes the carriage return ordinary content.
    fn resolve_pending_cr<'text>(&mut self, text: &'text str) -> Result<&'text str, Stopped> {
        if !self.pending_cr {
            return Ok(text);
        }
        if let Some(rest) = text.strip_prefix('\n') {
            self.pending_cr = false;
            self.write_newline()?;
            Ok(rest)
        } else {
            self.flush_held_cr()?;
            Ok(text)
        }
    }

    /// Write the content before a carriage return and hold the terminator.
    fn write_cr_boundary(&mut self, text: &str, start: usize, end: usize) -> Result<(), Stopped> {
        self.write_content(text.get(start..end).unwrap_or_default())?;
        self.flush_held_cr()?;
        self.pending_cr = true;
        Ok(())
    }

    /// Write the content before a line feed and end the line.
    fn write_lf_boundary(&mut self, text: &str, start: usize, end: usize) -> Result<(), Stopped> {
        self.write_content(text.get(start..end).unwrap_or_default())?;
        self.pending_cr = false;
        self.write_newline()
    }

    /// Write a non-empty content fragment with this level's line prefix.
    fn write_content_fragment(&mut self, text: &str) -> Result<(), Stopped> {
        debug_assert!(!text.is_empty(), "a content fragment carries bytes");
        if self.at_line_start {
            self.parent.write_text(MEMBER_PREFIX)?;
            self.at_line_start = false;
        }
        self.parent.write_text(text)
    }

    /// Write a line feed, prefixing an empty line that ends here.
    fn write_newline(&mut self) -> Result<(), Stopped> {
        if self.at_line_start {
            self.parent.write_text(MEMBER_PREFIX)?;
        }
        self.at_line_start = true;
        self.parent.write_text("\n")
    }

    /// Scan and forward one bounded chunk of a fragment.
    ///
    /// A carriage return held from the previous chunk is a CRLF terminator
    /// when this chunk starts with LF, and ordinary content otherwise.
    /// Consuming the LF here, rather than recursing, keeps a long run of line
    /// feeds from growing the call stack.
    fn write_chunk(&mut self, text: &str) -> Result<(), Stopped> {
        if text.is_empty() {
            return Ok(());
        }
        #[cfg(test)]
        {
            self.scanned_bytes += text.len();
        }

        let text = self.resolve_pending_cr(text)?;
        if text.is_empty() {
            return Ok(());
        }

        let mut start = 0;
        for (index, byte) in text.bytes().enumerate() {
            match byte {
                b'\r' => {
                    self.write_cr_boundary(text, start, index)?;
                    start = index + 1;
                }
                b'\n' => {
                    self.write_lf_boundary(text, start, index)?;
                    start = index + 1;
                }
                _ => {}
            }
        }
        self.write_content(text.get(start..).unwrap_or_default())
    }
}

impl ExceptionWrite for MemberWriter<'_> {
    fn write_text(&mut self, text: &str) -> Result<(), Stopped> {
        let mut remaining = text;
        while !remaining.is_empty() {
            let mut end = remaining.len().min(CONTENT_CHUNK_BYTES);
            while end < remaining.len() && !remaining.is_char_boundary(end) {
                end += 1;
            }
            self.write_chunk(remaining.get(..end).unwrap_or_default())?;
            remaining = remaining.get(end..).unwrap_or_default();
        }
        Ok(())
    }

    fn is_truncated(&self) -> bool {
        self.parent.is_truncated()
    }
}
