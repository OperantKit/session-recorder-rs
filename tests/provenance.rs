//! Versions and seeds in the header (OperantKitLog `spec/header.md` 5.1).

use session_recorder::{read_str, MemorySink, OnUnknown, Provenance, SessionMeta, Value};

fn pair(name: &str, version: &str) -> (String, String) {
    (name.to_string(), version.to_string())
}

#[test]
fn versions_and_seeds_come_back() {
    let origin = Provenance {
        versions: vec![pair("b-pkg", "2.0"), pair("a_pkg", "1.0rc1")],
        seed: Some(0),
        schedule_seed: Some(7),
    };
    let mut meta = SessionMeta::new("s", "ManualClock", 0.0);
    meta.metadata = origin.to_metadata();
    let mut sink = MemorySink::new(Vec::new());
    sink.write_header(&meta).unwrap();
    let text = sink.into_string();
    assert!(text.contains(
        "#   seed = 0\n#   schedule_seed = 7\n#   version.a_pkg = \"1.0rc1\"\n#   version.b-pkg = \"2.0\"\n"
    ));
    let read = read_str(&text, OnUnknown::Error).unwrap();
    assert_eq!(
        Provenance::from_metadata(&read.meta.metadata),
        Provenance {
            versions: vec![pair("a_pkg", "1.0rc1"), pair("b-pkg", "2.0")],
            ..origin
        }
    );
}

#[test]
fn absent_facts_and_other_types_stay_absent() {
    assert!(Provenance::default().to_metadata().is_empty());
    let other = [
        ("dsl".to_string(), Value::Str("FR 3".into())),
        ("seed".to_string(), Value::Str("1".into())),
        ("schedule_seed".to_string(), Value::Bool(true)),
        ("version.x".to_string(), Value::Int(2)),
    ];
    assert_eq!(Provenance::from_metadata(&other), Provenance::default());
}
