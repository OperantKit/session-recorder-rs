use crate::error::OklError;
use crate::events::{SessionEvent, SessionMeta, Value};
use crate::format::{canonical_codebook, Codebook, PhaseContext};
use crate::sink::{open_empty, write_methods, EventSink, OklWriter};
use std::fmt;
use std::fs::{File, OpenOptions};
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
/// itself, also during a panic, and says any such error on standard error.
///
/// The lines that are still waiting are lost if the process ends without the
/// sink being dropped: when it is killed (Ctrl-C does that unless the program
/// handles it) or aborts, with [`std::process::exit`], and when `main` returns
/// while another thread has the sink. A sink in a `static` is never dropped, nor
/// is one that only its own callback still has.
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
    shared: Arc<Shared>,
    writer: Option<OklWriter<Queue>>,
    /// `None` before the header and when `close` has waited for it.
    thread: Option<JoinHandle<()>>,
    /// Taken over from the thread when it has ended.
    failure: Option<Failure>,
}

/// Opens the file at its end, for one attempt to write.
type Open = Box<dyn FnMut() -> io::Result<Box<dyn Target>> + Send>;

/// An open file.
trait Target: Write {
    /// Have the system put the file on the disk, and hear of the errors that it
    /// found only after it had taken the bytes.
    fn sync(&mut self) -> io::Result<()>;
}

impl Target for File {
    fn sync(&mut self) -> io::Result<()> {
        // A device or a pipe has nothing to put on a disk.
        if !self.metadata()?.is_file() {
            return Ok(());
        }
        self.sync_all()
    }
}

/// What the callers' thread and the writing thread have in common.
struct Shared {
    path: PathBuf,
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
    /// Set as the thread ends.
    failure: Option<Failure>,
    /// Whether the sink was dropped where nobody can wait for the thread, so
    /// that the thread has to say itself what it could not do.
    orphaned: bool,
}

/// Why the log is not complete, or not known to be.
struct Failure {
    error: io::Error,
    /// What is missing in the file; empty if `error` came after all of it was
    /// written.
    unwritten: Vec<u8>,
}

impl Failure {
    fn to_error(&self, path: &Path) -> OklError {
        let error = match self.error.raw_os_error() {
            Some(code) => io::Error::from_raw_os_error(code),
            None => io::Error::new(self.error.kind(), self.error.to_string()),
        };
        if self.unwritten.is_empty() {
            return OklError::Io(error);
        }
        OklError::Unwritten {
            path: path.to_path_buf(),
            lines: self.unwritten.iter().filter(|b| **b == b'\n').count(),
            error,
        }
    }

    /// Say it on standard error, for want of a caller.
    fn say(&self, path: &Path) {
        let error = self.to_error(path);
        // Not `eprintln!`, which panics without a standard error.
        let _ = match error {
            OklError::Unwritten { .. } => writeln!(io::stderr(), "session-recorder: {error}"),
            _ => writeln!(
                io::stderr(),
                "session-recorder: {}: {error}",
                path.display()
            ),
        };
    }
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
            shared: Arc::new(Shared {
                path,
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
            failure: None,
        })
    }

    /// Call `tell` with the error when writing begins to fail; not again until
    /// it has recovered.
    ///
    /// It runs in the writing thread, which writes nothing until it returns; so
    /// it must not wait for a thread that is in [`close`](Self::close). A panic
    /// in it is ignored.
    ///
    /// Nobody waits for the last lines of a sink that is dropped in a callback:
    /// they are lost if the program ends before they are written. Close it from
    /// the session instead.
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

    /// For how long [`close`](Self::close) goes on trying while the file cannot
    /// be written or opened; 5 seconds if not set. A write or a sync that does
    /// not return is waited for without a limit.
    pub fn give_up_after(self, limit: Duration) -> Self {
        lock(&self.shared.settings).give_up_after = limit;
        self
    }

    /// Where the log is written.
    pub fn path(&self) -> &Path {
        &self.shared.path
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
        let path = std::path::absolute(self.path())?;
        open_empty(self.path())?;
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
        self.thread = Some(thread.spawn(move || {
            write_lines(&shared, open);
            // One of them may have the sink, which would then never be dropped.
            let callbacks = {
                let mut settings = lock(&shared.settings);
                (settings.on_failure.take(), settings.on_recovery.take())
            };
            drop(callbacks);
        })?);
        let mut writer = OklWriter::new(Queue(Arc::clone(&self.shared)));
        writer.write_header_with_codebook(meta, codebook)?;
        self.writer = Some(writer);
        Ok(())
    }

    write_methods!();

    /// Wait until every line is in the file, and have the system put the file
    /// on the disk. Nothing is taken afterwards.
    ///
    /// The error is [`OklError::Unwritten`] if some lines could not be written;
    /// they are in [`unwritten`](Self::unwritten). It is [`OklError::Io`] if all
    /// were written but the file is gone, or the system could not put it on the
    /// disk. Closing again gives the same answer.
    ///
    /// Do not rename or move the file before this returns: it is looked for until
    /// [`give_up_after`](Self::give_up_after) is over, and then counts as gone.
    ///
    /// A callback cannot wait for the thread it runs in. There this only begins
    /// to close and returns an [`OklError::Io`] of the kind
    /// [`Deadlock`](io::ErrorKind::Deadlock); close again from another thread
    /// to get the answer.
    pub fn close(&mut self) -> Result<(), OklError> {
        self.shared.begin_to_close();
        if self.is_in_callback() {
            return Err(OklError::Io(io::Error::new(
                io::ErrorKind::Deadlock,
                "the log is closing, but a callback cannot wait for it",
            )));
        }
        if let Some(thread) = self.thread.take() {
            // If it panicked, `failure` says so.
            let _ = thread.join();
            self.failure = self.shared.lines().failure.take();
        }
        match &self.failure {
            None => Ok(()),
            Some(failure) => Err(failure.to_error(self.path())),
        }
    }

    /// What [`close`](Self::close) could not write; empty before it and when
    /// nothing is missing. The first line lacks its beginning if that is in the
    /// file already: the file and these bytes, one after the other, are the
    /// whole log.
    pub fn unwritten(&self) -> &[u8] {
        self.failure.as_ref().map_or(&[], |f| &f.unwritten)
    }

    /// Whether this is called in the writing thread.
    fn is_in_callback(&self) -> bool {
        let thread = self.thread.as_ref();
        thread.is_some_and(|t| t.thread().id() == thread::current().id())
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
        if self.thread.is_none() {
            return; // nothing was begun, or `close` has given the answer
        }
        if self.is_in_callback() {
            self.shared.begin_to_close();
            let mut lines = self.shared.lines();
            lines.orphaned = true;
            self.failure = lines.failure.take();
        } else {
            let _ = self.close();
        }
        if let Some(failure) = &self.failure {
            failure.say(self.path());
        }
    }
}

