//! Generated properties for the bounded INI reader.
//!
//! The named `rstest` cases pin individual boundary values. These properties
//! cover the ranges between them: arbitrary limits and input lengths, checked
//! against the reader's byte and capacity bounds rather than one fixed size.

use super::super::{BoundedRead, read_bounded};

use proptest::prelude::*;
use std::io::Cursor;

proptest! {
    /// A source within the limit is returned unchanged with bounded capacity.
    #[test]
    fn input_within_the_limit_is_returned_unchanged(
        limit in 0usize..=4096,
        data in prop::collection::vec(any::<u8>(), 0..=4096),
    ) {
        prop_assume!(data.len() <= limit);
        let outcome = read_bounded(Cursor::new(data.clone()), limit).expect("in-memory read");
        match outcome {
            BoundedRead::Complete(bytes) => {
                prop_assert_eq!(bytes.as_slice(), data.as_slice());
                prop_assert!(
                    bytes.capacity() <= limit + 1,
                    "capacity {} exceeded the {}-byte budget",
                    bytes.capacity(),
                    limit + 1
                );
            }
            BoundedRead::TooLarge => {
                prop_assert!(false, "input within the limit reported TooLarge");
            }
        }
    }

    /// A source past the limit is reported as too large.
    #[test]
    fn input_past_the_limit_is_rejected(limit in 0usize..=4096, extra in 1usize..=4096) {
        let data = vec![b'a'; limit + extra];
        let outcome = read_bounded(Cursor::new(data), limit).expect("in-memory read");
        prop_assert_eq!(outcome, BoundedRead::TooLarge);
    }
}
