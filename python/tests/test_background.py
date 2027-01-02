"""``BackgroundOklSink``: a slow or failing disk does not hold up the caller.

A file that is renamed stands for a disk that takes nothing for a while, and a
pipe that nobody reads for one that does not return. The crate has tests of its
own for a disk that is full in the middle of a line.
"""

from __future__ import annotations

import errno
import os
import signal
import subprocess
import sys
import textwrap
import threading
import time
from pathlib import Path

import pytest

from session_recorder import BackgroundOklSink, EventSink, OklSink, ResponseEvent, read_log

posix = pytest.mark.skipif(os.name != "posix", reason="needs a POSIX system")


def _begin(sink: OklSink) -> None:
    sink.write_header(session_name="s", clock_type="monotonic", session_start=0.0)


def _respond(sink: OklSink, n: int, first: int = 1) -> None:
    for i in range(first, first + n):
        sink.emit(ResponseEvent(id=i, timestamp=float(i)))


def _ids(path: Path) -> list[int]:
    return [e.id for e in read_log(path, on_unknown="error").events]


def _until(condition, timeout: float = 5.0) -> None:
    end = time.monotonic() + timeout
    while not condition():
        assert time.monotonic() < end, "timed out"
        time.sleep(0.005)


def _run(program: str, path: Path) -> subprocess.CompletedProcess[str]:
    """Run ``program`` with a sink that has a header."""
    head = f"""
        import os, sys, threading, time, warnings
        from pathlib import Path
        from session_recorder import BackgroundOklSink, ResponseEvent
        path = Path({str(path)!r})
        def begin(**options):
            sink = BackgroundOklSink(path, **options)
            sink.write_header(session_name="s", clock_type="monotonic", session_start=0.0)
            return sink
        def respond(sink, n, first=1):
            for i in range(first, first + n):
                sink.emit(ResponseEvent(id=i, timestamp=float(i)))
    """
    code = textwrap.dedent(head) + textwrap.dedent(program)
    # A deadlock ends here.
    return subprocess.run([sys.executable, "-c", code], capture_output=True, text=True, timeout=30)


def test_is_an_event_sink(tmp_log: Path) -> None:
    with BackgroundOklSink(tmp_log) as sink:
        assert isinstance(sink, EventSink)


def test_the_file_is_the_one_oklsink_writes(tmp_path: Path) -> None:
    plain = OklSink(tmp_path / "plain.txt")
    background = BackgroundOklSink(tmp_path / "background.txt")
    for sink in (plain, background):
        _begin(sink)
        sink.write_phase_enter(timestamp=0.0, label="基線", context={"a": 1})
        _respond(sink, 100)
        sink.write_phase_exit(timestamp=101.0, label="基線")
    background.close()
    assert background.output_path.read_bytes() == plain.output_path.read_bytes()
    assert background.lines == plain.lines


@posix
def test_a_disk_that_does_not_return_holds_up_neither_the_caller_nor_ctrl_c(
    tmp_path: Path,
) -> None:
    pipe = tmp_path / "pipe"
    os.mkfifo(pipe)
    reader = os.open(pipe, os.O_RDONLY | os.O_NONBLOCK)
    sink = BackgroundOklSink(pipe)
    _begin(sink)
    _respond(sink, 20_000)  # more than a pipe holds
    assert len(sink.lines) > 20_000

    interrupt = threading.Timer(0.3, os.kill, (os.getpid(), signal.SIGINT))
    interrupt.start()
    with pytest.raises(KeyboardInterrupt):
        sink.close()
    interrupt.join()

    os.set_blocking(reader, True)
    closing = threading.Thread(target=sink.close)
    closing.start()
    size = sum(len(line) + 1 for line in sink.lines)
    text = b""
    while len(text) < size:
        text += os.read(reader, 65536)
    closing.join(5)
    assert not closing.is_alive()
    os.close(reader)
    assert text.decode().splitlines() == sink.lines


def test_lines_reach_the_file_without_close(tmp_log: Path) -> None:
    sink = BackgroundOklSink(tmp_log)
    _begin(sink)
    _respond(sink, 3)
    _until(lambda: tmp_log.read_text().count("\tresponse\t") == 3)
    sink.close()


