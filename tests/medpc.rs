//! MED-PC data files, compared with what the Python session-recorder made of
//! them (`scripts/gen_medpc_logs.py`). Files and values are made up.

mod common;
#[allow(dead_code)]
#[path = "../examples/dump_medpc.rs"]
mod dump_medpc;

use common::{fixture, temp_path, txt_files};
use session_recorder::format::{canonical_codebook, FieldType};
use session_recorder::medpc::{
    guess_protocol, medpc_codebook, medpc_to_okl, read_medpc, split_code, Converted,
    DeclaredCounts, MedPcFormat, MedPcHeader, MedPcSession, Protocol, Row, HEAD_ENTRY, HEAD_EXIT,
    PROTOCOLS,
};
use session_recorder::{
    read_log, OklError, OnUnknown, PhaseKind, ResponseEvent, SessionEvent, SessionLog, Value,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn input(name: &str) -> PathBuf {
    fixture(&format!("medpc/input/{name}.txt"))
}

fn session(name: &str) -> MedPcSession {
    let mut sessions = read_medpc(input(name)).unwrap();
    assert_eq!(sessions.len(), 1, "{name}");
    sessions.remove(0)
}

fn read_text(name: &str, text: &str) -> Result<Vec<MedPcSession>, OklError> {
    read_bytes(&format!("{name}.txt"), text.as_bytes())
}

fn read_bytes(file_name: &str, bytes: &[u8]) -> Result<Vec<MedPcSession>, OklError> {
    let path = temp_path(&format!("medpc-{file_name}")).with_file_name(file_name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    read_medpc(path)
}

fn error<T>(result: Result<T, OklError>) -> String {
    match result {
        Err(OklError::MedPc(message)) => message,
        Err(e) => panic!("another error: {e}"),
        Ok(_) => panic!("no error"),
    }
}

fn convert(name: &str, protocol: Option<&Protocol>) -> (Converted, SessionLog) {
    let path = temp_path(&format!("medpc-convert-{name}"));
    let converted = medpc_to_okl(&session(name), &path, protocol).unwrap();
    (converted, read_log(&path, OnUnknown::Error).unwrap())
}

/// How many lines of each type the log has.
fn counts(log: &SessionLog) -> BTreeMap<&str, usize> {
    let phases = log.phase_markers.iter().map(|m| match m.kind {
        PhaseKind::Enter => "phase_enter",
        PhaseKind::Exit => "phase_exit",
    });
    let records = log.raw_records.iter().map(|r| r.type_name.as_str());
    let mut counts = BTreeMap::new();
    for name in phases.chain(records) {
        *counts.entry(name).or_default() += 1;
    }
    counts
}

fn meta<'a>(log: &'a SessionLog, key: &str) -> Option<&'a Value> {
    let mut entries = log.meta.metadata.iter();
    entries.find(|(k, _)| k == key).map(|(_, v)| v)
}

fn text(s: &str) -> Value {
    Value::Str(s.to_string())
}

/// How many of the events of an array have this code.
fn with_code(session: &MedPcSession, letter: char, code: &str) -> usize {
    let events = session.arrays[&letter].iter();
    events.filter(|e| split_code(e).unwrap().1 == code).count()
}

// What Python gave.

#[test]
fn every_file_is_read_as_python_reads_it() {
    let files = txt_files(&fixture("medpc/input"));
    assert_eq!(files.len(), 10);
    for path in files {
        let name = path.file_stem().unwrap().to_str().unwrap();
        let python = std::fs::read_to_string(fixture(&format!("medpc/{name}.dump"))).unwrap();
        assert_eq!(dump_medpc::read_lines(&path), python, "{name}");
    }
}

#[test]
fn every_session_is_converted_to_the_bytes_that_python_writes() {
    for (name, protocol) in [
        ("training", None),
        ("vdrl", None),
        ("R3_inhibition", None),
        ("progressive_ratio", Some("mccutcheon-prpr")),
        ("no_events", Some("mccutcheon-prpr")),
        ("magazine", Some("mccutcheon-prpr")),
    ] {
        let path = temp_path(&format!("medpc-bytes-{name}"));
        let protocol = protocol.map(|name| Protocol::named(name).unwrap());
        medpc_to_okl(&session(name), &path, protocol.as_ref()).unwrap();
        let python = std::fs::read_to_string(fixture(&format!("medpc/{name}.txt"))).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), python, "{name}");
    }
}

