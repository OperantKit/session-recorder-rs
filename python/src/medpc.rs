//! `session_recorder.medpc`.

use crate::{convert, errors};
use pyo3::exceptions::PyAssertionError;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyTuple, PyType};
use session_recorder::medpc::{self, Converted, MedPcFormat, MedPcHeader, MedPcSession, Protocol};
use session_recorder::OklError;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

convert::class!(counter, "collections", "Counter");
convert::class!(session, "session_recorder.medpc.parse", "MedPcSession");
convert::class!(row, "session_recorder.medpc.to_okl", "Row");
convert::class!(converted, "session_recorder.medpc.to_okl", "Converted");

#[pyfunction]
pub fn medpc_codebook(py: Python<'_>) -> PyResult<Bound<'_, PyDict>> {
    convert::codebook_to_py(py, &medpc::medpc_codebook())
}

#[pyfunction]
pub fn split_code(token: &str) -> PyResult<(i64, &str)> {
    medpc::split_code(token).map_err(errors::of_value)
}

/// The keys of the header and where the crate has their values.
fn keys(header: &mut MedPcHeader) -> [(&'static str, &mut Option<String>); 10] {
    [
        ("file", &mut header.file),
        ("start_date", &mut header.start_date),
        ("end_date", &mut header.end_date),
        ("subject", &mut header.subject),
        ("experiment", &mut header.experiment),
        ("group", &mut header.group),
        ("box", &mut header.box_id),
        ("start_time", &mut header.start_time),
        ("end_time", &mut header.end_time),
        ("msn", &mut header.msn),
    ]
}

#[pyfunction]
pub fn read_medpc<'py>(
    py: Python<'py>,
    source: &Bound<'py, PyAny>,
) -> PyResult<Vec<Bound<'py, PyAny>>> {
    let path: PathBuf = source.extract()?;
    let sessions = py
        .detach(|| medpc::read_medpc(&path))
        .map_err(|e| errors::of_reading(py, &path, e))?;
    let to_py = |mut read: MedPcSession| {
        let header = PyDict::new(py);
        for (key, value) in keys(&mut read.header) {
            if let Some(value) = value {
                header.set_item(key, &*value)?;
            }
        }
        let arrays = PyDict::new(py);
        for (letter, values) in &read.arrays {
            arrays.set_item(letter, PyTuple::new(py, values)?)?;
        }
        let declared = PyDict::new(py);
        if let Some(counts) = read.declared {
            declared.set_item("scalars", counts.scalars)?;
            declared.set_item("arrays", counts.arrays)?;
        }
        session(py)?.call1((
            read.format.name(),
            header,
            read.scalars,
            arrays,
            source,
            declared,
        ))
    };
    sessions.into_iter().map(to_py).collect()
}

/// A session as the crate has it, without the counts that only the reader uses.
fn from_py(session: &Bound<'_, PyAny>) -> PyResult<MedPcSession> {
    let format: String = session.getattr("format")?.extract()?;
    let given = session.getattr("header")?;
    let mut header = MedPcHeader::default();
    for (key, field) in keys(&mut header) {
        if given.contains(key)? {
            *field = given.get_item(key)?.extract()?;
        }
    }
    Ok(MedPcSession {
        format: match format == MedPcFormat::StrippedVarid.name() {
            true => MedPcFormat::StrippedVarid,
            false => MedPcFormat::Annotated,
        },
        header,
        scalars: session.getattr("scalars")?.extract()?,
        arrays: session.getattr("arrays")?.extract()?,
        source: session.getattr("source")?.extract()?,
        declared: None,
    })
}

#[pyfunction]
pub fn protocol_names() -> Vec<&'static str> {
    medpc::PROTOCOLS.iter().map(|p| p.name).collect()
}

#[pyfunction]
pub fn guess_protocol(session: &Bound<'_, PyAny>) -> PyResult<Option<&'static str>> {
    Ok(medpc::guess_protocol(&from_py(session)?).map(|p| p.name))
}

/// What the built-in protocol `name` makes of a session.
#[pyfunction]
pub fn convert_medpc<'py>(
    py: Python<'py>,
    name: &str,
    session: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let protocol = Protocol::named(name).map_err(errors::of_value)?;
    let made = (protocol.convert)(&from_py(session)?).map_err(errors::of_value)?;
    let rows = made.rows.iter().map(|r| {
        let args = convert::args_to_py(py, &r.args)?;
        row(py)?.call1((r.timestamp, &r.type_name, args, r.synthesised))
    });
    converted(py)?.call1((
        rows.collect::<PyResult<Vec<_>>>()?,
        made.source_events,
        counter(py)?.call1((made.unmapped,))?,
        convert::metadata_to_py(py, &made.metadata)?,
    ))
}

fn converted_from_py(made: &Bound<'_, PyAny>) -> PyResult<Converted> {
    let codebook = medpc::medpc_codebook();
    let row = |row: PyResult<Bound<'_, PyAny>>| {
        let row = row?;
        let type_name: String = row.getattr("type")?.extract()?;
        let args = row.getattr("args")?;
        let fields = codebook.get(&type_name).unwrap_or_default();
        Ok(medpc::Row {
            timestamp: convert::float(&row.getattr("timestamp")?)?,
            args: convert::columns(args.cast()?, fields)?,
            type_name,
            synthesised: row.getattr("synthesised")?.is_truthy()?,
        })
    };
    let rows = made.getattr("rows")?.try_iter()?.map(row);
    Ok(Converted {
        rows: rows.collect::<PyResult<_>>()?,
        source_events: made.getattr("source_events")?.extract()?,
        unmapped: made
            .getattr("unmapped")?
            .extract::<BTreeMap<String, usize>>()?,
        metadata: convert::metadata(made.getattr("metadata")?.cast()?)?,
    })
}

/// Write what `convert` makes of a session, and return that.
#[pyfunction]
pub fn medpc_to_okl<'py>(
    py: Python<'py>,
    session: &Bound<'py, PyAny>,
    out_path: PathBuf,
    name: &str,
    convert: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    // What `convert` returned, and whether its counts agree.
    let made = RefCell::new(None);
    let raised = RefCell::new(None);
    let call = |_: &MedPcSession| {
        let result = convert.call1((session,)).and_then(|returned| {
            let converted = converted_from_py(&returned)?;
            let unmapped: usize = converted.unmapped.values().sum();
            let agree = converted.primary() + unmapped == converted.source_events;
            made.replace(Some((returned, agree)));
            Ok(converted)
        });
        result.map_err(|e| {
            raised.replace(Some(e));
            OklError::MedPc(String::new())
        })
    };
    let protocol = Protocol {
        name,
        convert: &call,
    };
    let result = medpc::medpc_to_okl(&from_py(session)?, &out_path, Some(&protocol));
    if let Some(error) = raised.take() {
        return Err(error);
    }
    match (result, made.take()) {
        (Ok(_), Some((returned, _))) => Ok(returned),
        (Err(e), Some((_, false))) => Err(PyAssertionError::new_err(
            errors::of_value(e).value(py).to_string(),
        )),
        (Err(e), _) => Err(errors::of_writing(py, &out_path, e)),
        (Ok(_), None) => unreachable!("the crate calls `convert`"),
    }
}
