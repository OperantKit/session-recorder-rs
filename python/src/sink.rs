//! The two sinks of the crate behind one class.
//!
//! A lock is taken only while the thread is detached from the interpreter, so
//! that a callback, which needs the interpreter, never waits for a caller that
//! waits for the callback.

use crate::{convert, errors};
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyString};
use session_recorder::format::Codebook;
use session_recorder::{BackgroundOklSink, EventSink, MemorySink, OklError, OklSink};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, ThreadId};
use std::time::Duration;

enum Target {
    File(OklSink),
    Background(BackgroundOklSink),
}

struct State {
    /// `None` once the sink closes.
    target: Option<Target>,
    /// What was written, for `lines`.
    written: MemorySink,
    /// Whether the thread that closes the sink has ended.
    ended: bool,
    /// What it found, until somebody is told.
    error: Option<OklError>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn end(&self, result: Result<(), OklError>) {
        let mut state = self.lock();
        state.ended = true;
        state.error = result.err();
        drop(state);
        self.changed.notify_all();
    }
}

#[pyclass(frozen, module = "session_recorder._core")]
pub struct Sink {
    path: PathBuf,
    /// What the header declares, once it is written.
    codebook: OnceLock<Codebook>,
    shared: Arc<Shared>,
    /// The thread that calls the callbacks, once it has called one.
    writer: Arc<OnceLock<ThreadId>>,
    /// The process with the writing thread; `None` for a sink without one.
    process: Option<u32>,
}

/// Why nothing was written.
enum Refusal {
    Closed,
    Okl(OklError),
}

impl From<OklError> for Refusal {
    fn from(error: OklError) -> Self {
        Refusal::Okl(error)
    }
}

/// Make a call on the sink and, when that has gone well, for `lines`.
macro_rules! put {
    ($this:expr, $py:expr, $sink:ident => $call:expr) => {
        $this.write($py, |state| {
            match state.target.as_mut() {
                None => return Err(Refusal::Closed),
                Some(Target::File($sink)) => $call?,
                Some(Target::Background($sink)) => $call?,
            }
            let $sink = &mut state.written;
            Ok($call?)
        })
    };
}

impl Sink {
    fn new(path: PathBuf, target: Target, writer: Arc<OnceLock<ThreadId>>) -> Self {
        let process = match target {
            Target::File(_) => None,
            Target::Background(_) => Some(std::process::id()),
        };
        let state = State {
            target: Some(target),
            written: MemorySink::new(Vec::new()),
            ended: false,
            error: None,
        };
        Sink {
            path,
            codebook: OnceLock::new(),
            shared: Arc::new(Shared {
                state: Mutex::new(state),
                changed: Condvar::new(),
            }),
            writer,
            process,
        }
    }

    /// Whether this is a copy in a forked process, where the writing thread does
    /// not exist and its locks may be held for ever.
    fn is_forked(&self) -> bool {
        self.process.is_some_and(|id| id != std::process::id())
    }

    fn write(
        &self,
        py: Python<'_>,
        call: impl FnOnce(&mut State) -> Result<(), Refusal> + Send,
    ) -> PyResult<()> {
        if self.is_forked() {
            return Err(PyRuntimeError::new_err(
                "BackgroundOklSink: the thread that writes is not in this forked process",
            ));
        }
        py.detach(|| call(&mut self.shared.lock()))
            .map_err(|refusal| match refusal {
                Refusal::Closed => PyRuntimeError::new_err("BackgroundOklSink: the sink is closed"),
                Refusal::Okl(e) => errors::of_writing(py, &self.path, e),
            })
    }

    fn header(&self) -> PyResult<&Codebook> {
        self.codebook.get().ok_or_else(|| {
            PyRuntimeError::new_err(
                "OklSink: write_header(...) must be called before emit() or any other write_*()",
            )
        })
    }

