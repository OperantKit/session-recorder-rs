"""Write tests/fixtures/medpc/: made-up MED-PC files and what Python makes of them.

Needs a Python with session-recorder installed. The times are drawn with fixed
seeds, so the output does not change between runs:

    python scripts/gen_medpc_logs.py

`input/NAME.txt` is a data file, `NAME.dump` what `read_medpc` returns for it
(in the lines of `check_python_medpc.py`), and `NAME.txt` the log that
`medpc_to_okl` writes for its session.
"""

from random import Random

from check_python_medpc import read_lines, root

from session_recorder.medpc import medpc_to_okl, read_medpc

OUT = root / "tests/fixtures/medpc"
INPUT = OUT / "input"
LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"


def annotated(name, arrays, *, msn, subject, experiment="demo", group="1", columns=1, scalars=None):
    """An annotated file, with the mixed line ends that MED-PC writes."""
    head = [
        *("Start Date: 01/02/24", "End Date: 01/02/24", f"Subject: {subject}"),
        *(f"Experiment: {experiment}", f"Group: {group}", "Box: 2"),
        *("Start Time:  9:05:07", "End Time: 10:00:00", f"MSN: {msn}"),
    ]
    rest = [letter for letter in LETTERS if letter not in arrays]
    body = [f"{k}:{(scalars or {}).get(k, '0.000'):>12}" for k in rest]
    for letter, values in sorted(arrays.items()):
        body.append(f"{letter}:")
        for i in range(0, len(values), columns):
            body.append(f"{i:>6}:" + "".join(f"{v:>13}" for v in values[i : i + columns]))
    text = f"File: C:\\MED-PC\\DATA\\{name}.txt\r\n\n\r\r\n" + "".join(f"{v}\r\n" for v in head + body)
    return text + "\r\n\r\n"


def ticks(rng, count, mean):
    """`count` increasing numbers of 10 ms ticks."""
    t = 0
    for _ in range(count):
        t += 1 + int(rng.expovariate(1 / mean))
        yield t


def vi_training():
    events = ["0.111"]
    for t in ticks(Random(1), 60, 150):
        events.append(f"{t}.200")
        if t % 5 == 0:
            events.append(f"{t}.400")
    events.append(f"{t + 100}.999")
    a = ("0.000", "60000.000", "12.000", "3.000", "15.000", "0.000")
    return annotated("training", {"A": a, "C": events, "I": ("10.000", "190.000")}, msn="Training", subject="S1")


def vdrl():
    events = ["0.123"]
    for n, t in enumerate(ticks(Random(2), 24, 900)):
        events.append(f"{t}.{'210' if n % 7 == 3 else '200'}")
        if n % 3 == 0:
            # The reinforcer stays for 3 s; the next response can come before its end.
            events += [f"{t}.300", f"{t + 300}.310"]
        else:
            events.append(f"{t + 1}.678")
    events.append(f"{t + 500}.789")
    arrays = {
        "A": ("60.000", "60000.000", "8.000", "0.000"),
        "D": events,
        "L": ("1.000", "2.500"),
    }
    return annotated("vdrl", arrays, msn="VDRL", subject="S2")


def inhibition():
    """Pavlovian trials, then responses; the file does not name the subject."""
    rng = Random(3)
    events, t = ["0.999"], 0
    for trial in range(8):
        t += rng.randrange(1500, 4000)
        events += [f"{t}.987", f"{t + 50}.100", f"{t + 90}.110"]
        t += 500
        if trial % 2 == 0:
            events += [f"{t}.300", f"{t + 1000}.200", f"{t + 1000}.100", f"{t + 1100}.200"]
            events.append(f"{t + 1200}.110")
        else:
            events += [f"{t}.400", f"{t + 1000}.240"]
        t += 1200
    events += [f"{t}.998", f"{t}.531"]
    for n in range(20):
        t += rng.randrange(200, 2000)
        events.append(f"{t}.{'310' if n % 6 == 5 else '307'}")
        if n % 3 == 1:
            events.append(f"{t}.218")
    events.append(f"{t + 10}.155")
    return annotated(
        "R3_inhibition",
        {"A": [f"{200 * n}.000" for n in range(1, 13)], "J": events},
        msn="A inhibicion",
        subject="",
        experiment="DEMO BOX 2",
        group="",
        columns=5,
        scalars={"B": "1234.000"},
    )


