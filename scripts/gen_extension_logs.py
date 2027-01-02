"""Write the logs in tests/fixtures/okl/ that have extension types.

Needs a Python with session-recorder installed. The values are written out
below, so the output does not change between runs:

    python scripts/gen_extension_logs.py
"""

import math
from pathlib import Path

from session_recorder import (
    APPARATUS_CODEBOOK,
    CANONICAL_CODEBOOK,
    SYNC_PULSE_CODEBOOK,
    Field,
    OklSink,
    ReinforcerEndEvent,
    ReinforcerStartEvent,
    ResponseEvent,
    SessionState,
    StateChangeEvent,
)

OUT = Path(__file__).resolve().parent.parent / "tests/fixtures/okl"

# The types that operantkit-cli declares for the trials of a session.
TRIAL_CODEBOOK = {
    **CANONICAL_CODEBOOK,
    "trial_start": (Field("trial", "int", False), Field("correct", "str", True)),
    "trial_end": (
        Field("trial", "int", False),
        Field("is_correct", "bool", True),
        Field("outcome", "str", True),
        Field("choice", "str", True),
    ),
}
# One type for each type of column, and one without columns.
VALUE_CODEBOOK = {
    **CANONICAL_CODEBOOK,
    "count": (Field("value", "int", True),),
    "level": (Field("value", "float", True),),
    "note": (Field("value", "str", True),),
    "door": (Field("value", "bool", True),),
    "mark": (),
}


def outages(sink):
    """The reinforcer port fails while sending; later the only port is gone."""
    sink.emit(ResponseEvent(id=1, timestamp=1.5, operandum=0, device_time=101.5))
    sink.emit(ReinforcerStartEvent(id=1, timestamp=1.5, operandum=0))
    sink.write_apparatus_disconnected(
        timestamp=1.5,
        operation="write",
        host_time=1.5001,
        device_time=101.5,
        cause="write failed:\t[Errno 6]\nDevice \\ 装置 not configured",
        connection="reinforcers",
    )
    sink.write_reinforcer_undelivered(timestamp=1.5, id=1, operandum=0, reason="write_failed")
    sink.emit(ReinforcerEndEvent(id=1, timestamp=4.5, operandum=0))
    sink.write_apparatus_reconnected(
        timestamp=5.0, connection="reinforcers", host_time=5.0, outage=3.4999
    )
    # Nothing was received before this one, so the device time is not known.
    sink.write_apparatus_disconnected(
        timestamp=6.0, operation="read", host_time=6.0, cause="-", connection="both"
    )
    sink.emit(ReinforcerStartEvent(id=2, timestamp=7.0))
    sink.write_reinforcer_undelivered(timestamp=7.0, id=2, reason="disconnected")
    sink.emit(ReinforcerEndEvent(id=2, timestamp=10.0))
    sink.write_apparatus_reconnected(
        timestamp=1e16, connection="both", host_time=1e16, outage=0.1 + 0.2
    )
    sink.emit(ResponseEvent(id=2, timestamp=1e16, device_time=1e-05))
    sink.write_apparatus_resumed(
        timestamp=1e16, device_time=1e-05, device_restarted=True, lost_lines=0
    )
    sink.write_apparatus_resumed(
        timestamp=1e16, device_time=-0.0, device_restarted=False, lost_lines=2**32
    )
    sink.write_apparatus_resumed(timestamp=1e16, device_time=3.0)


def pulses(sink):
    """Pulses with and without the time of their sender; number 3 is missing."""
    sink.write_custom(timestamp=0.25, type="sync_pulse", args={"id": 1, "device_time": 100.247})
    sink.emit(ResponseEvent(id=0, timestamp=0.5, operandum=0))
    sink.write_custom(timestamp=0.75, type="sync_pulse", args={"id": 2})
    sink.write_custom(timestamp=1.25, type="sync_pulse", args={"id": 4, "device_time": None})


def trials(sink):
    """A matching trial, a no-go trial and one where nothing depends on a response."""
    sink.write_custom(timestamp=0.0, type="trial_start", args={"trial": 1, "correct": "choice_1"})
    sink.write_stimulus_on(timestamp=0.0, stimulus="comparisons")
    sink.emit(ResponseEvent(id=1, timestamp=1.25, operandum=1))
    sink.write_stimulus_off(timestamp=1.25, stimulus="comparisons")
    sink.write_custom(
        timestamp=1.25,
        type="trial_end",
        args={"trial": 1, "is_correct": True, "outcome": "correct", "choice": "choice_1"},
    )
    sink.emit(ReinforcerStartEvent(id=1, timestamp=1.25, operandum=1))
    sink.emit(ReinforcerEndEvent(id=1, timestamp=4.25, operandum=1))
    sink.write_custom(timestamp=6.25, type="trial_start", args={"trial": 2, "correct": "nogo"})
    sink.emit(ResponseEvent(id=2, timestamp=7.1))
    sink.write_custom(
        timestamp=7.1,
        type="trial_end",
        args={"trial": 2, "is_correct": False, "outcome": "incorrect", "choice": None},
    )
    sink.write_custom(timestamp=12.1, type="trial_start", args={"trial": 3, "correct": None})
    sink.write_custom(timestamp=17.1, type="trial_end", args={"trial": 3})


def values(sink):
    """Unusual values for each type of column; time goes on by 1 per line."""
    lines = [("count", v) for v in (0, -3, 2**53 + 1, None)]
    lines += [("level", v) for v in (0.1 + 0.2, -0.0, 1e16, 1e-5, 2, 2**53 + 1)]
    lines += [("level", v) for v in (math.inf, -math.inf, None)]
    lines += [("note", v) for v in ("left\tmagazine", "a\nb\rc\\d", "-", "--", "\\-", "")]
    lines += [("note", v) for v in (" ", "nan", "装置", None)]
    lines += [("door", v) for v in (True, False, None)]
    for timestamp, (kind, value) in enumerate(lines):
        sink.write_custom(timestamp=timestamp, type=kind, args={"value": value})
    sink.write_custom(timestamp=len(lines), type="count", args={})
    sink.write_custom(timestamp=1e16, type="mark", args={})


LOGS = {
    "no_extension": (None, []),
    "apparatus": (APPARATUS_CODEBOOK, [outages]),
    "sync_pulse": (SYNC_PULSE_CODEBOOK, [pulses]),
    "apparatus_sync_pulse": ({**APPARATUS_CODEBOOK, **SYNC_PULSE_CODEBOOK}, [pulses, outages]),
    "trials": (TRIAL_CODEBOOK, [trials]),
    "custom_values": (VALUE_CODEBOOK, [values]),
}
for name, (codebook, parts) in LOGS.items():
    path = OUT / f"{name}.txt"
    path.unlink(missing_ok=True)
    sink = OklSink(path)
    sink.write_header(
        session_name=name, clock_type="monotonic", session_start=0.0, codebook=codebook
    )
    sink.emit(StateChangeEvent(SessionState.IDLE, SessionState.RUNNING, 0.0))
    for part in parts:
        part(sink)
