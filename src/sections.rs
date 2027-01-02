//! Splitting a log that has been read into the sections an analysis counts over.
//!
//! Responses before and after the session proper are ordinary `response` lines,
//! so counting every response of a log mixes them with those made under the
//! schedule. Both functions split by the order of the lines, not by their
//! times: where one phase ends and the next begins, several lines carry the
//! same time.

use crate::error::OklError;
use crate::events::{SessionEvent, SessionState, Value};
use crate::format::{self, ParsedRecord, PhaseContext};
use crate::reader::{has_session_event, PhaseKind, SessionLog};

/// A stretch of a log in which a schedule was in effect.
#[derive(Clone, Debug, PartialEq)]
pub struct ScheduleSection<'a> {
    /// Time of the change to `RUNNING`; `None` if the log records no
    /// `state_change`, so that it does not say when the schedule started.
    pub start_time: Option<f64>,
    /// Time of the change to `FINISHED` or `IDLE`; `None` if the log has no such
    /// line (yet).
    pub end_time: Option<f64>,
    /// The events of the stretch in file order, including the state changes that
    /// start and end it.
    pub events: &'a [SessionEvent],
    /// The same stretch of [`SessionLog::raw_records`], which also holds stimulus
    /// presentations and extension types.
    pub raw_records: &'a [ParsedRecord],
}

/// A phase of a log and what was recorded in it.
#[derive(Clone, Debug, PartialEq)]
pub struct PhaseSection<'a> {
    /// Phase label.
    pub label: &'a str,
    /// Time of the `phase_enter` line.
    pub start_time: f64,
    /// Time of the `phase_exit` line; `None` if the phase was not closed, in
    /// which case it runs to the end of the log.
    pub end_time: Option<f64>,
    /// What ended the phase; `None` where the log does not say.
    pub ended_by: Option<&'a str>,
    /// Context of the phase.
    pub context: &'a PhaseContext,
    /// Whether a schedule was in effect during any part of the phase; `None` if
    /// the log records no `state_change`, so that it does not say.
    pub has_schedule: Option<bool>,
    /// The events of the phase in file order.
    pub events: &'a [SessionEvent],
    /// The same stretch of [`SessionLog::raw_records`].
    pub raw_records: &'a [ParsedRecord],
}

/// The stretches of `log` in which a schedule was in effect, in file order.
///
/// - Each run from `RUNNING` to `FINISHED` or `IDLE` is one section; reinforcer
///   delivery and a pause lie inside it. A log may hold several (for example one
///   per phase). Compute inter-response times and post-reinforcement pauses
///   within a section, not across two.
/// - A session that has not finished (a log being written, or one cut short)
///   gives a last section without an `end_time`.
/// - A log without any `state_change` line does not say when a schedule was in
///   effect. The whole log is one section with neither time. This includes a log
///   being written whose session has not started yet.
/// - A log with `state_change` lines but no change to `RUNNING` has no section.
///
/// A `log` that [`read_log`](crate::read_log) or [`read_str`](crate::read_str)
/// did not make is [`OklError::Log`].
pub fn schedule_sections(log: &SessionLog) -> Result<Vec<ScheduleSection<'_>>, OklError> {
    let event_index = event_index(log)?;
    let Some(ranges) = schedule_ranges(log)? else {
        return Ok(vec![ScheduleSection {
            start_time: None,
            end_time: None,
            events: &log.events,
            raw_records: &log.raw_records,
        }]);
    };
    Ok(ranges
        .into_iter()
        .map(|range| {
            let (events, raw_records) = cut(log, &event_index, range);
            ScheduleSection {
                start_time: raw_records.first().map(|r| r.timestamp),
                end_time: range
                    .stop
                    .and_then(|_| raw_records.last().map(|r| r.timestamp)),
                events,
                raw_records,
            }
        })
        .collect())
}

