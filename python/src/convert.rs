//! The values and dataclasses of Python as those of the crate, and back.

use pyo3::exceptions::{PyOverflowError, PyTypeError, PyValueError};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{
    PyBool, PyDict, PyFloat, PyFrozenSet, PyInt, PyIterator, PyList, PyString, PyTuple, PyType,
};
use session_recorder::format::{Codebook, Field, FieldType, ParsedHeader, ParsedRecord};
use session_recorder::{
    ComponentChangeEvent, PhaseContext, PhaseKind, PhaseMarker, ReinforcerEndEvent,
    ReinforcerStartEvent, ResponseEvent, SessionEvent, SessionLog, SessionMeta, SessionState,
    StateChangeEvent, Value,
};

/// A class of the package, looked up once.
macro_rules! class {
    ($name:ident, $module:literal, $class:literal) => {
        pub fn $name(py: Python<'_>) -> PyResult<&Bound<'_, PyType>> {
            static CLASS: PyOnceLock<Py<PyType>> = PyOnceLock::new();
            CLASS.import(py, $module, $class)
        }
    };
}
pub(crate) use class;

class!(datetime, "datetime", "datetime");
class!(response, "session_recorder.events", "ResponseEvent");
class!(start, "session_recorder.events", "ReinforcerStartEvent");
class!(end, "session_recorder.events", "ReinforcerEndEvent");
class!(change, "session_recorder.events", "StateChangeEvent");
class!(component, "session_recorder.events", "ComponentChangeEvent");
class!(state, "session_recorder.events", "SessionState");
class!(session_meta, "session_recorder.events", "SessionMeta");
class!(field, "session_recorder.format", "Field");
class!(parsed_header, "session_recorder.format", "ParsedHeader");
class!(parsed_record, "session_recorder.format", "ParsedRecord");
class!(phase_marker, "session_recorder.reader", "PhaseMarker");
class!(session_log, "session_recorder.reader", "SessionLog");

// --- values -----------------------------------------------------------------

/// `int(value)`
fn int(value: &Bound<'_, PyAny>) -> PyResult<i64> {
    let whole = match value.is_exact_instance_of::<PyInt>() {
        true => value.clone(),
        false => value.py().get_type::<PyInt>().call1((value,))?,
    };
    whole
        .extract()
        .map_err(|_| PyOverflowError::new_err(format!("{whole} does not fit in 64 bits")))
}

/// `float(value)`
pub fn float(value: &Bound<'_, PyAny>) -> PyResult<f64> {
    match value.is_exact_instance_of::<PyFloat>() {
        true => value.extract(),
        false => value.py().get_type::<PyFloat>().call1((value,))?.extract(),
    }
}

/// `str(value)`
fn text(value: &Bound<'_, PyAny>) -> PyResult<String> {
    value.str()?.extract()
}

fn type_name(value: &Bound<'_, PyAny>) -> String {
    let name = value.get_type().name();
    name.map_or_else(|_| "?".to_string(), |name| name.to_string())
}

/// A value for a column of type `ty`, converted as the constructor of that type
/// does. A `bool` is no number and no text here, and nothing else is a `bool`.
fn typed(name: &str, ty: FieldType, value: &Bound<'_, PyAny>) -> PyResult<Option<Value>> {
    if value.is_none() {
        return Ok(None);
    }
    let is_bool = value.is_instance_of::<PyBool>();
    if is_bool != (ty == FieldType::Bool) {
        return Err(PyTypeError::new_err(format!(
            "field '{name}' is declared '{}' but got {} {}",
            ty.name(),
            type_name(value),
            value.repr()?
        )));
    }
    Ok(Some(match ty {
        FieldType::Int => Value::Int(int(value)?),
        FieldType::Float => Value::Float(float(value)?),
        FieldType::Str => Value::Str(text(value)?),
        FieldType::Bool => Value::Bool(value.extract()?),
    }))
}

fn required<T>(name: &str, value: Option<T>) -> PyResult<T> {
    value.ok_or_else(|| PyValueError::new_err(format!("required field '{name}' is None")))
}

/// Functions that take the value of a column: one that may be missing, and one
/// that may not.
macro_rules! column {
    ($optional:ident, $required:ident, $ty:ident, $rust:ty) => {
        pub fn $optional(name: &str, value: &Bound<'_, PyAny>) -> PyResult<Option<$rust>> {
            Ok(match typed(name, FieldType::$ty, value)? {
                Some(Value::$ty(value)) => Some(value),
                _ => None,
            })
        }

        pub fn $required(name: &str, value: &Bound<'_, PyAny>) -> PyResult<$rust> {
            required(name, $optional(name, value)?)
        }
    };
}
column!(optional_int, required_int, Int, i64);
column!(optional_float, required_float, Float, f64);
column!(optional_str, required_str, Str, String);

/// The columns that `fields` declares, from a `dict` by their names.
pub fn columns(
    args: &Bound<'_, PyDict>,
    fields: &[Field],
) -> PyResult<Vec<(String, Option<Value>)>> {
    let named = fields.iter().map(|field| {
        let value = match args.get_item(&field.name)? {
            Some(value) => typed(&field.name, field.ty, &value)?,
            None => None,
        };
        Ok((field.name.clone(), value))
    });
    named.collect()
}

/// A value of no declared type; `None` if the format has none like it.
pub fn value(value: &Bound<'_, PyAny>) -> PyResult<Option<Value>> {
    Ok(if value.is_instance_of::<PyBool>() {
        Some(Value::Bool(value.extract()?))
    } else if value.is_instance_of::<PyInt>() {
        Some(Value::Int(int(value)?))
    } else if value.is_instance_of::<PyFloat>() {
        Some(Value::Float(float(value)?))
    } else if value.is_instance_of::<PyString>() {
        Some(Value::Str(value.extract()?))
    } else {
        None
    })
}

fn value_to_py<'py>(py: Python<'py>, value: &Value) -> PyResult<Bound<'py, PyAny>> {
    Ok(match value {
        Value::Int(i) => i.into_pyobject(py)?.into_any(),
        Value::Float(f) => f.into_pyobject(py)?.into_any(),
        Value::Str(s) => s.into_pyobject(py)?.into_any(),
        Value::Bool(b) => b.into_pyobject(py)?.to_owned().into_any(),
    })
}

