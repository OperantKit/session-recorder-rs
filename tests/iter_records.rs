//! Reading a log one record at a time. The logs in
//! `tests/fixtures/python_tests/` are those of the Python tests (see SOURCES.md
//! there).

mod common;

use common::{fixture, txt_files};
use session_recorder::format::ParsedRecord;
use session_recorder::{iter_records, read_log, OklError, OnUnknown, Records, Value};
use std::cell::Cell;
use std::io::{self, BufReader, Read};
use std::path::PathBuf;
use std::rc::Rc;

const HEAD: &str = "# OKL v1\n# session_name = \"s\"\n# clock_type = \"c\"\n\
    # session_start = 0.0\n# events:\n#   response : id:int\n#   note : text:str\n# ---\n";

fn python_test(name: &str) -> PathBuf {
    fixture(&format!("python_tests/{name}.txt"))
}

fn read_all(name: &str, on_unknown: OnUnknown) -> Result<Vec<ParsedRecord>, OklError> {
    iter_records(python_test(name), on_unknown)?.collect()
}

fn ids(records: &[ParsedRecord]) -> Vec<i64> {
    records
        .iter()
        .map(|r| match r.get("id") {
            Some(Value::Int(id)) => *id,
            other => panic!("{other:?}"),
        })
        .collect()
}

/// The records before the first error, and the error.
fn until_error(
    bytes: &[u8],
    on_unknown: OnUnknown,
) -> Result<(Vec<ParsedRecord>, Option<OklError>), OklError> {
    let mut read = Vec::new();
    let mut records = Records::new(bytes, on_unknown)?;
    for record in &mut records {
        match record {
            Ok(record) => read.push(record),
            Err(e) => {
                assert!(records.next().is_none(), "nothing follows an error");
                return Ok((read, Some(e)));
            }
        }
    }
    Ok((read, None))
}

/// Input that counts the bytes taken from it.
struct Counted<R> {
    inner: R,
    taken: Rc<Cell<usize>>,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.taken.set(self.taken.get() + n);
        Ok(n)
    }
}

fn counted<R: Read>(inner: R, buffer: usize) -> (BufReader<Counted<R>>, Rc<Cell<usize>>) {
    let taken = Rc::new(Cell::new(0));
    let input = Counted {
        inner,
        taken: Rc::clone(&taken),
    };
    (BufReader::with_capacity(buffer, input), taken)
}

#[test]
fn a_record_has_its_time_type_and_columns() {
    let records = read_all("parsed_record", OnUnknown::Error).unwrap();
    assert_eq!(
        records,
        [ParsedRecord {
            timestamp: 0.5,
            type_name: "response".into(),
            args: vec![
                ("id".into(), Some(Value::Int(1))),
                ("operandum".into(), None),
                ("device_time".into(), None),
            ],
        }]
    );
}

#[test]
fn blank_lines_are_passed_over() {
    let records = read_all("blank_line", OnUnknown::Error).unwrap();
    assert_eq!(ids(&records), [1, 2]);
    let text = format!("{HEAD}\n  \n0.0\tresponse\t1\n\t\n\r\n1.0\tresponse\t2\n\n");
    let (records, error) = until_error(text.as_bytes(), OnUnknown::Error).unwrap();
    assert_eq!(ids(&records), [1, 2]);
    assert!(error.is_none());
}

#[test]
fn crlf_is_accepted() {
    let bytes = std::fs::read(python_test("crlf")).unwrap();
    assert!(bytes.ends_with(b"\r\n"), "the fixture lost its line ends");
    assert_eq!(ids(&read_all("crlf", OnUnknown::Error).unwrap()), [1]);
}

