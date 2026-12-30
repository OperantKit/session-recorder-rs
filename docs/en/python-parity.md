# Compared with the Python package

:jp: [日本語版](../ja/python-parity.md)

## What is the same

- The header, the canonical codebook, the escapes and the columns of each
  event type.
- The spelling of floats: `format::fmt_float` gives the same characters as
  Python's `repr(float)`.

Checked by the tests:

- every valid file of OperantKitLog is read and keeps its values when written
  back, and every invalid file is rejected for the reason it states;
- of the valid files, all are reproduced byte for byte except
  `03-tsv-escapes.txt` and `04-empty-body.txt`, which the Python writer does
  not reproduce either;
- logs written by Python (`tests/fixtures/okl/`) are reproduced byte for byte.

`scripts/check_python_roundtrip.py` checks the other direction: Python reads
what this crate writes.

## Where it differs

| Case | Python | This crate |
|---|---|---|
| A type the codebook does not declare | `"warn"`, `"skip"` or `"error"` | `OnUnknown::Skip` or `OnUnknown::Error`; nothing is printed, skipped types are in `SessionLog::unknown_types` |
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
