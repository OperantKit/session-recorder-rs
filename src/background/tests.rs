//! The writing thread on a disk that stalls, fills up, fails and comes back.

use super::*;
use crate::events::ResponseEvent;
use crate::format::canonical_codebook;
use crate::{read_str, OnUnknown, SessionEvent};
use std::process::{Command, Output};
use std::sync::mpsc;

/// How long a test waits for something that must happen. Only a test that
/// fails takes this long.
const LIMIT: Duration = Duration::from_secs(20);
const SOON: Duration = Duration::from_millis(1);
const NEVER: Duration = Duration::from_secs(3600);

/// Stands in for the disk and the file on it.
#[derive(Clone, Default)]
struct Disk(Arc<(Mutex<DiskState>, Condvar)>);

#[derive(Default)]
struct DiskState {
    file: Vec<u8>,
    /// Attempts to open the file so far.
    tries: usize,
    /// A write does not return while this is set.
    stalled: bool,
    /// Whether a write is waiting for that to end.
    in_write: bool,
    /// Bytes that still fit.
    room: Option<usize>,
    /// The most that one write takes.
    chunk: Option<usize>,
    error: Option<io::ErrorKind>,
    /// Every other write is interrupted by a signal.
    interrupts: bool,
    interrupted: bool,
    panics: bool,
}

impl Disk {
    fn set(&self, change: impl FnOnce(&mut DiskState)) {
        change(&mut self.0 .0.lock().unwrap());
        self.0 .1.notify_all();
    }

    fn get<T>(&self, read: impl FnOnce(&DiskState) -> T) -> T {
        read(&self.0 .0.lock().unwrap())
    }

    fn until(&self, condition: impl Fn(&DiskState) -> bool) {
        let state = self.0 .0.lock().unwrap();
        let (_state, waited) = self
            .0
             .1
            .wait_timeout_while(state, LIMIT, |s| !condition(s))
            .unwrap();
        assert!(!waited.timed_out(), "timed out");
    }

    fn text(&self) -> String {
        self.get(|s| String::from_utf8(s.file.clone()).unwrap())
    }

    fn open(&self) -> Open {
        let disk = self.clone();
        Box::new(move || {
            disk.set(|s| s.tries += 1);
            Ok(Box::new(disk.clone()))
        })
    }
}

