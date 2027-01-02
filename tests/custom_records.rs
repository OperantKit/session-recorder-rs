//! Lines of types the file declares itself: `write_custom`, on each sink.
//!
//! The refusals and the first lines are those of the Python test
//! `test_custom_records.py`; the logs were written by the Python
//! session-recorder (`scripts/gen_extension_logs.py`).

mod common;

use common::{fixture, parse_all, temp_path, write_through_sink};
use session_recorder::format::{
    canonical_codebook, sync_pulse_codebook, Codebook, Field, FieldType, SYNC_PULSE,
};
use session_recorder::{
    read_str, BackgroundOklSink, EventSink, MemorySink, OklError, OklSink, OnUnknown,
    ReinforcerEndEvent, ReinforcerStartEvent, ResponseEvent, SessionMeta, SessionState,
    StateChangeEvent, Value,
};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

type Args = Vec<(String, Option<Value>)>;

/// The calls made here, which each sink has as methods of its own.
trait Sink: EventSink {
    fn header(&mut self, name: &str, codebook: &Codebook) -> Result<(), OklError>;
    fn custom(&mut self, timestamp: f64, type_name: &str, args: &Args) -> Result<(), OklError>;
    fn stimulus_on(&mut self, timestamp: f64, stimulus: &str) -> Result<(), OklError>;
    fn stimulus_off(&mut self, timestamp: f64, stimulus: &str) -> Result<(), OklError>;
}

macro_rules! sink {
    ($($ty:ty),*) => {$(
        impl Sink for $ty {
            fn header(&mut self, name: &str, codebook: &Codebook) -> Result<(), OklError> {
                let meta = SessionMeta::new(name, "monotonic", 0.0);
                self.write_header_with_codebook(&meta, codebook)
            }
            fn custom(&mut self, t: f64, type_name: &str, args: &Args) -> Result<(), OklError> {
                self.write_custom(t, type_name, args)
            }
            fn stimulus_on(&mut self, t: f64, stimulus: &str) -> Result<(), OklError> {
                self.write_stimulus_on(t, stimulus)
            }
            fn stimulus_off(&mut self, t: f64, stimulus: &str) -> Result<(), OklError> {
                self.write_stimulus_off(t, stimulus)
            }
        }
    )*};
}
sink!(MemorySink, OklSink, BackgroundOklSink);

/// Make the same calls on each sink and give the log, which must be the same.
fn written(name: &str, calls: impl Fn(&mut dyn Sink)) -> String {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let name = format!("custom-{name}-{}", CALLS.fetch_add(1, Ordering::Relaxed));
    let mut memory = MemorySink::new(Vec::new());
    calls(&mut memory);
    let text = memory.into_string();

    let path = temp_path(&format!("{name}-file"));
    calls(&mut OklSink::new(&path).unwrap());
    assert_eq!(read_or_empty(&path), text, "{name}");

    let path = temp_path(&format!("{name}-background"));
    let mut background = BackgroundOklSink::new(&path).unwrap();
    calls(&mut background);
    background.close().unwrap();
    assert_eq!(read_or_empty(&path), text, "{name}");
    text
}

fn read_or_empty(path: &Path) -> String {
    if path.exists() {
        std::fs::read_to_string(path).unwrap()
    } else {
        String::new()
    }
}

fn header(codebook: &Codebook) -> String {
    let mut sink = MemorySink::new(Vec::new());
    sink.header("s", codebook).unwrap();
    sink.into_string()
}

fn python_log(name: &str) -> String {
    std::fs::read_to_string(fixture(&format!("okl/{name}.txt"))).unwrap()
}

fn field(name: &str, ty: FieldType, optional: bool) -> Field {
    Field {
        name: name.to_string(),
        ty,
        optional,
    }
}

fn args<const N: usize>(columns: [(&str, Option<Value>); N]) -> Args {
    columns
        .map(|(name, value)| (name.to_string(), value))
        .into()
}

fn int(value: i64) -> Option<Value> {
    Some(Value::Int(value))
}

fn float(value: f64) -> Option<Value> {
    Some(Value::Float(value))
}

fn text(value: &str) -> Option<Value> {
    Some(Value::Str(value.to_string()))
}

fn flag(value: bool) -> Option<Value> {
    Some(Value::Bool(value))
}

/// Whether an error is the one that is meant.
type Expected = fn(&OklError) -> bool;

