//! Print what `read_medpc` returns for MED-PC data files, and the logs that
//! `medpc_to_okl` writes for their sessions.
//!
//! ```text
//! cargo run --example dump_medpc -- FILE...
//! ```
//!
//! `scripts/check_python_medpc.py` compares the output with that of Python, and
//! `tests/medpc.rs` with what Python gave for the files in tests/fixtures.

use session_recorder::format::encode_str;
use session_recorder::medpc::{guess_protocol, medpc_to_okl, read_medpc, Protocol, PROTOCOLS};
use session_recorder::OklError;
use std::path::Path;

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    if files.is_empty() {
        eprintln!("usage: dump_medpc <file>...");
        std::process::exit(2);
    }
    let tmp = std::env::temp_dir().join(format!("dump-medpc-{}", std::process::id()));
    for file in &files {
        println!("file {}", encode_str(file));
        print!("{}", read_lines(Path::new(file)));
        print!("{}", converted_lines(Path::new(file), &tmp.join("okl.txt")));
    }
    let _ = std::fs::remove_dir_all(tmp);
}

/// What `read_medpc` returns.
pub fn read_lines(path: &Path) -> String {
    let sessions = match read_medpc(path) {
        Ok(sessions) => sessions,
        Err(e) => return format!("error: {}\n", message(&e, path)),
    };
    let mut out = String::new();
    for s in sessions {
        out += &format!("session {}\n", s.format.name());
        if let Some(declared) = s.declared {
            out += &format!("  declared {} {}\n", declared.scalars, declared.arrays);
        }
        let header = [
            ("file", &s.header.file),
            ("start_date", &s.header.start_date),
            ("end_date", &s.header.end_date),
            ("subject", &s.header.subject),
            ("experiment", &s.header.experiment),
            ("group", &s.header.group),
            ("box", &s.header.box_id),
            ("start_time", &s.header.start_time),
            ("end_time", &s.header.end_time),
            ("msn", &s.header.msn),
        ];
        for (name, value) in header {
            if let Some(value) = value {
                out += &format!("  {name} {}\n", encode_str(value));
            }
        }
        for (letter, value) in &s.scalars {
            out += &format!("  scalar {letter} {}\n", encode_str(value));
        }
        for (letter, values) in &s.arrays {
            out += &format!("  array {letter}");
            for value in values {
                out += &format!("\t{}", encode_str(value));
            }
            out += "\n";
        }
        out += &format!("  guess {}\n", guess_protocol(&s).map_or("-", |p| p.name));
    }
    out
}

/// What `medpc_to_okl` returns and writes, without a protocol and with each of
/// the built-in ones.
fn converted_lines(path: &Path, out_path: &Path) -> String {
    let mut out = String::new();
    let mut protocols: Vec<Option<Protocol>> = PROTOCOLS.iter().copied().map(Some).collect();
    protocols.push(None);
    protocols.sort_by_key(|p| p.map(|p| p.name));
    for (n, session) in read_medpc(path).unwrap_or_default().iter().enumerate() {
        for protocol in &protocols {
            out += &format!("convert {n} {}\n", protocol.map_or("-", |p| p.name));
            let result = match medpc_to_okl(session, out_path, protocol.as_ref()) {
                Ok(result) => result,
                Err(e) => {
                    out += &format!("  error: {}\n", message(&e, path));
                    continue;
                }
            };
            out += &format!(
                "  source_events {} primary {} synthesised {}\n",
                result.source_events,
                result.primary(),
                result.synthesised()
            );
            for (code, count) in &result.unmapped {
                out += &format!("  unmapped {} {count}\n", encode_str(code));
            }
            let text = std::fs::read_to_string(out_path).expect("the log was written");
            for line in text.split('\n') {
                out += &format!("  {line}\n");
            }
        }
    }
    out
}

/// What an error says, without the path and what it quotes: the two languages
/// quote differently.
fn message(error: &OklError, path: &Path) -> String {
    let OklError::MedPc(text) = error else {
        return "unreadable".to_string();
    };
    let path = path.to_string_lossy();
    let text = text.strip_prefix(&*path).unwrap_or(text);
    // Python's own errors do not say where the text stands that is no number.
    if text.contains("not a number") {
        return "not a number".to_string();
    }
    let quotes = ['\'', '"'];
    match (text.find(quotes), text.rfind(quotes)) {
        (Some(first), Some(last)) if first < last => {
            format!("{}\"...\"{}", &text[..first], &text[last + 1..])
        }
        _ => text.to_string(),
    }
}