#[test]
fn a_last_line_without_a_line_end_is_dropped() {
    let records = read_all("torn_last_line", OnUnknown::Error).unwrap();
    assert_eq!(ids(&records), [1, 2]);
    // A complete record without its line end, and a line cut inside a character.
    for tail in [&b"1.0\tresponse\t2"[..], b"1.0\tnote\t\xe6\x97"] {
        let bytes = [HEAD.as_bytes(), b"0.0\tresponse\t1\n", tail].concat();
        let (records, error) = until_error(&bytes, OnUnknown::Error).unwrap();
        assert_eq!(ids(&records), [1]);
        assert!(error.is_none());
    }
}

#[test]
fn an_undeclared_type_is_an_error_or_skipped() {
    for (name, before, without) in [
        ("unknown_type_only", vec![], vec![]),
        ("unknown_type_first", vec![], vec![1]),
        ("unknown_type_between", vec![1], vec![1, 2]),
    ] {
        let bytes = std::fs::read(python_test(name)).unwrap();
        let (records, error) = until_error(&bytes, OnUnknown::Error).unwrap();
        assert_eq!(ids(&records), before, "{name}");
        assert!(
            matches!(&error, Some(OklError::UnknownType(t)) if t == "nope"),
            "{name}: {error:?}"
        );
        let skipped = read_all(name, OnUnknown::Skip).unwrap();
        assert_eq!(ids(&skipped), without, "{name}");
    }
}

#[test]
fn a_file_that_does_not_exist_is_an_error() {
    let error = iter_records(python_test("no-such-log"), OnUnknown::Error).unwrap_err();
    assert!(matches!(error, OklError::Io(e) if e.kind() == io::ErrorKind::NotFound));
}

#[test]
fn an_empty_or_blank_file_has_no_records() {
    for name in ["empty", "whitespace"] {
        assert_eq!(read_all(name, OnUnknown::Error).unwrap(), [], "{name}");
    }
    // Without a line end there is no complete line, whatever the text.
    for text in ["", "   ", " \n\t", "\r\n\r\n", "# OKL v1", "\u{feff}"] {
        let (records, error) = until_error(text.as_bytes(), OnUnknown::Error).unwrap();
        assert!(records.is_empty() && error.is_none(), "{text:?}");
    }
}

#[test]
fn a_bad_header_is_an_error_before_the_first_record() {
    let missing = HEAD.replace("# clock_type = \"c\"\n", "");
    let unended = HEAD.replace("# ---\n", "");
    for (text, reason) in [
        (format!("\u{feff}{HEAD}"), "BOM"),
        ("\u{feff}\n".to_string(), "BOM"),
        (HEAD.replace("v1", "v2"), "expected \"# OKL v1\""),
        (format!("\n{HEAD}"), "expected \"# OKL v1\""),
        ("\n# OKL v1".to_string(), "expected \"# OKL v1\""),
        (missing, "missing required keys: clock_type"),
        (unended.clone(), "EOF"),
        // The line that should end the header is itself cut off.
        (format!("{unended}# ---"), "EOF"),
        (format!("{unended}0.0\tresponse\t1\n"), "not a header line"),
    ] {
        let error = Records::new(text.as_bytes(), OnUnknown::Error).unwrap_err();
        assert!(
            matches!(&error, OklError::Header(m) if m.contains(reason)),
            "{text:?}: {error}"
        );
    }
}

#[test]
fn the_records_before_a_broken_line_are_returned() {
    for broken in [
        "1.0\tresponse\tx",
        "1.0\tresponse\t1\t2",
        "1.0\tresponse\t-",
        "1.0",
        "later\tresponse\t1",
    ] {
        let text = format!("{HEAD}0.0\tresponse\t1\n{broken}\n2.0\tresponse\t2\n");
        for on_unknown in [OnUnknown::Error, OnUnknown::Skip] {
            let (records, error) = until_error(text.as_bytes(), on_unknown).unwrap();
            assert_eq!(ids(&records), [1], "{broken}");
            assert!(
                matches!(error, Some(OklError::Record(_))),
                "{broken}: {error:?}"
            );
        }
    }
}