/// `refused` is an error at once and writes nothing; the next line is written.
fn assert_refused(codebook: &Codebook, type_name: &str, refused: &Args, expected: Expected) {
    let log = written("refused", |sink| {
        sink.header("s", codebook).unwrap();
        let error = sink.custom(1.0, type_name, refused).unwrap_err();
        assert!(expected(&error), "{type_name} {refused:?}: {error}");
        sink.stimulus_on(2.0, "tone").unwrap();
    });
    let want = header(codebook) + "2.0\tstimulus_on\ttone\n";
    assert_eq!(log, want, "{type_name} {refused:?}");
}

// --- the cases of the Python test --------------------------------------------

#[test]
fn the_codebook_adds_sync_pulse_and_nothing_else() {
    assert_eq!(SYNC_PULSE, "sync_pulse");
    let mut codebook = canonical_codebook();
    assert_eq!(codebook.get("sync_pulse"), None);
    codebook.set(
        "sync_pulse",
        vec![
            field("id", FieldType::Int, false),
            field("device_time", FieldType::Float, true),
        ],
    );
    assert_eq!(codebook, sync_pulse_codebook());
}

#[test]
fn sync_pulses_round_trip() {
    let log = written("pulses", |sink| {
        sink.header("s", &sync_pulse_codebook()).unwrap();
        let first = args([("id", int(1)), ("device_time", float(5.247))]);
        sink.custom(5.25, "sync_pulse", &first).unwrap();
        sink.emit(&response(1, 6.0, Some(0))).unwrap();
        sink.custom(9.5, "sync_pulse", &args([("id", int(2))]))
            .unwrap();
    });
    let body = "5.25\tsync_pulse\t1\t5.247\n6.0\tresponse\t1\t0\t-\n9.5\tsync_pulse\t2\t-\n";
    assert_eq!(log, header(&sync_pulse_codebook()) + body);

    let log = read_str(&log, OnUnknown::Error).unwrap();
    assert_eq!(log.events, [response(1, 6.0, Some(0))]);
    let pulses = log.raw_records.iter().filter(|r| r.type_name == SYNC_PULSE);
    let pulses: Vec<_> = pulses.map(|r| (r.timestamp, r.args.clone())).collect();
    assert_eq!(
        pulses,
        [
            (5.25, args([("id", int(1)), ("device_time", float(5.247))])),
            (9.5, args([("id", int(2)), ("device_time", None)])),
        ]
    );
}

#[test]
fn any_declared_type_can_be_written() {
    let mut codebook = canonical_codebook();
    codebook.set("head_entry", vec![field("port", FieldType::Str, false)]);
    let log = written("head-entry", |sink| {
        sink.header("s", &codebook).unwrap();
        let port = args([("port", text("left\tmagazine"))]);
        sink.custom(1.0, "head_entry", &port).unwrap();
    });
    assert_eq!(
        log,
        header(&codebook) + "1.0\thead_entry\tleft\\tmagazine\n"
    );
}

#[test]
fn a_line_the_header_does_not_describe_is_refused() {
    let codebook = sync_pulse_codebook();
    let cases: [(&str, Args, Expected); 4] = [
        (
            "head_entry",
            args([]),
            |e| matches!(e, OklError::UnknownType(t) if t == "head_entry"),
        ),
        (
            "response",
            args([("id", int(1))]),
            |e| matches!(e, OklError::Record(m) if m.contains("\"response\" is a canonical type")),
        ),
        (
            "sync_pulse",
            args([("id", int(1)), ("time", float(2.0))]),
            |e| matches!(e, OklError::Record(m) if m.contains("no field \"time\"")),
        ),
        (
            "sync_pulse",
            args([("device_time", float(2.0))]),
            |e| matches!(e, OklError::Record(m) if m.contains("\"id\"")),
        ),
    ];
    for (type_name, refused, expected) in cases {
        assert_refused(&codebook, type_name, &refused, expected);
    }
}

#[test]
fn the_header_comes_first() {
    let log = written("no-header", |sink| {
        let refused = sink.custom(1.0, "sync_pulse", &args([("id", int(1))]));
        assert!(matches!(refused, Err(OklError::Header(_))), "{refused:?}");
    });
    assert_eq!(log, "");
}

#[test]
fn only_a_log_with_sync_pulses_names_them() {
    assert!(!header(&canonical_codebook()).contains("sync_pulse"));
    let declared = "\n#   sync_pulse        : id:int device_time:float?\n";
    assert!(header(&sync_pulse_codebook()).contains(declared));
}

// --- the logs written by Python ----------------------------------------------

