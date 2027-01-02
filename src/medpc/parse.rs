//! Reading the data files.
//!
//! Two of the four disk formats described in Appendix F of the MED-PC IV User's
//! Manual (Med Associates, DOC-010) are supported:
//!
//! - FORMAT 1, annotated: a `File:` line, a labelled header (`Start Date:` ...
//!   `MSN:`), simple variables as `X: value`, arrays as `X:` followed by rows
//!   `<index>: v v v`. Each session starts at `Start Date:`.
//! - FORMAT 4, stripped with variable identification, one value per line: 16
//!   header lines, the number of simple variables, the number of arrays, a `.3`
//!   marker, the 26 element counts for A..Z, then the values of A..Z in order.
//!
//! FORMAT 2 and 3 (stripped without identification) and the CONDENSED header
//! are refused: the letters of the variables cannot be recovered without the
//! MSN program.

use crate::error::OklError;
use crate::format::{parse_float, parse_int};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The disk format a session was read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MedPcFormat {
    /// FORMAT 1.
    Annotated,
    /// FORMAT 4.
    StrippedVarid,
}

impl MedPcFormat {
    /// The spelling used in the header of the log.
    pub fn name(self) -> &'static str {
        match self {
            MedPcFormat::Annotated => "annotated",
            MedPcFormat::StrippedVarid => "stripped-varid",
        }
    }
}

/// The header of a session as text; `None` for a line the file does not have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MedPcHeader {
    /// `File` (FORMAT 1 only).
    pub file: Option<String>,
    /// `Start Date`, as `M/D/YY`.
    pub start_date: Option<String>,
    /// `End Date`, as `M/D/YY`.
    pub end_date: Option<String>,
    /// `Subject`
    pub subject: Option<String>,
    /// `Experiment`
    pub experiment: Option<String>,
    /// `Group`
    pub group: Option<String>,
    /// `Box`
    pub box_id: Option<String>,
    /// `Start Time`, as `H:MM:SS`.
    pub start_time: Option<String>,
    /// `End Time`, as `H:MM:SS`.
    pub end_time: Option<String>,
    /// `MSN`, the name of the program (FORMAT 1 only).
    pub msn: Option<String>,
}

impl MedPcHeader {
    /// The field of a label of FORMAT 1.
    fn labelled(&mut self, label: &str) -> Option<&mut Option<String>> {
        Some(match label {
            "Start Date" => &mut self.start_date,
            "End Date" => &mut self.end_date,
            "Subject" => &mut self.subject,
            "Experiment" => &mut self.experiment,
            "Group" => &mut self.group,
            "Box" => &mut self.box_id,
            "Start Time" => &mut self.start_time,
            "End Time" => &mut self.end_time,
            "MSN" => &mut self.msn,
            _ => return None,
        })
    }
}

/// How many variables a file of FORMAT 4 says it has; 26 together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclaredCounts {
    /// Simple variables.
    pub scalars: i64,
    /// Arrays.
    pub arrays: i64,
}

/// One session read from a MED-PC data file.
///
/// The values are the text that MED-PC wrote. Event codes are usually packed
/// into the digits after the point (`3829.678` is tick 3829 with the code
/// `678`), and as floats `.1` and `.10` would be one code; see [`split_code`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MedPcSession {
    /// The disk format.
    pub format: MedPcFormat,
    /// The header.
    pub header: MedPcHeader,
    /// Simple variables by their letter.
    pub scalars: BTreeMap<char, String>,
    /// Arrays by their letter. In FORMAT 4 an array of one element cannot be
    /// told from a simple variable and is in `scalars`.
    pub arrays: BTreeMap<char, Vec<String>>,
    /// The file the session was read from.
    pub source: PathBuf,
    /// What the file says about its variables (FORMAT 4 only).
    pub declared: Option<DeclaredCounts>,
}

impl MedPcSession {
    fn new(format: MedPcFormat, source: &Path) -> Self {
        MedPcSession {
            format,
            header: MedPcHeader::default(),
            scalars: BTreeMap::new(),
            arrays: BTreeMap::new(),
            source: source.to_path_buf(),
            declared: None,
        }
    }
}