#[test]
fn the_records_before_a_line_that_is_not_utf8_are_returned() {
    let body = b"0.0\tresponse\t1\n1.0\tnote\t\xff\n2.0\tresponse\t2\n";
    let bytes = [HEAD.as_bytes(), body].concat();
    let (records, error) = until_error(&bytes, OnUnknown::Error).unwrap();
    assert_eq!(ids(&records), [1]);
    assert!(
        matches!(error, Some(OklError::Io(e)) if e.kind() == io::ErrorKind::InvalidData),
        "the file is not text"
    );
}

#[test]
fn only_the_lines_asked_for_are_read() {
    let mut body = String::new();
    for id in 0..10_000 {
        body.push_str(&format!("{id}.0\tresponse\t{id}\n"));
    }
    let text = format!("{HEAD}{body}");
    let buffer = 64;
    let (input, taken) = counted(text.as_bytes(), buffer);
    let mut records = Records::new(input, OnUnknown::Error).unwrap();
    assert!(taken.get() <= HEAD.len() + buffer, "{}", taken.get());

    let first: Vec<_> = records.by_ref().take(3).map(Result::unwrap).collect();
    assert_eq!(ids(&first), [0, 1, 2]);
    let asked_for = HEAD.len() + 3 * "0.0\tresponse\t0\n".len();
    assert!(taken.get() <= asked_for + buffer, "{}", taken.get());

    assert_eq!(records.count(), 10_000 - 3);
    assert_eq!(taken.get(), text.len());
}

#[test]
fn nothing_is_read_after_a_broken_line() {
    let text = format!(
        "{HEAD}0.0\tresponse\t1\n1.0\tresponse\tx\n{}",
        "2.0\tresponse\t2\n".repeat(10_000)
    );
    let (input, taken) = counted(text.as_bytes(), 64);
    let results: Vec<_> = Records::new(input, OnUnknown::Error).unwrap().collect();
    assert_eq!(results.len(), 2);
    assert!(results[0].is_ok() && results[1].is_err());
    assert!(taken.get() < HEAD.len() + 128, "{}", taken.get());
}

#[test]
fn phase_lines_are_records_too() {
    let types: Vec<_> = read_all("same_time", OnUnknown::Error)
        .unwrap()
        .into_iter()
        .map(|r| r.type_name)
        .collect();
    assert_eq!(
        types,
        [
            "phase_enter",
            "response",
            "phase_exit",
            "phase_enter",
            "state_change",
            "response",
            "state_change",
            "phase_exit",
            "response",
        ]
    );
}

#[test]
fn what_was_skipped_is_known_once_it_is_passed() {
    let text = HEAD.replace("# events:", "# sesion = \"x\"\n# events:")
        + "0.0\tresponse\t1\n0.5\tnope\n0.6\tnope\n1.0\tresponse\t2\n";
    let mut records = Records::new(text.as_bytes(), OnUnknown::Skip).unwrap();
    assert_eq!(records.unknown_keys(), ["sesion"]);
    records.next().unwrap().unwrap();
    assert!(records.unknown_types().is_empty());
    records.next().unwrap().unwrap();
    assert!(records.unknown_types().iter().eq(["nope"]));
    assert!(records.next().is_none());

    let blank = Records::new(&b"\n"[..], OnUnknown::Skip).unwrap();
    assert!(blank.unknown_keys().is_empty());
}

#[test]
fn apart_from_phase_lines_the_records_are_those_of_the_whole_log() {
    for path in txt_files(&fixture("python_tests")) {
        let log = read_log(&path, OnUnknown::Skip).unwrap();
        let records: Vec<_> = iter_records(&path, OnUnknown::Skip)
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let (phases, others): (Vec<_>, Vec<_>) = records
            .into_iter()
            .partition(|r| r.type_name.starts_with("phase_"));
        assert_eq!(others, log.raw_records, "{}", path.display());
        assert_eq!(phases.len(), log.phase_markers.len(), "{}", path.display());
    }
}
