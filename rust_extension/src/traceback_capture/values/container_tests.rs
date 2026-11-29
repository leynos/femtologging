//! Container rendering at the item, depth and byte ceilings.

use pyo3::types::{PyDict, PyFrozenSet, PyList, PySet, PyTuple};
use rstest::rstest;

use super::*;

/// Assert that a rendering fits `limit` and was cut by the byte ceiling.
fn assert_bounded(rendered: &BoundedText, limit: usize) {
    assert!(
        rendered.text.len() <= limit,
        "the summary must respect the ceiling: {:?}",
        rendered.text
    );
    assert!(rendered.clipped, "the byte ceiling caused the cut");
}

#[test]
fn a_marker_separator_fits_inside_the_ceiling() {
    Python::attach(|py| {
        let list = PyList::new(py, ["12345", "6"]).expect("list should build");
        let rendered = render(list.as_any(), 8, 0).expect("a list should render");

        assert_bounded(&rendered, 8);
    });
}

#[test]
fn a_complete_container_is_not_reported_as_clipped() {
    Python::attach(|py| {
        let list = PyList::new(py, [1, 2]).expect("list should build");
        let rendered = render(list.as_any(), 32, 0).expect("a list should render");

        assert_eq!(rendered.text, "[1, 2]");
        assert!(!rendered.truncated);
        assert!(!rendered.clipped);
    });
}

#[test]
fn a_small_complete_container_fits_before_the_marker_is_reserved() {
    Python::attach(|py| {
        let list = PyList::new(py, [1]).expect("list should build");
        let rendered = render(list.as_any(), 7, 0).expect("a list should render");

        assert_eq!(rendered.text, "[1]");
        assert!(!rendered.truncated);
    });
}

#[test]
fn a_tiny_ceiling_still_bounds_the_marker() {
    Python::attach(|py| {
        let list = PyList::new(py, [123456]).expect("list should build");
        let rendered = render(list.as_any(), 5, 0).expect("a list should render");

        assert_bounded(&rendered, 5);
    });
}

#[test]
fn singleton_tuples_and_empty_sets_keep_their_forms() {
    Python::attach(|py| {
        let tuple = PyTuple::new(py, [1]).expect("tuple should build");
        assert_eq!(render(tuple.as_any(), 16, 0).unwrap().text, "(1,)");

        let set = PySet::empty(py).expect("set should build");
        assert_eq!(render(set.as_any(), 16, 0).unwrap().text, "set()");

        let frozen = PyFrozenSet::empty(py).expect("frozenset should build");
        assert_eq!(render(frozen.as_any(), 16, 0).unwrap().text, "frozenset()");
    });
}

#[test]
fn a_set_subclass_keeps_its_type_wrapper() {
    Python::attach(|py| {
        let value = py
            .eval(c"type('Tags', (set,), {})({1})", None, None)
            .expect("set subclass should build");
        let rendered = render(&value, 32, 0).expect("a set subclass should render");

        assert_eq!(rendered.text, "Tags({1})");
        assert!(!rendered.truncated);
    });
}

#[rstest]
#[case::marker_only(&[123456i64], 5, "(...)")]
#[case::retained_prefix(&[1i64, 234567890], 10, "(1, ...)")]
fn a_shortened_tuple_keeps_what_fits(
    #[case] items: &[i64],
    #[case] limit: usize,
    #[case] expected: &str,
) {
    Python::attach(|py| {
        let tuple = PyTuple::new(py, items).expect("tuple should build");
        let rendered = render(tuple.as_any(), limit, 0).expect("a tuple should render");

        assert_eq!(rendered.text, expected, "the tuple keeps what fits");
        assert!(rendered.truncated);
        assert!(rendered.clipped);
    });
}

#[test]
fn a_singleton_tuple_reserves_its_trailing_comma() {
    Python::attach(|py| {
        let tuple = PyTuple::new(py, [1]).expect("tuple should build");

        let complete = render(tuple.as_any(), 4, 0).expect("a tuple should render");
        assert_eq!(complete.text, "(1,)", "a four-byte ceiling fits the comma");
        assert!(!complete.truncated);

        let tight = render(tuple.as_any(), 3, 0).expect("a tuple should render");
        assert!(
            tight.text.len() <= 3,
            "the comma reservation must keep the rendering inside the ceiling: {:?}",
            tight.text
        );
        assert!(tight.truncated, "a cut rendering must say so");
    });
}

#[test]
fn a_failing_entry_marks_the_container_as_shortened() {
    Python::attach(|py| {
        let globals = PyDict::new(py);
        py.run(
            c"
class BadRepr:
    def __repr__(self):
        raise RuntimeError('no repr')

value = [1, BadRepr(), 3]
",
            Some(&globals),
            None,
        )
        .expect("script should run");
        let value = globals
            .get_item("value")
            .expect("lookup should succeed")
            .expect("value should be defined");
        let rendered = render(&value, 64, 0).expect("a list should render");

        assert_eq!(
            rendered.text, "[1, ...]",
            "the entries after the failure must not read as complete"
        );
        assert!(rendered.truncated, "a missing entry shortens the body");
        assert!(rendered.failed, "the failed conversion is still reported");
    });
}

#[test]
fn a_cut_dictionary_value_marks_the_container_as_clipped() {
    Python::attach(|py| {
        let value = py
            .eval(c"{'k': [12345678, 1]}", None, None)
            .expect("dict should build");
        let rendered = render(&value, 19, 0).expect("a dict should render");

        assert!(
            rendered.clipped,
            "a nested byte cut must reach the outer container: {:?}",
            rendered.text
        );
    });
}
