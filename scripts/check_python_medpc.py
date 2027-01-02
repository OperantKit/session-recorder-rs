"""Check that this crate reads and converts MED-PC files as the Python session-recorder does.

Needs `cargo` and the Python implementation, `operantkit-session-recorder<0.3`:

    python scripts/check_python_medpc.py [FILE ...]

For each MED-PC data file, the `dump_medpc` example prints what `read_medpc`
returns, and the log that `medpc_to_okl` writes for each session without a
protocol and with each of the built-in ones; Python must give the same, errors
included. By default the files are those in tests/fixtures/medpc/input and the
ones in EDGES below. All of them are made up.

docs/en/python-parity.md lists where the two differ on purpose; no file here has
such a value.
"""

import importlib.util
import re
import subprocess
import sys
import tempfile
from pathlib import Path

from session_recorder.format import encode_str
from session_recorder.medpc import PROTOCOLS, guess_protocol, medpc_to_okl, read_medpc

if importlib.util.find_spec("session_recorder._core"):
    sys.exit("install operantkit-session-recorder<0.3: later versions are this crate")

root = Path(__file__).resolve().parent.parent

HEADER_FIELDS = (
    "file",
    "start_date",
    "end_date",
    "subject",
    "experiment",
    "group",
    "box",
    "start_time",
    "end_time",
    "msn",
)


def annotated(
    body="C:\n     0:  0.111  5.200  7.400  9.999\n",
    date="01/02/24",
    time=" 9:05:07",
    subject="S1",
    msn="Training",
):
    """An annotated file with one session."""
    return (
        f"Start Date: {date}\nEnd Date: {date}\nSubject: {subject}\nExperiment: demo\n"
        f"Group: 1\nBox: 2\nStart Time: {time}\nEnd Time: 10:00:00\nMSN: {msn}\n{body}"
    )


def training(*schedule):
    """An annotated file whose array A is `schedule`."""
    return annotated(f"A:\n     0:  {'  '.join(schedule)}\nC:\n     0:  0.111\n")


def stripped(
    b=("-1", "1.5", "2.25"),
    d=("-1", "2.25"),
    z=("2", "5", "8"),
    subject="S1",
    experiment="PR3",
    a=None,
    c=None,
    t="60.5",
    simple="23",
    arrays="3",
    marker=".3",
    counts=None,
):
    """The lines of a stripped file with variable identification, one session."""
    values = {letter: ("0",) for letter in "ABCDEFGHIJKLMNOPQRSTUVWXYZ"}
    values |= {"B": b, "D": d, "Z": z, "T": (t,)}
    values["A"] = (str(len(b) - 1) if a is None else a,)
    values["C"] = (str(len(d) - 1) if c is None else c,)
    sizes = {letter: str(len(v)) for letter, v in values.items()} | (counts or {})
    return [
        *("1", "2", "24", "1", "2", "24", subject, experiment, "1", "2"),
        *("9", "05", "07", "10", "00", "00", simple, arrays, marker),
        *sizes.values(),
        *(v for letter in values.values() for v in letter),
    ]


def lines(values, end="\r\n"):
    return "".join(v + end for v in values)


