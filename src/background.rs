use crate::error::OklError;
use crate::events::{SessionEvent, SessionMeta};
use crate::format::{canonical_codebook, Codebook, PhaseContext};
use crate::sink::{open_empty, write_methods, EventSink, OklWriter};
use std::fmt;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::mem;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// Writes the same file as [`OklSink`](crate::OklSink), from a thread of its
/// own.
///
/// `OklSink` returns once the line is in the file. On a busy disk that takes up
/// to seconds, and a program that reads responses and delivers reinforcers in
/// the same thread is late by as much. Here no call that writes a record waits
/// for the disk.
///
/// When writing fails (a full disk, a volume that is gone), the lines are kept
/// in memory and written later, in order and from the byte at which the file
/// stops. The calls go on returning `Ok`; [`on_failure`](Self::on_failure) and
/// [`on_recovery`](Self::on_recovery) are told.
///
/// Call [`close`](Self::close) at the end: it waits for the last line and is an
/// error if some could not be written. A sink that is dropped without it closes
/// itself, also during a panic, and says on standard error what it could not
/// write. The lines that are still waiting are lost if the process ends without
/// the sink being dropped: when it is killed or aborts, with
/// [`std::process::exit`], and when `main` returns while another thread has the
/// sink.
///
/// ```no_run
/// use session_recorder::{BackgroundOklSink, EventSink, ResponseEvent, SessionMeta};
///
/// # fn main() -> Result<(), session_recorder::OklError> {
/// let mut sink = BackgroundOklSink::new("session.txt")?
///     .on_failure(|e| eprintln!("the log cannot be written: {e}"))
///     .on_recovery(|| eprintln!("the log is written again"));
/// sink.write_header(&SessionMeta::new("demo", "monotonic", 0.0))?;
/// sink.emit(&ResponseEvent { id: 1, timestamp: 0.5, operandum: None, device_time: None }.into())?;
/// sink.close()?;
/// # Ok(())
/// # }
/// ```
pub struct BackgroundOklSink {
    path: PathBuf,
    shared: Arc<Shared>,
    writer: Option<OklWriter<Queue>>,
    thread: Option<JoinHandle<()>>,
    /// Taken over from the thread when it has ended.
    unwritten: Option<Unwritten>,
}

/// Opens the file at its end, for one attempt to write.
type Open = Box<dyn FnMut() -> io::Result<Box<dyn Write>> + Send>;

/// What the callers' thread and the writing thread have in common.
struct Shared {
    lines: Mutex<Lines>,
    /// Notified when `lines` changes.
    changed: Condvar,
    settings: Mutex<Settings>,
}

/// Locked only to move bytes, never during a write or a callback.
#[derive(Default)]
struct Lines {
    waiting: Vec<u8>,
    closing: bool,
    /// When `closing` and writing fails: the time of the last attempt, if
    /// there is to be a last one.
    give_up_at: Option<Instant>,
    /// Whether the thread has ended. Nobody writes `waiting` any more.
    ended: bool,
    unwritten: Option<Unwritten>,
}

struct Unwritten {
    bytes: Vec<u8>,
    error: io::Error,
}

type OnFailure = Box<dyn FnMut(&io::Error) + Send>;
type OnRecovery = Box<dyn FnMut() + Send>;

struct Settings {
    on_failure: Option<OnFailure>,
    on_recovery: Option<OnRecovery>,
    retry_interval: Duration,
    give_up_after: Duration,
}

