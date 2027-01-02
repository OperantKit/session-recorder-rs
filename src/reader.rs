use crate::error::OklError;
use crate::events::{SessionEvent, SessionMeta, Value};
use crate::format::{
    self, framed_lines, materialise, parse_event_line, parse_header, Codebook, ParsedHeader,
    ParsedRecord, PhaseContext,
};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::Path;

/// What to do with a line whose type the file's codebook does not declare.
/// Nothing is printed; [`read_log`] and [`read_str`] list skipped types in
/// [`SessionLog::unknown_types`], and [`Records`] in [`Records::unknown_types`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnUnknown {
    /// Skip the line.
    Skip,
    /// Stop with [`OklError::UnknownType`]: the file is invalid.
    #[default]
    Error,
}

/// Which end of a phase a [`PhaseMarker`] stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhaseKind {
    /// The start.
    Enter,
    /// The end.
    Exit,
}

/// The start or end of a phase.
#[derive(Clone, Debug)]
pub struct PhaseMarker {
    /// Start or end.
    pub kind: PhaseKind,
    /// Session time.
    pub timestamp: f64,
    /// Phase label.
    pub label: String,
    /// Context; empty for the end of a phase.
    pub context: PhaseContext,
    /// What ended the phase; `None` for its start and where the log does not
    /// say.
    pub ended_by: Option<String>,
    /// Number of [`SessionLog::raw_records`] before the marker in the file. Set
    /// by [`read_log`] and [`read_str`]; not part of equality.
    pub position: Option<usize>,
}

impl PartialEq for PhaseMarker {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.timestamp == other.timestamp
            && self.label == other.label
            && self.context == other.context
            && self.ended_by == other.ended_by
    }
}

/// Everything read from a log.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionLog {
    /// The header.
    pub meta: SessionMeta,
    /// The file's own event declarations.
    pub codebook: Codebook,
    /// Session events in file order.
    pub events: Vec<SessionEvent>,
    /// Every line except phase markers, in file order: the lines behind
    /// `events`, stimulus presentations and extension types.
    pub raw_records: Vec<ParsedRecord>,
    /// Phase markers in file order.
    pub phase_markers: Vec<PhaseMarker>,
    /// Types that were skipped.
    pub unknown_types: BTreeSet<String>,
    /// Top-level header keys the format does not define; their values are in
    /// `meta.metadata`.
    pub unknown_keys: Vec<String>,
}

/// Read a log from a file. A file that is missing, empty or blank is an
/// empty log.
pub fn read_log(path: impl AsRef<Path>, on_unknown: OnUnknown) -> Result<SessionLog, OklError> {
    let bytes = match std::fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        other => other?,
    };
    // An interrupted write can stop inside a character, so the incomplete last
    // line is cut off before the bytes are decoded.
    let end = bytes
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(0, |last| last + 1);
    let (complete, torn) = bytes.split_at(end);
    let text = std::str::from_utf8(complete)
        .map_err(|e| OklError::Io(io::Error::new(io::ErrorKind::InvalidData, e)))?;
    if text.trim().is_empty() && !torn.trim_ascii().is_empty() {
        return Err(OklError::Header("unexpected EOF".to_string()));
    }
    read_str(text, on_unknown)
}

/// Read a log from text. Blank text is an empty log.
pub fn read_str(text: &str, on_unknown: OnUnknown) -> Result<SessionLog, OklError> {
    let mut log = SessionLog {
        meta: SessionMeta::new("", "", 0.0),
        codebook: Codebook::default(),
        events: Vec::new(),
        raw_records: Vec::new(),
        phase_markers: Vec::new(),
        unknown_types: BTreeSet::new(),
        unknown_keys: Vec::new(),
    };
    if text.trim().is_empty() {
        return Ok(log);
    }
    let lines = framed_lines(text);
    let (header, consumed) = parse_header(&lines)?;
    log.meta = header.session_meta();
    for line in &lines[consumed..] {
        if line.trim().is_empty() {
            continue;
        }
        let record = match parse_event_line(line, &header.codebook) {
            Err(OklError::UnknownType(name)) if on_unknown == OnUnknown::Skip => {
                log.unknown_types.insert(name);
                continue;
            }
            other => other?,
        };
        let position = log.raw_records.len();
        match record.type_name.as_str() {
            format::PHASE_ENTER => {
                let marker = phase_marker(PhaseKind::Enter, &record, position)?;
                log.phase_markers.push(marker);
            }
            format::PHASE_EXIT => {
                let marker = phase_marker(PhaseKind::Exit, &record, position)?;
                log.phase_markers.push(marker);
            }
            type_name => {
                if has_session_event(type_name) {
                    log.events.push(materialise(&record)?);
                }
                log.raw_records.push(record);
            }
        }
    }
    log.codebook = header.codebook;
    log.unknown_keys = header.unknown_keys;
    Ok(log)
}

/// Whether records of this type appear in [`SessionLog::events`].
pub(crate) fn has_session_event(type_name: &str) -> bool {
    matches!(
        type_name,
        format::RESPONSE
            | format::REINFORCER_START
            | format::REINFORCER_END
            | format::STATE_CHANGE
            | format::COMPONENT_CHANGE
    )
}

