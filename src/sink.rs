use crate::error::OklError;
use crate::events::{SessionEvent, SessionMeta, Value};
use crate::format::{self, Codebook, PhaseContext};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Accepts session events as they are emitted.
pub trait EventSink {
    /// Take one event.
    fn emit(&mut self, event: &SessionEvent) -> Result<(), OklError>;
}

/// Writes an OKL v1 log to any [`Write`]: the header once, then one line per
/// record. Each line reaches the writer in a single `write_all`.
#[derive(Debug)]
pub struct OklWriter<W: Write> {
    out: W,
    /// What the header declares; `None` until it is written.
    codebook: Option<Codebook>,
}

/// An [`OklWriter`] that keeps the log in memory.
pub type MemorySink = OklWriter<Vec<u8>>;

impl<W: Write> OklWriter<W> {
    /// Wrap a writer. Nothing is written until [`OklWriter::write_header`].
    pub fn new(out: W) -> Self {
        OklWriter {
            out,
            codebook: None,
        }
    }

    /// Write the header. It comes first and only once.
    pub fn write_header(&mut self, meta: &SessionMeta) -> Result<(), OklError> {
        self.write_header_with_codebook(meta, &format::canonical_codebook())
    }

    /// Write the header with another codebook than the canonical one. It must
    /// contain the canonical types; an empty one is replaced by them.
    ///
    /// Pass [`format::apparatus_codebook`] for a log that is to say when the
    /// port to the apparatus was gone, and [`format::sync_pulse_codebook`] for
    /// one with sync pulses. The records of those types are refused if the
    /// header does not declare them. Declare a type of your own to write its
    /// records with [`OklWriter::write_custom`].
    pub fn write_header_with_codebook(
        &mut self,
        meta: &SessionMeta,
        codebook: &Codebook,
    ) -> Result<(), OklError> {
        if self.codebook.is_some() {
            return Err(OklError::Header("already written".to_string()));
        }
        let codebook = if codebook.is_empty() {
            format::canonical_codebook()
        } else {
            codebook.clone()
        };
        format::write_header(&mut self.out, meta, Some(&codebook))?;
        self.codebook = Some(codebook);
        Ok(())
    }

    /// Write the start of a phase.
    pub fn write_phase_enter(
        &mut self,
        timestamp: f64,
        label: &str,
        context: &PhaseContext,
    ) -> Result<(), OklError> {
        self.line(format::encode_phase_enter(timestamp, label, context))
    }

    /// Write the end of a phase without saying what ended it.
    pub fn write_phase_exit(&mut self, timestamp: f64, label: &str) -> Result<(), OklError> {
        self.line(format::encode_phase_exit(timestamp, label))
    }

    /// Write the end of a phase and what ended it; see
    /// [`format::encode_phase_exit_ended_by`].
    pub fn write_phase_exit_ended_by(
        &mut self,
        timestamp: f64,
        label: &str,
        ended_by: &str,
    ) -> Result<(), OklError> {
        self.line(format::encode_phase_exit_ended_by(
            timestamp, label, ended_by,
        ))
    }

    /// Write the onset of a stimulus presentation.
    pub fn write_stimulus_on(&mut self, timestamp: f64, stimulus: &str) -> Result<(), OklError> {
        self.line(format::encode_stimulus_on(timestamp, stimulus))
    }

    /// Write the offset of a stimulus presentation.
    pub fn write_stimulus_off(&mut self, timestamp: f64, stimulus: &str) -> Result<(), OklError> {
        self.line(format::encode_stimulus_off(timestamp, stimulus))
    }