def test_a_path_that_cannot_be_opened_is_refused_at_the_header(tmp_path: Path) -> None:
    gone = tmp_path / "gone"
    with BackgroundOklSink(gone / "x.txt") as sink, pytest.raises(FileNotFoundError):
        gone.rmdir()
        _begin(sink)
    taken = tmp_path / "taken.txt"
    taken.write_text("x")
    with BackgroundOklSink(taken) as sink, pytest.raises(RuntimeError, match="non-empty"):
        _begin(sink)
    assert taken.read_text() == "x"


def test_lines_are_kept_while_the_file_cannot_be_written(tmp_log: Path) -> None:
    failures: list[OSError] = []
    recovered = threading.Event()
    sink = BackgroundOklSink(
        tmp_log, on_failure=failures.append, on_recovery=recovered.set, retry_interval=0.01
    )
    _begin(sink)
    _respond(sink, 5)
    _until(lambda: tmp_log.read_text().count("\tresponse\t") == 5)
    away = tmp_log.rename(tmp_log.with_name("away"))
    _respond(sink, 5, first=6)
    _until(lambda: failures)
    time.sleep(0.1)  # several attempts
    assert not recovered.is_set()
    assert [(type(e), e.errno) for e in failures] == [(FileNotFoundError, errno.ENOENT)]
    assert not tmp_log.exists()  # no second log is begun without a header
    away.rename(tmp_log)
    assert recovered.wait(5)
    _respond(sink, 5, first=11)
    sink.close()
    assert _ids(tmp_log) == list(range(1, 16))


def test_close_raises_when_lines_could_not_be_written(tmp_log: Path) -> None:
    sink = BackgroundOklSink(tmp_log, retry_interval=0.02, give_up_after=0.0)
    _begin(sink)
    _respond(sink, 2)
    _until(lambda: tmp_log.read_text().count("\tresponse\t") == 2)
    away = tmp_log.rename(tmp_log.with_name("away"))
    _respond(sink, 5, first=3)
    with pytest.raises(FileNotFoundError, match="5 lines were not written") as caught:
        sink.close()
    assert caught.value.errno == errno.ENOENT
    assert caught.value.filename == str(tmp_log)
    assert isinstance(caught.value.__cause__, FileNotFoundError)
    sink.close()  # said once
    assert _ids(away) == [1, 2]
    assert sum("\tresponse\t" in line for line in sink.lines) == 7  # still at hand


def test_a_callback_that_fails_loses_no_line(tmp_log: Path) -> None:
    told = threading.Event()

    def fail(_: Exception) -> None:
        told.set()
        raise ValueError("I/O operation on closed file")

    sink = BackgroundOklSink(tmp_log, on_failure=fail, retry_interval=0.01)
    _begin(sink)
    away = tmp_log.rename(tmp_log.with_name("away"))
    _respond(sink, 2)
    assert told.wait(5)
    away.rename(tmp_log)
    sink.close()
    assert _ids(tmp_log) == [1, 2]


def test_a_callback_may_use_the_sink_while_another_thread_closes_it(tmp_log: Path) -> None:
    told, closing = threading.Event(), threading.Event()
    refused: list[str] = []

    def use(_: Exception) -> None:
        sink.write_stimulus_on(timestamp=2.0, stimulus="kept")
        told.set()
        assert closing.wait(5)
        _until(lambda: _is_closed(sink))
        for call in (lambda: _respond(sink, 1, first=9), sink.close):
            try:
                call()
            except RuntimeError as error:
                refused.append(str(error))
        away.rename(tmp_log)

    sink = BackgroundOklSink(tmp_log, on_failure=use, retry_interval=0.01)
    _begin(sink)
    _until(lambda: tmp_log.read_text().endswith("# ---\n"))
    away = tmp_log.rename(tmp_log.with_name("away"))
    _respond(sink, 1)
    assert told.wait(5)
    closing.set()
    sink.close()
    assert ["closed" in refused[0], "callback" in refused[1]] == [True, True]
    assert any(line.endswith("\tkept") for line in sink.lines)
    assert tmp_log.read_text().splitlines() == sink.lines


def _is_closed(sink: BackgroundOklSink) -> bool:
    try:
        sink.write_stimulus_on(timestamp=0.0, stimulus="probe")
    except RuntimeError:
        return True
    return False