// Reading.

#[test]
fn split_code_keeps_codes_that_float_rounding_would_merge() {
    for (token, tick, code) in [
        ("2436.110", 2436, "110"),
        ("2432.100", 2432, "100"),
        ("0.999", 0, "999"),
        ("12", 12, ""),
        (".5", 0, "5"),
        (" +1_0.5.2 ", 10, "5.2"),
    ] {
        assert_eq!(split_code(token).unwrap(), (tick, code), "{token}");
    }
    for token in ["-987.987", "1e3.5", "x", "+.5"] {
        assert!(matches!(split_code(token), Err(OklError::MedPc(_))));
    }
    assert_eq!(
        split_code(&format!("{}.5", i64::MAX)).unwrap(),
        (i64::MAX, "5")
    );
    let larger = format!("{}.5", i64::MAX as u64 + 1);
    assert!(error(split_code(&larger)).contains("64 bits"));
}

#[test]
fn an_annotated_header_with_mixed_line_ends_is_read() {
    let s = session("training");
    assert_eq!(s.format, MedPcFormat::Annotated);
    assert!(s.header.file.unwrap().ends_with("training.txt"));
    assert_eq!(s.header.subject.as_deref(), Some("S1"));
    assert_eq!(s.header.msn.as_deref(), Some("Training"));
    assert_eq!(s.header.start_time.as_deref(), Some("9:05:07"));
    assert_eq!(s.arrays[&'A'][1], "60000.000");
    assert_eq!(s.arrays[&'C'].len(), 78); // one column
    assert_eq!(s.scalars[&'D'], "0.000");
    assert_eq!(s.declared, None);
}

#[test]
fn five_columns_and_an_empty_subject_are_read() {
    let s = session("R3_inhibition");
    assert_eq!(s.header.subject.as_deref(), Some(""));
    assert_eq!(s.header.msn.as_deref(), Some("A inhibicion"));
    assert_eq!(s.arrays[&'J'].len(), 83);
    assert_eq!(s.arrays[&'J'][..3], ["0.999", "2474.987", "2524.100"]);
}

#[test]
fn an_annotated_file_can_hold_several_sessions_and_comments() {
    let sessions = read_medpc(input("two_sessions")).unwrap();
    let [first, second] = sessions.as_slice() else {
        panic!("{} sessions", sessions.len());
    };
    assert_eq!(first.header.start_date.as_deref(), Some("1/2/24"));
    assert_eq!(first.arrays[&'C'], ["1.200", "5.200"]);
    assert_eq!(second.header.start_time.as_deref(), Some("10:00:00"));
    let file = second.header.file.as_deref();
    assert_eq!(file, Some("C:\\MED-PC\\DATA\\demo"));
    assert!(second.arrays[&'C'].is_empty());
}

#[test]
fn a_stripped_file_with_variable_identification_is_read() {
    let s = session("progressive_ratio");
    assert_eq!(s.format, MedPcFormat::StrippedVarid);
    assert_eq!(s.header.subject.as_deref(), Some("S3.1"));
    assert_eq!(s.header.experiment.as_deref(), Some("PR4_day1"));
    assert_eq!(s.header.start_time.as_deref(), Some("9:05:07"));
    assert_eq!(s.header.file, None);
    assert_eq!(s.header.msn, None);
    assert_eq!(s.arrays[&'B'][..2], ["-1", "5.385008729584443"]);
    assert_eq!(s.arrays[&'Z'].len(), 30);
    assert_eq!(s.scalars[&'T'], "1411.74961880893102");
    let declared = DeclaredCounts {
        scalars: 23,
        arrays: 3,
    };
    assert_eq!(s.declared, Some(declared));
}

#[test]
fn files_that_cannot_be_read_are_refused() {
    let refused = |name: &str| error(read_medpc(input(name)));
    assert!(refused("format_2").contains("FORMAT 2 / 3"));
    assert!(refused("condensed").contains("CONDENSED"));
    assert!(refused("row_gap").contains(":6: array C row starts at 5, expected 2"));
    assert!(error(read_text("empty", " \r\n")).contains("empty MED-PC file"));
    assert!(error(read_text("other", "hello\n")).contains("not a recognised"));
    let missing = read_medpc(input("there_is_no_such_file"));
    assert!(matches!(missing, Err(OklError::Io(_))));
}