    /// Write a record of a type that is not canonical: `args` holds its columns
    /// by name, as in [`ParsedRecord::args`](format::ParsedRecord::args). Their
    /// order does not matter, and an optional one may be left out. Of a name that
    /// is given twice, the first value is written.
    ///
    /// It is an error, and nothing is written, if the header does not declare
    /// the type, if the type is canonical (those have [`EventSink::emit`] and
    /// methods of their own), if a name is not a column of the type, or if a
    /// value is missing or of another type than its column. An integer in a
    /// `float` column is not an error; it is written as a float.
    ///
    /// ```
    /// use session_recorder::format::{canonical_codebook, Field, FieldType};
    /// use session_recorder::{MemorySink, SessionMeta, Value};
    ///
    /// # fn main() -> Result<(), session_recorder::OklError> {
    /// let mut codebook = canonical_codebook();
    /// let port = Field { name: "port".to_string(), ty: FieldType::Str, optional: false };
    /// codebook.set("head_entry", vec![port]);
    ///
    /// let mut sink = MemorySink::new(Vec::new());
    /// sink.write_header_with_codebook(&SessionMeta::new("demo", "monotonic", 0.0), &codebook)?;
    /// let port = Value::Str("left".to_string());
    /// sink.write_custom(1.5, "head_entry", &[("port".to_string(), Some(port))])?;
    /// assert!(sink.into_string().ends_with("\n1.5\thead_entry\tleft\n"));
    /// # Ok(())
    /// # }
    /// ```
    pub fn write_custom(
        &mut self,
        timestamp: f64,
        type_name: &str,
        args: &[(String, Option<Value>)],
    ) -> Result<(), OklError> {
        let codebook = self.codebook.as_ref().ok_or_else(no_header)?;
        self.line(format::encode_custom(timestamp, type_name, args, codebook)?)
    }

    /// Write that the port to the apparatus failed. The arguments after
    /// `timestamp` are the columns in their order.
    ///
    /// `operation` is what failed (`read` or `write`). `host_time` is the host
    /// clock when the failure was seen, and `device_time` the last time stamped
    /// by the apparatus that reached the host. `connection` says what the port
    /// carried: `responses`, `reinforcers` or `both`.
    ///
    /// This and the other records about the port are refused, and nothing is
    /// written, unless the header declares them as
    /// [`format::apparatus_codebook`] does.
    pub fn write_apparatus_disconnected(
        &mut self,
        timestamp: f64,
        operation: &str,
        host_time: f64,
        device_time: Option<f64>,
        cause: &str,
        connection: &str,
    ) -> Result<(), OklError> {
        let values = [
            Some(Value::Str(operation.to_string())),
            Some(Value::Float(host_time)),
            device_time.map(Value::Float),
            Some(Value::Str(cause.to_string())),
            Some(Value::Str(connection.to_string())),
        ];
        self.extension(timestamp, format::APPARATUS_DISCONNECTED, values)
    }

    /// Write that the port that carried `connection` is open again, `outage`
    /// seconds of the host clock after it failed.
    pub fn write_apparatus_reconnected(
        &mut self,
        timestamp: f64,
        connection: &str,
        host_time: f64,
        outage: f64,
    ) -> Result<(), OklError> {
        let values = [
            Some(Value::Str(connection.to_string())),
            Some(Value::Float(host_time)),
            Some(Value::Float(outage)),
        ];
        self.extension(timestamp, format::APPARATUS_RECONNECTED, values)
    }

    /// Write that the first thing the apparatus sent after a reconnection has
    /// arrived, stamped `device_time` by its clock. `None` is for what is not
    /// known: whether that clock began again, and how many lines were lost.
    pub fn write_apparatus_resumed(
        &mut self,
        timestamp: f64,
        device_time: f64,
        device_restarted: Option<bool>,
        lost_lines: Option<i64>,
    ) -> Result<(), OklError> {
        let values = [
            Some(Value::Float(device_time)),
            device_restarted.map(Value::Bool),
            lost_lines.map(Value::Int),
        ];
        self.extension(timestamp, format::APPARATUS_RESUMED, values)
    }

    /// Write that the command for the reinforcer whose `reinforcer_start` has
    /// this `id` did not go out.
    ///
    /// `reason` is `disconnected` when the port was already gone, and
    /// `write_failed` when sending the command is what failed, in which case it
    /// may still have reached the apparatus.
    pub fn write_reinforcer_undelivered(
        &mut self,
        timestamp: f64,
        id: i64,
        operandum: Option<i64>,
        reason: &str,
    ) -> Result<(), OklError> {
        let values = [
            Some(Value::Int(id)),
            operandum.map(Value::Int),
            Some(Value::Str(reason.to_string())),
        ];
        self.extension(timestamp, format::REINFORCER_UNDELIVERED, values)
    }

