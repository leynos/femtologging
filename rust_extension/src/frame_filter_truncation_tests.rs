//! Tests that frame filtering preserves capture truncation markers.
//!
//! Filtering changes which frames a consumer sees; it cannot undo an omission
//! made during capture. These tests pin the pass-through so a future rewrite of
//! the payload cloning cannot quietly erase the marker.

use super::test_helpers::{TestFilterOptions, filter_frames_with_defaults};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use serial_test::serial;

/// Build a frame dict.
fn frame<'py>(py: Python<'py>, filename: &str) -> PyResult<Bound<'py, PyDict>> {
    let frame = PyDict::new(py);
    frame.set_item("filename", filename)?;
    frame.set_item("lineno", 1u32)?;
    frame.set_item("function", "work")?;
    Ok(frame)
}

/// Build a truncation marker dict.
fn truncation<'py>(
    py: Python<'py>,
    frames_omitted: u32,
    cause_omitted: bool,
) -> PyResult<Bound<'py, PyDict>> {
    let marker = PyDict::new(py);
    marker.set_item("frames_omitted", frames_omitted)?;
    if cause_omitted {
        marker.set_item("cause_omitted", true)?;
    }
    Ok(marker)
}

/// Return the `frames_omitted` count carried by `payload["truncation"]`.
fn frames_omitted(payload: &Bound<'_, PyDict>) -> PyResult<u32> {
    payload
        .get_item("truncation")?
        .expect("truncation key should survive filtering")
        .cast::<PyDict>()?
        .get_item("frames_omitted")?
        .expect("frames_omitted should survive filtering")
        .extract()
}

#[test]
#[serial]
fn stack_payload_preserves_truncation_marker() -> PyResult<()> {
    Python::attach(|py| {
        let frames = PyList::empty(py);
        frames.append(frame(py, "app.py")?)?;
        frames.append(frame(py, "lib.py")?)?;
        let payload = PyDict::new(py);
        payload.set_item("schema_version", 1u16)?;
        payload.set_item("frames", frames)?;
        payload.set_item("truncation", truncation(py, 7, false)?)?;

        let result = filter_frames_with_defaults(
            py,
            &payload,
            TestFilterOptions {
                max_depth: Some(1),
                ..TestFilterOptions::default()
            },
        )?;
        let result = result.cast_bound::<PyDict>(py)?;

        assert_eq!(frames_omitted(result)?, 7);
        assert_eq!(
            result
                .get_item("frames")?
                .expect("one frame should be retained")
                .cast::<PyList>()?
                .len(),
            1
        );
        Ok(())
    })
}

/// Build a two-frame list for a nested payload.
fn two_frames<'py>(py: Python<'py>, prefix: &str) -> PyResult<Bound<'py, PyList>> {
    let frames = PyList::empty(py);
    frames.append(frame(py, &format!("{prefix}_app.py"))?)?;
    frames.append(frame(py, &format!("{prefix}_lib.py"))?)?;
    Ok(frames)
}

/// Return the number of frames retained in `payload`.
fn frame_count(payload: &Bound<'_, PyDict>) -> PyResult<usize> {
    Ok(payload
        .get_item("frames")?
        .expect("filtered payload should still carry frames")
        .cast::<PyList>()?
        .len())
}

/// The identifying text and marker counts of one nested payload.
struct NestedCase<'a> {
    /// Exception type name the payload reports.
    type_name: &'a str,
    /// Message the payload reports.
    message: &'a str,
    /// Frame count the payload's marker reports as omitted.
    frames_omitted: u32,
    /// Filename prefix for the payload's two frames.
    prefix: &'a str,
}

/// Build a nested exception payload with two frames and its own marker.
///
/// Two frames guarantee the depth ceiling has something to remove; otherwise
/// the test would pass even if the filter left nested payloads untouched.
fn nested_exception<'py>(py: Python<'py>, case: NestedCase<'_>) -> PyResult<Bound<'py, PyDict>> {
    let payload = PyDict::new(py);
    payload.set_item("schema_version", 1u16)?;
    payload.set_item("type_name", case.type_name)?;
    payload.set_item("message", case.message)?;
    payload.set_item("truncation", truncation(py, case.frames_omitted, false)?)?;
    payload.set_item("frames", two_frames(py, case.prefix)?)?;
    Ok(payload)
}

