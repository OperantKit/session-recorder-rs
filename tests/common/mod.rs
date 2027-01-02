//! Helpers shared by the integration tests.
#![allow(dead_code)]

use session_recorder::format::{self, ParsedHeader, ParsedRecord};
use session_recorder::{materialise, MemorySink, OklError, SessionMeta, Value};
use std::path::{Path, PathBuf};

/// Every header and body value of one file, body lines in file order.
pub struct Parsed {
    pub header: ParsedHeader,
    pub records: Vec<ParsedRecord>,
}

/// Parse strictly: a type that the codebook does not declare is an error.
pub fn parse_all(text: &str) -> Result<Parsed, OklError> {
    let lines = format::framed_lines(text);
    let (header, consumed) = format::parse_header(&lines)?;
    let mut records = Vec::new();
    for line in &lines[consumed..] {
        if line.trim().is_empty() {
            continue;
        }
        records.push(format::parse_event_line(line, &header.codebook)?);
    }
    Ok(Parsed { header, records })
}

/// Write the header and records with the file's own codebook.
pub fn write_all(parsed: &Parsed) -> Result<String, OklError> {
    let mut out = Vec::new();
    format::write_header(
        &mut out,
        &parsed.header.session_meta(),
        Some(&parsed.header.codebook),
    )?;
    let mut text = String::from_utf8(out).expect("the writer emits UTF-8");
    for r in &parsed.records {
        text.push_str(&format::encode_record(
            r.timestamp,
            &r.type_name,
            &r.args,
            &parsed.header.codebook,
        )?);
        text.push('\n');
    }
    Ok(text)
}

/// Write through the sink, as a session does: events with `emit`, the other
/// types with their own methods.
pub fn write_through_sink(parsed: &Parsed) -> Result<String, OklError> {
    let mut sink = MemorySink::new(Vec::new());
    let meta: SessionMeta = parsed.header.session_meta();
    if parsed.header.codebook == format::canonical_codebook() {
        sink.write_header(&meta)?;
    } else {
        sink.write_header_with_codebook(&meta, &parsed.header.codebook)?;
    }
    let text = |r: &ParsedRecord, name: &str| match r.get(name) {
        Some(Value::Str(s)) => Some(s.clone()),
        _ => None,
    };
    let int = |r: &ParsedRecord, name: &str| match r.get(name) {
        Some(Value::Int(i)) => Some(*i),
        _ => None,
    };
    let float = |r: &ParsedRecord, name: &str| match r.get(name) {
        Some(Value::Float(f)) => Some(*f),
        _ => None,
    };
    for r in &parsed.records {
        match r.type_name.as_str() {
            "phase_enter" => {
                let label = text(r, "label").unwrap();
                let context = session_recorder::PhaseContext {
                    name: text(r, "name"),
                    time: text(r, "time"),
                    location: text(r, "location"),
                    cue: text(r, "cue"),
                };
                sink.write_phase_enter(r.timestamp, &label, &context)?;
            }
            "phase_exit" => {
                let label = text(r, "label").unwrap();
                match text(r, "ended_by") {
                    Some(by) => sink.write_phase_exit_ended_by(r.timestamp, &label, &by)?,
                    None => sink.write_phase_exit(r.timestamp, &label)?,
                }
            }
            "stimulus_on" => sink.write_stimulus_on(r.timestamp, &text(r, "stimulus").unwrap())?,
            "stimulus_off" => {
                sink.write_stimulus_off(r.timestamp, &text(r, "stimulus").unwrap())?
            }
            "apparatus_disconnected" => sink.write_apparatus_disconnected(
                r.timestamp,
                &text(r, "operation").unwrap(),
                float(r, "host_time").unwrap(),
                float(r, "device_time"),
                &text(r, "cause").unwrap(),
                &text(r, "connection").unwrap(),
            )?,
            "apparatus_reconnected" => sink.write_apparatus_reconnected(
                r.timestamp,
                &text(r, "connection").unwrap(),
                float(r, "host_time").unwrap(),
                float(r, "outage").unwrap(),
            )?,
            "apparatus_resumed" => sink.write_apparatus_resumed(
                r.timestamp,
                float(r, "device_time").unwrap(),
                match r.get("device_restarted") {
                    Some(Value::Bool(b)) => Some(*b),
                    _ => None,
                },
                int(r, "lost_lines"),
            )?,
            "reinforcer_undelivered" => sink.write_reinforcer_undelivered(
                r.timestamp,
                int(r, "id").unwrap(),
                int(r, "operandum"),
                &text(r, "reason").unwrap(),
            )?,
            "sync_pulse" => {
                sink.write_sync_pulse(r.timestamp, int(r, "id").unwrap(), float(r, "device_time"))?
            }
            other if format::canonical_codebook().get(other).is_none() => {
                sink.write_custom(r.timestamp, other, &r.args)?
            }
            _ => {
                use session_recorder::EventSink;
                sink.emit(&materialise(r)?)?;
            }
        }
    }
    Ok(sink.into_string())
}

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// A path in a directory that does not exist yet.
pub fn temp_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("session-recorder-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("nested").join("log.txt")
}

/// `OKL_CONFORMANCE_ROOT`, or an `OperantKitLog/spec/conformance` checkout next
/// to one of this crate's parent directories.
pub fn conformance_root() -> Option<PathBuf> {
    if let Ok(root) = std::env::var("OKL_CONFORMANCE_ROOT") {
        return Some(PathBuf::from(root));
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|dir| dir.join("OperantKitLog/spec/conformance"))
        .find(|dir| dir.is_dir())
}

pub fn txt_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "txt"))
        .collect();
    files.sort();
    files
}
