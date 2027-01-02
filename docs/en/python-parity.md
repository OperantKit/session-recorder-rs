# Compared with the Python package

:jp: [日本語版](../ja/python-parity.md)

## What is the same

- The header, the canonical codebook, the escapes and the columns of each
  event type.
- The spelling of floats: `format::fmt_float` gives the same characters as
  Python's `repr(float)`.
- The records that `iter_records` gives one at a time, and the line at which it
  stops with an error.
- The stretches that `schedule_sections` and `phase_sections` return.

Checked by the tests:

- every valid file of OperantKitLog is read and keeps its values when written
  back, and every invalid file is rejected for the reason it states;
- of the valid files, all are reproduced byte for byte except
  `03-tsv-escapes.txt` and `04-empty-body.txt`, which the Python writer does
  not reproduce either;
- logs written by Python (`tests/fixtures/okl/`) are reproduced byte for byte;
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
| Line ends | every Unicode line end separates lines | only LF and CRLF, as the specification says |
| A last line cut inside a character | decoding error | dropped like any incomplete last line |
| Integers | any size | 64-bit; a larger one is an error |

Reading MED-PC files is not included.

## Tests

```bash
cargo test
```

The conformance tests read the files of OperantKitLog from a checkout beside
one of the parent directories, or from `OKL_CONFORMANCE_ROOT` (the directory
holding `valid/` and `invalid/`). Without either they print `SKIP` and pass;
`cargo test -- --nocapture` shows it.
