//! The extension types: the port to the apparatus, and sync pulses.
//!
//! The logs they are compared with were written by the Python session-recorder
//! (`scripts/gen_extension_logs.py`); the calls here are the ones made there.

mod common;

use common::{fixture, parse_all, temp_path, write_all, write_through_sink};
use session_recorder::format::{
    apparatus_codebook, canonical_codebook, sync_pulse_codebook, Codebook, Field, FieldType,
    APPARATUS_DISCONNECTED, APPARATUS_RECONNECTED, APPARATUS_RESUMED, REINFORCER_UNDELIVERED,
    SYNC_PULSE,
};
use session_recorder::{
    read_log, BackgroundOklSink, EventSink, MemorySink, OklError, OklSink, OnUnknown,
    ReinforcerEndEvent, ReinforcerStartEvent, ResponseEvent, SessionMeta, SessionState,
    StateChangeEvent, Value,
};

const FILES: [&str; 4] = [
    "no_extension",
    "apparatus",
    "sync_pulse",
    "apparatus_sync_pulse",
];

fn both() -> Codebook {
    let mut codebook = apparatus_codebook();
    for (name, fields) in sync_pulse_codebook().iter() {
        codebook.set(name, fields.to_vec());
    }
    codebook
}

/// Make the calls of the Python script on any of the sinks.
macro_rules! write_log {
    ($sink:expr, $name:expr) => {{
        let (sink, name) = (&mut $sink, $name);
        let meta = SessionMeta::new(name, "monotonic", 0.0);
        match name {
            "no_extension" => sink.write_header(&meta)?,
            "apparatus" => sink.write_header_with_codebook(&meta, &apparatus_codebook())?,
            "sync_pulse" => sink.write_header_with_codebook(&meta, &sync_pulse_codebook())?,
            _ => sink.write_header_with_codebook(&meta, &both())?,
        }
        let start = StateChangeEvent {
            from_state: SessionState::Idle,
            to_state: SessionState::Running,
            timestamp: 0.0,
        };
        sink.emit(&start.into())?;
        if name.contains("sync_pulse") {
            sink.write_sync_pulse(0.25, 1, Some(100.247))?;
            sink.emit(&response(0, 0.5, Some(0), None).into())?;
            sink.write_sync_pulse(0.75, 2, None)?;
            sink.write_sync_pulse(1.25, 4, None)?;
        }
        if name.contains("apparatus") {
            sink.emit(&response(1, 1.5, Some(0), Some(101.5)).into())?;
            sink.emit(&reinforcer_start(1, 1.5, Some(0)).into())?;
            let cause = "write failed:\t[Errno 6]\nDevice \\ 装置 not configured";
            sink.write_apparatus_disconnected(
                1.5,
                "write",
                1.5001,
                Some(101.5),
                cause,
                "reinforcers",
            )?;
            sink.write_reinforcer_undelivered(1.5, 1, Some(0), "write_failed")?;
            sink.emit(&reinforcer_end(1, 4.5, Some(0)).into())?;
            sink.write_apparatus_reconnected(5.0, "reinforcers", 5.0, 3.4999)?;
            sink.write_apparatus_disconnected(6.0, "read", 6.0, None, "-", "both")?;
            sink.emit(&reinforcer_start(2, 7.0, None).into())?;
            sink.write_reinforcer_undelivered(7.0, 2, None, "disconnected")?;
            sink.emit(&reinforcer_end(2, 10.0, None).into())?;
            sink.write_apparatus_reconnected(1e16, "both", 1e16, 0.1 + 0.2)?;
            sink.emit(&response(2, 1e16, None, Some(1e-5)).into())?;
            sink.write_apparatus_resumed(1e16, 1e-5, Some(true), Some(0))?;
            sink.write_apparatus_resumed(1e16, -0.0, Some(false), Some(1 << 32))?;
            sink.write_apparatus_resumed(1e16, 3.0, None, None)?;
        }
    }};
}

fn response(id: i64, t: f64, operandum: Option<i64>, device_time: Option<f64>) -> ResponseEvent {
    ResponseEvent {
        id,
        timestamp: t,
        operandum,
        device_time,
    }
}

