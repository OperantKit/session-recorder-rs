//! Splitting a log into schedule sections and phases. The logs are those of the
//! Python tests (`tests/fixtures/python_tests/`, see SOURCES.md there).

mod common;

use common::fixture;
use session_recorder::format::ParsedRecord;
use session_recorder::{
    phase_sections, read_log, schedule_sections, OklError, OnUnknown, PhaseSection,
    ScheduleSection, SessionEvent, SessionLog, SessionState, StateChangeEvent,
};

fn log(name: &str) -> SessionLog {
    read_log(
        fixture(&format!("python_tests/{name}.txt")),
        OnUnknown::Error,
    )
    .unwrap()
}

fn schedule(log: &SessionLog) -> Vec<ScheduleSection<'_>> {
    schedule_sections(log).unwrap()
}

fn phases(log: &SessionLog) -> Vec<PhaseSection<'_>> {
    phase_sections(log).unwrap()
}

/// The only schedule section of a log.
fn one(log: &SessionLog) -> ScheduleSection<'_> {
    let [section] = schedule(log).try_into().unwrap();
    section
}

fn response_times(events: &[SessionEvent]) -> Vec<f64> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::Response(r) => Some(r.timestamp),
            _ => None,
        })
        .collect()
}

fn response_ids(events: &[SessionEvent]) -> Vec<i64> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::Response(r) => Some(r.id),
            _ => None,
        })
        .collect()
}

fn reinforcers(events: &[SessionEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, SessionEvent::ReinforcerStart(_)))
        .count()
}

fn types(records: &[ParsedRecord]) -> Vec<&str> {
    records.iter().map(|r| r.type_name.as_str()).collect()
}

fn change(from_state: SessionState, to_state: SessionState, timestamp: f64) -> SessionEvent {
    StateChangeEvent {
        from_state,
        to_state,
        timestamp,
    }
    .into()
}

#[test]
fn a_schedule_section_leaves_out_habituation_and_post_session() {
    let log = log("habituation_training_post");
    let section = one(&log);
    assert_eq!(
        (section.start_time, section.end_time),
        (Some(60.0), Some(111.0))
    );
    let times = response_times(section.events);
    assert_eq!((times.len(), times[0]), (25, 62.0));
    assert_eq!(reinforcers(section.events), 5);
}

#[test]
fn a_schedule_section_includes_the_state_changes_that_bound_it() {
    use SessionState::{Finished, Idle, Running};
    let log = log("habituation_training_post");
    let section = one(&log);
    assert_eq!(section.events.first(), Some(&change(Idle, Running, 60.0)));
    assert_eq!(
        section.events.last(),
        Some(&change(Running, Finished, 111.0))
    );
}

#[test]
fn phase_sections_hold_their_own_events() {
    let log = log("habituation_training_post");
    let phases: Vec<_> = phases(&log)
        .iter()
        .map(|p| {
            (
                (p.label, p.start_time, p.end_time, p.ended_by),
                p.has_schedule,
                response_times(p.events).len(),
                reinforcers(p.events),
            )
        })
        .collect();
    assert_eq!(
        phases,
        [
            (
                ("habituation", 0.0, Some(60.0), Some("experimenter")),
                Some(false),
                12,
                0
            ),
            (
                ("training", 60.0, Some(111.0), Some("reinforcers")),
                Some(true),
                25,
                5
            ),
            (
                ("post", 111.0, Some(170.0), Some("time")),
                Some(false),
                2,
                0
            ),
        ]
    );
}

#[test]
fn lines_at_the_same_time_are_split_by_their_order() {
    let log = log("same_time");
    assert_eq!(response_ids(one(&log).events), [2]);
    let ids: Vec<_> = phases(&log)
        .iter()
        .map(|p| response_ids(p.events))
        .collect();
    assert_eq!(ids, [[1], [2]]);
}

#[test]
fn a_log_without_state_change_is_one_schedule_section() {
    let log = log("no_state_change");
    let section = one(&log);
    assert_eq!(section.events, log.events);
    assert_eq!(section.raw_records, log.raw_records);
    assert_eq!((section.start_time, section.end_time), (None, None));
    let [phase] = phases(&log).try_into().unwrap();
    assert_eq!(phase.has_schedule, None);
    assert_eq!(response_times(phase.events), [1.0]);
}

#[test]
fn a_log_without_phase_lines_has_no_phases() {
    let log = log("no_phase_lines");
    assert_eq!(phases(&log), []);
    assert_eq!(response_times(one(&log).events), [3.0]);
}

