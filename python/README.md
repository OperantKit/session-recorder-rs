# operantkit-session-recorder

Writes the events of an operant session as [OperantKitLog](https://github.com/OperantKit/OperantKitLog) (OKL) text and turns that text back into typed events. The package it installs is `session_recorder`.

```python
from session_recorder import (
    OklSink,
    ReinforcerEndEvent,
    ReinforcerStartEvent,
    ResponseEvent,
    read_log,
)

sink = OklSink("fr3.txt")
sink.write_header(session_name="demo", clock_type="VirtualClock", session_start=0.0,
                  metadata={"dsl": "FR 3"})
for i, t in enumerate([1.0, 2.0, 3.0], start=1):
    sink.emit(ResponseEvent(id=i, timestamp=t))
sink.emit(ReinforcerStartEvent(id=1, timestamp=3.0))
sink.emit(ReinforcerEndEvent(id=1, timestamp=6.0))  # a 3-s delivery

log = read_log("fr3.txt")
print(log.meta.metadata["dsl"], len(log.events))  # FR 3 5
```

| Purpose | What to use |
|---|---|
| Marking phases | `write_phase_enter`, `write_phase_exit` |
| Presenting stimuli | `write_stimulus_on`, `write_stimulus_off` |
| Isolation from a slow disk | `BackgroundOklSink` |
| Reading a large record piece by piece | `iter_records` |
| Separating the session from habituation | `schedule_sections`, `phase_sections` |
| Converting MED-PC data files | `session_recorder.medpc` |

The reading, writing and splitting are done in Rust, by [session-recorder-rs](https://github.com/OperantKit/session-recorder-rs). The docstrings link to the lines of its source, so "Go to Definition" on a function leads there.

## Platforms

The wheels are for Linux x86_64 and aarch64 (manylinux2014, so glibc), macOS x86_64 and arm64, and Windows x86_64, for Python 3.11 and newer. On another platform, such as Alpine Linux or 32-bit Windows, pip builds the source distribution, which needs Rust 1.85 or newer.

## Coming from a version before 0.3

Those versions are written in Python. The names, the arguments and the format of the files are the same, and they read each other's logs. What a program may notice:

- Integers are limited to 64 bits.
- A state that does not exist, or a `response` without an `id`, is a `ValueError` instead of a `KeyError`.
- `OklSink` keeps its file open. If the file is deleted during a session, the lines after that are lost without an error. Before, they went to a second file without a header.
- `BackgroundOklSink` raises `RuntimeError` in a forked process instead of losing the lines.
- An `OklSink` cannot be pickled or copied.
- Names that begin with an underscore, such as `OklSink._write`, are gone, and replacing `pathlib.Path.open` has no effect on the writing.

[All the differences](https://github.com/OperantKit/session-recorder-rs/blob/main/docs/en/python-parity.md#the-python-package-of-this-repository)

MIT License.
