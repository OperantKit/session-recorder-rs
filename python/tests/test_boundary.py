"""Where the values and errors of Python become those of Rust and back."""

from __future__ import annotations

import copy
import errno
import pickle
from collections import Counter
from pathlib import Path
from types import MappingProxyType

import pytest

from session_recorder import (
    CANONICAL_CODEBOOK,
    ComponentChangeEvent,
    Field,
    OklSink,
    ParsedRecord,
    ReinforcerEndEvent,
    ReinforcerStartEvent,
    ResponseEvent,
    SessionState,
    StateChangeEvent,
    encode_event,
    iter_records,
    parse_event_line,
    parse_header,
    read_log,
    schedule_sections,
)
from session_recorder.format import encode_record
from session_recorder.medpc import PROTOCOLS, Converted, Protocol, Row, medpc_to_okl, read_medpc

HEAD = (
    '# OKL v1\n# session_name = "s"\n# clock_type = "c"\n# session_start = 0.0\n'
    "# events:\n#   response : id:int\n#   note : text:str\n# ---\n"
)
EVENTS = [
    ResponseEvent(1, 0.5, 0, 0.25),
    ReinforcerStartEvent(1, 1.0, None, 0.5),
    ReinforcerEndEvent(1, 2.0, 1),
    StateChangeEvent(SessionState.IDLE, SessionState.RUNNING, 3.0),
    ComponentChangeEvent("", "A\tB", 4.0),
]


# -- Values --------------------------------------------------------------------


@pytest.mark.parametrize(
    ("ty", "value", "written"),
    [
        ("int", 2.7, "2"),
        ("int", "3", "3"),
        ("int", -(2**63), str(-(2**63))),
        ("float", 5, "5.0"),
        ("float", "1e16", "1e+16"),
        ("str", 1.5, "1.5"),
        ("str", OSError(5, "gone"), "[Errno 5] gone"),
        ("bool", False, "false"),
    ],
)
def test_a_value_is_converted_to_the_type_of_its_column(
    ty: str, value: object, written: str
) -> None:
    codebook = {"t": (Field("a", ty, False),)}
    assert encode_record(1, "t", {"a": value, "other": 1}, codebook) == f"1.0\tt\t{written}"


@pytest.mark.parametrize(
    ("ty", "value", "error"),
    [
        ("int", "x", ValueError),
        ("int", None, ValueError),
        ("int", True, TypeError),
        ("int", 2**63, OverflowError),
        ("str", True, TypeError),
        ("bool", 1, TypeError),
        ("blob", 1, ValueError),
    ],
)
def test_a_value_that_does_not_fit_its_column_is_refused(
    ty: str, value: object, error: type[Exception]
) -> None:
    with pytest.raises(error):
        encode_record(1.0, "t", {"a": value}, {"t": (Field("a", ty, False),)})


def test_a_subclass_of_an_event_is_that_event() -> None:
    class Press(ResponseEvent):
        pass

    assert encode_event(Press(1, 2)) == "2.0\tresponse\t1\t-\t-"


def test_a_codebook_may_be_any_mapping() -> None:
    codebook = MappingProxyType(CANONICAL_CODEBOOK)
    assert parse_event_line("1.0\tstimulus_on\ttone", codebook).args == {"stimulus": "tone"}


def test_what_was_read_is_made_of_the_classes_of_the_package(tmp_log: Path) -> None:
    sink = OklSink(tmp_log)
    sink.write_header(session_name="s", clock_type="c", session_start=0.0, metadata={"a": True})
    for event in EVENTS:
        sink.emit(event)
    log = read_log(tmp_log)
    assert log.events == EVENTS
    assert [type(e) for e in log.events] == [type(e) for e in EVENTS]
    assert log.events[3].from_state is SessionState.IDLE
    assert log.meta.metadata["a"] is True
    assert pickle.loads(pickle.dumps(log)) == log == copy.deepcopy(log)
    with pytest.raises(AttributeError):
        log.raw_records[0].type = "x"  # type: ignore[misc]


def test_a_section_holds_the_objects_of_the_log(tmp_log: Path) -> None:
    sink = OklSink(tmp_log)
    sink.write_header(session_name="s", clock_type="c", session_start=0.0)
    for event in EVENTS:
        sink.emit(event)
    log = read_log(tmp_log)
    (section,) = schedule_sections(log)
    assert section.events[0] is log.events[3]
    assert section.raw_records[-1] is log.raw_records[-1]


def test_a_header_leaves_an_iterator_at_the_line_after_it() -> None:
    lines = iter([*HEAD.splitlines(keepends=True), "0.0\tresponse\t1\n", "rest\n"])
    header, consumed = parse_header(lines)
    assert (header.session_name, consumed) == ("s", 8)
    assert list(lines) == ["0.0\tresponse\t1\n", "rest\n"]


# -- Errors --------------------------------------------------------------------


def test_an_error_of_the_system_has_its_class_number_and_file(tmp_path: Path) -> None:
    missing = tmp_path / "missing.txt"
    for read in (read_log, lambda path: next(iter_records(path)), read_medpc):
        with pytest.raises(FileNotFoundError) as caught:
            read(missing)
        assert caught.value.errno == errno.ENOENT
        assert caught.value.filename == str(missing)
        assert "os error" not in str(caught.value)
    missing.touch()
    with pytest.raises(OSError, match="missing.txt"):  # a file where a directory has to be
        OklSink(missing / "x" / "s.txt")


