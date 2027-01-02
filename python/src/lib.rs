//! `session_recorder._core`: the crate `session-recorder` for the Python package
//! `session_recorder`.
//!
//! What is here turns the values of Python into those of the crate, calls it, and
//! turns the result and the errors back. The package documents the names.

mod convert;
mod errors;
mod medpc;
mod sink;

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyString};
use session_recorder as recorder;
use session_recorder::format::{self, Codebook, ParsedRecord};
use session_recorder::{
    OnUnknown, PhaseKind, PhaseMarker, Provenance, ReinforcerEndEvent, SessionLog, SessionMeta,
    Value,
};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::LazyLock;

static CANONICAL: LazyLock<Codebook> = LazyLock::new(format::canonical_codebook);

// --- the format --------------------------------------------------------------

#[pyfunction]
fn encode_str(value: &str) -> String {
    format::encode_str(value)
}

#[pyfunction]
fn decode_str(token: &str) -> String {
    format::decode_str(token)
}

#[pyfunction]
fn encode_header(
    meta: &Bound<'_, PyAny>,
    codebook: Option<&Bound<'_, PyDict>>,
) -> PyResult<String> {
    let codebook = codebook.map(convert::codebook).transpose()?;
    let mut text = Vec::new();
    format::write_header(&mut text, &convert::meta(meta)?, codebook.as_ref())
        .map_err(errors::of_value)?;
    Ok(String::from_utf8(text)?)
}

#[pyfunction]
fn parse_header<'py>(
    py: Python<'py>,
    lines: &Bound<'py, PyAny>,
) -> PyResult<(Bound<'py, PyAny>, usize, Vec<String>)> {
    let lines = convert::header_lines(&lines.try_iter()?)?;
    let (header, consumed) = format::parse_header(&lines).map_err(errors::of_value)?;
    Ok((
        convert::header_to_py(py, &header)?,
        consumed,
        header.unknown_keys,
    ))
}

#[pyfunction]
fn encode_record(
    timestamp: &Bound<'_, PyAny>,
    type_name: &str,
    args: &Bound<'_, PyDict>,
    codebook: Option<&Bound<'_, PyAny>>,
) -> PyResult<String> {
    let given = codebook
        .map(|declared| convert::codebook_of(declared, type_name))
        .transpose()?;
    let codebook = given.as_ref().unwrap_or(&CANONICAL);
    let args = convert::columns(args, codebook.get(type_name).unwrap_or_default())?;
    format::encode_record(convert::float(timestamp)?, type_name, &args, codebook)
        .map_err(errors::of_value)
}

#[pyfunction]
fn encode_event(event: &Bound<'_, PyAny>) -> PyResult<String> {
    Ok(format::encode_event(&convert::event(event)?))
}

#[pyfunction]
fn encode_phase_enter(
    timestamp: &Bound<'_, PyAny>,
    label: &Bound<'_, PyAny>,
    context: Option<&Bound<'_, PyDict>>,
) -> PyResult<String> {
    Ok(format::encode_phase_enter(
        convert::float(timestamp)?,
        &convert::required_str("label", label)?,
        &convert::context(context)?,
    ))
}

#[pyfunction]
fn encode_phase_exit(
    timestamp: &Bound<'_, PyAny>,
    label: &Bound<'_, PyAny>,
    ended_by: &Bound<'_, PyAny>,
) -> PyResult<String> {
    let timestamp = convert::float(timestamp)?;
    let label = convert::required_str("label", label)?;
    Ok(match convert::optional_str("ended_by", ended_by)? {
        Some(ended_by) => format::encode_phase_exit_ended_by(timestamp, &label, &ended_by),
        None => format::encode_phase_exit(timestamp, &label),
    })
}

#[pyfunction]
fn encode_stimulus_on(
    timestamp: &Bound<'_, PyAny>,
    stimulus: &Bound<'_, PyAny>,
) -> PyResult<String> {
    let stimulus = convert::required_str("stimulus", stimulus)?;
    Ok(format::encode_stimulus_on(
        convert::float(timestamp)?,
        &stimulus,
    ))
}

#[pyfunction]
fn encode_stimulus_off(
    timestamp: &Bound<'_, PyAny>,
    stimulus: &Bound<'_, PyAny>,
) -> PyResult<String> {
    let stimulus = convert::required_str("stimulus", stimulus)?;
    Ok(format::encode_stimulus_off(
        convert::float(timestamp)?,
        &stimulus,
    ))
}

#[pyfunction]
fn parse_event_line<'py>(
    py: Python<'py>,
    line: &str,
    codebook: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let type_name = line.trim_end_matches(['\r', '\n']).split('\t').nth(1);
    let codebook = convert::codebook_of(codebook, type_name.unwrap_or_default())?;
    let record = format::parse_event_line(line, &codebook).map_err(errors::of_value)?;
    convert::record_to_py(py, &record)
}

#[pyfunction]
fn materialise<'py>(py: Python<'py>, record: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let record = convert::record(record)?;
    let event = format::materialise(&record).map_err(|e| {
        let why = errors::of_value(e).into_value(py);
        PyValueError::new_err(format!(
            "cannot materialise type '{}' as SessionEvent: {why}",
            record.type_name
        ))
    })?;
    convert::event_to_py(py, &event)
}