    /// Write a pulse sent to other recording devices: its number, from 1, and
    /// its onset on the clock of the sender.
    ///
    /// It is refused, and nothing is written, unless the header declares it as
    /// [`format::sync_pulse_codebook`] does.
    pub fn write_sync_pulse(
        &mut self,
        timestamp: f64,
        id: i64,
        device_time: Option<f64>,
    ) -> Result<(), OklError> {
        let values = [Some(Value::Int(id)), device_time.map(Value::Float)];
        self.extension(timestamp, format::SYNC_PULSE, values)
    }

    /// The wrapped writer.
    pub fn get_ref(&self) -> &W {
        &self.out
    }

    /// Give the wrapped writer back.
    pub fn into_inner(self) -> W {
        self.out
    }

    fn extension<const N: usize>(
        &mut self,
        timestamp: f64,
        type_name: &str,
        values: [Option<Value>; N],
    ) -> Result<(), OklError> {
        let codebook = self.codebook.as_ref().ok_or_else(no_header)?;
        self.line(format::encode_extension(
            timestamp, type_name, values, codebook,
        )?)
    }

    fn line(&mut self, mut line: String) -> Result<(), OklError> {
        if self.codebook.is_none() {
            return Err(no_header());
        }
        line.push('\n');
        self.out.write_all(line.as_bytes())?;
        Ok(())
    }
}

fn no_header() -> OklError {
    OklError::Header("not written yet".to_string())
}

impl MemorySink {
    /// The log as text.
    pub fn into_string(self) -> String {
        String::from_utf8(self.into_inner()).expect("only UTF-8 is written")
    }
}

impl<W: Write> EventSink for OklWriter<W> {
    fn emit(&mut self, event: &SessionEvent) -> Result<(), OklError> {
        self.line(format::encode_event(event))
    }
}

/// Open a file that is new or empty, to append to it.
pub(crate) fn open_empty(path: &Path) -> Result<File, OklError> {
    let file = OpenOptions::new().append(true).create(true).open(path)?;
    if file.metadata()?.len() > 0 {
        return Err(OklError::Header(format!(
            "{} is not empty; the header must be at byte 0",
            path.display()
        )));
    }
    Ok(file)
}