    /// The header, if it declares `type_name`.
    fn declaring(&self, type_name: &str, advice: &str) -> PyResult<&Codebook> {
        let codebook = self.header()?;
        match codebook.get(type_name) {
            Some(_) => Ok(codebook),
            None => Err(PyValueError::new_err(format!(
                "the header does not declare '{type_name}'; {advice}"
            ))),
        }
    }

    fn with_apparatus(&self, type_name: &str) -> PyResult<()> {
        self.declaring(
            type_name,
            "pass codebook=APPARATUS_CODEBOOK to write_header",
        )
        .map(|_| ())
    }

    /// Let a thread of its own close the sink, so that a caller that waits for it
    /// can be interrupted.
    fn begin_to_close(&self) {
        let Some(target) = self.shared.lock().target.take() else {
            return;
        };
        let shared = Arc::clone(&self.shared);
        let close = move || {
            shared.end(match target {
                Target::File(_) => Ok(()),
                Target::Background(mut sink) => sink.close(),
            });
        };
        if let Err(e) = thread::Builder::new().spawn(close) {
            self.shared.end(Err(e.into()));
        }
    }
}

#[pymethods]
impl Sink {
    /// A sink that writes each line before the call returns.
    #[staticmethod]
    fn file(py: Python<'_>, path: PathBuf) -> PyResult<Self> {
        let sink = OklSink::new(&path).map_err(|e| errors::of_writing(py, &path, e))?;
        Ok(Sink::new(path, Target::File(sink), Arc::default()))
    }

    /// A sink that writes from a thread of its own.
    #[staticmethod]
    fn background(
        py: Python<'_>,
        path: PathBuf,
        on_failure: Option<Py<PyAny>>,
        on_recovery: Option<Py<PyAny>>,
        retry_interval: f64,
        give_up_after: f64,
    ) -> PyResult<Self> {
        let writer = Arc::new(OnceLock::new());
        let mut sink = BackgroundOklSink::new(&path)
            .map_err(|e| errors::of_writing(py, &path, e))?
            .retry_interval(seconds(retry_interval)?)
            .give_up_after(seconds(give_up_after)?);
        // What a callback raises is ignored, and it is not called any more when
        // the interpreter has ended.
        if let Some(tell) = on_failure {
            let (writer, path) = (Arc::clone(&writer), path.clone());
            sink = sink.on_failure(move |error| {
                writer.get_or_init(|| thread::current().id());
                Python::try_attach(|py| {
                    let error = errors::of_io(error, Some(&path)).into_value(py);
                    let _ = tell.call1(py, (error,));
                });
            });
        }
        if let Some(tell) = on_recovery {
            let writer = Arc::clone(&writer);
            sink = sink.on_recovery(move || {
                writer.get_or_init(|| thread::current().id());
                Python::try_attach(|py| {
                    let _ = tell.call0(py);
                });
            });
        }
        Ok(Sink::new(path, Target::Background(sink), writer))
    }

    /// The text of the log so far, line by line.
    fn lines(&self, py: Python<'_>) -> PyResult<Vec<String>> {
        if self.is_forked() {
            return Err(PyRuntimeError::new_err(
                "BackgroundOklSink: its lines are not in this forked process",
            ));
        }
        let text = py.detach(|| self.shared.lock().written.get_ref().clone());
        let text = String::from_utf8(text)?;
        Ok(text.split_terminator('\n').map(str::to_string).collect())
    }