#[test]
fn every_byte_is_a_character_of_latin_1() {
    let bytes = b"Start Date: 1/2/24\x85Subject:\xa0\xe9\x1f\x0bC:\x0c\x1f0:\xa01.200\x1f2.200\n";
    let s = &read_bytes("latin_1.txt", bytes).unwrap()[0];
    assert_eq!(s.header.subject.as_deref(), Some("é"));
    assert_eq!(s.arrays[&'C'], ["1.200", "2.200"]);
}

// Converting: the counts are those of the source file.

#[test]
fn a_training_session_is_converted() {
    let s = session("training");
    assert_eq!(guess_protocol(&s).unwrap().name, "bernardy-training");
    let (converted, log) = convert("training", None);
    assert_eq!(converted.source_events, 78);
    assert_eq!((converted.primary(), converted.synthesised()), (78, 0));
    assert!(converted.unmapped.is_empty());
    let (responses, reinforcers) = (with_code(&s, 'C', "200"), with_code(&s, 'C', "400"));
    assert_eq!((responses, reinforcers), (60, 16));
    let expected = [
        ("reinforcer_start", reinforcers),
        ("response", responses),
        ("state_change", 2),
    ];
    assert_eq!(counts(&log), BTreeMap::from(expected));
    assert_eq!(meta(&log, "schedule.spec_dsl"), Some(&text("VI 15s")));
    assert_eq!(log.meta.subject_id.as_deref(), Some("S1"));
    let first = ResponseEvent {
        id: 1,
        timestamp: 0.22,
        operandum: Some(0),
        device_time: None,
    };
    assert_eq!(log.events[1], first.into());
}

#[test]
fn a_code_without_a_meaning_is_counted() {
    let s = session("vdrl");
    let (converted, log) = convert("vdrl", None);
    assert_eq!(converted.source_events, 58);
    assert_eq!(with_code(&s, 'D', "678"), 16);
    let unmapped = BTreeMap::from([("678".to_string(), 16)]);
    assert_eq!(converted.unmapped, unmapped);
    assert_eq!((converted.primary(), converted.synthesised()), (42, 0));
    let expected = [
        ("reinforcer_end", 8),
        ("reinforcer_start", 8),
        ("response", 24),
        ("state_change", 2),
    ];
    assert_eq!(counts(&log), BTreeMap::from(expected));
    assert_eq!(meta(&log, "medpc.unmapped_codes"), Some(&text(".678:16")));
    assert_eq!(meta(&log, "medpc.source_events"), Some(&Value::Int(58)));
    assert_eq!(meta(&log, "schedule.spec_dsl"), None); // VDRL has no DSL form
}

#[test]
fn an_inhibition_session_is_converted() {
    let (converted, log) = convert("R3_inhibition", None);
    assert_eq!((converted.source_events, converted.primary()), (83, 83));
    assert!(converted.unmapped.is_empty());
    // The start of PCI, four A+ offsets, the component DRL and FINISHED.
    assert_eq!(converted.synthesised(), 7);
    let expected = [
        ("component_change", 8 + 8 + 4 + 4 + 1),
        (HEAD_ENTRY, 12),
        (HEAD_EXIT, 12),
        ("phase_enter", 2),
        ("phase_exit", 2),
        ("reinforcer_start", 8 + 7),
        ("response", 20),
        ("state_change", 2),
    ];
    assert_eq!(counts(&log), BTreeMap::from(expected));
    assert_eq!(counts(&log).values().sum::<usize>(), 90);
    let phases: Vec<_> = log
        .phase_markers
        .iter()
        .map(|m| (m.kind, m.label.as_str()))
        .collect();
    let expected = [
        (PhaseKind::Enter, "PCI"),
        (PhaseKind::Exit, "PCI"),
        (PhaseKind::Enter, "DRL"),
        (PhaseKind::Exit, "DRL"),
    ];
    assert_eq!(phases, expected);
    // Head entries stay out of the events.
    let responses = log.events.iter();
    let responses = responses.filter(|e| matches!(e, SessionEvent::Response(_)));
    assert_eq!(responses.count(), 20);
    assert_eq!(log.meta.subject_id.as_deref(), Some("R3"));
    let first = log.events.iter().find_map(|e| match e {
        SessionEvent::ReinforcerStart(e) => Some(e),
        _ => None,
    });
    assert_eq!(first.unwrap().operandum, None);
}