/// An error about a file, or with `:line` at the start of `message` about a
/// line of it.
pub(super) fn bad(source: &Path, message: impl std::fmt::Display) -> OklError {
    OklError::MedPc(format!("{}{message}", source.display()))
}

// Python takes four control characters more than Rust as white space. MED-PC
// writes none of them, but a file with one is to be read the same way.

pub(super) fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

pub(super) fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// Whether Python's `str.splitlines` ends a line at `c`.
fn is_line_end(c: char) -> bool {
    matches!(c, '\n'..='\r' | '\x1c'..='\x1e' | '\u{85}')
}

/// `float(text)` of Python.
pub(super) fn number(source: &Path, text: &str) -> Result<f64, OklError> {
    parse_float(strip(text)).ok_or_else(|| bad(source, format!(": not a number: {text:?}")))
}

/// `int(float(text))` of Python. What an `i64` does not hold becomes the
/// largest or smallest one, which is no possible count either.
pub(super) fn count(source: &Path, text: &str) -> Result<i64, OklError> {
    let value = number(source, text)?;
    if !value.is_finite() {
        return Err(bad(source, format!(": not a number: {text:?}")));
    }
    Ok(value as i64)
}

/// Split `"3829.678"` into `(3829, "678")`.
///
/// The code is the digits after the point as written; a value without a point
/// has the code `""`. A negative value is an error.
pub fn split_code(token: &str) -> Result<(i64, &str), OklError> {
    let text = strip(token);
    if text.starts_with('-') {
        return Err(OklError::MedPc(format!(
            "negative value cannot carry an event code: {token:?}"
        )));
    }
    let (whole, code) = text.split_once('.').unwrap_or((text, ""));
    let whole = if whole.is_empty() { "0" } else { whole };
    let tick = parse_int(strip(whole))
        .ok_or_else(|| OklError::MedPc(format!("not a number of at most 64 bits: {whole:?}")))?;
    Ok((tick, code))
}

/// Read every session of a MED-PC data file of FORMAT 1 or FORMAT 4.
pub fn read_medpc(path: impl AsRef<Path>) -> Result<Vec<MedPcSession>, OklError> {
    let source = path.as_ref();
    // MED-PC writes ASCII. As Latin-1, a stray byte is a character too.
    let text: String = std::fs::read(source)?.into_iter().map(char::from).collect();
    let text = text.replace("\r\n", "\n");
    let mut lines: Vec<&str> = text.split(is_line_end).collect();
    // What follows the last line end is a line only if there is something.
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let lines: Vec<&str> = lines.into_iter().map(strip).collect();
    let Some(first) = lines.iter().find(|line| !line.is_empty()) else {
        return Err(bad(source, ": empty MED-PC file"));
    };
    if first.starts_with("File:") || first.starts_with("Start Date:") {
        return parse_annotated(&lines, source);
    }
    if first.to_uppercase().starts_with("BOX:") {
        return Err(bad(source, ": CONDENSED MED-PC header is not supported"));
    }
    if parse_float(first).is_some() {
        return parse_stripped_varid(&lines, source);
    }
    Err(bad(
        source,
        format!(": not a recognised MED-PC data file (first line {first:?})"),
    ))
}

// ---------------------------------------------------------------------------
// FORMAT 1
// ---------------------------------------------------------------------------

/// The letter if `label` is that of a variable.
fn variable(label: &str) -> Option<char> {
    let mut chars = label.chars();
    let letter = chars.next().filter(char::is_ascii_uppercase);
    letter.filter(|_| chars.next().is_none())
}