/// The `metadata` of a header.
pub fn metadata(metadata: &Bound<'_, PyDict>) -> PyResult<Vec<(String, Value)>> {
    let entries = metadata.iter().map(|(key, entry)| {
        let value = value(&entry)?.ok_or_else(|| {
            PyTypeError::new_err(format!(
                "unsupported metadata value type: {} (OKL v1 metadata must be str/int/float/bool)",
                type_name(&entry)
            ))
        })?;
        Ok((text(&key)?, value))
    });
    entries.collect()
}

pub fn metadata_to_py<'py>(
    py: Python<'py>,
    metadata: &[(String, Value)],
) -> PyResult<Bound<'py, PyDict>> {
    let entries = PyDict::new(py);
    for (key, value) in metadata {
        entries.set_item(key, value_to_py(py, value)?)?;
    }
    Ok(entries)
}

// --- the codebook and the header --------------------------------------------

fn fields(declared: &Bound<'_, PyAny>) -> PyResult<Vec<Field>> {
    let field = |declared: PyResult<Bound<'_, PyAny>>| {
        let declared = declared?;
        let ty: String = declared.getattr("ty")?.extract()?;
        let types = [
            FieldType::Int,
            FieldType::Float,
            FieldType::Str,
            FieldType::Bool,
        ];
        Ok(Field {
            name: declared.getattr("name")?.extract()?,
            ty: types
                .into_iter()
                .find(|known| known.name() == ty)
                .ok_or_else(|| PyValueError::new_err(format!("unknown field type: {ty}")))?,
            optional: declared.getattr("optional")?.is_truthy()?,
        })
    };
    declared.try_iter()?.map(field).collect()
}

pub fn codebook(declared: &Bound<'_, PyDict>) -> PyResult<Codebook> {
    let mut codebook = Codebook::default();
    for (name, declared) in declared {
        codebook.set(text(&name)?, fields(&declared)?);
    }
    Ok(codebook)
}

/// A codebook with `type_name` alone, and empty if it is not declared: all that
/// one line needs.
pub fn codebook_of(declared: &Bound<'_, PyAny>, type_name: &str) -> PyResult<Codebook> {
    let mut codebook = Codebook::default();
    if declared.contains(type_name)? {
        codebook.set(type_name, fields(&declared.get_item(type_name)?)?);
    }
    Ok(codebook)
}

pub fn codebook_to_py<'py>(py: Python<'py>, codebook: &Codebook) -> PyResult<Bound<'py, PyDict>> {
    let declared = PyDict::new(py);
    for (name, fields) in codebook.iter() {
        let fields = fields
            .iter()
            .map(|f| field(py)?.call1((&f.name, f.ty.name(), f.optional)))
            .collect::<PyResult<Vec<_>>>()?;
        declared.set_item(name, PyTuple::new(py, fields)?)?;
    }
    Ok(declared)
}