def test_records_before_a_broken_line_are_returned_first(tmp_log: Path) -> None:
    tmp_log.write_text(HEAD + "0.0\tresponse\t1\n1.0\tresponse\tx\n2.0\tresponse\t2\n")
    records = iter_records(tmp_log)
    assert next(records) == ParsedRecord(0.0, "response", {"id": 1})
    with pytest.raises(ValueError, match="'id' is declared int but got 'x'"):
        next(records)
    assert list(records) == []


def test_nothing_is_read_before_the_first_record_is_asked_for(tmp_log: Path) -> None:
    records = iter_records(tmp_log)
    tmp_log.write_text(HEAD + "0.0\tresponse\t1\n")
    assert len(list(records)) == 1


def test_bytes_that_are_not_utf_8_are_named_with_their_place(tmp_log: Path) -> None:
    good = (HEAD + "0.0\tresponse\t1\n").encode()
    tmp_log.write_bytes(good + b"1.0\tnote\t\xff\n")
    for read in (read_log, lambda path: list(iter_records(path))):
        with pytest.raises(UnicodeDecodeError) as caught:
            read(tmp_log)
        assert caught.value.start == len(good) + len(b"1.0\tnote\t")


@pytest.mark.parametrize("on_unknown", ["error", "warn", "skip"])
def test_a_warning_points_at_the_caller(tmp_log: Path, on_unknown: str) -> None:
    tmp_log.write_text(HEAD.replace("# events", "# sesion = 1\n# events") + "0.0\tresponse\t1\n")
    for read in (read_log, lambda path, **k: list(iter_records(path, **k))):
        with pytest.warns(UserWarning, match="unknown top-level key 'sesion'") as caught:
            read(tmp_log, on_unknown=on_unknown)
        assert [w.filename for w in caught] == [__file__]


def test_skipped_types_are_warned_of_once_as_they_come(tmp_log: Path) -> None:
    tmp_log.write_text(HEAD + "0.0\tb\n0.0\ta\n1.0\tresponse\t1\n2.0\tb\n3.0\tc\n")
    with pytest.warns(UserWarning) as caught:
        records = iter_records(tmp_log, on_unknown="warn")
        next(records)
        assert [str(w.message).split()[-1] for w in caught] == ["'a'", "'b'"]
        assert list(records) == []
    assert [str(w.message).split()[-1] for w in caught] == ["'a'", "'b'", "'c'"]


# -- A MED-PC protocol of the caller -------------------------------------------


@pytest.fixture
def session(tmp_path: Path) -> object:
    data = tmp_path / "data.txt"
    data.write_text("Start Date: 01/02/24\nMSN: mine\nC:\n     0:  1.100  2.200\n")
    return read_medpc(data)[0]


def _register(monkeypatch: pytest.MonkeyPatch, convert: object) -> None:
    monkeypatch.setitem(PROTOCOLS, "mine", Protocol("mine", convert))  # type: ignore[arg-type]


def test_a_protocol_can_be_added(
    tmp_path: Path, session: object, monkeypatch: pytest.MonkeyPatch
) -> None:
    given = []

    def convert(session: object) -> Converted:
        given.append(session)
        rows = [Row(0.5, "head_entry", {"id": 1}), Row(0, "phase_enter", {"label": "x"}, True)]
        return Converted(rows, 2, Counter({"200": 1}), {"medpc.protocol": "other"})

    _register(monkeypatch, convert)
    out = tmp_path / "new" / "log.txt"
    result = medpc_to_okl(session, out, protocol="mine")
    assert given[0] is session
    assert (result.primary, result.synthesised) == (1, 1)
    log = read_log(out)
    assert [r.type for r in log.raw_records] == ["head_entry"]
    assert log.meta.metadata["medpc.protocol"] == "other"
    assert log.meta.metadata["medpc.unmapped_codes"] == ".200:1"


def test_what_a_protocol_raises_reaches_the_caller(
    tmp_path: Path, session: object, monkeypatch: pytest.MonkeyPatch
) -> None:
    def convert(session: object) -> Converted:
        raise LookupError("mine")

    _register(monkeypatch, convert)
    out = tmp_path / "log.txt"
    with pytest.raises(LookupError, match="mine"):
        medpc_to_okl(session, out, protocol="mine")
    _register(monkeypatch, lambda session: Converted([], 2, Counter(), {}))
    with pytest.raises(AssertionError, match="0 primary \\+ 0 unmapped != 2 source"):
        medpc_to_okl(session, out, protocol="mine")
    assert not out.exists()


# -- The messages of the Python implementation -------------------------------


@pytest.mark.parametrize(
    ("change", "message"),
    [
        (("# OKL v1", "delay,value"), "expected '# OKL v1' as first line, got 'delay,value'"),
        (('# clock_type = "m"\n', ""), "OKL v1 header missing required keys: ['clock_type']"),
        (("id:int", "id:foo"), "malformed codebook field: 'id:foo'"),
        (("1.0\tresponse\t1", "1.0\tresponse\t-"), "required field 'id' got absent token"),
        (("\t-\t-\n", "\n"), "event 'response': expected 3 payload cols, got 1"),
    ],
)
def test_message_of_a_log_that_is_refused(
    tmp_log: Path, change: tuple[str, str], message: str
) -> None:
    sink = OklSink(tmp_log)
    sink.write_header(session_name="s", clock_type="m", session_start=0.0)
    sink.emit(ResponseEvent(id=1, timestamp=1.0))
    text = tmp_log.read_text(encoding="utf-8")
    assert change[0] in text
    tmp_log.write_text(text.replace(*change, 1), encoding="utf-8", newline="\n")

    with pytest.raises(ValueError) as refused:
        read_log(tmp_log)

    assert str(refused.value) == message
