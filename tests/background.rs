//! `BackgroundOklSink` on real files. The disk that fails at a chosen byte is
//! in the unit tests of the module.

mod common;

use common::temp_path;
use session_recorder::format::{apparatus_codebook, sync_pulse_codebook};
use session_recorder::{
    BackgroundOklSink, ComponentChangeEvent, EventSink, OklError, OklSink, PhaseContext,
    ResponseEvent, SessionEvent, SessionMeta,
};
use std::io::ErrorKind;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(20);
const SOON: Duration = Duration::from_millis(1);

fn meta() -> SessionMeta {
    SessionMeta::new("s", "c", 0.0)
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

fn whole(name: &str, last_id: i64) -> Vec<u8> {
    let path = temp_path(&format!("{name}-whole"));
    let mut sink = OklSink::new(&path).unwrap();
    sink.write_header(&meta()).unwrap();
    for id in 1..=last_id {
        sink.emit(&response(id)).unwrap();
    }
    std::fs::read(path).unwrap()
}

fn until(condition: impl Fn() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(started.elapsed() < LIMIT, "timed out");
        std::thread::sleep(SOON);
    }
}

fn holds(path: &Path, bytes: &[u8]) -> bool {
    std::fs::read(path).is_ok_and(|found| found == bytes)
}

#[test]
fn it_is_an_event_sink() {
    fn takes(_: &mut impl EventSink) {}
    takes(&mut BackgroundOklSink::new(temp_path("trait")).unwrap());
}

#[test]
fn the_file_is_the_one_oklsink_writes() -> Result<(), OklError> {
    macro_rules! write_all {
        ($sink:expr) => {{
            let sink = &mut $sink;
            let mut codebook = apparatus_codebook();
            for (name, fields) in sync_pulse_codebook().iter() {
                codebook.set(name, fields.to_vec());
            }
            sink.write_header_with_codebook(&meta(), &codebook)?;
            let context = PhaseContext {
                name: Some("A".into()),
                ..Default::default()
            };
            sink.write_phase_enter(0.0, "基線", &context)?;
            for id in 1..=100 {
                sink.emit(&response(id))?;
            }
            sink.emit(
                &ComponentChangeEvent {
                    from_component: "a\tb".into(),
                    to_component: String::new(),
                    timestamp: 100.0,
                }
                .into(),
            )?;
            sink.write_stimulus_on(100.5, "tone")?;
            sink.write_stimulus_off(100.75, "tone")?;
            sink.write_apparatus_disconnected(101.0, "read", 1.0, None, "gone", "both")?;
            sink.write_reinforcer_undelivered(101.5, 1, None, "disconnected")?;
            sink.write_apparatus_reconnected(102.0, "both", 2.0, 1.0)?;
            sink.write_apparatus_resumed(103.0, 0.5, None, None)?;
            sink.write_sync_pulse(104.0, 1, Some(1.5))?;
            sink.write_phase_exit(105.0, "基線")?;
            sink.write_phase_exit_ended_by(105.0, "基線", "time")?;
        }};
    }
    let (plain, background) = (temp_path("plain"), temp_path("background"));
    write_all!(OklSink::new(&plain)?);
    let mut sink = BackgroundOklSink::new(&background)?;
    write_all!(sink);
    sink.close()?;
    assert_eq!(std::fs::read(&background)?, std::fs::read(&plain)?);
    Ok(())
}

#[test]
fn lines_reach_the_file_without_close() {
    let path = temp_path("without-close");
    let mut sink = BackgroundOklSink::new(&path).unwrap();
    sink.write_header(&meta()).unwrap();
    for id in 1..=3 {
        sink.emit(&response(id)).unwrap();
    }
    until(|| holds(&path, &whole("without-close", 3)));
    sink.close().unwrap();
}