pub fn meta(meta: &Bound<'_, PyAny>) -> PyResult<SessionMeta> {
    let get = |name: &str| meta.getattr(name);
    let wall_clock = get("wall_clock_start")?;
    Ok(SessionMeta {
        timestamp: float(&get("timestamp")?)?,
        clock_type: get("clock_type")?.extract()?,
        session_name: get("session_name")?.extract()?,
        subject_id: get("subject_id")?.extract()?,
        replication_index: match get("replication_index")? {
            index if index.is_none() => None,
            index => Some(int(&index)?),
        },
        experiment_name: get("experiment_name")?.extract()?,
        protocol_id: get("protocol_id")?.extract()?,
        task_file_hash: get("task_file_hash")?.extract()?,
        wall_clock_start: match wall_clock.is_none() {
            true => None,
            false => Some(wall_clock.call_method0("isoformat")?.extract()?),
        },
        notes: get("notes")?.extract()?,
        metadata: metadata(get("metadata")?.cast()?)?,
    })
}

fn wall_clock_to_py<'py>(
    py: Python<'py>,
    written: &Option<String>,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    let written = written.as_deref();
    written
        .map(|text| datetime(py)?.call_method1("fromisoformat", (text,)))
        .transpose()
}

fn meta_to_py<'py>(py: Python<'py>, meta: &SessionMeta) -> PyResult<Bound<'py, PyAny>> {
    session_meta(py)?.call1((
        meta.timestamp,
        &meta.clock_type,
        &meta.session_name,
        &meta.subject_id,
        meta.replication_index,
        &meta.experiment_name,
        &meta.protocol_id,
        &meta.task_file_hash,
        wall_clock_to_py(py, &meta.wall_clock_start)?,
        &meta.notes,
        metadata_to_py(py, &meta.metadata)?,
    ))
}

pub fn header_to_py<'py>(py: Python<'py>, header: &ParsedHeader) -> PyResult<Bound<'py, PyAny>> {
    parsed_header(py)?.call1((
        &header.session_name,
        &header.clock_type,
        header.session_start,
        &header.subject_id,
        header.replication_index,
        &header.experiment_name,
        &header.protocol_id,
        &header.task_file_hash,
        wall_clock_to_py(py, &header.wall_clock_start)?,
        &header.notes,
        metadata_to_py(py, &header.metadata)?,
        codebook_to_py(py, &header.codebook)?,
    ))
}

// --- records ----------------------------------------------------------------

/// A record whose values have the types they come with.
pub fn record(record: &Bound<'_, PyAny>) -> PyResult<ParsedRecord> {
    let args = record.getattr("args")?;
    let args = args.cast::<PyDict>()?.iter().map(|(name, entry)| {
        let name = text(&name)?;
        let value = value(&entry)?;
        if value.is_none() && !entry.is_none() {
            return Err(PyTypeError::new_err(format!(
                "field '{name}' has a value of type {}",
                type_name(&entry)
            )));
        }
        Ok((name, value))
    });
    Ok(ParsedRecord {
        timestamp: float(&record.getattr("timestamp")?)?,
        type_name: record.getattr("type")?.extract()?,
        args: args.collect::<PyResult<_>>()?,
    })
}

pub fn args_to_py<'py>(
    py: Python<'py>,
    args: &[(String, Option<Value>)],
) -> PyResult<Bound<'py, PyDict>> {
    let columns = PyDict::new(py);
    for (name, value) in args {
        // There are few names, in every record again.
        let name = PyString::intern(py, name);
        match value {
            Some(value) => columns.set_item(name, value_to_py(py, value)?)?,
            None => columns.set_item(name, py.None())?,
        }
    }
    Ok(columns)
}

pub fn record_to_py<'py>(py: Python<'py>, record: &ParsedRecord) -> PyResult<Bound<'py, PyAny>> {
    parsed_record(py)?.call1((
        record.timestamp,
        PyString::intern(py, &record.type_name),
        args_to_py(py, &record.args)?,
    ))
}

pub fn event(event: &Bound<'_, PyAny>) -> PyResult<SessionEvent> {
    let py = event.py();
    macro_rules! get {
        ($name:literal) => {
            &event.getattr(intern!(py, $name))?
        };
    }
    if event.is_instance(response(py)?)? {
        return Ok(ResponseEvent {
            id: required_int("id", get!("id"))?,
            timestamp: float(get!("timestamp"))?,
            operandum: optional_int("operandum", get!("operandum"))?,
            device_time: optional_float("device_time", get!("device_time"))?,
        }
        .into());
    }
    if event.is_instance(start(py)?)? {
        return Ok(ReinforcerStartEvent {
            id: required_int("id", get!("id"))?,
            timestamp: float(get!("timestamp"))?,
            operandum: optional_int("operandum", get!("operandum"))?,
            potency: required_float("potency", get!("potency"))?,
        }
        .into());
    }
    if event.is_instance(end(py)?)? {
        return Ok(ReinforcerEndEvent {
            id: required_int("id", get!("id"))?,
            timestamp: float(get!("timestamp"))?,
            operandum: optional_int("operandum", get!("operandum"))?,
        }
        .into());
    }
    if event.is_instance(change(py)?)? {
        let state = |state: &Bound<'_, PyAny>| {
            let state: String = state.getattr(intern!(py, "name"))?.extract()?;
            SessionState::from_name(&state)
                .ok_or_else(|| PyValueError::new_err(format!("unknown session state '{state}'")))
        };
        return Ok(StateChangeEvent {
            from_state: state(get!("from_state"))?,
            to_state: state(get!("to_state"))?,
            timestamp: float(get!("timestamp"))?,
        }
        .into());
    }
    if event.is_instance(component(py)?)? {
        return Ok(ComponentChangeEvent {
            from_component: required_str("from", get!("from_component"))?,
            to_component: required_str("to", get!("to_component"))?,
            timestamp: float(get!("timestamp"))?,
        }
        .into());
    }
    let class = event.get_type();
    let old = class.module()?.to_str()?.starts_with("experiment_core");
    Err(PyTypeError::new_err(format!(
        "unknown session event type: {}{}",
        class.name()?,
        // It had classes of its own.
        match old {
            true => " (an experiment-core < 0.2 event; install experiment-core >= 0.2)",
            false => "",
        }
    )))
}