impl fmt::Debug for BackgroundOklSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackgroundOklSink")
            .field("path", &self.path())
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

    fn begin_to_close(&self) {
        let give_up_after = lock(&self.settings).give_up_after;
        {
            let mut lines = self.lines();
            if !lines.closing {
                lines.closing = true;
                lines.give_up_at = Instant::now().checked_add(give_up_after);
            }
        }
        self.changed.notify_all();
    }

    /// Call a callback, if it is set; what it panics with is dropped. It is out
    /// of its place meanwhile, as it may use the sink, which locks `settings`.
    fn tell<C>(&self, place: fn(&mut Settings) -> &mut Option<C>, call: impl FnOnce(&mut C)) {
        let Some(mut callback) = place(&mut lock(&self.settings)).take() else {
            return;
        };
        let _ = catch_unwind(AssertUnwindSafe(|| call(&mut callback)));
        let mut settings = lock(&self.settings);
        let place = place(&mut settings);
        if place.is_none() {
            *place = Some(callback);
        }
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
            kept.error = match open() {
                Ok(mut file) => file.sync().err().filter(|e| !cannot_be_synced(e)),
                Err(_) if !last => {
                    shared.wait_to_retry(closing);
                    continue;
                }
                Err(error) => Some(error),
            };
            return;
        }
        match kept.write(&mut open) {
            Ok(()) => {
                if kept.error.take().is_some() {
                    shared.tell(|s| &mut s.on_recovery, |tell| tell());
                }
            }
            Err(error) => {
                if kept.error.is_none() {
                    shared.tell(|s| &mut s.on_failure, |tell| tell(&error));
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

/// Whether the error of a sync says that the file system has none, and nothing
/// about the file.
fn cannot_be_synced(error: &io::Error) -> bool {
    use io::ErrorKind::{InvalidInput, Unsupported};
    // ENOTTY and ENOTSUP, which have no kind there: `sync_all` asks for more on
    // these systems than every file system can do.
    let apple = cfg!(target_vendor = "apple") && matches!(error.raw_os_error(), Some(25 | 45));
    apple || matches!(error.kind(), InvalidInput | Unsupported)
}

/// The lines that the writing thread has taken. However the thread ends, those
/// that are not in the file go back to [`Shared`].
struct Kept<'a> {
    shared: &'a Shared,
    bytes: Vec<u8>,
    /// How many of `bytes` are in the file.
    written: usize,
    /// Why the last attempt, or the sync after the last line, failed.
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
        let error = if thread::panicking() {
            io::Error::other("the thread that writes the log panicked")
        } else if let Some(error) = self.error.take() {
            error
        } else if self.bytes.is_empty() {
            return;
        } else {
            // No path leads here; if one did, the lines must not go unnoticed.
            io::Error::other("the thread that writes the log ended too early")
        };
        let failure = Failure {
            error,
            unwritten: mem::take(&mut self.bytes),
        };
        if lines.orphaned {
            drop(lines);
            failure.say(&self.shared.path);
        } else {
            lines.failure = Some(failure);
        }
    }
}