// --- reading -----------------------------------------------------------------

fn on_unknown(skip: bool) -> OnUnknown {
    match skip {
        true => OnUnknown::Skip,
        false => OnUnknown::Error,
    }
}

/// The log and the unknown keys of its header.
#[pyfunction]
fn read_log(
    py: Python<'_>,
    path: PathBuf,
    skip_unknown: bool,
) -> PyResult<(Bound<'_, PyAny>, Vec<String>)> {
    let read = || {
        std::fs::metadata(&path)?; // `read_log` takes a missing file for an empty log
        recorder::read_log(&path, on_unknown(skip_unknown))
    };
    let log = py
        .detach(read)
        .map_err(|e| errors::of_reading(py, &path, e))?;
    Ok((convert::log_to_py(py, &log)?, log.unknown_keys))
}

/// The records of a log, each read when it is asked for.
#[pyclass(module = "session_recorder._core")]
struct Records {
    path: PathBuf,
    records: recorder::Records<BufReader<File>>,
}

#[pymethods]
impl Records {
    #[new]
    fn new(py: Python<'_>, path: PathBuf, skip_unknown: bool) -> PyResult<Self> {
        let records = py
            .detach(|| recorder::iter_records(&path, on_unknown(skip_unknown)))
            .map_err(|e| errors::of_reading(py, &path, e))?;
        Ok(Records { path, records })
    }

    fn __iter__(this: PyRef<'_, Self>) -> PyRef<'_, Self> {
        this
    }

    fn __next__<'py>(&mut self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        match py.detach(|| self.records.next()) {
            None => Ok(None),
            Some(Ok(record)) => convert::record_to_py(py, &record).map(Some),
            Some(Err(e)) => Err(errors::of_reading(py, &self.path, e)),
        }
    }

    fn unknown_keys(&self) -> Vec<String> {
        self.records.unknown_keys().to_vec()
    }

    fn unknown_types(&self) -> BTreeSet<String> {
        self.records.unknown_types().clone()
    }
}

// --- sections ----------------------------------------------------------------

/// A log with the lines of `log` and, as the time of each, its index: what the
/// sections of it hold says where those of `log` begin and end.
fn indices_of(log: &Bound<'_, PyAny>) -> PyResult<SessionLog> {
    let list = |name: &str| Ok::<_, PyErr>(log.getattr(name)?.cast_into::<PyList>()?);
    let mut raw_records = Vec::new();
    for (i, record) in list("raw_records")?.iter().enumerate() {
        let type_name: String = record.getattr("type")?.extract()?;
        let mut args = Vec::new();
        if type_name == format::STATE_CHANGE {
            let to: String = record.getattr("args")?.get_item("to")?.extract()?;
            args.push(("to".to_string(), Some(Value::Str(to))));
        }
        raw_records.push(ParsedRecord {
            timestamp: i as f64,
            type_name,
            args,
        });
    }
    let event = |i: usize| ReinforcerEndEvent {
        id: 0,
        timestamp: i as f64,
        operandum: None,
    };
    let events = (0..list("events")?.len()).map(|i| event(i).into());
    let mut phase_markers = Vec::new();
    for (i, marker) in list("phase_markers")?.iter().enumerate() {
        phase_markers.push(PhaseMarker {
            kind: match marker.getattr("kind")?.cast::<PyString>()?.to_str()? {
                "enter" => PhaseKind::Enter,
                _ => PhaseKind::Exit,
            },
            timestamp: i as f64,
            label: marker.getattr("label")?.extract()?,
            context: recorder::PhaseContext::default(),
            ended_by: None,
            position: marker.getattr("position")?.extract()?,
        });
    }
    Ok(SessionLog {
        meta: SessionMeta::new("", "", 0.0),
        codebook: Codebook::default(),
        events: events.collect(),
        raw_records,
        phase_markers,
        unknown_types: BTreeSet::new(),
        unknown_keys: Vec::new(),
    })
}

/// The first index and the one after the last.
type Span = (usize, usize);

fn span(mut times: impl ExactSizeIterator<Item = f64>) -> Span {
    let len = times.len();
    let first = times.next().map_or(0, |index| index as usize);
    (first, first + len)
}

fn event_time(event: &recorder::SessionEvent) -> f64 {
    match event {
        recorder::SessionEvent::ReinforcerEnd(e) => e.timestamp,
        _ => unreachable!("`indices_of` makes no other"),
    }
}

fn spans(events: &[recorder::SessionEvent], records: &[ParsedRecord]) -> (Span, Span) {
    (
        span(events.iter().map(event_time)),
        span(records.iter().map(|r| r.timestamp)),
    )
}

/// The records that start and end the section, its events, its records.
type ScheduleSpans = (Option<usize>, Option<usize>, Span, Span);