#[test]
fn each_run_of_the_schedule_is_a_section() {
    for name in ["two_runs_finished", "two_runs_idle"] {
        let log = log(name);
        let sections: Vec<_> = schedule(&log)
            .iter()
            .map(|s| (s.start_time, s.end_time, response_times(s.events)))
            .collect();
        assert_eq!(
            sections,
            [
                (Some(0.0), Some(10.0), vec![1.0]),
                (Some(100.0), Some(110.0), vec![101.0]),
            ],
            "{name}"
        );
    }
}

#[test]
fn a_pause_does_not_end_the_section() {
    let log = log("pause");
    let section = one(&log);
    assert_eq!(
        (section.start_time, section.end_time),
        (Some(0.0), Some(9.0))
    );
    assert_eq!(response_times(section.events), [6.0]);
}

#[test]
fn an_unfinished_session_and_an_open_phase_have_no_end() {
    let log = log("unfinished");
    let section = one(&log);
    assert_eq!((section.start_time, section.end_time), (Some(0.0), None));
    assert_eq!(response_times(section.events), [1.0]);
    let [phase] = phases(&log).try_into().unwrap();
    assert_eq!(
        (phase.end_time, phase.ended_by, phase.has_schedule),
        (None, None, Some(true))
    );
    assert_eq!(phase.context.name.as_deref(), Some("A"));
    assert_eq!(phase.context.cue, None);
    assert_eq!(response_times(phase.events), [1.0]);
}

#[test]
fn state_changes_that_never_reach_running_give_no_section() {
    assert_eq!(schedule(&log("never_running")), []);
}

#[test]
fn an_exit_pairs_with_the_most_recent_enter_of_its_label() {
    let log = log("exit_pairing");
    let phases: Vec<_> = phases(&log)
        .iter()
        .map(|p| (p.label, p.start_time, p.end_time, response_times(p.events)))
        .collect();
    assert_eq!(
        phases,
        [
            ("A", 0.0, Some(4.0), vec![1.0, 3.0]),
            ("B", 2.0, Some(6.0), vec![3.0, 5.0]),
            ("A", 6.0, Some(7.0), vec![]),
        ]
    );
}

#[test]
fn an_exit_closes_the_later_of_two_open_phases_with_one_label() {
    let log = log("two_open_phases");
    let phases: Vec<_> = phases(&log)
        .iter()
        .map(|p| (p.start_time, p.end_time))
        .collect();
    assert_eq!(phases, [(0.0, None), (1.0, Some(2.0))]);
}

#[test]
fn records_outside_the_event_types_are_kept() {
    let log = log("outside_event_types");
    let section = one(&log);
    let [phase] = phases(&log).try_into().unwrap();
    let expected = [
        "state_change",
        "stimulus_on",
        "response",
        "apparatus_disconnected",
    ];
    assert_eq!(types(section.raw_records), expected);
    assert_eq!(types(phase.raw_records), expected);
    assert_eq!(section.events, log.events);
    assert_eq!(phase.events, log.events);
    assert_eq!(section.end_time, None);
}

#[test]
fn an_empty_log_is_one_schedule_section_without_events() {
    for name in ["empty", "whitespace"] {
        let log = log(name);
        assert_eq!(phases(&log), []);
        assert_eq!(one(&log).events, []);
    }
}

#[test]
fn a_log_that_was_not_read_from_a_file_is_refused() {
    let read = log("unfinished");

    let mut log = read.clone();
    log.phase_markers[0].position = None;
    assert!(matches!(phase_sections(&log), Err(OklError::Log(_))));
    assert!(schedule_sections(&log).is_ok(), "it does not use phases");

    let mut log = read;
    log.events.pop();
    assert!(matches!(phase_sections(&log), Err(OklError::Log(_))));
    assert!(matches!(schedule_sections(&log), Err(OklError::Log(_))));
}

#[test]
fn a_marker_past_the_last_record_encloses_nothing() {
    let mut log = log("unfinished");
    log.phase_markers[0].position = Some(log.raw_records.len() + 1);
    let [phase] = phases(&log).try_into().unwrap();
    assert!(phase.events.is_empty() && phase.raw_records.is_empty());
}

#[test]
fn the_position_of_a_marker_is_not_part_of_its_equality() {
    let marker = log("unfinished").phase_markers.remove(0);
    assert_eq!(marker.position, Some(0));
    let mut other = marker.clone();
    other.position = None;
    assert_eq!(marker, other);
    other.label = "other".to_string();
    assert_ne!(marker, other);
}