/// No panic leaves a change half done behind a lock, so a poisoned one is used
/// all the same.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl BackgroundOklSink {
    /// Prepare a log at `path`, making its parent directories. The file itself
    /// is created by [`write_header`](Self::write_header).
    pub fn new(path: impl AsRef<Path>) -> Result<Self, OklError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        Ok(BackgroundOklSink {
            path,
            shared: Arc::new(Shared {
                lines: Mutex::default(),
                changed: Condvar::new(),
                settings: Mutex::new(Settings {
                    on_failure: None,
                    on_recovery: None,
                    retry_interval: Duration::from_secs(1),
                    give_up_after: Duration::from_secs(5),
                }),
            }),
            writer: None,
            thread: None,
            unwritten: None,
        })
    }

    /// Call `tell` with the error when writing begins to fail; not again until
    /// it has recovered.
    ///
    /// It runs in the writing thread, which writes nothing until it returns. A
    /// panic in it is ignored.
    pub fn on_failure(self, tell: impl FnMut(&io::Error) + Send + 'static) -> Self {
        lock(&self.shared.settings).on_failure = Some(Box::new(tell));
        self
    }

    /// Call `tell` when everything that was kept has been written after a
    /// failure. It runs as [`on_failure`](Self::on_failure) says.
    pub fn on_recovery(self, tell: impl FnMut() + Send + 'static) -> Self {
        lock(&self.shared.settings).on_recovery = Some(Box::new(tell));
        self
    }

    /// The time between two attempts while writing fails; 1 second if not set.
    pub fn retry_interval(self, interval: Duration) -> Self {
        lock(&self.shared.settings).retry_interval = interval;
        self
    }

    /// For how long [`close`](Self::close) goes on trying while writing fails;
    /// 5 seconds if not set. A write that does not return is waited for without
    /// a limit.
    pub fn give_up_after(self, limit: Duration) -> Self {
        lock(&self.shared.settings).give_up_after = limit;
        self
    }

    /// Where the log is written.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Write the header. It comes first, only once, and only to a file that
    /// is new or empty.
    ///
    /// This call does wait for the disk, to say at once if the file cannot be
    /// opened. If it is an error, nothing was begun.
    pub fn write_header(&mut self, meta: &SessionMeta) -> Result<(), OklError> {
        self.write_header_with_codebook(meta, &canonical_codebook())
    }

    /// Write the header with another codebook than the canonical one; see
    /// [`OklWriter::write_header_with_codebook`].
    pub fn write_header_with_codebook(
        &mut self,
        meta: &SessionMeta,
        codebook: &Codebook,
    ) -> Result<(), OklError> {
        if self.shared.lines().closing {
            return Err(closed().into());
        }
        if self.writer.is_some() {
            return Err(OklError::Header("already written".to_string()));
        }
        // The file is opened again for every attempt, so that a volume that
        // comes back is found, and always at the same place.
        let path = std::path::absolute(&self.path)?;
        open_empty(&self.path)?;
        self.begin(
            meta,
            codebook,
            Box::new(move || {
                // Not created again: a file begun in the middle of a log would
                // hide that the first part is gone.
                let file = OpenOptions::new().append(true).open(&path)?;
                Ok(Box::new(file))
            }),
        )
    }

    fn begin(
        &mut self,
        meta: &SessionMeta,
        codebook: &Codebook,
        open: Open,
    ) -> Result<(), OklError> {
        let shared = Arc::clone(&self.shared);
        let thread = thread::Builder::new().name("okl-writer".to_string());
        self.thread = Some(thread.spawn(move || write_lines(&shared, open))?);
        let mut writer = OklWriter::new(Queue(Arc::clone(&self.shared)));
        writer.write_header_with_codebook(meta, codebook)?;
        self.writer = Some(writer);
        Ok(())
    }

    write_methods!();

    /// Wait until every line is in the file. Nothing is taken afterwards.
    ///
    /// The error is [`OklError::Unwritten`] if some lines could not be written.
    /// They are in [`unwritten`](Self::unwritten). Closing again gives the same
    /// answer.
    pub fn close(&mut self) -> Result<(), OklError> {
        let give_up_after = lock(&self.shared.settings).give_up_after;
        {
            let mut lines = self.shared.lines();
            if !lines.closing {
                lines.closing = true;
                lines.give_up_at = Instant::now().checked_add(give_up_after);
            }
        }
        self.shared.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            // If it panicked, `unwritten` says so.
            let _ = thread.join();
            self.unwritten = self.shared.lines().unwritten.take();
        }
        match &self.unwritten {
            None => Ok(()),
            Some(Unwritten { bytes, error }) => Err(OklError::Unwritten {
                path: self.path.clone(),
                lines: bytes.iter().filter(|b| **b == b'\n').count(),
                error: match error.raw_os_error() {
                    Some(code) => io::Error::from_raw_os_error(code),
                    None => io::Error::new(error.kind(), error.to_string()),
                },
            }),
        }
    }

    /// What [`close`](Self::close) could not write; empty before it and when
    /// nothing is missing. The first line lacks its beginning if that is in the
    /// file already: the file and these bytes, one after the other, are the
    /// whole log.
    pub fn unwritten(&self) -> &[u8] {
        self.unwritten.as_ref().map_or(&[], |u| &u.bytes)
    }

    fn writer(&mut self) -> Result<&mut OklWriter<Queue>, OklError> {
        self.writer
            .as_mut()
            .ok_or_else(|| OklError::Header("not written yet".to_string()))
    }
}

impl EventSink for BackgroundOklSink {
    fn emit(&mut self, event: &SessionEvent) -> Result<(), OklError> {
        self.writer()?.emit(event)
    }
}