fn reinforcer_start(id: i64, timestamp: f64, operandum: Option<i64>) -> ReinforcerStartEvent {
    ReinforcerStartEvent {
        id,
        timestamp,
        operandum,
        potency: 1.0,
    }
}

fn reinforcer_end(id: i64, timestamp: f64, operandum: Option<i64>) -> ReinforcerEndEvent {
    ReinforcerEndEvent {
        id,
        timestamp,
        operandum,
    }
}

fn python_log(name: &str) -> String {
    std::fs::read_to_string(fixture(&format!("okl/{name}.txt"))).unwrap()
}

#[test]
fn the_same_calls_write_the_bytes_that_python_writes() -> Result<(), OklError> {
    for name in FILES {
        let mut memory = MemorySink::new(Vec::new());
        write_log!(memory, name);
        assert_eq!(memory.into_string(), python_log(name), "{name}");

        let path = temp_path(name);
        let mut file = OklSink::new(&path)?;
        write_log!(file, name);
        assert_eq!(std::fs::read_to_string(&path)?, python_log(name), "{name}");

        let path = temp_path(&format!("{name}-background"));
        let mut background = BackgroundOklSink::new(&path)?;
        write_log!(background, name);
        background.close()?;
        assert_eq!(std::fs::read_to_string(&path)?, python_log(name), "{name}");
    }
    Ok(())
}

#[test]
fn rewriting_a_python_log_gives_the_same_bytes() {
    for name in FILES {
        let text = python_log(name);
        let parsed = parse_all(&text).unwrap();
        assert_eq!(write_all(&parsed).unwrap(), text, "{name}");
        assert_eq!(write_through_sink(&parsed).unwrap(), text, "{name}");
    }
}

#[test]
fn the_codebooks_add_their_types_to_the_canonical_ones() {
    let canonical = canonical_codebook();
    let added = |codebook: &Codebook| -> Vec<String> {
        for (name, fields) in canonical.iter() {
            assert_eq!(codebook.get(name), Some(fields));
        }
        let names = codebook.iter().map(|(name, _)| name.to_string());
        names.skip(canonical.iter().count()).collect()
    };
    let apparatus = [
        APPARATUS_DISCONNECTED,
        APPARATUS_RECONNECTED,
        APPARATUS_RESUMED,
        REINFORCER_UNDELIVERED,
    ];
    assert_eq!(added(&apparatus_codebook()), apparatus);
    assert_eq!(added(&sync_pulse_codebook()), [SYNC_PULSE]);
}

#[test]
fn what_was_written_is_read_back() {
    let log = read_log(fixture("okl/apparatus_sync_pulse.txt"), OnUnknown::Error).unwrap();
    assert_eq!(log.codebook, both());
    assert_eq!(log.events.len(), 8, "the extension types are not events");
    let of = |name: &str| -> Vec<_> {
        let records = log.raw_records.iter();
        records.filter(|r| r.type_name == name).collect()
    };
    let text = |s: &str| Some(Value::Str(s.to_string()));

    let gone = of(APPARATUS_DISCONNECTED);
    assert_eq!(
        gone[0].get("cause").cloned(),
        text("write failed:\t[Errno 6]\nDevice \\ 装置 not configured")
    );
    assert_eq!(gone[0].get("device_time"), Some(&Value::Float(101.5)));
    assert_eq!(gone[1].get("cause").cloned(), text("-"));
    assert_eq!(gone[1].get("device_time"), None);
    let back = of(APPARATUS_RECONNECTED);
    assert_eq!(back[0].get("outage"), Some(&Value::Float(3.4999)));
    let resumed = of(APPARATUS_RESUMED);
    assert_eq!(resumed[0].get("device_restarted"), Some(&Value::Bool(true)));
    assert_eq!(resumed[1].get("lost_lines"), Some(&Value::Int(1 << 32)));
    assert_eq!(resumed[2].get("device_restarted"), None);
    let undelivered = of(REINFORCER_UNDELIVERED);
    assert_eq!(undelivered[0].get("id"), Some(&Value::Int(1)));
    assert_eq!(undelivered[1].get("reason").cloned(), text("disconnected"));
    let pulses: Vec<_> = of(SYNC_PULSE)
        .iter()
        .map(|r| {
            (
                r.timestamp,
                r.get("id").cloned(),
                r.get("device_time").cloned(),
            )
        })
        .collect();
    assert_eq!(
        pulses,
        [
            (0.25, Some(Value::Int(1)), Some(Value::Float(100.247))),
            (0.75, Some(Value::Int(2)), None),
            (1.25, Some(Value::Int(4)), None),
        ]
    );
}