# File name: the text, one byte per character.
EDGES = {
    # Line ends and blanks.
    "lf.txt": annotated(),
    "crlf.txt": annotated().replace("\n", "\r\n"),
    "cr.txt": annotated().replace("\n", "\r"),
    "cr_crlf.txt": annotated().replace("\n", "\r\r\n"),
    "every_line_end.txt": "File: f\vStart Date: 1/2/24\fMSN: Training\x1cB: 1\x1dC:\x1e 0: 0.111\x85 1: 5.200",
    "no_last_line_end.txt": annotated().rstrip("\n"),
    "unit_separator.txt": annotated("C:\n\x1f 0:\x1f0.111\x1f5.200\x1f\nD:\x1f 1\x1f\n"),
    "no_break_space.txt": annotated("C:\n\xa00:\xa00.111\xa05.200\n\xa0\n", subject="\xa0S1\xa0"),
    "stripped_lf.txt": lines(stripped(), "\n"),
    "stripped_cr.txt": lines(stripped(), "\r"),
    "stripped_cr_crlf.txt": lines(stripped(), "\r\r\n"),
    "stripped_unit_separator.txt": lines(stripped(b=("-1", "12\x1f.200"), a="0")),
    # Characters.
    "latin_1.txt": annotated(subject="\xe9\xb5\xff", msn="\xdf"),
    "utf_8.txt": annotated(subject="\xe8\xa3\x85\xe7\xbd\xae"),
    "byte_order_mark.txt": "\xef\xbb\xbf" + annotated(),
    "null.txt": annotated(subject="a\0b"),
    "quotes_and_tabs.txt": annotated(subject='a"b\\c\td'),
    "stripped_latin_1.txt": lines(stripped(experiment="pr\xdf\xb5")),
    # Files of other kinds.
    "empty.txt": "",
    "blank.txt": " \r\n\t\n\x1f\n",
    "condensed.txt": "Box: 1  Subject: S1\nA: 0\n",
    "text.txt": "hello\n",
    "a_number.txt": "1\n",
    "not_a_number_number.txt": "nan\n",
    "blank_first.txt": "\n \n" + annotated(),
    # The lines of an annotated file.
    "no_header.txt": "File: f\nB: 1\n",
    "only_start_date.txt": "Start Date:\n",
    "no_space_after_label.txt": "Start Date:1/2/24\nMSN:Training\nC:\n0:0.111 5.200\n",
    "label_in_capitals.txt": "Start Date: 1/2/24\nSUBJECT: S1\n",
    "empty_array.txt": annotated("C:\n"),
    "empty_row.txt": annotated("C:\n     0:\n     0: 0.111\n     1:\n"),
    "no_event_array.txt": annotated("D: 1\n"),
    "event_scalar.txt": annotated("C: 5.200\n"),
    "scalar_and_array.txt": annotated("C: 5.200\nC:\n 0: 7.200\n"),
    "array_twice.txt": annotated("C:\n 0: 7.200 8.200\nC:\n 0: 9.200\n"),
    "two_values.txt": annotated("B: 1 2\n"),
    "comment.txt": annotated("C:\n 0: 0.111\n\\ note\n 1: 5.200\n"),
    "row_first.txt": annotated(" 0: 1.000\n"),
    "row_after_scalar.txt": annotated("C:\n 0: 0.111\nD: 1\n 1: 5.200\n"),
    "row_gap.txt": annotated("C:\n 0: 0.111\n 2: 5.200\n"),
    "row_back.txt": annotated("C:\n 0: 0.111 5.200\n 1: 5.200\n"),
    "row_far.txt": annotated(f"C:\n {10**20}: 0.111\n"),
    "row_zeros.txt": annotated("C:\n 000: 0.111\n 001: 5.200\n"),
    "row_negative.txt": annotated("C:\n -1: 0.111\n"),
    "row_colons.txt": annotated("C:\n 0: 1:2 3\n"),
    "small_letter.txt": annotated("c: 1\n"),
    "unknown_line.txt": annotated("C:\n 0: 0.111\nend\n"),
    "header_in_array.txt": annotated("C:\n 0: 0.111\nBox: 7\n 1: 5.200\n"),
    # Several sessions.
    "two_sessions.txt": "File: f\n" + annotated() + "\n" + annotated(date="1/3/24"),
    "two_files.txt": "File: f\n" + annotated() + "File: g\n" + annotated(date="1/3/24"),
    "session_before_start_date.txt": "File: f\nB: 1\n" + annotated(),
    "stripped_two.txt": lines([*stripped(), "", "", *stripped(subject="S2"), ""]),
    "stripped_two_no_blank.txt": lines([*stripped(), *stripped(subject="S2")]),
    "stripped_two_second_cut.txt": lines([*stripped(), *stripped()[:30]]),
    # Files cut short.
    "cut_header.txt": annotated()[:60],
    "cut_row.txt": annotated()[:-8],
    "cut_number.txt": annotated()[:-4],
    "stripped_44.txt": lines(stripped()[:44]),
    "stripped_45.txt": lines(stripped()[:45]),
    "stripped_last_missing.txt": lines(stripped()[:-1]),
    "stripped_cut_number.txt": lines(stripped(t="0", z=("1", "2000")))[:-4],
    "stripped_blank_last.txt": lines(stripped(z=("2", "5", ""))),
    "stripped_blank_last_lost.txt": lines(stripped(z=("2", "5", ""))).rstrip(),
    # The counts and the marker of a stripped file.
    "stripped_no_subject.txt": lines(stripped(subject="")),
    "stripped_marker_0.3.txt": lines(stripped(marker="0.3")),
    "stripped_marker_3e-1.txt": lines(stripped(marker="3e-1")),
    "stripped_marker_long.txt": lines(stripped(marker=".30000000000000000001")),
    "stripped_marker_near.txt": lines(stripped(marker=".3000000000000001")),
    "stripped_marker_text.txt": lines(stripped(marker="x")),
    "stripped_marker_blank.txt": lines(stripped(marker="")),
    "stripped_sum_25.txt": lines(stripped(simple="22")),
    "stripped_sum_negative.txt": lines(stripped(simple="27", arrays="-1")),
    "stripped_sum_fraction.txt": lines(stripped(simple="23.9", arrays="3.9")),
    "stripped_sum_infinite.txt": lines(stripped(simple="inf")),
    "stripped_sum_text.txt": lines(stripped(simple="x")),
    "stripped_count_0.txt": lines(stripped(d=())),
    "stripped_count_fraction.txt": lines(stripped(counts={"B": "3.9"})),
    "stripped_count_exponent.txt": lines(stripped(counts={"B": "3e0"})),
    "stripped_count_negative.txt": lines(stripped(counts={"B": "-3"})),
    "stripped_count_minus_half.txt": lines(stripped(b=(), a="0", counts={"B": "-0.5"})),
    "stripped_count_too_many.txt": lines(stripped(counts={"Z": "4"})),
    "stripped_count_large.txt": lines(stripped(counts={"Z": "1e30"})),
    "stripped_count_infinite.txt": lines(stripped(counts={"Z": "1e400"})),
    "stripped_count_nan.txt": lines(stripped(counts={"Z": "nan"})),
    "stripped_count_text.txt": lines(stripped(counts={"Z": "x"})),
    "stripped_count_blank.txt": lines(stripped(counts={"Z": ""})),
    # Times in seconds.
    "stripped_unsorted.txt": lines(stripped(b=("-1", "9", "3", "3.0"), d=("-1", "3", "1"))),
    "stripped_zeros.txt": lines(stripped(b=("-1", "0", "-0.0"), d=("-1", "0.0", "-0"))),
    "stripped_no_marker_value.txt": lines(stripped(b=("1", "-2", "3"), a="3")),
    "stripped_only_marker_value.txt": lines(stripped(b=("-1",), d=("-0.5",))),
    "stripped_spellings.txt": lines(
        stripped(b=("-1", "1e3", "1_000.5", "+.5", "5.", "1E-7", "1e22", "0.1000000000000000055"))
    ),
    "stripped_infinite.txt": lines(stripped(b=("-1", "inf", "1e999"), t="Infinity")),
    "stripped_time_text.txt": lines(stripped(b=("-1", "x"))),
    "stripped_time_blank.txt": lines(stripped(b=("", "1"))),
    "stripped_end_text.txt": lines(stripped(t="x")),
    "stripped_wrong_count.txt": lines(stripped(a="7")),
    "stripped_wrong_count_c.txt": lines(stripped(c="7.5")),
    "stripped_count_as_fraction.txt": lines(stripped(a="2.9")),
    "stripped_count_as_text.txt": lines(stripped(a="x")),
    "stripped_count_as_infinity.txt": lines(stripped(a="inf")),
    # What the experiment says.
    "stripped_small_letters.txt": lines(stripped(experiment="pr_x")),
    "stripped_fr5.txt": lines(stripped(experiment="fr5_day1")),
    "stripped_fr50.txt": lines(stripped(experiment="FR50")),
    "stripped_fr_end.txt": lines(stripped(experiment="FR1")),
    "stripped_magazine.txt": lines(stripped(experiment="Mag 1")),
    "stripped_no_experiment.txt": lines(stripped(experiment="")),
    "stripped_one_ratio.txt": lines(stripped(z=("2",))),
    "stripped_step_zero.txt": lines(stripped(z=("2", "2"))),
    "stripped_step_minus_zero.txt": lines(stripped(z=("0", "-0.0"))),
    "stripped_step_rounded.txt": lines(stripped(z=("0.1", "1234567.25"))),
    "stripped_step_tie.txt": lines(stripped(z=("0", "0.5000025"))),
    "stripped_step_small.txt": lines(stripped(z=("0", "0.00001234565"))),
    "stripped_step_text.txt": lines(stripped(z=("x", "1"))),
    "stripped_step_infinite.txt": lines(stripped(z=("-inf", "inf"))),
    "stripped_step_inf_minus_inf.txt": lines(stripped(z=("inf", "inf"))),
    # Values of the schedule in annotated files.
    "interval_1e1.txt": training("0", "0", "0", "0", "1e1"),
    "interval_0.txt": training("0", "0", "0", "0", "0"),
    "interval_negative.txt": training("0", "0", "0", "0", "-3"),
    "interval_nan.txt": training("0", "0", "0", "0", "nan"),
    "interval_infinite.txt": training("0", "0", "0", "0", "inf"),
    "interval_text.txt": training("0", "0", "0", "0", "x"),
    "interval_999999.5.txt": training("0", "0", "0", "0", "999999.5"),
    "interval_0.0001.txt": training("0", "0", "0", "0", "0.0001"),
    "interval_0.00001.txt": training("0", "0", "0", "0", "0.00001"),
    "interval_tie.txt": training("0", "0", "0", "0", "2.000005"),
    "interval_tie_down.txt": training("0", "0", "0", "0", "100000.5"),
    "interval_tie_up.txt": training("0", "0", "0", "0", "100001.5"),
    "interval_tie_exponent.txt": training("0", "0", "0", "0", "1000005"),
    "interval_missing.txt": training("0", "0", "0", "0"),
    # Ticks and codes.
    "codes.txt": annotated("C:\n 0: .111 5 6. +7.200 1_0.200 5.2.0 . 8.20 8.2000 9.x\n"),
    "tick_negative.txt": annotated("C:\n 0: 0.111 -5.200\n"),
    "tick_exponent.txt": annotated("C:\n 0: 1e3.200\n"),
    "tick_text.txt": annotated("C:\n 0: x.200\n"),
    "tick_sign.txt": annotated("C:\n 0: +.200\n"),
    "ticks_large.txt": annotated(
        f"C:\n 0: {2**53 + 1}.200 {2**53 + 3}.200 {2**63 - 1}.200 {10**17}.200\n"
    ),
    "ticks_rounded.txt": annotated("C:\n 0: " + " ".join(f"{t}.200" for t in range(1, 400, 7)) + "\n"),
}
DATES = (
    *("1/2/24", "01/02/24", "12/31/68", "12/31/69", "2/29/24", "2/29/23", "2/29/00", "2/30/24"),
    *("4/31/24", "13/1/24", "0/1/24", "00/1/24", "1/0/24", "1/ 2/24", "1/32/24", " 1/2/24"),
    *("1/2/2024", "1/2/4", "1/2", "1/2/24/1", "1-2-24", "24/1/2", "", "001/2/24", "+1/2/24"),
)
TIMES = (
    *("9:05:07", "09:5:7", "0:0:0", "23:59:59", "24:00:00", "9:60:00", "9:00:60", "9:00:61"),
    *("9:00:62", " 9: 5:07", "9:05", "9:05:07.5", "9:05:07 PM", "009:05:07", "", "9:05:007"),
)
for n, date in enumerate(DATES):
    EDGES[f"date_{n}.txt"] = annotated(date=date)