fn phase_marker(
    kind: PhaseKind,
    record: &ParsedRecord,
    position: usize,
) -> Result<PhaseMarker, OklError> {
    let text = |name: &str| match record.get(name) {
        Some(Value::Str(s)) => Some(s.clone()),
        _ => None,
    };
    let label = text("label").ok_or_else(|| {
        OklError::Record(format!(
            "event {:?}: field \"label\" is missing or has the wrong type",
            record.type_name
        ))
    })?;
    let context = match kind {
        PhaseKind::Enter => PhaseContext {
            name: text("name"),
            time: text("time"),
            location: text("location"),
            cue: text("cue"),
        },
        PhaseKind::Exit => PhaseContext::default(),
    };
    let ended_by = match kind {
        PhaseKind::Enter => None,
        PhaseKind::Exit => text("ended_by"),
    };
    Ok(PhaseMarker {
        kind,
        timestamp: record.timestamp,
        label,
        context,
        ended_by,
        position: Some(position),
    })
}

/// Read a log from a file one record at a time, without holding the whole file
/// in memory.
///
/// A file that is missing or whose header is broken is an error here; a broken
/// line is an error when it is reached. An empty or blank file has no records.
///
/// ```no_run
/// use session_recorder::{iter_records, OnUnknown};
///
/// # fn main() -> Result<(), session_recorder::OklError> {
/// for record in iter_records("session.txt", OnUnknown::Error)? {
///     let record = record?;
///     println!("{} {}", record.timestamp, record.type_name);
/// }
/// # Ok(())
/// # }
/// ```
pub fn iter_records(
    path: impl AsRef<Path>,
    on_unknown: OnUnknown,
) -> Result<Records<BufReader<File>>, OklError> {
    Records::new(BufReader::new(File::open(path)?), on_unknown)
}

/// The records of a log in file order, phase markers included, each read when
/// it is asked for. Nothing follows an error.
///
/// A last line that has no line end is the trace of an interrupted write and is
/// dropped.
#[derive(Debug)]
pub struct Records<R> {
    reader: R,
    codebook: Codebook,
    unknown_keys: Vec<String>,
    unknown_types: BTreeSet<String>,
    on_unknown: OnUnknown,
    done: bool,
}

impl<R: BufRead> Records<R> {
    /// Read the header; the records are then read by iterating.
    pub fn new(mut reader: R, on_unknown: OnUnknown) -> Result<Self, OklError> {
        let header = read_header(&mut reader)?;
        let done = header.is_none();
        let (codebook, unknown_keys) = header
            .map(|h| (h.codebook, h.unknown_keys))
            .unwrap_or_default();
        Ok(Records {
            reader,
            codebook,
            unknown_keys,
            unknown_types: BTreeSet::new(),
            on_unknown,
            done,
        })
    }

    /// Top-level header keys the format does not define; see
    /// [`SessionLog::unknown_keys`].
    pub fn unknown_keys(&self) -> &[String] {
        &self.unknown_keys
    }

    /// The types of the lines skipped so far.
    pub fn unknown_types(&self) -> &BTreeSet<String> {
        &self.unknown_types
    }

    fn read_record(&mut self) -> Result<Option<ParsedRecord>, OklError> {
        while let Some(line) = read_line(&mut self.reader)? {
            if line.trim().is_empty() {
                continue;
            }
            match parse_event_line(&line, &self.codebook) {
                Err(OklError::UnknownType(name)) if self.on_unknown == OnUnknown::Skip => {
                    self.unknown_types.insert(name);
                }
                record => return record.map(Some),
            }
        }
        Ok(None)
    }
}

impl<R: BufRead> Iterator for Records<R> {
    type Item = Result<ParsedRecord, OklError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let record = self.read_record().transpose();
        self.done = !matches!(record, Some(Ok(_)));
        record
    }
}

/// The next complete line without its line end, as [`framed_lines`] gives it.
fn read_line(reader: &mut impl BufRead) -> Result<Option<String>, OklError> {
    let mut line = Vec::new();
    reader.read_until(b'\n', &mut line)?;
    if line.pop() != Some(b'\n') {
        return Ok(None);
    }
    let mut line = String::from_utf8(line)
        .map_err(|e| OklError::Io(io::Error::new(io::ErrorKind::InvalidData, e)))?;
    line.truncate(line.trim_end_matches('\r').len());
    Ok(Some(line))
}

/// Read up to the end of the header; `None` for a log without any.
fn read_header(reader: &mut impl BufRead) -> Result<Option<ParsedHeader>, OklError> {
    let Some(first) = read_line(reader)? else {
        return Ok(None);
    };
    if first.trim().is_empty() && rest_is_blank(reader)? {
        return Ok(None);
    }
    let mut lines = vec![first];
    if lines[0] == format::MAGIC {
        while let Some(line) = read_line(reader)? {
            // A line that cannot be in a header is left to `parse_header`.
            let last = line == format::HEADER_TERMINATOR || !line.starts_with('#');
            lines.push(line);
            if last {
                break;
            }
        }
    }
    parse_header(&lines).map(|(header, _)| Some(header))
}

/// Whether only blanks follow. Stops at the first line that has anything else.
fn rest_is_blank(reader: &mut impl BufRead) -> Result<bool, OklError> {
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line)? > 0 {
        if !String::from_utf8_lossy(&line).trim().is_empty() {
            return Ok(false);
        }
        line.clear();
    }
    Ok(true)
}