def stripped(subject, experiment, variables, *, simple, arrays):
    """A stripped file with variable identification."""
    values = {letter: ("0",) for letter in LETTERS} | variables
    head = ["1", "2", "24", "1", "2", "24", subject, experiment, "0", "3"]
    times = ["9", "05", "07", "9", "38", "27"]
    counts = [str(len(v)) for v in values.values()]
    flat = [v for letter in values.values() for v in letter]
    return "".join(f"{v}\r\n" for v in [*head, *times, str(simple), str(arrays), ".3", *counts, *flat])


def progressive_ratio():
    rng = Random(4)
    ratios = [str(1 + 4 * n) for n in range(30)]
    presses, deliveries, t, left = ["-1"], ["-1"], 0.0, 1
    for _ in range(40):
        t += rng.expovariate(1 / 20)
        # More digits than a float holds, as in the files of the program.
        presses.append(f"{t:.15f}")
        left -= 1
        if left == 0:
            deliveries.append(f"{t + 0.001:.15f}")
            left = int(ratios[len(deliveries) - 1])
    variables = {
        "A": (str(len(presses) - 1),),
        "B": presses,
        "C": (str(len(deliveries) - 1),),
        "D": deliveries,
        "T": (f"{t + 600:.14f}",),
        "X": ("2",),
        "Z": ratios,
    }
    return stripped("S3.1", "PR4_day1", variables, simple=23, arrays=3)


def no_events():
    variables = {"B": ("-1",), "D": ("-1",), "T": ("1800.49999999999983",)}
    return stripped("S3.2", "FR2_day1", variables, simple=24, arrays=2)


def magazine():
    variables = {"A": ("30",), "C": ("30",), "T": ("1200.5",)}
    return stripped("S3.3", "mag_1", variables, simple=26, arrays=0)


def two_sessions():
    session = (
        "Start Date: {0}\r\nEnd Date: {0}\r\nSubject: S1\r\nExperiment: x\r\nGroup: \r\nBox: 1\r\n"
        "Start Time: {1}\r\nEnd Time: {2}\r\nMSN: demo\r\nB:       {3}\r\nC:\r\n{4}"
    )
    row = "     0:        1.200        5.200\r\n"
    return (
        "File: C:\\MED-PC\\DATA\\demo\r\n\n\r\r\n"
        + session.format("1/2/24", " 9:00:00", " 9:10:00", "3.000", row)
        + "\r\n\r\n"
        + session.format("1/3/24", "10:00:00", "10:10:00", "0.000", "\\ a trailing comment\r\n")
    )


# File name: the text and the protocol; None for a file that is only read.
FILES = {
    "training": (vi_training(), "bernardy-training"),
    "vdrl": (vdrl(), "bernardy-vdrl"),
    "R3_inhibition": (inhibition(), "sosa-inh"),
    "progressive_ratio": (progressive_ratio(), "mccutcheon-prpr"),
    "no_events": (no_events(), "mccutcheon-prpr"),
    "magazine": (magazine(), "mccutcheon-prpr"),
    "two_sessions": (two_sessions(), None),
    "format_2": ("\r\n".join(["1"] * 16 + ["24", "2", "7"] + ["1"] * 26 + ["0"] * 26) + "\r\n", None),
    "condensed": ("BOX: 1  SUBJECT: S1\nA: 0\n", None),
    "row_gap": ("Start Date: 1/2/24\nSubject: x\nMSN: m\nC:\n     0:  1.0  2.0\n     5:  3.0\n", None),
}
INPUT.mkdir(parents=True, exist_ok=True)
for name, (text, protocol) in FILES.items():
    path = INPUT / f"{name}.txt"
    path.write_bytes(text.encode("ascii"))
    (OUT / f"{name}.dump").write_bytes("".join(f"{v}\n" for v in read_lines(path)).encode())
    if protocol is not None:
        (session,) = read_medpc(path)
        medpc_to_okl(session, OUT / f"{name}.txt", protocol=protocol)
