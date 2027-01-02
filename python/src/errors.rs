//! The errors of the crate as the exceptions that the package documents.

use pyo3::exceptions::{PyKeyError, PyOSError, PyRuntimeError, PyUnicodeDecodeError, PyValueError};
use pyo3::prelude::*;
use session_recorder::OklError;
use std::io;
use std::path::Path;

/// For a value that is not as the format wants it. `KeyError` has the undeclared
/// type alone, for a caller who looks at it.
pub fn of_value(error: OklError) -> PyErr {
    match error {
        OklError::UnknownType(name) => PyKeyError::new_err(name),
        OklError::Io(e) => of_io(&e, None),
        OklError::Header(message) => PyValueError::new_err(quoted(&of_header(&message))),
        OklError::Record(message) => PyValueError::new_err(quoted(&message)),
        other => PyValueError::new_err(quoted(&other.to_string())),
    }
}

/// What is wrong with a header, in the words of the Python implementation where
/// it has the same message: programs show it, or compare it.
fn of_header(message: &str) -> String {
    if message.starts_with("expected ") || message.starts_with("malformed codebook field") {
        message.to_string()
    } else if message.starts_with("missing required keys") {
        format!("OKL v1 header {message}")
    } else {
        format!("OKL v1 header: {message}")
    }
}

/// For reading the file at `path`.
pub fn of_reading(py: Python<'_>, path: &Path, error: OklError) -> PyErr {
    match error {
        OklError::UnknownType(name) => PyKeyError::new_err(quoted(&format!(
            "unknown event type {name:?} (not declared in codebook)"
        ))),
        OklError::Io(e) if e.kind() == io::ErrorKind::InvalidData => not_utf8(py, path, &e),
        OklError::Io(e) => of_io(&e, Some(path)),
        other => of_value(other),
    }
}

/// For writing the file at `path`.
pub fn of_writing(py: Python<'_>, path: &Path, error: OklError) -> PyErr {
    match error {
        // A sink that takes nothing any more, not a pipe: that has an OS error.
        OklError::Io(e) if e.kind() == io::ErrorKind::BrokenPipe && e.raw_os_error().is_none() => {
            PyRuntimeError::new_err(e.to_string())
        }
        OklError::Io(e) => of_io(&e, Some(path)),
        OklError::Unwritten { path, lines, error } => {
            let lines = match lines {
                1 => "1 line was".to_string(),
                n => format!("{n} lines were"),
            };
            let text = format!("{}; {lines} not written", os_text(&error));
            let raised = os_error(error.raw_os_error(), text, Some(&path));
            raised.set_cause(py, Some(of_io(&error, None)));
            raised
        }
        other => of_value(other),
    }
}

/// `OSError` makes the class for the error number, such as `FileNotFoundError`.
pub fn of_io(error: &io::Error, path: Option<&Path>) -> PyErr {
    os_error(error.raw_os_error(), os_text(error), path)
}

fn os_error(code: Option<i32>, text: String, path: Option<&Path>) -> PyErr {
    let path = path.map(|p| p.as_os_str().to_os_string());
    match code {
        // There the code is one of Windows; Python finds the `errno` for it.
        Some(code) if cfg!(windows) => PyOSError::new_err((0, text, path, code)),
        code => PyOSError::new_err((code, text, path)),
    }
}

/// The text of the system without the number that Rust puts after it.
fn os_text(error: &io::Error) -> String {
    let text = error.to_string();
    match error.raw_os_error() {
        Some(code) => text.replace(&format!(" (os error {code})"), ""),
        None => text,
    }
}

/// The exception that decoding the whole file gives, with the place in it.
fn not_utf8(py: Python<'_>, path: &Path, error: &io::Error) -> PyErr {
    let bytes = std::fs::read(path).unwrap_or_default();
    let Err(place) = std::str::from_utf8(&bytes) else {
        return PyValueError::new_err(error.to_string()); // the file has changed
    };
    match PyUnicodeDecodeError::new_utf8(py, &bytes, place) {
        Ok(error) => PyErr::from_value(error.into_any()),
        Err(error) => error,
    }
}

/// A message with its quoted parts and its list as Python writes them.
fn quoted(message: &str) -> String {
    let mut text = String::with_capacity(message.len());
    let mut chars = message.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => text.push('\''),
            '\\' => match chars.next() {
                Some('"') => text.push('"'),
                escaped => text.extend(Some(c).into_iter().chain(escaped)),
            },
            _ => text.push(c),
        }
    }
    match text.split_once("missing required keys: ") {
        Some((before, keys)) => format!(
            "{before}missing required keys: ['{}']",
            keys.replace(", ", "', '")
        ),
        None => text,
    }
}