/// Return the nested payload stored under `key`.
fn nested<'py>(payload: &Bound<'py, PyDict>, key: &str) -> PyResult<Bound<'py, PyDict>> {
    Ok(payload
        .get_item(key)?
        .expect("nested payload should survive")
        .cast::<PyDict>()?
        .clone())
}

/// Assert one filtered nested payload kept its marker and a single frame.
fn assert_filtered(payload: &Bound<'_, PyDict>, omitted: u32, reason: &str) -> PyResult<()> {
    assert_eq!(frames_omitted(payload)?, omitted);
    assert_eq!(frame_count(payload)?, 1, "{reason}");
    Ok(())
}

/// Build the group payload whose cause, context and member are all nested.
///
/// Each nested payload carries its own marker count so the test can tell a
/// preserved marker from a copied one.
fn nested_group_payload(py: Python<'_>) -> PyResult<Bound<'_, PyDict>> {
    let frames = PyList::empty(py);
    frames.append(frame(py, "app.py")?)?;

    let payload = PyDict::new(py);
    payload.set_item("schema_version", 1u16)?;
    payload.set_item("type_name", "ExceptionGroup")?;
    payload.set_item("message", "several")?;
    payload.set_item("frames", frames)?;
    payload.set_item("truncation", truncation(py, 3, true)?)?;
    payload.set_item(
        "cause",
        nested_exception(
            py,
            NestedCase {
                type_name: "OSError",
                message: "root",
                frames_omitted: 2,
                prefix: "cause",
            },
        )?,
    )?;
    payload.set_item(
        "context",
        nested_exception(
            py,
            NestedCase {
                type_name: "RuntimeError",
                message: "handled",
                frames_omitted: 4,
                prefix: "context",
            },
        )?,
    )?;
    let members = PyList::empty(py);
    members.append(nested_exception(
        py,
        NestedCase {
            type_name: "ValueError",
            message: "member",
            frames_omitted: 1,
            prefix: "member",
        },
    )?)?;
    payload.set_item("exceptions", members)?;
    Ok(payload)
}

#[test]
#[serial]
fn exception_payload_preserves_markers_at_every_level() -> PyResult<()> {
    Python::attach(|py| {
        let payload = nested_group_payload(py)?;

        let result = filter_frames_with_defaults(
            py,
            &payload,
            TestFilterOptions {
                max_depth: Some(1),
                ..TestFilterOptions::default()
            },
        )?;
        let result = result.cast_bound::<PyDict>(py)?;

        assert_eq!(frames_omitted(result)?, 3);
        let cause_omitted: bool = result
            .get_item("truncation")?
            .expect("root marker should survive")
            .cast::<PyDict>()?
            .get_item("cause_omitted")?
            .expect("cause_omitted should survive")
            .extract()?;
        assert!(cause_omitted, "cause_omitted flag should survive");

        assert_filtered(&nested(result, "cause")?, 2, "the cause should be filtered")?;
        assert_filtered(
            &nested(result, "context")?,
            4,
            "the context should be filtered",
        )?;
        let member = result
            .get_item("exceptions")?
            .expect("group members should survive")
            .cast::<PyList>()?
            .get_item(0)?
            .cast::<PyDict>()?
            .clone();
        assert_filtered(&member, 1, "the member should be filtered")?;
        Ok(())
    })
}

#[test]
#[serial]
fn marker_survives_removal_of_all_frames() -> PyResult<()> {
    Python::attach(|py| {
        let frames = PyList::empty(py);
        frames.append(frame(py, "app.py")?)?;
        let payload = PyDict::new(py);
        payload.set_item("schema_version", 1u16)?;
        payload.set_item("frames", frames)?;
        payload.set_item("truncation", truncation(py, 9, false)?)?;

        let result = filter_frames_with_defaults(
            py,
            &payload,
            TestFilterOptions {
                max_depth: Some(0),
                ..TestFilterOptions::default()
            },
        )?;
        let result = result.cast_bound::<PyDict>(py)?;

        assert!(
            result.get_item("frames")?.is_none(),
            "an emptied frames key is removed, matching serde"
        );
        assert_eq!(frames_omitted(result)?, 9);
        Ok(())
    })
}