#[test]
fn a_progressive_ratio_session_is_converted() {
    assert!(guess_protocol(&session("progressive_ratio")).is_none());
    let protocol = Protocol::named("mccutcheon-prpr").unwrap();
    let (converted, log) = convert("progressive_ratio", Some(&protocol));
    // B and D without the leading -1.
    assert_eq!((converted.source_events, converted.primary()), (44, 44));
    assert_eq!(converted.synthesised(), 2);
    let SessionEvent::Response(first) = &log.events[1] else {
        panic!("{:?}", log.events[1]);
    };
    assert_eq!((first.id, first.timestamp), (1, 5.385008729584443));
    assert_eq!(log.raw_records.last().unwrap().timestamp, 1411.749618808931);
    assert_eq!(meta(&log, "medpc.pr.step"), Some(&text("4")));
    assert_eq!(log.meta.subject_id.as_deref(), Some("S3.1"));
}

#[test]
fn a_session_without_events_is_converted() {
    let protocol = Protocol::named("mccutcheon-prpr").unwrap();
    let (converted, log) = convert("no_events", Some(&protocol));
    assert_eq!(converted.source_events, 0);
    assert_eq!(counts(&log), BTreeMap::from([("state_change", 2)]));
    assert_eq!(meta(&log, "schedule.spec_dsl"), Some(&text("FR 2")));
}

#[test]
fn magazine_training_has_no_time_stamps() {
    let protocol = Protocol::named("mccutcheon-prpr").unwrap();
    let (converted, log) = convert("magazine", Some(&protocol));
    assert_eq!(converted.source_events, 0);
    assert_eq!(counts(&log), BTreeMap::from([("state_change", 2)]));
    assert_eq!(meta(&log, "medpc.var.A"), Some(&text("30")));
}

#[test]
fn a_stripped_file_needs_a_protocol() {
    let path = temp_path("medpc-no-protocol");
    let message = error(medpc_to_okl(&session("progressive_ratio"), &path, None));
    assert!(message.contains("cannot infer a protocol"), "{message}");
    assert!(!path.exists());
    let message = error(Protocol::named("nope").map(|_| ()));
    assert!(message.contains("unknown protocol"), "{message}");
    for protocol in PROTOCOLS {
        let found = Protocol::named(protocol.name).unwrap();
        assert_eq!(found.name, protocol.name);
    }
}

#[test]
fn a_variant_of_the_program_uses_the_same_protocol() {
    let mut s = session("R3_inhibition");
    s.header.msn = Some("A inhibicion c7".to_string());
    assert_eq!(guess_protocol(&s).unwrap().name, "sosa-inh");
    s.header.msn = None;
    assert!(guess_protocol(&s).is_none());
}

#[test]
fn the_codebook_adds_the_head_entries_to_the_canonical_types() {
    let (ours, canonical) = (medpc_codebook(), canonical_codebook());
    let names: Vec<_> = ours.iter().map(|(name, _)| name).collect();
    let (shared, added) = names.split_at(canonical.iter().count());
    assert!(shared.iter().all(|n| ours.get(n) == canonical.get(n)));
    assert_eq!(added, [HEAD_ENTRY, HEAD_EXIT]);
    for name in added {
        let [id] = ours.get(name).unwrap() else {
            panic!("{name}");
        };
        assert_eq!(
            (id.name.as_str(), id.ty, id.optional),
            ("id", FieldType::Int, false)
        );
    }
}

// A protocol of the caller.

/// Each event of array E is a response; `lost` of them are not accounted for.
fn responses(session: &MedPcSession, lost: usize) -> Result<Converted, OklError> {
    let events = &session.arrays[&'E'];
    let mut rows = Vec::new();
    for (n, token) in events.iter().skip(lost).enumerate() {
        rows.push(Row {
            timestamp: split_code(token)?.0 as f64,
            type_name: "response".to_string(),
            args: vec![("id".to_string(), Some(Value::Int(n as i64 + 1)))],
            synthesised: false,
        });
    }
    Ok(Converted {
        rows,
        source_events: events.len(),
        unmapped: BTreeMap::new(),
        metadata: vec![("medpc.box".to_string(), Value::Int(9))],
    })
}

