# Compared with the Python package

:jp: [日本語版](../ja/python-parity.md)

## What is the same

- The header, the canonical codebook, the escapes and the columns of each
  event type.
- The lines about the port to the apparatus and the sync pulses, and the
  codebooks that declare them. A header that does not declare a type refuses
  its lines, and nothing is written.
- The spelling of floats: `format::fmt_float` gives the same characters as
  Python's `repr(float)`.
- The records that `iter_records` gives one at a time, and the line at which it
  stops with an error.
- The stretches that `schedule_sections` and `phase_sections` return.

Checked by the tests:

- every valid file of OperantKitLog is read and keeps its values when written
  back, and every invalid file is rejected for the reason it states;
- of the valid files, all are reproduced byte for byte except
  `04-empty-body.txt`, which declares no event types; both writers put the
  canonical ones in their place;
- logs written by Python (`tests/fixtures/okl/`) are reproduced byte for byte,
  and the calls that wrote those with the types about the port and the sync
  pulses write the same bytes here;
- the logs of the Python tests (`tests/fixtures/python_tests/`) give the records
  and sections that those tests expect.

Two scripts run the Python package itself. `scripts/check_python_roundtrip.py`
checks the other direction: Python reads what this crate writes.
`scripts/check_python_reading.py` checks that both give the same records and
sections for the logs above, the files of OperantKitLog, and logs with broken or
cut-off lines.

## Where it differs

| Case | Python | This crate |
|---|---|---|
| A type the codebook does not declare | `"warn"`, `"skip"` or `"error"` | `OnUnknown::Skip` or `OnUnknown::Error`; nothing is printed, skipped types are in `SessionLog::unknown_types` (`iter_records` does not report them) |
| A file that does not exist | error | error from `iter_records`; `read_log` reads it as an empty log |
| A missing file or a broken header in `iter_records` | error when the first record is asked for | error from the call itself |
| How `iter_records` reads | the whole file first, so bytes that are not UTF-8 are an error before the first record | line by line, so the records before such bytes are returned first |
| An unknown top-level header key | warns, keeps it in `metadata` | keeps it in `metadata` and lists it in `unknown_keys` |
| `wall_clock_start` | parsed as a date and time | kept as the string in the file, not checked |
| A line of U+001F only | skipped as blank | error |
| Line ends | every Unicode line end separates lines | only LF and CRLF, as the specification says |
| A last line cut inside a character | decoding error | dropped like any incomplete last line |
| Integers | any size | 64-bit; a larger one is an error |

### Writing

| Case | Python | This crate |
|---|---|---|
| Another codebook than the canonical one | `write_header(codebook=...)` | `write_header_with_codebook` |
| `sync_pulse` | `write_custom`, which also takes any other type the header declares | `write_sync_pulse`; other types have no method, `format::encode_record` gives their line |
| A header that declares `sync_pulse` with other columns | the columns of the header are written | refused |
| The lines written so far | `OklSink.lines` | not kept in memory |

### `BackgroundOklSink`

| Case | Python | This crate |
|---|---|---|
| The file is deleted, or its volume is gone but the directory is still there | a new file is begun in the middle of the log | a failure like any other: the lines are kept, and `on_failure` is called |
| The program changes its working directory | a relative path leads to another file | the file stays the same |
| `close` while writing fails | waits for the next attempt, and gives up without one if the time is over before it | tries at once, then at every interval, and a last time when the time is over |
| What `close` could not write | in `lines`, with everything else | in `unwritten`, from the byte at which the file stops |
| `close` a second time after such an error | nothing | the same error |
| The sink is not closed | closed when the program ends, also by `sys.exit` | closed when it is dropped, and what is missing is written to standard error; not closed by `std::process::exit` |
| The writing thread ends by an error of its own | the lines pile up, and `close` says nothing | the next record is refused, and `close` says how many lines are missing |

Neither asks the system to put the file on the disk (`fsync`). A line that is
written outlives the program, but not a power failure, and an error that the
system finds only after it has taken the bytes is not seen.

Reading MED-PC files is not included.

## Tests

```bash
cargo test
```

The conformance tests read the files of OperantKitLog from a checkout beside
one of the parent directories, or from `OKL_CONFORMANCE_ROOT` (the directory
holding `valid/` and `invalid/`). Without either they print `SKIP` and pass;
`cargo test -- --nocapture` shows it.