impl Write for Disk {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.set(|s| s.in_write = true);
        self.until(|s| !s.stalled);
        let mut result = Ok(0);
        let mut panics = false;
        self.set(|s| {
            s.in_write = false;
            panics = s.panics;
            s.interrupted = s.interrupts && !s.interrupted;
            result = if s.interrupted {
                Err(io::ErrorKind::Interrupted.into())
            } else if let Some(kind) = s.error {
                Err(kind.into())
            } else if s.room == Some(0) {
                Err(io::ErrorKind::StorageFull.into())
            } else {
                let most = s.room.unwrap_or(usize::MAX);
                let n = data.len().min(most).min(s.chunk.unwrap_or(usize::MAX));
                s.room = s.room.map(|room| room - n);
                s.file.extend_from_slice(&data[..n]);
                Ok(n)
            };
        });
        assert!(!panics, "the disk panics");
        result
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn new_sink() -> BackgroundOklSink {
    // A name only: `begin` is given another file to open.
    BackgroundOklSink::new("log.txt").unwrap()
}

fn begin(sink: &mut BackgroundOklSink, disk: &Disk) {
    sink.begin(
        &SessionMeta::new("s", "c", 0.0),
        &canonical_codebook(),
        disk.open(),
    )
    .unwrap();
}

fn response(id: i64) -> SessionEvent {
    ResponseEvent {
        id,
        timestamp: id as f64,
        operandum: None,
        device_time: None,
    }
    .into()
}

fn respond(sink: &mut BackgroundOklSink, ids: std::ops::RangeInclusive<i64>) {
    for id in ids {
        sink.emit(&response(id)).unwrap();
    }
}

fn ids(text: &str) -> Vec<i64> {
    let log = read_str(text, OnUnknown::Error).unwrap();
    log.events
        .iter()
        .map(|e| match e {
            SessionEvent::Response(r) => r.id,
            other => panic!("{other:?}"),
        })
        .collect()
}

/// The file when nothing goes wrong.
fn whole(last_id: i64) -> String {
    let mut sink = crate::MemorySink::new(Vec::new());
    sink.write_header(&SessionMeta::new("s", "c", 0.0)).unwrap();
    for id in 1..=last_id {
        sink.emit(&response(id)).unwrap();
    }
    sink.into_string()
}

fn unwritten(result: Result<(), OklError>) -> (usize, io::ErrorKind) {
    match result {
        Err(OklError::Unwritten { lines, error, .. }) => (lines, error.kind()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_disk_that_stalls_does_not_hold_up_the_caller() {
    let disk = Disk::default();
    disk.set(|s| s.stalled = true);
    let mut sink = new_sink();
    begin(&mut sink, &disk);
    disk.until(|s| s.in_write);
    respond(&mut sink, 1..=50);
    // The first write has not returned yet.
    assert!(disk.get(|s| s.in_write && s.file.is_empty()));
    disk.set(|s| s.stalled = false);
    sink.close().unwrap();
    assert_eq!(disk.text(), whole(50));
}

#[test]
fn close_waits_for_the_last_line() {
    let disk = Disk::default();
    disk.set(|s| s.stalled = true);
    let mut sink = new_sink();
    begin(&mut sink, &disk);
    respond(&mut sink, 1..=3);
    let (done, closed) = mpsc::channel();
    let closing = thread::spawn(move || {
        sink.close().unwrap();
        done.send(()).unwrap();
    });
    disk.until(|s| s.in_write);
    assert!(closed.try_recv().is_err());
    disk.set(|s| s.stalled = false);
    closing.join().unwrap();
    assert_eq!(disk.text(), whole(3));
}

#[test]
fn lines_reach_the_file_without_close() {
    let disk = Disk::default();
    let mut sink = new_sink();
    begin(&mut sink, &disk);
    for id in 1..=3 {
        respond(&mut sink, id..=id);
        disk.until(|s| s.file == whole(id).as_bytes());
    }
    sink.close().unwrap();
}

#[test]
fn lines_are_kept_while_the_disk_is_full_and_both_ends_are_told() {
    let disk = Disk::default();
    let (told, events) = mpsc::channel();
    let recovered = told.clone();
    let mut sink = new_sink()
        .retry_interval(SOON)
        .on_failure(move |e| told.send(Some(e.kind())).unwrap())
        .on_recovery(move || recovered.send(None).unwrap());
    begin(&mut sink, &disk);
    respond(&mut sink, 1..=5);
    disk.until(|s| s.file == whole(5).as_bytes());
    for (first, last) in [(6, 10), (11, 15)] {
        disk.set(|s| s.room = Some(7)); // the next line is torn
        respond(&mut sink, first..=last);
        let tries = disk.get(|s| s.tries);
        disk.until(|s| s.tries > tries + 20);
        assert_eq!(
            events.recv_timeout(LIMIT),
            Ok(Some(io::ErrorKind::StorageFull))
        );
        assert!(events.try_recv().is_err(), "told once, and not recovered");
        disk.set(|s| s.room = None);
        assert_eq!(events.recv_timeout(LIMIT), Ok(None));
        assert_eq!(disk.text(), whole(last), "written when recovery is told");
    }
    respond(&mut sink, 16..=20);
    sink.close().unwrap();
    assert_eq!(disk.text(), whole(20));
    assert!(events.try_recv().is_err());
}

/// Wherever a write stops, the next one goes on with the byte after it.
#[test]
fn no_byte_is_lost_or_repeated_wherever_a_write_stops() {
    let complete = whole(3);
    for room in 0..=complete.len() {
        let disk = Disk::default();
        disk.set(|s| s.room = Some(room));
        let mut sink = new_sink().retry_interval(SOON);
        begin(&mut sink, &disk);
        respond(&mut sink, 1..=2);
        disk.until(|s| s.tries > 1 || s.room != Some(0));
        disk.set(|s| s.room = s.room.map(|left| left + 3)); // stops again
        respond(&mut sink, 3..=3);
        disk.until(|s| s.room == Some(0) || s.file == complete.as_bytes());
        disk.set(|s| s.room = None);
        sink.close().unwrap();
        assert_eq!(disk.text(), complete, "{room} bytes at first");
        assert_eq!(sink.unwritten(), b"");
    }
}

#[test]
fn close_gives_what_is_missing_wherever_the_writes_stop() {
    let complete = whole(3);
    for room in 0..complete.len() {
        let disk = Disk::default();
        disk.set(|s| s.room = Some(room));
        let mut sink = new_sink()
            .retry_interval(SOON)
            .give_up_after(Duration::ZERO);
        begin(&mut sink, &disk);
        respond(&mut sink, 1..=3);
        let missing = &complete[room..];
        assert_eq!(
            unwritten(sink.close()),
            (missing.matches('\n').count(), io::ErrorKind::StorageFull)
        );
        assert_eq!(disk.text(), complete[..room]);
        assert_eq!(sink.unwritten(), missing.as_bytes());
    }
}

#[test]
fn close_says_how_many_lines_could_not_be_written_and_why() {
    let disk = Disk::default();
    let mut sink = new_sink()
        .retry_interval(SOON)
        .give_up_after(Duration::ZERO);
    begin(&mut sink, &disk);
    respond(&mut sink, 1..=2);
    disk.until(|s| s.file == whole(2).as_bytes());
    disk.set(|s| s.error = Some(io::ErrorKind::PermissionDenied));
    respond(&mut sink, 3..=5);
    let tries = disk.get(|s| s.tries);
    disk.until(|s| s.tries > tries + 5);
    respond(&mut sink, 6..=7); // these come while writing fails
    let error = sink.close().unwrap_err();
    assert!(
        error.to_string().starts_with("log.txt: ")
            && error.to_string().ends_with("; 5 lines were not written"),
        "{error}"
    );
    assert_eq!(unwritten(Err(error)), (5, io::ErrorKind::PermissionDenied));
    assert_eq!(ids(&disk.text()), [1, 2]);
    // The disk is fine again, but it is too late: no second answer differs.
    disk.set(|s| s.error = None);
    assert_eq!(
        unwritten(sink.close()),
        (5, io::ErrorKind::PermissionDenied)
    );
    let mut saved = disk.text().into_bytes();
    saved.extend_from_slice(sink.unwritten());
    assert_eq!(String::from_utf8(saved).unwrap(), whole(7));
}

#[test]
fn a_single_line_is_named_in_the_singular() {
    let disk = Disk::default();
    let mut sink = new_sink().give_up_after(Duration::ZERO);
    begin(&mut sink, &disk);
    disk.until(|s| s.file == whole(0).as_bytes());
    disk.set(|s| s.error = Some(io::ErrorKind::Other));
    respond(&mut sink, 1..=1);
    let error = sink.close().unwrap_err().to_string();
    assert!(error.ends_with("; 1 line was not written"), "{error}");
}

/// An attempt is due at the end even when the next one is far away.
#[test]
fn close_tries_at_once() {
    for (retry_interval, give_up_after) in [
        (NEVER, LIMIT),
        (NEVER, Duration::ZERO),
        (Duration::MAX, Duration::MAX),
    ] {
        let disk = Disk::default();
        disk.set(|s| s.error = Some(io::ErrorKind::Other));
        let (told, failed) = mpsc::channel();
        let mut sink = new_sink()
            .retry_interval(retry_interval)
            .give_up_after(give_up_after)
            .on_failure(move |_| told.send(()).unwrap());
        begin(&mut sink, &disk);
        failed.recv_timeout(LIMIT).unwrap();
        respond(&mut sink, 1..=2);
        disk.set(|s| s.error = None);
        sink.close().unwrap();
        assert_eq!(disk.text(), whole(2));
    }
}

#[test]
fn close_goes_on_trying_until_the_disk_is_back() {
    let disk = Disk::default();
    disk.set(|s| s.error = Some(io::ErrorKind::Other));
    let mut sink = new_sink().retry_interval(SOON).give_up_after(NEVER);
    begin(&mut sink, &disk);
    respond(&mut sink, 1..=2);
    let shared = Arc::clone(&sink.shared);
    let repair = {
        let disk = disk.clone();
        thread::spawn(move || {
            while !shared.lines().closing {
                thread::yield_now();
            }
            let tries = disk.get(|s| s.tries);
            disk.until(|s| s.tries > tries + 5);
            disk.set(|s| s.error = None);
        })
    };
    sink.close().unwrap();
    repair.join().unwrap();
    assert_eq!(disk.text(), whole(2));
}

#[test]
fn close_gives_up_when_the_time_is_over() {
    let disk = Disk::default();
    disk.set(|s| s.error = Some(io::ErrorKind::Other));
    let mut sink = new_sink()
        .retry_interval(NEVER)
        .give_up_after(Duration::from_millis(20));
    begin(&mut sink, &disk);
    let started = Instant::now();
    assert_eq!(
        unwritten(sink.close()),
        (whole(0).matches('\n').count(), io::ErrorKind::Other)
    );
    assert!(started.elapsed() >= Duration::from_millis(20));
}

#[test]
fn short_interrupted_and_empty_writes() {
    let disk = Disk::default();
    disk.set(|s| {
        s.chunk = Some(3);
        s.interrupts = true;
    });
    let (told, failed) = mpsc::channel();
    let mut sink = new_sink().on_failure(move |e| told.send(e.kind()).unwrap());
    begin(&mut sink, &disk);
    respond(&mut sink, 1..=3);
    disk.until(|s| s.file == whole(3).as_bytes());
    assert!(failed.try_recv().is_err(), "neither is a failure");
    disk.set(|s| s.chunk = Some(0)); // as a device that takes nothing more
    respond(&mut sink, 4..=4);
    assert_eq!(failed.recv_timeout(LIMIT), Ok(io::ErrorKind::WriteZero));
    disk.set(|s| s.chunk = None);
    sink.close().unwrap();
    assert_eq!(disk.text(), whole(4));
}

#[test]
fn a_callback_that_panics_loses_no_line() {
    let disk = Disk::default();
    disk.set(|s| s.error = Some(io::ErrorKind::Other));
    let mut sink = new_sink()
        .retry_interval(SOON)
        .on_failure(|_| panic!("from on_failure"))
        .on_recovery(|| panic!("from on_recovery"));
    begin(&mut sink, &disk);
    respond(&mut sink, 1..=2);
    disk.until(|s| s.tries > 3);
    disk.set(|s| s.error = None);
    disk.until(|s| s.file == whole(2).as_bytes());
    respond(&mut sink, 3..=3);
    sink.close().unwrap();
    assert_eq!(disk.text(), whole(3));
}

#[test]
fn callbacks_can_be_set_after_the_header() {
    let disk = Disk::default();
    let mut sink = new_sink().retry_interval(NEVER);
    begin(&mut sink, &disk);
    disk.until(|s| s.file == whole(0).as_bytes());
    let (told, failed) = mpsc::channel();
    let mut sink = sink.on_failure(move |_| told.send(()).unwrap());
    disk.set(|s| s.error = Some(io::ErrorKind::Other));
    respond(&mut sink, 1..=1);
    failed.recv_timeout(LIMIT).unwrap();
    disk.set(|s| s.error = None);
    sink.close().unwrap();
}

#[test]
fn nothing_is_taken_after_close() {
    let disk = Disk::default();
    let mut sink = new_sink();
    begin(&mut sink, &disk);
    respond(&mut sink, 1..=1);
    sink.close().unwrap();
    for refused in [
        sink.emit(&response(2)),
        sink.write_stimulus_on(2.0, "tone"),
        sink.write_header(&SessionMeta::new("s", "c", 0.0)),
    ] {
        assert!(refused.unwrap_err().to_string().contains("closed"));
    }
    sink.close().unwrap();
    assert_eq!(disk.text(), whole(1));
}

/// The thread has no code that panics; if it does all the same, the caller
/// hears of it from the next line on, and `close` counts what is missing.
#[test]
fn a_writing_thread_that_panics_is_noticed() {
    let disk = Disk::default();
    let mut sink = new_sink();
    begin(&mut sink, &disk);
    respond(&mut sink, 1..=2);
    disk.until(|s| s.file == whole(2).as_bytes());
    disk.set(|s| s.panics = true);
    let mut taken = 2;
    let started = Instant::now();
    let refused = loop {
        assert!(started.elapsed() < LIMIT);
        match sink.emit(&response(taken + 1)) {
            Ok(()) => taken += 1,
            Err(e) => break e,
        }
    };
    assert!(refused.to_string().contains("thread"), "{refused}");
    let on_disk = disk.text();
    let error = sink.close().unwrap_err();
    assert!(error.to_string().contains("panicked"), "{error}");
    let mut saved = on_disk.into_bytes();
    // The write that panicked had put its bytes in the file all the same.
    let missing = whole(taken).len() - whole(2).len();
    assert_eq!(sink.unwritten().len(), missing);
    saved.truncate(whole(2).len());
    saved.extend_from_slice(sink.unwritten());
    assert_eq!(String::from_utf8(saved).unwrap(), whole(taken));
}

#[test]
fn the_sink_can_move_to_another_thread() {
    fn send<T: Send + Sync>(_: &T) {}
    send(&new_sink());
}

// --- how the program ends ---------------------------------------------------

const CHILD: &str = "SESSION_RECORDER_TEST_ENDING";

/// Run `child` below in a process of its own.
fn run_child(ending: &str, path: &Path) -> Output {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "background::tests::child", "--nocapture"])
        .env(CHILD, ending)
        .env("SESSION_RECORDER_TEST_PATH", path)
        .output()
        .unwrap()
}

/// Not a test of its own: the program that `run_child` starts.
#[test]
fn child() {
    let Ok(ending) = std::env::var(CHILD) else {
        return;
    };
    let path = PathBuf::from(std::env::var_os("SESSION_RECORDER_TEST_PATH").unwrap());
    let fails = ending == "return while writing fails";
    let mut sink = BackgroundOklSink::new(&path)
        .unwrap()
        .give_up_after(Duration::ZERO);
    let open: Open = Box::new(move || {
        thread::sleep(Duration::from_millis(100));
        if fails {
            return Err(io::ErrorKind::StorageFull.into());
        }
        let mut file = std::fs::OpenOptions::new();
        Ok(Box::new(file.create(true).append(true).open(&path)?))
    });
    sink.begin(
        &SessionMeta::new("s", "c", 0.0),
        &canonical_codebook(),
        open,
    )
    .unwrap();
    respond(&mut sink, 1..=200);
    match ending.as_str() {
        "close" => sink.close().unwrap(),
        "panic" => panic!("the session fails"),
        _ => {}
    }
}

fn child_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("session-recorder-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("log.txt")
}

#[test]
fn every_line_is_in_the_file_when_the_program_ends_by_return_or_panic() {
    for ending in ["return", "close", "panic"] {
        let path = child_path(ending);
        let output = run_child(ending, &path);
        assert_eq!(output.status.success(), ending != "panic");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), whole(200));
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(!stderr.contains("not written"), "{stderr}");
    }
}

#[test]
fn a_sink_that_is_dropped_says_on_stderr_what_is_missing() {
    let path = child_path("dropped");
    let output = run_child("return while writing fails", &path);
    assert!(output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let lines = whole(200).matches('\n').count();
    assert!(
        stderr.contains(&format!("{lines} lines were not written"))
            && stderr.contains(path.to_str().unwrap()),
        "{stderr}"
    );
}
