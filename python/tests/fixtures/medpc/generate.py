"""Write the MED-PC data files in this directory. They are made up.

The layout is that of MED-PC and of the programs the built-in protocols are for;
subjects, dates and times are invented. The times are drawn with fixed seeds, so
running this again gives the same files:

    python tests/fixtures/medpc/generate.py
"""

from pathlib import Path
from random import Random

OUT = Path(__file__).parent
LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"


def annotated(name, arrays, *, msn, subject, experiment="demo", group="1", columns=1):
    """A FORMAT 1 file, with the mixed line ends that MED-PC writes."""
    head = [
        *("Start Date: 01/02/24", "End Date: 01/02/24", f"Subject: {subject}"),
        *(f"Experiment: {experiment}", f"Group: {group}", "Box: 2"),
        *("Start Time:  8:03:09", "End Time: 10:00:00", f"MSN: {msn}"),
    ]
    body = [f"{letter}:{'0.000':>12}" for letter in LETTERS if letter not in arrays]
    for letter, values in sorted(arrays.items()):
        body.append(f"{letter}:")
        for i in range(0, len(values), columns):
            body.append(f"{i:>6}:" + "".join(f"{v:>13}" for v in values[i : i + columns]))
    file_line = f"File: C:\\MED-PC\\DATA\\{name}\r\n\n\r\r\n"
    return file_line + "".join(f"{line}\r\n" for line in head + body)


def training():
    """VI 20 s: 75 responses; every fifth one is reinforced on the same tick."""
    rng = Random(21)
    tick, events = 0, ["0.111"]
    for n in range(1, 76):
        tick += rng.randrange(40, 4000)
        events.append(f"{tick}.200")
        if n % 5 == 0:
            events.append(f"{tick}.400")
    events.append(f"{tick}.999")
    arrays = {
        # Besides the mean interval, 20 s, the program keeps other times here.
        "A": ["0.000", "240000.000", "40.000", "2.000", "20.000", "0.000"],
        # The program's own counts: responses, reinforcers.
        "B": ["1.000", "75.000", "15.000"],
        "C": events,
        "I": ["35.500", "164.500"],
    }
    return annotated("demo.Subject S1", arrays, msn="Training", subject="S1")


def vdrl():
    """VDRL 8 s, one letter a step: x, a wait without a response (.678, which has
    no meaning in OKL); s, a response too early; r, a reinforced response; o, a
    reinforced response and two more while the reinforcer is there."""
    rng = Random(8)
    tick, events = 0, ["0.123"]
    for step in "xrsrxorssxrrxsrox" * 2:
        tick += rng.randrange(150, 9000)
        if step == "x":
            events.append(f"{tick}.678")
            continue
        events.append(f"{tick}.200")
        if step == "s":
            continue
        events.append(f"{tick + 1}.300")
        if step == "o":
            events += [f"{tick + 90}.210", f"{tick + 170}.210"]
        tick += 301
        events.append(f"{tick}.310")
    events.append(f"{tick + 700}.789")
    arrays = {
        "A": ["40.000", "240000.000", "8.000", "0.000"],
        "D": events,
        "L": ["1.500", "4.000", "7.500", "19.000"],
    }
    return annotated("demo.Subject S2", arrays, msn="VDRL", subject="S2")


def inhibition():
    """12 Pavlovian trials, then 50 responses on DRL. The header does not name the
    subject, and events go on after the end of the session."""
    rng = Random(12)
    tick, events = 0, ["0.999"]

    def head(length):
        events.extend([f"{tick}.100", f"{tick + length}.110"])

    for trial in "+--+-++-+--+":
        tick += rng.randrange(1500, 9000)
        head(0)  # in and out within one tick
        tick += rng.randrange(100, 900)
        events.append(f"{tick}.987")
        tick += 600
        if trial == "+":
            # Food comes twice while the head is in the cup.
            events += [f"{tick}.300", f"{tick + 320}.100", f"{tick + 700}.200"]
            events += [f"{tick + 760}.200", f"{tick + 940}.110"]
            tick += 940
        else:
            events.append(f"{tick}.400")
            tick += 210
            head(35)
            events.append(f"{tick + 490}.240")
            tick += 490
    tick += 2000
    events.append(f"{tick}.998")
    head(44)
    tick += 60
    events.append(f"{tick}.531")
    for n in range(1, 51):
        tick += rng.randrange(200, 2600)
        events.append(f"{tick}.{'310' if n % 10 == 0 else '307'}")
        if n % 3 == 0:
            events.append(f"{tick}.218")
            tick += 130
            head(25)
            tick += 25
    tick += 80
    events.append(f"{tick}.155")
    tick += 15
    events.append(f"{tick}.307")
    tick += 120
    head(20)
    arrays = {
        "A": [f"{1750 * n}.000" for n in range(1, 13)],
        "J": events,
        "Y": ["-4.300", "3.300", "0.000"],
    }
    return annotated(
        "R4_inh_s2.txt",
        arrays,
        msn="A inhibicion",
        subject="",
        experiment="DEMO BOX 2",
        group="",
        columns=5,
    )


def stripped(subject, experiment, variables, *, simple, arrays):
    """A FORMAT 4 file. An array of one element is declared as an array."""
    values = {letter: ["0"] for letter in LETTERS} | variables
    lines = ["1", "2", "24", "1", "2", "24", subject, experiment, "0", "2"]
    lines += ["8", "03", "09", "8", "41", "26", str(simple), str(arrays), ".3"]
    lines += [str(len(v)) for v in values.values()]
    lines += [v for letter in values.values() for v in letter]
    return "".join(f"{line}\r\n" for line in lines)


def seconds(ms):
    """A time with more digits than a float holds, as the program writes them."""
    return f"{ms // 1000}.{ms % 1000:03}000000000271"


def ratio_pr5():
    """10 responses on a ratio that grows by 5 (1, 6, 11): 2 reinforcers."""
    rng = Random(5)
    ms, presses, deliveries = 100_000, ["-1"], ["-1"]
    for n in range(1, 11):
        ms += rng.randrange(900, 40_000)
        presses.append(seconds(ms))
        if n in (1, 1 + 6):
            deliveries.append(seconds(ms + 1))
    variables = {
        "A": ["10"],
        "B": presses,
        "C": ["2"],
        "D": deliveries,
        "T": ["1234.56700000000271"],
        "X": ["6"],
        "Z": [str(1 + 5 * n) for n in range(40)],
    }
    return stripped("S3.1", "PR5_day1.2", variables, simple=23, arrays=3)


def ratio_fr2_no_events():
    variables = {"B": ["-1"], "D": ["-1"], "T": ["1500.40299999999917"]}
    return stripped("S3.2", "FR2_day4", variables, simple=24, arrays=2)


FILES = {
    "training_vi20s": training,
    "vdrl_8s": vdrl,
    "inhibition_R4_s2": inhibition,
    "ratio_PR5": ratio_pr5,
    "ratio_FR2_no_events": ratio_fr2_no_events,
}

if __name__ == "__main__":
    for name, text in FILES.items():
        (OUT / f"{name}.txt").write_bytes(text().encode("ascii"))
