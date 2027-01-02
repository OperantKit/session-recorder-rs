//! The golden files of OperantKitLog (`spec/conformance/`).
//!
//! The files are not copied into this crate. Without a checkout the tests
//! print a SKIP line and pass; set `OKL_CONFORMANCE_ROOT` to point at one.
//! When it is set, a file that is not found is a failure.

mod common;

use common::{conformance_root, parse_all, txt_files, write_all};
use session_recorder::format::canonical_codebook;
use session_recorder::{
    iter_records, phase_sections, read_str, schedule_sections, OklError, OnUnknown, PhaseKind,
    SessionEvent,
};
use std::path::PathBuf;

/// Print a SKIP line, or fail when `OKL_CONFORMANCE_ROOT` is set.
fn skip(reason: &str) {
    assert!(
        std::env::var_os("OKL_CONFORMANCE_ROOT").is_none(),
        "{reason}"
    );
    eprintln!("SKIP: {reason}");
}

fn files(kind: &str) -> Option<Vec<PathBuf>> {
    let Some(root) = conformance_root() else {
        skip("no OperantKitLog/spec/conformance checkout; set OKL_CONFORMANCE_ROOT");
        return None;
    };
    let files = txt_files(&root.join(kind));
    assert!(!files.is_empty(), "no {kind} fixtures");
    Some(files)
}

fn name(path: &std::path::Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

/// The writer does not reproduce these bytes: 04 declares no events, which the
/// writer replaces with the canonical declarations.
const NOT_BYTE_IDENTICAL: [&str; 1] = ["04-empty-body.txt"];

#[test]
fn valid_files_are_read() {
    let Some(files) = files("valid") else { return };
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap();
        read_str(&text, OnUnknown::Error).unwrap_or_else(|e| panic!("{}: {e}", name(&path)));
    }
}

#[test]
fn valid_files_keep_their_values_when_written_back() {
    let Some(files) = files("valid") else { return };
    for path in files {
        let file = name(&path);
        let text = std::fs::read_to_string(&path).unwrap();
        let first = parse_all(&text).unwrap();
        let second = parse_all(&write_all(&first).unwrap()).unwrap();
        assert_eq!(
            first.header.session_meta(),
            second.header.session_meta(),
            "{file}"
        );
        assert_eq!(first.records, second.records, "{file}");
        if first.header.codebook.is_empty() {
            assert_eq!(second.header.codebook, canonical_codebook(), "{file}");
        } else {
            assert_eq!(first.header.codebook, second.header.codebook, "{file}");
        }
    }
}

#[test]
fn valid_files_are_byte_identical_when_written_back() {
    let Some(files) = files("valid") else { return };
    for path in files {
        let file = name(&path);
        let text = std::fs::read_to_string(&path).unwrap();
        let written = write_all(&parse_all(&text).unwrap()).unwrap();
        if NOT_BYTE_IDENTICAL.contains(&file.as_str()) {
            assert_ne!(written, text, "{file}: remove it from NOT_BYTE_IDENTICAL");
        } else {
            assert_eq!(written, text, "{file}");
        }
    }
}

#[test]
fn invalid_files_are_rejected() {
    let Some(files) = files("invalid") else {
        return;
    };
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            read_str(&text, OnUnknown::Error).is_err(),
            "{}",
            name(&path)
        );
    }
}

/// Whether `err` states the rule that the file breaks
/// (`spec/conformance/README.md` of OperantKitLog lists them).
fn is_the_stated_reason(file: &str, err: &OklError) -> bool {
    match file {
        "01-missing-required-key.txt" => {
            matches!(err, OklError::Header(m) if m.contains("session_start"))
        }
        "02-wrong-magic.txt" => matches!(err, OklError::Header(m) if m.contains("# OKL v1")),
        "03-column-count-mismatch.txt" => {
            matches!(err, OklError::Record(m) if m.contains("expected 2 payload cols, got 3"))
        }
        "04-required-field-absent.txt" => {
            matches!(err, OklError::Record(m) if m.contains("required field \"id\""))
        }
        "05-unknown-event-type.txt" => {
            matches!(err, OklError::UnknownType(t) if t == "mystery")
        }
        other => panic!("add the expected reason for {other}"),
    }
}