#[test]
fn a_path_that_cannot_be_opened_is_refused_at_the_header() {
    let gone = temp_path("gone");
    let mut sink = BackgroundOklSink::new(&gone).unwrap();
    std::fs::remove_dir(gone.parent().unwrap()).unwrap();
    let refused = sink.write_header(&meta());
    assert!(matches!(refused, Err(OklError::Io(e)) if e.kind() == ErrorKind::NotFound));
    assert!(matches!(sink.emit(&response(1)), Err(OklError::Header(_))));
    // Nothing was begun, so the header can still be written.
    std::fs::create_dir(gone.parent().unwrap()).unwrap();
    sink.write_header(&meta()).unwrap();
    assert!(matches!(
        sink.write_header(&meta()),
        Err(OklError::Header(_))
    ));
    sink.close().unwrap();
    assert!(holds(&gone, &whole("gone", 0)));

    let taken = temp_path("taken");
    let mut sink = BackgroundOklSink::new(&taken).unwrap();
    std::fs::write(&taken, "x").unwrap();
    let refused = sink.write_header(&meta());
    assert!(matches!(refused, Err(OklError::Header(m)) if m.contains("not empty")));
    sink.close().unwrap();
    assert!(holds(&taken, b"x"));
}

#[test]
fn lines_are_kept_while_the_volume_is_gone() {
    let path = temp_path("volume");
    let volume = path.parent().unwrap();
    let elsewhere = volume.with_file_name("elsewhere");
    let (told, events) = mpsc::channel();
    let recovered = told.clone();
    let mut sink = BackgroundOklSink::new(&path)
        .unwrap()
        .retry_interval(SOON)
        .on_failure(move |e| told.send(Some(e.kind())).unwrap())
        .on_recovery(move || recovered.send(None).unwrap());
    sink.write_header(&meta()).unwrap();
    sink.emit(&response(1)).unwrap();
    until(|| holds(&path, &whole("volume", 1)));
    std::fs::rename(volume, &elsewhere).unwrap();
    std::fs::create_dir(volume).unwrap(); // the mount point is still there
    for id in 2..=3 {
        sink.emit(&response(id)).unwrap();
    }
    assert_eq!(events.recv_timeout(LIMIT), Ok(Some(ErrorKind::NotFound)));
    std::fs::remove_dir(volume).expect("no other file was begun there");
    std::fs::rename(&elsewhere, volume).unwrap();
    assert_eq!(events.recv_timeout(LIMIT), Ok(None));
    sink.emit(&response(4)).unwrap();
    sink.close().unwrap();
    assert!(holds(&path, &whole("volume", 4)));
}

#[test]
fn a_file_that_was_deleted_is_not_begun_again_in_the_middle() {
    let path = temp_path("deleted");
    let mut sink = BackgroundOklSink::new(&path)
        .unwrap()
        .give_up_after(Duration::ZERO);
    sink.write_header(&meta()).unwrap();
    sink.emit(&response(1)).unwrap();
    let written = whole("deleted", 1);
    until(|| holds(&path, &written));
    std::fs::remove_file(&path).unwrap();
    for id in 2..=3 {
        sink.emit(&response(id)).unwrap();
    }
    match sink.close() {
        Err(OklError::Unwritten {
            path: p,
            lines,
            error,
        }) => {
            assert_eq!((p, lines), (path.clone(), 2));
            assert_eq!(error.kind(), ErrorKind::NotFound);
        }
        other => panic!("{other:?}"),
    }
    assert!(!path.exists());
    assert_eq!(sink.unwritten(), &whole("deleted", 3)[written.len()..]);
}

#[test]
fn a_file_that_is_gone_when_all_was_written_is_an_error() {
    let path = temp_path("gone-at-the-end");
    let mut sink = BackgroundOklSink::new(&path)
        .unwrap()
        .give_up_after(Duration::ZERO);
    sink.write_header(&meta()).unwrap();
    until(|| holds(&path, &whole("gone-at-the-end", 0)));
    std::fs::remove_file(&path).unwrap();
    for _ in 0..2 {
        let closed = sink.close();
        assert!(
            matches!(&closed, Err(OklError::Io(e)) if e.kind() == ErrorKind::NotFound),
            "{closed:?}"
        );
    }
    assert!(!path.exists());
}

#[test]
#[cfg(unix)]
fn a_device_that_cannot_be_synced_is_no_error() {
    let mut sink = BackgroundOklSink::new("/dev/null").unwrap();
    sink.write_header(&meta()).unwrap();
    sink.emit(&response(1)).unwrap();
    sink.close().unwrap();
}