fn parse_annotated(lines: &[&str], source: &Path) -> Result<Vec<MedPcSession>, OklError> {
    let new = || MedPcSession::new(MedPcFormat::Annotated, source);
    let mut sessions = Vec::new();
    let mut s = new();
    let mut file = None;
    // The array whose rows are being read.
    let mut current = None;
    for (line, number) in lines.iter().zip(1..) {
        if line.is_empty() || line.starts_with('\\') {
            continue;
        }
        let unexpected = || bad(source, format!(":{number}: unexpected line {line:?}"));
        let (label, value) = line.split_once(':').ok_or_else(unexpected)?;
        let value = strip(value);
        if label == "File" {
            file = Some(value.to_string());
            s.header.file.clone_from(&file);
            continue;
        }
        let started =
            s.header.start_date.is_some() || !s.scalars.is_empty() || !s.arrays.is_empty();
        if label == "Start Date" && started {
            sessions.push(std::mem::replace(&mut s, new()));
            s.header.file.clone_from(&file);
        }
        if let Some(field) = s.header.labelled(label) {
            *field = Some(value.to_string());
            current = None;
            continue;
        }
        if let Some(letter) = variable(label).filter(|_| !value.contains(is_space)) {
            if value.is_empty() {
                s.arrays.insert(letter, Vec::new());
                current = Some(letter);
            } else {
                s.scalars.insert(letter, value.to_string());
                current = None;
            }
            continue;
        }
        let is_index = !label.is_empty() && label.bytes().all(|b| b.is_ascii_digit());
        let Some(letter) = current.filter(|_| is_index) else {
            return Err(unexpected());
        };
        let values = s.arrays.entry(letter).or_default();
        if label.parse() != Ok(values.len()) {
            let expected = values.len();
            return Err(bad(
                source,
                format!(":{number}: array {letter} row starts at {label}, expected {expected}"),
            ));
        }
        let row = value.split(is_space).filter(|v| !v.is_empty());
        values.extend(row.map(str::to_string));
    }
    if s.header.start_date.is_none() {
        return Err(bad(source, ": no 'Start Date:' header found"));
    }
    sessions.push(s);
    Ok(sessions)
}

// ---------------------------------------------------------------------------
// FORMAT 4
// ---------------------------------------------------------------------------

/// Lines before the values: the header, two numbers, the marker, 26 counts.
const PREAMBLE: usize = 16 + 3 + 26;

fn parse_stripped_varid(lines: &[&str], source: &Path) -> Result<Vec<MedPcSession>, OklError> {
    let mut sessions = Vec::new();
    let mut pos = 0;
    loop {
        // Blank lines may separate sessions; inside a session every line counts
        // (an empty subject is still one line).
        pos += lines[pos..].iter().take_while(|v| v.is_empty()).count();
        if pos == lines.len() {
            return Ok(sessions);
        }
        if lines.len() - pos < PREAMBLE {
            return Err(bad(
                source,
                format!(": truncated FORMAT 4 session at value {}", pos + 1),
            ));
        }
        let head = &lines[pos..pos + PREAMBLE];
        let (scalars, arrays) = (count(source, head[16])?, count(source, head[17])?);
        if parse_float(head[18]) != Some(0.3) {
            return Err(bad(
                source,
                format!(
                    ": no '.3' marker at line {}; FORMAT 2 / 3 (stripped without variable \
                     identification) is not supported",
                    pos + 19
                ),
            ));
        }
        if scalars.saturating_add(arrays) != 26 {
            return Err(bad(
                source,
                format!(": {scalars} simple variables + {arrays} arrays != 26"),
            ));
        }
        let counts: Vec<i64> = head[19..]
            .iter()
            .map(|v| count(source, v))
            .collect::<Result<_, _>>()?;
        pos += PREAMBLE;

        let mut s = MedPcSession::new(MedPcFormat::StrippedVarid, source);
        for (letter, count) in ('A'..='Z').zip(counts) {
            let values = usize::try_from(count)
                .ok()
                .and_then(|count| lines[pos..].get(..count))
                .ok_or_else(|| bad(source, format!(": variable {letter} truncated")))?;
            pos += values.len();
            if let [value] = values {
                s.scalars.insert(letter, value.to_string());
            } else {
                let values = values.iter().map(|v| v.to_string()).collect();
                s.arrays.insert(letter, values);
            }
        }
        s.header = MedPcHeader {
            file: None,
            start_date: Some(head[0..3].join("/")),
            end_date: Some(head[3..6].join("/")),
            subject: Some(head[6].to_string()),
            experiment: Some(head[7].to_string()),
            group: Some(head[8].to_string()),
            box_id: Some(head[9].to_string()),
            start_time: Some(head[10..13].join(":")),
            end_time: Some(head[13..16].join(":")),
            msn: None,
        };
        s.declared = Some(DeclaredCounts { scalars, arrays });
        sessions.push(s);
    }
}