/// Each file breaks one rule, and must fail for that reason.
#[test]
fn invalid_files_are_rejected_for_the_stated_reason() {
    let Some(files) = files("invalid") else {
        return;
    };
    for path in files {
        let file = name(&path);
        let text = std::fs::read_to_string(&path).unwrap();
        let err = read_str(&text, OnUnknown::Error).expect_err(&file);
        assert!(is_the_stated_reason(&file, &err), "{file}: {err}");
    }
}

#[test]
fn valid_files_give_every_record_one_at_a_time() {
    let Some(files) = files("valid") else { return };
    for path in files {
        let file = name(&path);
        let text = std::fs::read_to_string(&path).unwrap();
        let records: Vec<_> = iter_records(&path, OnUnknown::Error)
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(records, parse_all(&text).unwrap().records, "{file}");
    }
}

/// A broken header is an error at once, a broken line when it is reached.
#[test]
fn invalid_files_fail_where_they_break_when_read_one_record_at_a_time() {
    let Some(files) = files("invalid") else {
        return;
    };
    for path in files {
        let file = name(&path);
        let err = match iter_records(&path, OnUnknown::Error) {
            Err(err) => {
                assert!(matches!(err, OklError::Header(_)), "{file}: {err}");
                err
            }
            Ok(mut records) => records.next().unwrap().expect_err(&file),
        };
        assert!(is_the_stated_reason(&file, &err), "{file}: {err}");
    }
}

#[test]
fn phases_without_a_schedule_are_told_from_the_schedule_section() {
    let Some(files) = files("valid") else { return };
    let Some(path) = files
        .into_iter()
        .find(|p| name(p) == "08-phase-ended-by.txt")
    else {
        skip("08-phase-ended-by.txt is not in the OperantKitLog checkout");
        return;
    };
    let text = std::fs::read_to_string(path).unwrap();
    let log = read_str(&text, OnUnknown::Error).unwrap();
    let ids = |events: &[SessionEvent]| -> Vec<i64> {
        events
            .iter()
            .filter_map(|e| match e {
                SessionEvent::Response(r) => Some(r.id),
                _ => None,
            })
            .collect()
    };
    let schedule: Vec<_> = schedule_sections(&log)
        .unwrap()
        .iter()
        .map(|s| (s.start_time, s.end_time, ids(s.events)))
        .collect();
    assert_eq!(schedule, [(Some(70.0), Some(80.5), vec![3, 4, 5, 6])]);
    let phases: Vec<_> = phase_sections(&log)
        .unwrap()
        .iter()
        .map(|p| (p.label, p.has_schedule, ids(p.events)))
        .collect();
    assert_eq!(
        phases,
        [
            ("habituation", Some(false), vec![0]),
            ("lever_exposure", Some(false), vec![1, 2]),
            ("training", Some(true), vec![3, 4, 5, 6]),
            ("post_session", Some(false), vec![7]),
            ("removal", Some(false), vec![]),
        ]
    );
}

fn ended_by(file: &str) -> Option<Vec<(String, Option<String>)>> {
    let path = files("valid")?.into_iter().find(|p| name(p) == file);
    let Some(path) = path else {
        skip(&format!("{file} is not in the OperantKitLog checkout"));
        return None;
    };
    let text = std::fs::read_to_string(path).unwrap();
    let log = read_str(&text, OnUnknown::Error).unwrap();
    Some(
        log.phase_markers
            .into_iter()
            .filter(|m| m.kind == PhaseKind::Exit)
            .map(|m| (m.label, m.ended_by))
            .collect(),
    )
}

#[test]
fn what_ended_each_phase_is_read() {
    let Some(exits) = ended_by("08-phase-ended-by.txt") else {
        return;
    };
    let exits: Vec<_> = exits
        .iter()
        .map(|(label, by)| (label.as_str(), by.as_deref()))
        .collect();
    assert_eq!(
        exits,
        [
            ("habituation", Some("experimenter")),
            ("lever_exposure", Some("responses")),
            ("training", Some("reinforcers")),
            ("post_session", Some("time")),
            ("removal", None),
        ]
    );
}

#[test]
fn a_file_without_the_ended_by_column_reads_as_absent() {
    let Some(exits) = ended_by("02-full-canonical.txt") else {
        return;
    };
    assert_eq!(
        exits,
        [("Train".to_string(), None), ("Test".to_string(), None)]
    );
}
