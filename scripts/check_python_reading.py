"""Check that this crate reads records and sections as the Python session-recorder does.

Needs `cargo` and the Python implementation, `operantkit-session-recorder<0.3`:

    python scripts/check_python_reading.py [LOG ...]

For each log, the `dump_okl` example prints what `iter_records`,
`schedule_sections` and `phase_sections` return; Python must give the same. By
default the logs are those in tests/fixtures, those in the conformance suite of
OperantKitLog (`OKL_CONFORMANCE_ROOT`, or a checkout next to one of the parent
directories), and the ones in EDGES below.

docs/en/python-parity.md lists where the two differ on purpose; no log here has
such a line.
"""

import importlib.util
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from session_recorder import iter_records, phase_sections, read_log, schedule_sections
from session_recorder.format import encode_event, encode_str

if importlib.util.find_spec("session_recorder._core"):
    sys.exit("install operantkit-session-recorder<0.3: later versions are this crate")

root = Path(__file__).resolve().parent.parent

HEAD = (
    '# OKL v1\n# session_name = "s"\n# clock_type = "c"\n# session_start = 0.0\n'
    "# events:\n#   response : id:int\n"
)
ONE = "0.0\tresponse\t1\n"
# Line ends, blanks, byte order marks, cut-off ends and broken lines.
EDGES = {
    "crlf": (HEAD + "# ---\n" + ONE + "\n" + ONE).replace("\n", "\r\n"),
    "blank_lines": HEAD + "# ---\n\n  \n" + ONE + "\t\n" + ONE + "\n",
    "cut_record": HEAD + "# ---\n" + ONE + "1.0\tresponse\t2",
    "cut_header_end": HEAD + "# ---",
    "no_header_end": HEAD,
    "body_in_header": HEAD + ONE,
    "no_body": HEAD + "# ---\n",
    "no_line_end": "# OKL v1",
    "spaces": "   ",
    "blank_then_cut": "\n# OKL v1",
    "blank_first_line": "\n" + HEAD + "# ---\n" + ONE,
    "byte_order_mark": "\ufeff" + HEAD + "# ---\n" + ONE,
    "byte_order_mark_only": "\ufeff",
    "byte_order_mark_line": "\ufeff\n",
    "broken_between": HEAD + "# ---\n" + ONE + "1.0\tresponse\tx\n" + ONE,
    "broken_after_undeclared": HEAD + "# ---\n" + ONE + "0.5\tnope\n1.0\n" + ONE,
    "unknown_state": HEAD
    + "#   state_change : from:str to:str\n# ---\n"
    + ONE
    + "1.0\tstate_change\tIDLE\tNOPE\n",
}


def conformance_root():
    if "OKL_CONFORMANCE_ROOT" in os.environ:
        return Path(os.environ["OKL_CONFORMANCE_ROOT"])
    checkouts = (parent / "OperantKitLog/spec/conformance" for parent in root.parents)
    return next((c for c in checkouts if c.is_dir()), None)


def default_logs(tmp):
    logs = sorted((root / "tests/fixtures").glob("*/*.txt"))
    conformance = conformance_root()
    if conformance is None:
        print("SKIP the conformance suite: no OperantKitLog checkout; set OKL_CONFORMANCE_ROOT")
    else:
        logs += sorted(conformance.glob("*/*.txt"))
    for name, text in EDGES.items():
        log = tmp / f"{name}.txt"
        log.write_bytes(text.encode())
        logs.append(log)
    return logs


def dump(log):
    lines = []
    for on_unknown in ("error", "skip"):
        lines.append(f"on_unknown {on_unknown}")
        for part in (records, sections):
            try:
                for line in part(log, on_unknown):
                    lines.append(line)
            except (ValueError, KeyError, OSError) as e:
                lines.append(f"error: {kind(e)}")
    return lines


def kind(error):
    if isinstance(error, OSError):
        return "unreadable"
    # A state that does not exist is a KeyError too.
    if isinstance(error, KeyError) and "unknown event type" in str(error):
        return "undeclared type"
    return "invalid"


def records(log, on_unknown):
    yield "records"
    for record in iter_records(log, on_unknown=on_unknown):
        yield f"  {record_line(record)}"


def sections(log, on_unknown):
    read = read_log(log, on_unknown=on_unknown)
    for s in schedule_sections(read):
        yield f"schedule {time(s.start_time)} {time(s.end_time)}"
        yield from contents(s)
    for p in phase_sections(read):
        has_schedule = "-" if p.has_schedule is None else str(p.has_schedule).lower()
        context = " ".join(
            f"{key}={text(p.context.get(key))}" for key in ("name", "time", "location", "cue")
        )
        yield (
            f"phase {encode_str(p.label)} {time(p.start_time)} {time(p.end_time)} "
            f"ended_by={text(p.ended_by)} has_schedule={has_schedule} {context}"
        )
        yield from contents(p)


def contents(section):
    yield from (f"  event {encode_event(e)}" for e in section.events)
    yield from (f"  record {record_line(r)}" for r in section.raw_records)


def record_line(record):
    columns = "".join(f" {name}={column(value)}" for name, value in record.args.items())
    return f"{record.timestamp!r} {record.type}{columns}"


def column(value):
    if value is None:
        return "-"
    if isinstance(value, bool):
        return f"bool:{str(value).lower()}"
    if isinstance(value, str):
        return f"str:{encode_str(value)}"
    return f"{type(value).__name__}:{value!r}"


def time(value):
    return "-" if value is None else repr(value)


def text(value):
    return "-" if value is None else encode_str(value)


failed = 0
with tempfile.TemporaryDirectory() as tmp:
    logs = [Path(p) for p in sys.argv[1:]] or default_logs(Path(tmp))
    for log in logs:
        ours = subprocess.run(
            ["cargo", "run", "-q", "--example", "dump_okl", "--", str(log.resolve())],
            cwd=root,
            check=True,
            capture_output=True,
        ).stdout.decode()
        python = dump(log)
        ok = ours.split("\n")[:-1] == python
        failed += not ok
        errors = sum(line.startswith("error: ") for line in python)
        print(
            f"{'ok  ' if ok else 'FAIL'} {log.parent.name}/{log.name}: "
            f"{len(python)} lines, {errors} errors"
        )
print(f"{len(logs)} logs, {failed} differ")
sys.exit(bool(failed))