#[pyfunction]
fn schedule_sections(log: &Bound<'_, PyAny>) -> PyResult<Vec<ScheduleSpans>> {
    let log = indices_of(log)?;
    let sections = recorder::schedule_sections(&log).map_err(errors::of_value)?;
    let index = |time: Option<f64>| time.map(|t| t as usize);
    Ok(sections
        .iter()
        .map(|s| {
            let (events, records) = spans(s.events, s.raw_records);
            (index(s.start_time), index(s.end_time), events, records)
        })
        .collect())
}

/// The markers that start and end the section, whether a schedule was in effect,
/// its events, its records.
type PhaseSpans = (usize, Option<usize>, Option<bool>, Span, Span);

#[pyfunction]
fn phase_sections(log: &Bound<'_, PyAny>) -> PyResult<Vec<PhaseSpans>> {
    let log = indices_of(log)?;
    let sections = recorder::phase_sections(&log).map_err(errors::of_value)?;
    Ok(sections
        .iter()
        .map(|s| {
            let (events, records) = spans(s.events, s.raw_records);
            let end = s.end_time.map(|t| t as usize);
            (s.start_time as usize, end, s.has_schedule, events, records)
        })
        .collect())
}

// --- provenance --------------------------------------------------------------

#[pyfunction]
fn provenance(
    py: Python<'_>,
    versions: Vec<(String, String)>,
    seed: Option<i64>,
    schedule_seed: Option<i64>,
) -> PyResult<Bound<'_, PyDict>> {
    let stated = Provenance {
        versions,
        seed,
        schedule_seed,
    };
    convert::metadata_to_py(py, &stated.to_metadata())
}

type Stated = (Vec<(String, String)>, Option<i64>, Option<i64>);

/// The versions and the two seeds.
#[pyfunction]
fn read_provenance(metadata: &Bound<'_, PyDict>) -> PyResult<Stated> {
    let mut entries = Vec::new();
    for (key, value) in metadata {
        // A header holds no other values, but the metadata of a caller may.
        if let Some(value) = convert::value(&value)? {
            entries.push((key.extract()?, value));
        }
    }
    let stated = Provenance::from_metadata(&entries);
    Ok((stated.versions, stated.seed, stated.schedule_seed))
}

// --- the module --------------------------------------------------------------

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    for (name, value) in [
        ("MAGIC", format::MAGIC),
        ("HEADER_TERMINATOR", format::HEADER_TERMINATOR),
        ("ABSENT", format::ABSENT),
        ("RESPONSE", format::RESPONSE),
        ("REINFORCER_START", format::REINFORCER_START),
        ("REINFORCER_END", format::REINFORCER_END),
        ("STATE_CHANGE", format::STATE_CHANGE),
        ("COMPONENT_CHANGE", format::COMPONENT_CHANGE),
        ("PHASE_ENTER", format::PHASE_ENTER),
        ("PHASE_EXIT", format::PHASE_EXIT),
        ("STIMULUS_ON", format::STIMULUS_ON),
        ("STIMULUS_OFF", format::STIMULUS_OFF),
        ("APPARATUS_DISCONNECTED", format::APPARATUS_DISCONNECTED),
        ("APPARATUS_RECONNECTED", format::APPARATUS_RECONNECTED),
        ("APPARATUS_RESUMED", format::APPARATUS_RESUMED),
        ("REINFORCER_UNDELIVERED", format::REINFORCER_UNDELIVERED),
        ("SYNC_PULSE", format::SYNC_PULSE),
        ("HEAD_ENTRY", recorder::medpc::HEAD_ENTRY),
        ("HEAD_EXIT", recorder::medpc::HEAD_EXIT),
    ] {
        m.add(name, PyString::intern(py, value))?;
    }
    m.add_class::<Records>()?;
    m.add_class::<sink::Sink>()?;
    macro_rules! functions {
        ($($($function:ident)::+),* $(,)?) => {
            $(m.add_function(wrap_pyfunction!($($function)::+, m)?)?;)*
        };
    }
    functions!(
        canonical_codebook,
        apparatus_codebook,
        sync_pulse_codebook,
        encode_str,
        decode_str,
        encode_header,
        parse_header,
        encode_record,
        encode_event,
        encode_phase_enter,
        encode_phase_exit,
        encode_stimulus_on,
        encode_stimulus_off,
        parse_event_line,
        materialise,
        read_log,
        schedule_sections,
        phase_sections,
        provenance,
        read_provenance,
        medpc::medpc_codebook,
        medpc::split_code,
        medpc::read_medpc,
        medpc::protocol_names,
        medpc::guess_protocol,
        medpc::convert_medpc,
        medpc::medpc_to_okl,
    );
    Ok(())
}

#[pyfunction]
fn canonical_codebook(py: Python<'_>) -> PyResult<Bound<'_, PyDict>> {
    convert::codebook_to_py(py, &CANONICAL)
}

#[pyfunction]
fn apparatus_codebook(py: Python<'_>) -> PyResult<Bound<'_, PyDict>> {
    convert::codebook_to_py(py, &format::apparatus_codebook())
}

#[pyfunction]
fn sync_pulse_codebook(py: Python<'_>) -> PyResult<Bound<'_, PyDict>> {
    convert::codebook_to_py(py, &format::sync_pulse_codebook())
}