fn response(id: i64, timestamp: f64, operandum: Option<i64>) -> session_recorder::SessionEvent {
    ResponseEvent {
        id,
        timestamp,
        operandum,
        device_time: None,
    }
    .into()
}

fn start(sink: &mut dyn Sink) {
    let start = StateChangeEvent {
        from_state: SessionState::Idle,
        to_state: SessionState::Running,
        timestamp: 0.0,
    };
    sink.emit(&start.into()).unwrap();
}

#[test]
fn the_trials_of_a_session_are_the_bytes_that_python_writes() {
    let mut codebook = canonical_codebook();
    codebook.set(
        "trial_start",
        vec![
            field("trial", FieldType::Int, false),
            field("correct", FieldType::Str, true),
        ],
    );
    codebook.set(
        "trial_end",
        vec![
            field("trial", FieldType::Int, false),
            field("is_correct", FieldType::Bool, true),
            field("outcome", FieldType::Str, true),
            field("choice", FieldType::Str, true),
        ],
    );
    let trial_end = |trial, is_correct, outcome, choice| {
        args([
            ("trial", int(trial)),
            ("is_correct", is_correct),
            ("outcome", outcome),
            ("choice", choice),
        ])
    };
    let trial_start = |trial, correct| args([("trial", int(trial)), ("correct", correct)]);
    let log = written("trials", |sink| {
        sink.header("trials", &codebook).unwrap();
        start(sink);
        let custom = |sink: &mut dyn Sink, t, name: &str, columns| {
            sink.custom(t, name, &columns).unwrap();
        };
        custom(sink, 0.0, "trial_start", trial_start(1, text("choice_1")));
        sink.stimulus_on(0.0, "comparisons").unwrap();
        sink.emit(&response(1, 1.25, Some(1))).unwrap();
        sink.stimulus_off(1.25, "comparisons").unwrap();
        let end = trial_end(1, flag(true), text("correct"), text("choice_1"));
        custom(sink, 1.25, "trial_end", end);
        let reinforcer = ReinforcerStartEvent {
            id: 1,
            timestamp: 1.25,
            operandum: Some(1),
            potency: 1.0,
        };
        sink.emit(&reinforcer.into()).unwrap();
        let reinforcer = ReinforcerEndEvent {
            id: 1,
            timestamp: 4.25,
            operandum: Some(1),
        };
        sink.emit(&reinforcer.into()).unwrap();
        custom(sink, 6.25, "trial_start", trial_start(2, text("nogo")));
        sink.emit(&response(2, 7.1, None)).unwrap();
        let end = trial_end(2, flag(false), text("incorrect"), None);
        custom(sink, 7.1, "trial_end", end);
        custom(sink, 12.1, "trial_start", trial_start(3, None));
        custom(sink, 17.1, "trial_end", args([("trial", int(3))]));
    });
    assert_eq!(log, python_log("trials"));
}

fn value_codebook(optional: bool) -> Codebook {
    let mut codebook = canonical_codebook();
    for (name, ty) in [
        ("count", FieldType::Int),
        ("level", FieldType::Float),
        ("note", FieldType::Str),
        ("door", FieldType::Bool),
    ] {
        codebook.set(name, vec![field("value", ty, optional)]);
    }
    codebook.set("mark", vec![]);
    codebook
}

#[test]
fn values_are_the_bytes_that_python_writes() {
    let mut lines = vec![
        ("count", int(0)),
        ("count", int(-3)),
        ("count", int((1 << 53) + 1)),
        ("count", None),
        ("level", float(0.1 + 0.2)),
        ("level", float(-0.0)),
        ("level", float(1e16)),
        ("level", float(1e-5)),
        ("level", int(2)),
        ("level", int((1 << 53) + 1)),
        ("level", float(f64::INFINITY)),
        ("level", float(f64::NEG_INFINITY)),
        ("level", None),
    ];
    let notes = [
        "left\tmagazine",
        "a\nb\rc\\d",
        "-",
        "--",
        "\\-",
        "",
        " ",
        "nan",
        "装置",
    ];
    lines.extend(notes.map(|note| ("note", text(note))));
    lines.push(("note", None));
    lines.extend([("door", flag(true)), ("door", flag(false)), ("door", None)]);
    let log = written("values", |sink| {
        sink.header("custom_values", &value_codebook(true)).unwrap();
        start(sink);
        for (i, (type_name, value)) in lines.iter().enumerate() {
            let value = args([("value", value.clone())]);
            sink.custom(i as f64, type_name, &value).unwrap();
        }
        sink.custom(lines.len() as f64, "count", &args([])).unwrap();
        sink.custom(1e16, "mark", &args([])).unwrap();
    });
    assert_eq!(log, python_log("custom_values"));
}

