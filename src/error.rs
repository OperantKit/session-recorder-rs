use std::fmt;
use std::io;
use std::path::PathBuf;

/// What can go wrong while writing or reading an OKL v1 log.
#[derive(Debug)]
#[non_exhaustive]
pub enum OklError {
    /// The header is malformed, incomplete, missing or written twice.
    Header(String),
    /// A body line, or a value to be written to one, does not fit its type.
    Record(String),
    /// A body line uses an event type that the codebook does not declare.
    UnknownType(String),
    /// A [`SessionLog`](crate::SessionLog) is not as
    /// [`read_log`](crate::read_log) or [`read_str`](crate::read_str) made it.
    Log(String),
    /// A MED-PC data file, or a value in it, is not as
    /// [`medpc`](crate::medpc) can read or convert it.
    MedPc(String),
    /// The file could not be read or written.
    Io(io::Error),
    /// Some lines are not in the file; see
    /// [`BackgroundOklSink::close`](crate::BackgroundOklSink::close).
    Unwritten {
        /// The file.
        path: PathBuf,
        /// How many lines are missing at its end, in part or in full.
        lines: usize,
        /// Why the last attempt to write them failed.
        error: io::Error,
    },
}

impl fmt::Display for OklError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OklError::Header(m) => write!(f, "OKL v1 header: {m}"),
            OklError::Record(m) => write!(f, "OKL v1 record: {m}"),
            OklError::UnknownType(t) => {
                write!(f, "unknown event type {t:?} (not declared in the codebook)")
            }
            OklError::Log(m) => write!(f, "the log was not made by read_log or read_str: {m}"),
            OklError::MedPc(m) => write!(f, "MED-PC data: {m}"),
            OklError::Io(e) => write!(f, "{e}"),
            OklError::Unwritten { path, lines, error } => {
                let lines = match lines {
                    1 => "1 line was".to_string(),
                    n => format!("{n} lines were"),
                };
                write!(f, "{}: {error}; {lines} not written", path.display())
            }
        }
    }
}

impl std::error::Error for OklError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            OklError::Io(e) | OklError::Unwritten { error: e, .. } => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for OklError {
    fn from(e: io::Error) -> Self {
        OklError::Io(e)
    }
}
