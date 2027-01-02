# session-recorder-rs

:jp: [日本語版 README](README.ja.md)

**The Rust implementation of session records.**

It writes the events of a session as [OperantKitLog](https://github.com/OperantKit/OperantKitLog) (OKL) text and turns that text back into typed events. It reads and writes the same format as the Python implementation, [session-recorder](https://github.com/OperantKit/session-recorder), and each reads the records of the other.

## Guarantees

- **Identical bytes.** The test records written by the Python implementation are byte-identical when read and written again. Decimal numbers follow the spelling of Python's `repr`.
- **Written as it happens.** `OklSink` does not buffer. Once a write call returns, the line remains even if the program stops.
- **Never overwrites.** A sink gives an error for a file that already has content, instead of writing a header to it.
- **Incomplete lines are dropped.** A last line cut off while being written is discarded, and everything before it is read.
- **Conforms to the specification.** The crate is tested against the [conformance suite](https://github.com/OperantKit/OperantKitLog/tree/main/spec/conformance) of OperantKitLog, for both acceptance and rejection.
- **Safe.** It contains no `unsafe` code (`#![forbid(unsafe_code)]`).

## Interface

```rust,no_run
use session_recorder::{
    read_log, EventSink, OklError, OklSink, OnUnknown, ResponseEvent, SessionMeta,
};

fn main() -> Result<(), OklError> {
    let mut sink = OklSink::new("demo.txt")?;
    sink.write_header(&SessionMeta::new("demo", "ManualClock", 0.0))?;
    sink.emit(
        &ResponseEvent {
            id: 1,
            timestamp: 0.5,
            operandum: None,
            device_time: None,
        }
        .into(),
    )?;
    sink.write_stimulus_on(1.0, "tone")?;
    sink.write_stimulus_off(2.0, "tone")?;

    let log = read_log("demo.txt", OnUnknown::Error)?;
    assert_eq!(log.events.len(), 1); // the response
    assert_eq!(log.raw_records.len(), 3); // every line, the tone included
    Ok(())
}
```

The body of `demo.txt` is as follows. From the left: the time in seconds, the type of event, and its columns.

```text
0.5	response	1	-	-
1.0	stimulus_on	tone
2.0	stimulus_off	tone
```

| Destination | Type |
|---|---|
| A file | `OklSink` |
| A file, without waiting for the disk | `BackgroundOklSink` |
| Memory | `MemorySink` |
| Any type that implements `std::io::Write` | `OklWriter` |

All of them implement `EventSink`.

`BackgroundOklSink` writes from a thread of its own. When writing fails, it keeps the lines and writes them later in order, and it calls `on_failure` and `on_recovery`. Call `close` at the end: it waits for the last line, has the system put the file on the disk, and returns an error if either failed. A sink that is dropped closes itself and says such an error on standard error. The lines not yet written are lost when the process is killed, also by Ctrl-C, or ends with `std::process::exit`, and when the sink is in a `static`, which is never dropped.

When the port to an apparatus was gone, which reinforcers were not sent, and when sync pulses were sent can be recorded as well. Pass `format::apparatus_codebook()` or `format::sync_pulse_codebook()` to `write_header_with_codebook`. [The columns and how to read them](https://github.com/OperantKit/session-recorder/blob/main/docs/en/format.md#extension-the-port-to-the-apparatus)

Other types of events, such as the start of a trial, can be added too. Declare the type and its columns in the codebook passed to `write_header_with_codebook`, and write each line with `write_custom`, giving the columns by name. A line that does not fit the declaration is an error, and nothing is written.

| Reading | Function |
|---|---|
| A whole record | `read_log` (a file), `read_str` (text) |
| A large record piece by piece | `iter_records` (a file), `Records::new` (any type that implements `std::io::BufRead`) |
| Separating the session from habituation | `schedule_sections`, `phase_sections` |

## Converting MED-PC data

Data files of MED-PC IV and V are converted to OKL. Every source event is either written as a line or counted as an unmapped code. None is lost in silence.

`medpc::read_medpc` reads a file, and `medpc::medpc_to_okl` writes one of its sessions to a log file, replacing one that is already there. A MED-PC file does not say what its codes mean. Conversion needs a description that matches the program that wrote the file. Some are built in, and you can define your own. [Procedure](docs/en/medpc.md)

## From Python

The directory [python](python) builds the Python package `session_recorder` on this crate. It has the names and arguments of the Python implementation, and leaves the reading, writing and splitting to the code here.

```python
from session_recorder import OklSink, ResponseEvent, read_log

sink = OklSink("fr2.txt")
sink.write_header(session_name="demo", clock_type="ManualClock", session_start=0.0)
for i, t in enumerate([1.0, 2.0], start=1):
    sink.emit(ResponseEvent(id=i, timestamp=t))

print([e.timestamp for e in read_log("fr2.txt").events])  # [1.0, 2.0]
```

```sh
pip install "operantkit-session-recorder>=0.3"
```

The versions of `operantkit-session-recorder` before 0.3 are the [Python implementation](https://github.com/OperantKit/session-recorder). The wheels are for Python 3.11 or newer on Linux x86_64 and aarch64 (glibc), macOS, and Windows x86_64. Elsewhere pip builds the package, which takes Rust 1.85 or newer.

The docstrings link to the lines of the Rust source. Some situations are handled differently from the Python implementation. [Differences](docs/en/python-parity.md#the-python-package-of-this-repository)

## Installation

Rust 1.84 or newer is required. There are no other dependencies.

```toml
[dependencies]
session-recorder = { git = "https://github.com/OperantKit/session-recorder-rs" }
```

## Scope

- Of the disk formats of MED-PC, FORMAT 1 (annotated) and FORMAT 4 (stripped with variable identification) are read. FORMAT 2 and 3 do not name their variables and are refused.
- Integers are limited to 64 bits. Some situations, such as the report of unknown types, are handled differently from Python. [Differences](docs/en/python-parity.md#where-it-differs)

## Position

| Layer | Package |
|---|---|
| Specification of the record | [OperantKitLog](https://github.com/OperantKit/OperantKitLog) |
| Running sessions | [experiment-core-rs](https://github.com/OperantKit/experiment-core-rs) |
| **Reading and writing records** | **session-recorder-rs**, [session-recorder](https://github.com/OperantKit/session-recorder) |
| Figures and analysis | [session-analyzer](https://github.com/OperantKit/session-analyzer) |

## Verification

The conformance suite belongs to OperantKitLog. Clone it next to this repository. Without it, those checks are skipped.

```sh
git clone https://github.com/OperantKit/OperantKitLog
git clone https://github.com/OperantKit/session-recorder-rs
cd session-recorder-rs
cargo test
```

[Comparison with Python](docs/en/python-parity.md)

MIT License. [LICENSE](LICENSE)