    fn write_header(
        &self,
        py: Python<'_>,
        meta: &Bound<'_, PyAny>,
        codebook: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<()> {
        if self.codebook.get().is_some() {
            return Err(PyRuntimeError::new_err("OKL v1 header already written"));
        }
        let meta = convert::meta(meta)?;
        let codebook = match codebook.filter(|given| !given.is_empty()) {
            Some(given) => convert::codebook(given)?,
            None => crate::CANONICAL.clone(),
        };
        let mut not_empty = false;
        let written = put!(self, py, sink => {
            let result = sink.write_header_with_codebook(&meta, &codebook);
            not_empty |= matches!(result, Err(OklError::Header(_)));
            result
        });
        if not_empty {
            return Err(PyRuntimeError::new_err(format!(
                "OKL v1 header must be at byte 0; {} is non-empty. \
                 Write to a fresh path or truncate before re-running.",
                self.path.display()
            )));
        }
        written?;
        let _ = self.codebook.set(codebook);
        Ok(())
    }

    fn emit(&self, py: Python<'_>, event: &Bound<'_, PyAny>) -> PyResult<()> {
        self.header()?;
        let event = convert::event(event)?;
        put!(self, py, sink => sink.emit(&event))
    }

    fn write_phase_enter(
        &self,
        py: Python<'_>,
        timestamp: &Bound<'_, PyAny>,
        label: &Bound<'_, PyAny>,
        context: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<()> {
        self.header()?;
        let timestamp = convert::float(timestamp)?;
        let label = convert::required_str("label", label)?;
        let context = convert::context(context)?;
        put!(self, py, sink => sink.write_phase_enter(timestamp, &label, &context))
    }

    fn write_phase_exit(
        &self,
        py: Python<'_>,
        timestamp: &Bound<'_, PyAny>,
        label: &Bound<'_, PyAny>,
        ended_by: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        self.header()?;
        let timestamp = convert::float(timestamp)?;
        let label = convert::required_str("label", label)?;
        match convert::optional_str("ended_by", ended_by)? {
            Some(ended_by) => {
                put!(self, py, sink => sink.write_phase_exit_ended_by(timestamp, &label, &ended_by))
            }
            None => put!(self, py, sink => sink.write_phase_exit(timestamp, &label)),
        }
    }

    fn write_stimulus_on(
        &self,
        py: Python<'_>,
        timestamp: &Bound<'_, PyAny>,
        stimulus: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        self.header()?;
        let timestamp = convert::float(timestamp)?;
        let stimulus = convert::required_str("stimulus", stimulus)?;
        put!(self, py, sink => sink.write_stimulus_on(timestamp, &stimulus))
    }

    fn write_stimulus_off(
        &self,
        py: Python<'_>,
        timestamp: &Bound<'_, PyAny>,
        stimulus: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        self.header()?;
        let timestamp = convert::float(timestamp)?;
        let stimulus = convert::required_str("stimulus", stimulus)?;
        put!(self, py, sink => sink.write_stimulus_off(timestamp, &stimulus))
    }

    fn write_custom(
        &self,
        py: Python<'_>,
        timestamp: &Bound<'_, PyAny>,
        type_name: &str,
        args: &Bound<'_, PyDict>,
    ) -> PyResult<()> {
        let codebook = self.declaring(type_name, "add it to the codebook of write_header")?;
        let fields = codebook.get(type_name).unwrap_or_default();
        let timestamp = convert::float(timestamp)?;
        let mut columns = convert::columns(args, fields)?;
        // The crate refuses a name that is not a column.
        for name in args.keys() {
            let name = name.cast::<PyString>()?.to_str()?;
            if !fields.iter().any(|field| field.name == name) {
                columns.push((name.to_string(), None));
            }
        }
        put!(self, py, sink => sink.write_custom(timestamp, type_name, &columns))
    }

    #[allow(clippy::too_many_arguments)] // the columns of the line
    fn write_apparatus_disconnected(
        &self,
        py: Python<'_>,
        timestamp: &Bound<'_, PyAny>,
        operation: &Bound<'_, PyAny>,
        host_time: &Bound<'_, PyAny>,
        device_time: &Bound<'_, PyAny>,
        cause: &Bound<'_, PyAny>,
        connection: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        self.with_apparatus("apparatus_disconnected")?;
        let timestamp = convert::float(timestamp)?;
        let operation = convert::required_str("operation", operation)?;
        let host_time = convert::required_float("host_time", host_time)?;
        let device_time = convert::optional_float("device_time", device_time)?;
        let cause = convert::required_str("cause", cause)?;
        let connection = convert::required_str("connection", connection)?;
        put!(self, py, sink => sink.write_apparatus_disconnected(
            timestamp, &operation, host_time, device_time, &cause, &connection,
        ))
    }

    fn write_apparatus_reconnected(
        &self,
        py: Python<'_>,
        timestamp: &Bound<'_, PyAny>,
        connection: &Bound<'_, PyAny>,
        host_time: &Bound<'_, PyAny>,
        outage: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        self.with_apparatus("apparatus_reconnected")?;
        let timestamp = convert::float(timestamp)?;
        let connection = convert::required_str("connection", connection)?;
        let host_time = convert::required_float("host_time", host_time)?;
        let outage = convert::required_float("outage", outage)?;
        put!(self, py, sink => sink.write_apparatus_reconnected(
            timestamp, &connection, host_time, outage,
        ))
    }

    fn write_apparatus_resumed(
        &self,
        py: Python<'_>,
        timestamp: &Bound<'_, PyAny>,
        device_time: &Bound<'_, PyAny>,
        device_restarted: Option<bool>,
        lost_lines: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        self.with_apparatus("apparatus_resumed")?;
        let timestamp = convert::float(timestamp)?;
        let device_time = convert::required_float("device_time", device_time)?;
        let lost_lines = convert::optional_int("lost_lines", lost_lines)?;
        put!(self, py, sink => sink.write_apparatus_resumed(
            timestamp, device_time, device_restarted, lost_lines,
        ))
    }

    fn write_reinforcer_undelivered(
        &self,
        py: Python<'_>,
        timestamp: &Bound<'_, PyAny>,
        id: &Bound<'_, PyAny>,
        operandum: &Bound<'_, PyAny>,
        reason: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        self.with_apparatus("reinforcer_undelivered")?;
        let timestamp = convert::float(timestamp)?;
        let id = convert::required_int("id", id)?;
        let operandum = convert::optional_int("operandum", operandum)?;
        let reason = convert::required_str("reason", reason)?;
        put!(self, py, sink => sink.write_reinforcer_undelivered(
            timestamp, id, operandum, &reason,
        ))
    }

    /// Wait until every line is in the file. An error is told once.
    fn close(&self, py: Python<'_>) -> PyResult<()> {
        if self.is_forked() {
            return Ok(()); // the process with the thread writes the lines
        }
        py.detach(|| self.begin_to_close());
        if self.writer.get() == Some(&thread::current().id()) {
            return Err(PyRuntimeError::new_err(
                "BackgroundOklSink: the sink is closing, but a callback cannot wait for it; \
                 close it again from another thread",
            ));
        }
        loop {
            let limit = Duration::from_millis(100); // so that Ctrl-C works
            let ended = py.detach(|| {
                let state = self.shared.lock();
                let waited = self
                    .shared
                    .changed
                    .wait_timeout_while(state, limit, |s| !s.ended);
                waited.unwrap_or_else(PoisonError::into_inner).0.ended
            });
            if ended {
                break;
            }
            py.check_signals()?;
        }
        match py.detach(|| self.shared.lock().error.take()) {
            None => Ok(()),
            Some(e) => Err(errors::of_writing(py, &self.path, e)),
        }
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        if self.process.is_none() {
            return;
        }
        if self.is_forked() {
            // Dropping the sink would wait for a thread that does not exist here.
            std::mem::forget(Arc::clone(&self.shared));
            return;
        }
        let target = self.shared.lock().target.take();
        let mut target = Some(target);
        Python::try_attach(|py| py.detach(|| drop(target.take())));
    }
}

/// Less than nothing is nothing, and more than a `Duration` holds is for ever.
fn seconds(seconds: f64) -> PyResult<Duration> {
    if seconds.is_nan() {
        return Err(PyValueError::new_err("a number of seconds cannot be nan"));
    }
    Ok(Duration::try_from_secs_f64(seconds.max(0.0)).unwrap_or(Duration::MAX))
}