for n, time in enumerate(TIMES):
    EDGES[f"time_{n}.txt"] = annotated(time=time)
# Without a subject in the file, its name can give one.
NAMES = (
    *("demo.Subject S4", "demo.Subject S4.txt", "SubjectS4.txt", "Subject  S4.txt", "Subject.txt"),
    *("Subject a b.txt", "Subject a Subject b.txt", "SubjectSubject1.txt", "Subject S1.5.txt"),
    *("subject S4.txt", "R12_x.txt", "x_R12.txt", "x_R12_y.txt", "xR12_y.txt", "x_R_R1a_R2_R3.txt"),
    *("R12", "R.txt", "R1 Subject S4.txt", "R1_Subject S4 .txt", ".R1_x", ".R1_x.txt"),
)
for name in NAMES:
    EDGES[name] = annotated(subject="")


def dump(path):
    """The lines that the example prints for one file."""
    with tempfile.TemporaryDirectory() as tmp:
        return [f"file {encode_str(str(path))}", *read_lines(path), *converted_lines(path, Path(tmp))]


def read_lines(path):
    """What `read_medpc` returns."""
    try:
        sessions = read_medpc(path)
    except (ValueError, OverflowError, OSError) as e:
        yield f"error: {message(e, path)}"
        return
    for s in sessions:
        yield f"session {s.format}"
        if s.declared:
            yield f"  declared {s.declared['scalars']} {s.declared['arrays']}"
        yield from (f"  {k} {encode_str(s.header[k])}" for k in HEADER_FIELDS if k in s.header)
        yield from (f"  scalar {k} {encode_str(v)}" for k, v in sorted(s.scalars.items()))
        for letter, values in sorted(s.arrays.items()):
            yield "\t".join([f"  array {letter}", *map(encode_str, values)])
        yield f"  guess {guess_protocol(s) or '-'}"