pub fn event_to_py<'py>(py: Python<'py>, event: &SessionEvent) -> PyResult<Bound<'py, PyAny>> {
    let state = |s: SessionState| state(py)?.getattr(PyString::intern(py, s.name()));
    match event {
        SessionEvent::Response(e) => {
            response(py)?.call1((e.id, e.timestamp, e.operandum, e.device_time))
        }
        SessionEvent::ReinforcerStart(e) => {
            start(py)?.call1((e.id, e.timestamp, e.operandum, e.potency))
        }
        SessionEvent::ReinforcerEnd(e) => end(py)?.call1((e.id, e.timestamp, e.operandum)),
        SessionEvent::StateChange(e) => {
            change(py)?.call1((state(e.from_state)?, state(e.to_state)?, e.timestamp))
        }
        SessionEvent::ComponentChange(e) => {
            component(py)?.call1((&e.from_component, &e.to_component, e.timestamp))
        }
    }
}

/// The context of a phase. What it has beside the four names is left out.
pub fn context(context: Option<&Bound<'_, PyDict>>) -> PyResult<PhaseContext> {
    let get = |name: &str| match context.map(|c| c.get_item(name)).transpose()?.flatten() {
        Some(value) => optional_str(name, &value),
        None => Ok(None),
    };
    Ok(PhaseContext {
        name: get("name")?,
        time: get("time")?,
        location: get("location")?,
        cue: get("cue")?,
    })
}

fn marker_to_py<'py>(py: Python<'py>, marker: &PhaseMarker) -> PyResult<Bound<'py, PyAny>> {
    let context = PyDict::new(py);
    for (name, value) in [
        ("name", &marker.context.name),
        ("time", &marker.context.time),
        ("location", &marker.context.location),
        ("cue", &marker.context.cue),
    ] {
        if let Some(value) = value {
            context.set_item(name, value)?;
        }
    }
    let kind = match marker.kind {
        PhaseKind::Enter => "enter",
        PhaseKind::Exit => "exit",
    };
    phase_marker(py)?.call1((
        kind,
        marker.timestamp,
        &marker.label,
        context,
        &marker.ended_by,
        marker.position,
    ))
}

pub fn log_to_py<'py>(py: Python<'py>, log: &SessionLog) -> PyResult<Bound<'py, PyAny>> {
    fn list<'py, T>(
        py: Python<'py>,
        items: &[T],
        to_py: impl Fn(Python<'py>, &T) -> PyResult<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyList>> {
        let items: Vec<_> = items
            .iter()
            .map(|i| to_py(py, i))
            .collect::<PyResult<_>>()?;
        PyList::new(py, items)
    }
    session_log(py)?.call1((
        meta_to_py(py, &log.meta)?,
        list(py, &log.events, event_to_py)?,
        list(py, &log.raw_records, record_to_py)?,
        list(py, &log.phase_markers, marker_to_py)?,
        PyFrozenSet::new(py, &log.unknown_types)?,
    ))
}

/// The lines of a header from an iterator, which is left at the line after it.
pub fn header_lines(lines: &Bound<'_, PyIterator>) -> PyResult<Vec<String>> {
    use session_recorder::format::{HEADER_TERMINATOR, MAGIC};
    let mut header: Vec<String> = Vec::new();
    for line in lines {
        let line: String = line?.extract()?;
        let line = line.trim_end_matches(['\r', '\n']).to_string();
        let first = header.is_empty();
        // A line that cannot be in a header is left to `parse_header`.
        let last = line == HEADER_TERMINATOR || !line.starts_with('#') || (first && line != MAGIC);
        header.push(line);
        if last {
            break;
        }
    }
    Ok(header)
}