fn own_session() -> MedPcSession {
    MedPcSession {
        format: MedPcFormat::Annotated,
        header: MedPcHeader {
            box_id: Some("1".to_string()),
            end_time: Some("10:00:00".to_string()),
            ..MedPcHeader::default()
        },
        scalars: BTreeMap::new(),
        arrays: BTreeMap::from([('E', vec!["1.1".to_string(), "2.1".to_string()])]),
        source: PathBuf::from("own"),
        declared: None,
    }
}

#[test]
fn a_protocol_of_the_caller_is_used() {
    let path = temp_path("medpc-own");
    let lost = 0;
    let protocol = Protocol {
        name: "own",
        convert: &|s| responses(s, lost),
    };
    medpc_to_okl(&own_session(), &path, Some(&protocol)).unwrap();
    let log = read_log(&path, OnUnknown::Error).unwrap();
    assert_eq!(log.events.len(), 2);
    assert_eq!(log.meta.session_name, "own");
    assert_eq!(meta(&log, "medpc.protocol"), Some(&text("own")));
    // An entry of the protocol takes the place of the one from the header.
    let keys: Vec<_> = log.meta.metadata.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys[4..], ["medpc.box", "medpc.end_time"]);
    assert_eq!(meta(&log, "medpc.box"), Some(&Value::Int(9)));
}

#[test]
fn a_protocol_that_loses_an_event_is_refused() {
    let path = temp_path("medpc-lost");
    let protocol = Protocol {
        name: "own",
        convert: &|s| responses(s, 1),
    };
    let message = error(medpc_to_okl(&own_session(), &path, Some(&protocol)));
    assert!(message.contains("1 primary + 0 unmapped != 2 source"));
    assert!(!path.exists());
}

#[test]
fn nothing_is_written_when_a_row_does_not_fit_the_codebook() {
    let path = temp_path("medpc-bad-row");
    let protocol = Protocol {
        name: "own",
        convert: &|s| {
            let mut converted = responses(s, 0)?;
            converted.rows[1].type_name = "nope".to_string();
            Ok(converted)
        },
    };
    let result = medpc_to_okl(&own_session(), &path, Some(&protocol));
    assert!(matches!(result, Err(OklError::UnknownType(t)) if t == "nope"));
    assert!(!path.exists());
}

#[test]
fn converting_again_replaces_the_log() {
    let path = temp_path("medpc-again");
    medpc_to_okl(&session("training"), &path, None).unwrap();
    medpc_to_okl(&session("vdrl"), &path, None).unwrap();
    let python = std::fs::read(fixture("medpc/vdrl.txt")).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), python);
}

// The header of the log. `scripts/check_python_medpc.py` has the same values.

/// A session of the training program with this array A.
fn training(a: &[&str]) -> MedPcSession {
    let a = a.iter().map(|v| v.to_string()).collect();
    let mut s = own_session();
    s.header.msn = Some("Training".to_string());
    s.arrays = BTreeMap::from([('A', a), ('C', vec!["0.111".to_string()])]);
    s
}

fn convert_own(name: &str, s: &MedPcSession, protocol: Option<&Protocol>) -> SessionLog {
    let path = temp_path(&format!("medpc-header-{name}"));
    medpc_to_okl(s, &path, protocol).unwrap();
    read_log(&path, OnUnknown::Error).unwrap()
}