#[test]
fn the_largest_integers_are_written_in_full() {
    let codebook = value_codebook(false);
    for value in [i64::MAX, i64::MIN] {
        let log = written("integers", |sink| {
            sink.header("s", &codebook).unwrap();
            let value = args([("value", int(value))]);
            sink.custom(1.0, "count", &value).unwrap();
        });
        assert_eq!(log, header(&codebook) + &format!("1.0\tcount\t{value}\n"));
    }
}

/// Not in a log above: Python does not compare `nan` as equal to itself, and
/// splits a line at the other two when it reads.
#[test]
fn nan_and_unicode_line_ends_are_written_as_they_are() {
    let codebook = value_codebook(false);
    let log = written("nan", |sink| {
        sink.header("s", &codebook).unwrap();
        let value = args([("value", float(f64::NAN))]);
        sink.custom(f64::NAN, "level", &value).unwrap();
        let value = args([("value", text("a\u{2028}b\u{85}c"))]);
        sink.custom(1.0, "note", &value).unwrap();
    });
    let body = "nan\tlevel\tnan\n1.0\tnote\ta\u{2028}b\u{85}c\n";
    assert_eq!(log, header(&codebook) + body);
}

#[test]
fn rewriting_a_python_log_gives_the_same_bytes() {
    for name in ["trials", "custom_values"] {
        let text = python_log(name);
        let parsed = parse_all(&text).unwrap();
        assert_eq!(write_through_sink(&parsed).unwrap(), text, "{name}");
    }
}

// --- values that do not fit their column -------------------------------------

#[test]
fn a_value_of_another_type_than_its_column_is_refused() {
    let values = [
        int(1),
        float(1.0),
        float(2.7),
        float(f64::NAN),
        float(f64::INFINITY),
        text("3"),
        text("x"),
        text(""),
        text("-"),
        flag(true),
        flag(false),
    ];
    let fits = |type_name: &str, value: &Value| match value {
        Value::Int(_) => type_name == "count" || type_name == "level",
        Value::Float(_) => type_name == "level",
        Value::Str(_) => type_name == "note",
        Value::Bool(_) => type_name == "door",
    };
    for optional in [false, true] {
        let codebook = value_codebook(optional);
        for type_name in ["count", "level", "note", "door"] {
            for value in &values {
                if fits(type_name, value.as_ref().unwrap()) {
                    continue;
                }
                let refused = args([("value", value.clone())]);
                assert_refused(
                    &codebook,
                    type_name,
                    &refused,
                    |e| matches!(e, OklError::Record(m) if m.contains("\"value\" is declared")),
                );
            }
        }
    }
}

#[test]
fn a_required_column_needs_a_value() {
    for type_name in ["count", "level", "note", "door"] {
        for refused in [args([]), args([("value", None)])] {
            assert_refused(
                &value_codebook(false),
                type_name,
                &refused,
                |e| matches!(e, OklError::Record(m) if m.contains("required field \"value\"")),
            );
        }
    }
}

#[test]
fn a_name_that_is_no_column_is_refused_even_without_a_value() {
    for (type_name, refused) in [
        ("mark", args([("other", None)])),
        ("count", args([("value", int(1)), ("other", None)])),
    ] {
        assert_refused(
            &value_codebook(true),
            type_name,
            &refused,
            |e| matches!(e, OklError::Record(m) if m.contains("no field \"other\"")),
        );
    }
}

#[test]
fn a_known_extension_type_is_written_with_the_columns_of_the_header() {
    let mut codebook = canonical_codebook();
    codebook.set(SYNC_PULSE, vec![field("channel", FieldType::Str, false)]);
    let log = written("other-columns", |sink| {
        sink.header("s", &codebook).unwrap();
        let channel = args([("channel", text("camera"))]);
        sink.custom(1.0, SYNC_PULSE, &channel).unwrap();
    });
    assert_eq!(log, header(&codebook) + "1.0\tsync_pulse\tcamera\n");
}

#[test]
fn a_canonical_type_is_refused_as_such_if_the_codebook_lacks_it() {
    let mut codebook = Codebook::default();
    codebook.set("mark", vec![]);
    let refused = args([("stimulus", text("tone"))]);
    assert_refused(
        &codebook,
        "stimulus_off",
        &refused,
        |e| matches!(e, OklError::Record(m) if m.contains("is a canonical type")),
    );
}