type Write = fn(&mut MemorySink) -> Result<(), OklError>;

const WRITERS: [(&str, Write); 5] = [
    (APPARATUS_DISCONNECTED, |s| {
        s.write_apparatus_disconnected(2.0, "read", 2.0, None, "gone", "both")
    }),
    (APPARATUS_RECONNECTED, |s| {
        s.write_apparatus_reconnected(4.5, "both", 4.5, 2.5)
    }),
    (APPARATUS_RESUMED, |s| {
        s.write_apparatus_resumed(5.0, 0.5, None, None)
    }),
    (REINFORCER_UNDELIVERED, |s| {
        s.write_reinforcer_undelivered(3.0, 7, None, "disconnected")
    }),
    (SYNC_PULSE, |s| s.write_sync_pulse(1.0, 1, None)),
];

fn open(codebook: &Codebook) -> MemorySink {
    let mut sink = MemorySink::new(Vec::new());
    sink.write_header_with_codebook(&SessionMeta::new("s", "c", 0.0), codebook)
        .unwrap();
    sink
}

#[test]
fn a_type_the_header_does_not_declare_is_refused_and_nothing_is_written() {
    for (name, write) in WRITERS {
        let other = if name == SYNC_PULSE {
            apparatus_codebook()
        } else {
            sync_pulse_codebook()
        };
        for codebook in [canonical_codebook(), Codebook::default(), other] {
            let before = open(&codebook).into_string();
            assert!(!before.contains(name));
            let mut sink = open(&codebook);
            let refused = write(&mut sink);
            assert!(matches!(refused, Err(OklError::UnknownType(t)) if t == name));
            assert_eq!(sink.into_string(), before, "{name}");
        }
    }
}

#[test]
fn a_type_declared_with_other_columns_is_refused_and_nothing_is_written() {
    for (name, write) in WRITERS {
        let mut codebook = both();
        let mut fields = codebook.get(name).unwrap().to_vec();
        fields.push(Field {
            name: "more".to_string(),
            ty: FieldType::Int,
            optional: true,
        });
        codebook.set(name, fields);
        let before = open(&codebook).into_string();
        let mut sink = open(&codebook);
        let refused = write(&mut sink);
        assert!(matches!(refused, Err(OklError::Record(m)) if m.contains(name)));
        assert_eq!(sink.into_string(), before, "{name}");
    }
}

#[test]
fn the_header_comes_first() {
    for (name, write) in WRITERS {
        let mut sink = MemorySink::new(Vec::new());
        assert!(
            matches!(write(&mut sink), Err(OklError::Header(_))),
            "{name}"
        );
        assert_eq!(sink.into_string(), "");
    }
}

#[test]
fn an_empty_codebook_is_the_canonical_one() {
    let mut plain = MemorySink::new(Vec::new());
    plain
        .write_header(&SessionMeta::new("s", "c", 0.0))
        .unwrap();
    assert_eq!(
        open(&Codebook::default()).into_string(),
        plain.into_string()
    );
}

#[test]
fn a_header_is_written_once_whichever_way() {
    let meta = SessionMeta::new("s", "c", 0.0);
    let path = temp_path("once");
    let mut sink = OklSink::new(&path).unwrap();
    sink.write_header_with_codebook(&meta, &apparatus_codebook())
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    assert!(matches!(sink.write_header(&meta), Err(OklError::Header(_))));
    let mut again = OklSink::new(&path).unwrap();
    assert!(matches!(
        again.write_header_with_codebook(&meta, &apparatus_codebook()),
        Err(OklError::Header(_))
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}