def test_closing_in_a_callback_leaves_the_answer_to_the_session(tmp_log: Path) -> None:
    refused: list[RuntimeError] = []

    def close(_: Exception) -> None:
        try:
            sink.close()
        except RuntimeError as error:
            refused.append(error)

    sink = BackgroundOklSink(tmp_log, on_failure=close, retry_interval=0.01, give_up_after=0.1)
    _begin(sink)
    _until(lambda: tmp_log.read_text().endswith("# ---\n"))
    tmp_log.rename(tmp_log.with_name("away"))
    _respond(sink, 1)
    _until(lambda: refused)
    with pytest.raises(OSError, match="1 line was not written"):
        sink.close()


def test_threads_can_write_to_one_sink(tmp_path: Path) -> None:
    for make in (OklSink, BackgroundOklSink):
        sink = make(tmp_path / make.__name__)
        _begin(sink)
        threads = [
            threading.Thread(target=_respond, args=(sink, 500, first)) for first in (1, 501, 1001)
        ]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        if isinstance(sink, BackgroundOklSink):
            sink.close()
        assert sorted(_ids(sink.output_path)) == list(range(1, 1501))
        assert sink.output_path.read_text().splitlines() == sink.lines


def test_nothing_is_taken_after_close(tmp_log: Path) -> None:
    sink = BackgroundOklSink(tmp_log)
    _begin(sink)
    sink.close()
    before = sink.lines
    with pytest.raises(RuntimeError, match="closed"):
        _respond(sink, 1)
    assert sink.lines == before


@pytest.mark.parametrize(
    "seconds", [{"retry_interval": -1.0, "give_up_after": float("inf")}, {"give_up_after": 1e300}]
)
def test_any_number_of_seconds_is_taken(tmp_log: Path, seconds: dict[str, float]) -> None:
    with BackgroundOklSink(tmp_log, **seconds) as sink:
        _begin(sink)
    with pytest.raises(ValueError, match="nan"):
        BackgroundOklSink(tmp_log, give_up_after=float("nan"))


@pytest.mark.parametrize(
    "ending",
    ["", "sink.close()", "raise RuntimeError", "raise KeyboardInterrupt", "raise SystemExit(3)"],
)
def test_every_line_is_in_the_file_however_the_program_ends(tmp_log: Path, ending: str) -> None:
    # The file is away for a while, so that lines are still waiting at the end.
    _run(
        f"""
        sink = begin(retry_interval=0.05)
        while not path.read_text().endswith("# ---\\n"):
            time.sleep(0.01)
        away = path.rename(path.with_name("away"))
        respond(sink, 200)
        threading.Timer(0.3, away.rename, (path,)).start()
        {ending}
        """,
        tmp_log,
    )
    assert _ids(tmp_log) == list(range(1, 201))


def test_a_program_that_ends_without_close_says_what_is_missing(tmp_log: Path) -> None:
    done = _run(
        """
        sink = begin(
            on_failure=lambda e: print("failed", type(e).__name__, flush=True),
            retry_interval=0.01,
            give_up_after=0.1,
        )
        while not path.read_text().endswith("# ---\\n"):
            time.sleep(0.01)
        path.unlink()
        respond(sink, 2)
        """,
        tmp_log,
    )
    assert done.stdout == "failed FileNotFoundError\n"
    assert "2 lines were not written" in done.stderr


@posix
def test_a_forked_process_neither_hangs_nor_writes(tmp_log: Path) -> None:
    done = _run(
        """
        sink = begin()
        respond(sink, 50)
        # Python 3.12 and newer warn of a fork beside another thread.
        warnings.simplefilter("ignore", DeprecationWarning)
        child = os.fork()
        if child == 0:
            for call in (lambda: respond(sink, 1, first=99), lambda: sink.lines):
                try:
                    call()
                except RuntimeError as error:
                    print("forked" in str(error), flush=True)
            sink.close()
            sys.exit(7)  # runs what is registered for the end of the program
        status = os.waitpid(child, 0)[1]
        print(os.waitstatus_to_exitcode(status), flush=True)
        respond(sink, 50, first=51)
        """,
        tmp_log,
    )
    assert (done.stdout, done.stderr) == ("True\nTrue\n7\n", "")
    assert _ids(tmp_log) == list(range(1, 101))