#[test]
fn closing_a_sink_without_a_header_makes_no_file() {
    let path = temp_path("no-header");
    let mut sink = BackgroundOklSink::new(&path).unwrap();
    assert!(matches!(sink.emit(&response(1)), Err(OklError::Header(_))));
    sink.close().unwrap();
    assert!(sink.write_header(&meta()).is_err());
    assert!(!path.exists());
}

#[test]
fn a_record_that_is_refused_is_not_written() {
    let path = temp_path("refused");
    let mut sink = BackgroundOklSink::new(&path).unwrap();
    sink.write_header(&meta()).unwrap();
    let refused = sink.write_sync_pulse(1.0, 1, None);
    assert!(matches!(refused, Err(OklError::UnknownType(_))));
    sink.close().unwrap();
    assert!(holds(&path, &whole("refused", 0)));
}

/// In processes of their own: what they set holds for the whole process. Each
/// test starts the test named `child_…` after it.
#[cfg(unix)]
mod in_a_process_of_its_own {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    fn run(test: &str, path: &Path, shell: &str) {
        let output = Command::new("sh")
            .args(["-c", shell])
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", &format!("in_a_process_of_its_own::{test}")])
            .arg("--nocapture")
            .env("SESSION_RECORDER_TEST_PATH", path)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && text.contains("1 passed"),
            "{text}{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// `None` when the whole suite runs the test: it is then no child.
    fn path_from_env() -> Option<PathBuf> {
        std::env::var_os("SESSION_RECORDER_TEST_PATH").map(PathBuf::from)
    }

    /// The system itself cuts writes short in the middle of a line.
    #[test]
    fn a_file_that_may_not_grow() {
        let path = temp_path("limit");
        let limited = "trap '' XFSZ; ulimit -f 2; exec \"$0\" \"$@\"";
        run("child_with_a_limit", &path, limited);
    }

    /// Whether the file may grow when it is opened again depends on the
    /// system; the file and what is missing are the whole log on all of them.
    #[test]
    fn child_with_a_limit() {
        let Some(path) = path_from_env() else {
            return;
        };
        let (told, failures) = mpsc::channel();
        let mut sink = BackgroundOklSink::new(&path)
            .unwrap()
            .retry_interval(SOON)
            .give_up_after(Duration::from_millis(5))
            .on_failure(move |e| told.send(e.kind()).unwrap());
        sink.write_header(&meta()).unwrap();
        // One record that is larger than the limit.
        let tone = "x".repeat(5000);
        sink.write_stimulus_on(1.0, &tone).unwrap();
        sink.write_stimulus_off(2.0, "tone").unwrap();
        let mut complete = String::from_utf8(whole("limit-child", 0)).unwrap();
        complete.push_str(&format!("1.0\tstimulus_on\t{tone}\n"));
        complete.push_str("2.0\tstimulus_off\ttone\n");
        let closed = sink.close();
        assert_eq!(failures.recv_timeout(LIMIT), Ok(ErrorKind::FileTooLarge));
        let mut found = std::fs::read(&path).unwrap();
        found.extend_from_slice(sink.unwritten());
        assert_eq!(String::from_utf8(found).unwrap(), complete);
        match closed {
            Ok(()) => assert_eq!(sink.unwritten(), b""),
            Err(OklError::Unwritten { lines, error, .. }) => {
                let missing = sink.unwritten().iter().filter(|b| **b == b'\n');
                assert_eq!(lines, missing.count());
                assert_eq!(error.kind(), ErrorKind::FileTooLarge);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_relative_path_stays_where_it_was() {
        run(
            "child_that_changes_its_directory",
            &temp_path("relative"),
            "exec \"$0\" \"$@\"",
        );
    }

    #[test]
    fn child_that_changes_its_directory() {
        let Some(path) = path_from_env() else {
            return;
        };
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir.join("other")).unwrap();
        std::env::set_current_dir(dir).unwrap();
        let mut sink = BackgroundOklSink::new("log.txt").unwrap();
        sink.write_header(&meta()).unwrap();
        std::env::set_current_dir(dir.join("other")).unwrap();
        sink.emit(&response(1)).unwrap();
        sink.close().unwrap();
        assert!(!dir.join("other/log.txt").exists());
        assert!(holds(&path, &whole("relative-child", 1)));
    }
}