/// The methods of [`OklWriter`] that write a record, for a sink that has one
/// behind `self.writer()?`.
macro_rules! write_methods {
    () => {
        /// Write the start of a phase.
        pub fn write_phase_enter(
            &mut self,
            timestamp: f64,
            label: &str,
            context: &PhaseContext,
        ) -> Result<(), OklError> {
            self.writer()?.write_phase_enter(timestamp, label, context)
        }

        /// Write the end of a phase without saying what ended it.
        pub fn write_phase_exit(&mut self, timestamp: f64, label: &str) -> Result<(), OklError> {
            self.writer()?.write_phase_exit(timestamp, label)
        }

        /// Write the end of a phase and what ended it; see
        /// [`format::encode_phase_exit_ended_by`](crate::format::encode_phase_exit_ended_by).
        pub fn write_phase_exit_ended_by(
            &mut self,
            timestamp: f64,
            label: &str,
            ended_by: &str,
        ) -> Result<(), OklError> {
            self.writer()?
                .write_phase_exit_ended_by(timestamp, label, ended_by)
        }

        /// Write the onset of a stimulus presentation.
        pub fn write_stimulus_on(
            &mut self,
            timestamp: f64,
            stimulus: &str,
        ) -> Result<(), OklError> {
            self.writer()?.write_stimulus_on(timestamp, stimulus)
        }

        /// Write the offset of a stimulus presentation.
        pub fn write_stimulus_off(
            &mut self,
            timestamp: f64,
            stimulus: &str,
        ) -> Result<(), OklError> {
            self.writer()?.write_stimulus_off(timestamp, stimulus)
        }

        /// Write a record of a type that is not canonical; see
        /// [`OklWriter::write_custom`].
        pub fn write_custom(
            &mut self,
            timestamp: f64,
            type_name: &str,
            args: &[(String, Option<Value>)],
        ) -> Result<(), OklError> {
            self.writer()?.write_custom(timestamp, type_name, args)
        }

        /// Write that the port to the apparatus failed; see
        /// [`OklWriter::write_apparatus_disconnected`].
        pub fn write_apparatus_disconnected(
            &mut self,
            timestamp: f64,
            operation: &str,
            host_time: f64,
            device_time: Option<f64>,
            cause: &str,
            connection: &str,
        ) -> Result<(), OklError> {
            self.writer()?.write_apparatus_disconnected(
                timestamp,
                operation,
                host_time,
                device_time,
                cause,
                connection,
            )
        }

        /// Write that the port to the apparatus is open again; see
        /// [`OklWriter::write_apparatus_reconnected`].
        pub fn write_apparatus_reconnected(
            &mut self,
            timestamp: f64,
            connection: &str,
            host_time: f64,
            outage: f64,
        ) -> Result<(), OklError> {
            self.writer()?
                .write_apparatus_reconnected(timestamp, connection, host_time, outage)
        }

        /// Write that the apparatus is heard again after a reconnection; see
        /// [`OklWriter::write_apparatus_resumed`].
        pub fn write_apparatus_resumed(
            &mut self,
            timestamp: f64,
            device_time: f64,
            device_restarted: Option<bool>,
            lost_lines: Option<i64>,
        ) -> Result<(), OklError> {
            self.writer()?.write_apparatus_resumed(
                timestamp,
                device_time,
                device_restarted,
                lost_lines,
            )
        }

        /// Write that the command for a reinforcer did not go out; see
        /// [`OklWriter::write_reinforcer_undelivered`].
        pub fn write_reinforcer_undelivered(
            &mut self,
            timestamp: f64,
            id: i64,
            operandum: Option<i64>,
            reason: &str,
        ) -> Result<(), OklError> {
            self.writer()?
                .write_reinforcer_undelivered(timestamp, id, operandum, reason)
        }

        /// Write a pulse sent to other recording devices; see
        /// [`OklWriter::write_sync_pulse`].
        pub fn write_sync_pulse(
            &mut self,
            timestamp: f64,
            id: i64,
            device_time: Option<f64>,
        ) -> Result<(), OklError> {
            self.writer()?.write_sync_pulse(timestamp, id, device_time)
        }
    };
}
pub(crate) use write_methods;

/// Writes an OKL v1 log to a file, unbuffered: a line that was written stays
/// readable if the program stops.
#[derive(Debug)]
pub struct OklSink {
    path: PathBuf,
    writer: Option<OklWriter<File>>,
}

impl OklSink {
    /// Prepare a log at `path`, making its parent directories. The file itself
    /// is created by [`OklSink::write_header`].
    pub fn new(path: impl AsRef<Path>) -> Result<Self, OklError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        Ok(OklSink { path, writer: None })
    }

    /// Where the log is written.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Write the header. It comes first, only once, and only to a file that
    /// is new or empty.
    pub fn write_header(&mut self, meta: &SessionMeta) -> Result<(), OklError> {
        self.write_header_with_codebook(meta, &format::canonical_codebook())
    }

    /// Write the header with another codebook than the canonical one; see
    /// [`OklWriter::write_header_with_codebook`].
    pub fn write_header_with_codebook(
        &mut self,
        meta: &SessionMeta,
        codebook: &Codebook,
    ) -> Result<(), OklError> {
        if self.writer.is_some() {
            return Err(OklError::Header("already written".to_string()));
        }
        let mut writer = OklWriter::new(open_empty(&self.path)?);
        writer.write_header_with_codebook(meta, codebook)?;
        self.writer = Some(writer);
        Ok(())
    }

    write_methods!();

    fn writer(&mut self) -> Result<&mut OklWriter<File>, OklError> {
        self.writer.as_mut().ok_or_else(no_header)
    }
}

impl EventSink for OklSink {
    fn emit(&mut self, event: &SessionEvent) -> Result<(), OklError> {
        self.writer()?.emit(event)
    }
}