/// The phases of `log` in the order they were entered.
///
/// - A `phase_exit` closes the most recent open `phase_enter` of the same label.
///   Phases may therefore overlap, and an event then belongs to each phase that
///   encloses it.
/// - A phase that is not closed runs to the end of the log, without an
///   `end_time`, even if another phase is entered after it.
/// - A `phase_exit` that closes nothing gives no section.
/// - Events outside every phase are in no section. A log without phase lines has
///   no phases.
///
/// A `log` that [`read_log`](crate::read_log) or [`read_str`](crate::read_str)
/// did not make is [`OklError::Log`].
pub fn phase_sections(log: &SessionLog) -> Result<Vec<PhaseSection<'_>>, OklError> {
    let event_index = event_index(log)?;
    let schedule = schedule_ranges(log)?;

    let mut sections: Vec<PhaseSection<'_>> = Vec::new();
    // The open phases: the index in `sections` and the first record of each.
    let mut open: Vec<(usize, usize)> = Vec::new();
    let has_schedule = |range: Range| {
        let schedule = schedule.as_ref()?;
        Some(schedule.iter().any(|s| range.overlaps(*s)))
    };
    for marker in &log.phase_markers {
        let position = marker
            .position
            .ok_or_else(|| OklError::Log("a phase marker has no position".to_string()))?;
        match marker.kind {
            PhaseKind::Enter => {
                let range = Range {
                    first: position,
                    stop: None,
                };
                let (events, raw_records) = cut(log, &event_index, range);
                open.push((sections.len(), position));
                sections.push(PhaseSection {
                    label: &marker.label,
                    start_time: marker.timestamp,
                    end_time: None,
                    ended_by: None,
                    context: &marker.context,
                    has_schedule: has_schedule(range),
                    events,
                    raw_records,
                });
            }
            PhaseKind::Exit => {
                let Some(i) = open
                    .iter()
                    .rposition(|(section, _)| sections[*section].label == marker.label)
                else {
                    continue;
                };
                let (section, first) = open.remove(i);
                let range = Range {
                    first,
                    stop: Some(position),
                };
                let (events, raw_records) = cut(log, &event_index, range);
                let section = &mut sections[section];
                section.end_time = Some(marker.timestamp);
                section.ended_by = marker.ended_by.as_deref();
                section.has_schedule = has_schedule(range);
                section.events = events;
                section.raw_records = raw_records;
            }
        }
    }
    Ok(sections)
}

/// A range of `raw_records`.
#[derive(Clone, Copy)]
struct Range {
    first: usize,
    /// The index after the last; `None` if still open at the end of the log.
    stop: Option<usize>,
}

impl Range {
    fn overlaps(self, other: Range) -> bool {
        self.stop.is_none_or(|stop| other.first < stop)
            && other.stop.is_none_or(|stop| self.first < stop)
    }
}

/// Ranges in which a schedule is in effect; `None` without `state_change`.
fn schedule_ranges(log: &SessionLog) -> Result<Option<Vec<Range>>, OklError> {
    let mut ranges = Vec::new();
    let mut start = None;
    let mut recorded = false;
    for (i, record) in log.raw_records.iter().enumerate() {
        if record.type_name != format::STATE_CHANGE {
            continue;
        }
        recorded = true;
        let to = match record.get("to") {
            Some(Value::Str(to)) => SessionState::from_name(to),
            _ => None,
        };
        let to = to.ok_or_else(|| OklError::Log("a state_change has no state".to_string()))?;
        match (start, to) {
            (None, SessionState::Running) => start = Some(i),
            (Some(first), SessionState::Finished | SessionState::Idle) => {
                ranges.push(Range {
                    first,
                    stop: Some(i + 1),
                });
                start = None;
            }
            _ => {}
        }
    }
    if let Some(first) = start {
        ranges.push(Range { first, stop: None });
    }
    Ok(recorded.then_some(ranges))
}

/// Index in `raw_records` of each of `log.events`.
fn event_index(log: &SessionLog) -> Result<Vec<usize>, OklError> {
    let records = log.raw_records.iter().enumerate();
    let index: Vec<usize> = records
        .filter(|(_, record)| has_session_event(&record.type_name))
        .map(|(i, _)| i)
        .collect();
    if index.len() != log.events.len() {
        return Err(OklError::Log(
            "events and raw_records do not match".to_string(),
        ));
    }
    Ok(index)
}

/// The events and records of a range. Positions past the end count as the end.
fn cut<'a>(
    log: &'a SessionLog,
    event_index: &[usize],
    range: Range,
) -> (&'a [SessionEvent], &'a [ParsedRecord]) {
    let len = log.raw_records.len();
    let first = range.first.min(len);
    let stop = range.stop.map_or(len, |stop| stop.clamp(first, len));
    let event = |record: usize| event_index.partition_point(|i| *i < record);
    (
        &log.events[event(first)..event(stop)],
        &log.raw_records[first..stop],
    )
}