impl Drop for BackgroundOklSink {
    fn drop(&mut self) {
        if self.shared.lines().closing {
            return; // `close` has said it
        }
        if let Err(e) = self.close() {
            // Not `eprintln!`, which panics without a standard error.
            let _ = writeln!(io::stderr(), "session-recorder: {e}");
        }
    }
}

impl fmt::Debug for BackgroundOklSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackgroundOklSink")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "the log is closed")
}

/// Takes the bytes for the writing thread. Never waits for it.
struct Queue(Arc<Shared>);

impl Write for Queue {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut lines = self.0.lines();
        if lines.closing {
            return Err(closed());
        }
        if lines.ended {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the thread that writes the log has ended",
            ));
        }
        lines.waiting.extend_from_slice(data);
        drop(lines);
        self.0.changed.notify_all();
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// --- the writing thread -----------------------------------------------------

impl Shared {
    fn lines(&self) -> MutexGuard<'_, Lines> {
        lock(&self.lines)
    }

    fn wait<'a>(&self, lines: MutexGuard<'a, Lines>) -> MutexGuard<'a, Lines> {
        self.changed
            .wait(lines)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Call a callback; what it panics with is dropped.
    fn tell(&self, call: impl FnOnce(&mut Settings)) {
        let mut settings = lock(&self.settings);
        let _ = catch_unwind(AssertUnwindSafe(|| call(&mut settings)));
    }

    /// Wait for the next attempt: until the interval is over, `close` is called
    /// or its time is over.
    fn wait_to_retry(&self, was_closing: bool) {
        let retry_at = Instant::now().checked_add(lock(&self.settings).retry_interval);
        let mut lines = self.lines();
        while lines.closing == was_closing {
            // `None` is later than any time.
            let until = [retry_at, lines.give_up_at].into_iter().flatten().min();
            let Some(until) = until else {
                lines = self.wait(lines);
                continue;
            };
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            // New lines wake it early.
            let woken = self.changed.wait_timeout(lines, left);
            lines = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

fn write_lines(shared: &Shared, mut open: Open) {
    let mut kept = Kept {
        shared,
        bytes: Vec::new(),
        written: 0,
        error: None,
    };
    loop {
        let (new, closing, last) = {
            let mut lines = shared.lines();
            while kept.bytes.is_empty() && lines.waiting.is_empty() && !lines.closing {
                lines = shared.wait(lines);
            }
            let over = lines.give_up_at.is_some_and(|t| Instant::now() >= t);
            (mem::take(&mut lines.waiting), lines.closing, over)
        };
        kept.add(new);
        if kept.bytes.is_empty() {
            return;
        }
        match kept.write(&mut open) {
            Ok(()) => {
                if kept.error.take().is_some() {
                    shared.tell(|settings| {
                        if let Some(on_recovery) = &mut settings.on_recovery {
                            on_recovery();
                        }
                    });
                }
            }
            Err(error) => {
                if kept.error.is_none() {
                    shared.tell(|settings| {
                        if let Some(on_failure) = &mut settings.on_failure {
                            on_failure(&error);
                        }
                    });
                }
                kept.error = Some(error);
                if last {
                    return;
                }
                shared.wait_to_retry(closing);
            }
        }
    }
}

/// The lines that the writing thread has taken. However the thread ends, those
/// that are not in the file go back to [`Shared`].
struct Kept<'a> {
    shared: &'a Shared,
    bytes: Vec<u8>,
    /// How many of `bytes` are in the file.
    written: usize,
    /// Why the last attempt failed.
    error: Option<io::Error>,
}

impl Kept<'_> {
    fn add(&mut self, new: Vec<u8>) {
        if self.bytes.is_empty() {
            self.bytes = new;
        } else {
            self.bytes.drain(..self.written);
            self.bytes.extend(new);
        }
        self.written = 0;
    }

    /// Write all. After an error, `written` is where the file stops.
    fn write(&mut self, open: &mut Open) -> io::Result<()> {
        let mut file = open()?;
        while self.written < self.bytes.len() {
            match file.write(&self.bytes[self.written..]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "the file takes no more bytes",
                    ))
                }
                Ok(n) => self.written += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        self.bytes = Vec::new();
        self.written = 0;
        Ok(())
    }
}

impl Drop for Kept<'_> {
    fn drop(&mut self) {
        let mut lines = self.shared.lines();
        lines.ended = true;
        let waiting = mem::take(&mut lines.waiting);
        self.add(waiting);
        if self.bytes.is_empty() {
            return;
        }
        let error = match self.error.take() {
            Some(error) if !thread::panicking() => error,
            _ => io::Error::other("the thread that writes the log panicked"),
        };
        lines.unwritten = Some(Unwritten {
            bytes: mem::take(&mut self.bytes),
            error,
        });
    }
}