def converted_lines(path, tmp):
    """What `medpc_to_okl` returns and writes."""
    try:
        sessions = read_medpc(path)
    except (ValueError, OverflowError, OSError):
        return
    for n, session in enumerate(sessions):
        for protocol in (None, *sorted(PROTOCOLS)):
            yield f"convert {n} {protocol or '-'}"
            out = tmp / "okl.txt"
            try:
                result = medpc_to_okl(session, out, protocol=protocol)
            except (ValueError, OverflowError) as e:
                yield f"  error: {message(e, path)}"
                continue
            yield (
                f"  source_events {result.source_events} primary {result.primary} "
                f"synthesised {result.synthesised}"
            )
            yield from (f"  unmapped {encode_str(c)} {k}" for c, k in sorted(result.unmapped.items()))
            yield from (f"  {line}" for line in out.read_bytes().decode().split("\n"))


def message(error, path):
    """What an error says, without the path and what it quotes: the two languages
    quote differently."""
    if isinstance(error, OSError):
        return "unreadable"
    text = str(error).removeprefix(str(path))
    if re.match("could not convert|invalid literal|cannot convert|int too large", text):
        # An error of Python's own int() or float().
        return "not a number"
    return re.sub("['\"].*['\"]", '"..."', text)


def main():
    with tempfile.TemporaryDirectory() as tmp:
        files = [Path(p).resolve() for p in sys.argv[1:]]
        if not files:
            files = sorted((root / "tests/fixtures/medpc/input").iterdir())
            for name, text in EDGES.items():
                files.append(Path(tmp).resolve() / name)
                files[-1].write_bytes(text.encode("latin-1"))
        ours = subprocess.run(
            ["cargo", "run", "-q", "--example", "dump_medpc", "--", *map(str, files)],
            cwd=root,
            check=True,
            capture_output=True,
        ).stdout.decode()
        parts = ("\n" + ours).rstrip("\n").split("\nfile ")[1:]
        failed = 0
        for file, part in zip(files, parts, strict=True):
            python = "\n".join(dump(file)).rstrip("\n")
            ok = f"file {part}".rstrip("\n") == python
            failed += not ok
            count = {what: len(re.findall(f"^{what}", python, re.M)) for what in ("session", "convert")}
            errors = len(re.findall("^ *error: ", python, re.M))
            print(
                f"{'ok  ' if ok else 'FAIL'} {file.name}: {count['session']} sessions, "
                f"{count['convert']} conversions, {errors} errors"
            )
    print(f"{len(files)} files, {failed} differ")
    sys.exit(bool(failed))


if __name__ == "__main__":
    main()