#[test]
fn the_start_is_written_if_its_date_and_time_exist() {
    for (date, time, expected) in [
        ("1/2/24", "9:05:07", Some("2024-01-02T09:05:07")),
        ("12/31/68", "23:59:59", Some("2068-12-31T23:59:59")),
        ("12/31/69", " 9:5:7 ", Some("1969-12-31T09:05:07")),
        ("2/29/00", "00:00:00", Some("2000-02-29T00:00:00")),
        ("1/ 2/24", "0:0:0", Some("2024-01-02T00:00:00")),
        ("2/29/24", "0:0:0", Some("2024-02-29T00:00:00")),
        ("2/29/23", "9:05:07", None),
        ("4/31/24", "9:05:07", None),
        ("13/1/24", "9:05:07", None),
        ("1/2/2024", "9:05:07", None),
        ("001/2/24", "9:05:07", None),
        ("1/2/24", "24:00:00", None),
        ("1/2/24", "9:00:60", None),
        ("1/2/24", "9:05", None),
        ("1/2/24", "", None),
        ("", "9:05:07", None),
    ] {
        let mut s = training(&[]);
        s.header.start_date = Some(date.to_string());
        s.header.start_time = Some(time.to_string());
        let start = convert_own("start", &s, None).meta.wall_clock_start;
        assert_eq!(start.as_deref(), expected, "{date} {time}");
    }
}

#[test]
fn the_file_name_gives_a_missing_subject() {
    for (file, expected) in [
        ("demo Subject S4.txt", Some("S4")),
        ("SubjectS4.txt", Some("S4")),
        ("Subject a Subject b.txt", Some("b")),
        ("Subject a b.txt", None),
        ("Subject.txt", None),
        // The id stands where a suffix is looked for.
        ("demo.Subject S4", None),
        ("x_R12_y.txt", Some("R12")),
        ("R12", Some("R12")),
        ("xR12_R1a_R.txt", None),
        ("R1_Subject S4.txt", Some("S4")),
    ] {
        let mut s = training(&[]);
        s.source = PathBuf::from("R9_dir").join(file);
        let subject = convert_own("subject", &s, None).meta.subject_id;
        assert_eq!(subject.as_deref(), expected, "{file}");
        s.header.subject = Some(" S1 ".to_string());
        let subject = convert_own("subject", &s, None).meta.subject_id;
        assert_eq!(subject.as_deref(), Some("S1"));
    }
}

#[test]
fn an_interval_is_spelled_with_six_digits() {
    for (interval, expected) in [
        ("30.000", Some("VI 30s")),
        ("1e1", Some("VI 10s")),
        ("2.5", Some("VI 2.5s")),
        ("100000.5", Some("VI 100000s")),
        ("100001.5", Some("VI 100002s")),
        ("999999.5", Some("VI 1e+06s")),
        ("1234567", Some("VI 1.23457e+06s")),
        ("0.0001", Some("VI 0.0001s")),
        ("0.00001", Some("VI 1e-05s")),
        ("inf", Some("VI infs")),
        ("0", None),
        ("-3", None),
        ("nan", None),
    ] {
        let s = training(&["0", "0", "0", "0", interval]);
        let log = convert_own("interval", &s, None);
        let spec = meta(&log, "schedule.spec_dsl").cloned();
        assert_eq!(spec, expected.map(text), "{interval}");
    }
    let s = training(&["0", "0", "0", "0", "x"]);
    assert!(error(medpc_to_okl(&s, temp_path("medpc-interval-x"), None)).contains("not a number"));
}

#[test]
fn responses_and_reinforcers_are_put_in_the_order_of_their_times() {
    let values = |v: &[&str]| v.iter().map(|v| v.to_string()).collect::<Vec<_>>();
    let mut s = own_session();
    s.arrays = BTreeMap::from([
        ('B', values(&["-1", "nan", "3", "0", "inf", "3.0"])),
        ('D', values(&["-1", "3", "-0.0", "1"])),
    ]);
    s.scalars = BTreeMap::from([('A', "5.9".to_string())]);
    let protocol = Protocol::named("mccutcheon-prpr").unwrap();
    let log = convert_own("order", &s, Some(&protocol));
    let order: Vec<_> = log.raw_records[1..]
        .iter()
        .map(|r| (r.type_name.as_str(), r.timestamp.to_string()))
        .collect();
    let expected = [
        ("response", "0"),
        ("reinforcer_start", "-0"),
        ("reinforcer_start", "1"),
        ("response", "3"),
        ("response", "3"),
        ("reinforcer_start", "3"),
        ("response", "inf"),
        ("response", "NaN"),
    ]
    .map(|(name, t)| (name, t.to_string()));
    assert_eq!(order, expected);

    s.scalars.insert('A', "4".to_string());
    let refused = medpc_to_okl(&s, temp_path("medpc-order"), Some(&protocol));
    assert!(error(refused).contains("A = 4 but 5 time stamps"));
}
