# Compared with the Python package

:jp: [日本語版](../ja/python-parity.md)

## What is the same

- The header, the canonical codebook, the escapes and the columns of each
  event type.
- The lines about the port to the apparatus and the sync pulses, and the
  codebooks that declare them. A header that does not declare a type refuses
  its lines, and nothing is written.
- The lines of other types that the header declares: `write_custom` takes their
  columns by name, and refuses the same types, names and missing values.
- The spelling of floats: `format::fmt_float` gives the same characters as
  Python's `repr(float)`.
- The records that `iter_records` gives one at a time, and the line at which it
  stops with an error.
- The stretches that `schedule_sections` and `phase_sections` return.
- What `medpc::read_medpc` reads from a MED-PC data file, and the bytes that
  `medpc::medpc_to_okl` writes for it ([names](medpc.md#the-names-of-the-python-package)).

Checked by the tests:

- every valid file of OperantKitLog is read and keeps its values when written
  back, and every invalid file is rejected for the reason it states;
- of the valid files, all are reproduced byte for byte except
  `04-empty-body.txt`, which declares no event types; both writers put the
  canonical ones in their place;
- logs written by Python (`tests/fixtures/okl/`) are reproduced byte for byte,
  and the calls that wrote those with the types about the port, the sync pulses,
  the trials of a session and other declared types write the same bytes here;
- the logs of the Python tests (`tests/fixtures/python_tests/`) give the records
  and sections that those tests expect;
- the made-up MED-PC files in `tests/fixtures/medpc/input/` are read with the same
  values, or refused at the same place, and give the logs that Python wrote, byte
  for byte.

Three scripts run the Python package itself. `scripts/check_python_roundtrip.py`
checks the other direction: Python reads what this crate writes.
`scripts/check_python_reading.py` checks that both give the same records and
sections for the logs above, the files of OperantKitLog, and logs with broken or
cut-off lines. `scripts/check_python_medpc.py` checks that both read and convert
MED-PC files alike: those above, and files with other line ends and characters,
unusual numbers, several sessions, and ends or lines that are missing.

## Where it differs

| Case | Python | This crate |
|---|---|---|
| A type the codebook does not declare | `"warn"`, `"skip"` or `"error"` | `OnUnknown::Skip` or `OnUnknown::Error`; nothing is printed, skipped types are in `SessionLog::unknown_types`, and in `Records::unknown_types` for `iter_records` |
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
| `sync_pulse` | `write_custom` | `write_sync_pulse`, or `write_custom` as for any other type the header declares |
| A header that declares `sync_pulse` with other columns | the columns of the header are written | refused by `write_sync_pulse`; `write_custom` writes the columns of the header |
| A value of another type than its column in `write_custom` | converted where `int()`, `float()` or `str()` can: in an `int` column `2.7` is written as `2` and `"3"` as `3`, and in a `str` column a number as its text; a `bool` in another column, and anything else in a `bool` column, is an error | an error, except for an integer in a `float` column, which both write as a float |
| The lines written so far | `OklSink.lines` | not kept in memory |

### `BackgroundOklSink`

| Case | Python | This crate |
|---|---|---|
| The file is deleted, or its volume is gone but the directory is still there | a new file is begun in the middle of the log | a failure like any other: the lines are kept, and `on_failure` is called |
| The program changes its working directory | a relative path leads to another file | the file stays the same |
| `close` while writing fails | waits for the next attempt, and gives up without one if the time is over before it | tries at once, then at every interval, and a last time when the time is over |
| What `close` could not write | in `lines`, with everything else | in `unwritten`, from the byte at which the file stops |
| `close` a second time after such an error | nothing | the same error |
| The sink is not closed | closed when the program ends, also by `sys.exit` and Ctrl-C | closed when it is dropped, and an error of that is written to standard error; not closed by `std::process::exit`, by Ctrl-C (unless the program handles it), or in a `static`, and the lines still waiting are lost |
| `close` in a callback | `RuntimeError`; the sink is closing, and `close` from the session gives the answer | the same, with an `OklError::Io` of the kind `Deadlock` |
| The file is gone (or was renamed) when `close` is called and every line was written | nothing | `OklError::Io`, after looking for it until `give_up_after` is over |
| The writing thread ends by an error of its own | the lines pile up, and `close` says nothing | the next record is refused, and `close` says how many lines are missing |

A system can take the bytes of a line and find only later that it cannot store
them. Python hears of it if closing the file fails, which it does after every
write: `on_failure` is called, but `close` says nothing. This crate says nothing
during the session; `close` asks the system once to put the file on the disk
(`fsync`) and returns the error as `OklError::Io`. Whether that still brings up
an error from earlier in the session depends on the system. A file system that
cannot do this, a device and a pipe give no error.

Until `close`, a line that is written outlives the program, but not a power
failure. Python never asks for the file to be put on the disk.

### MED-PC files

| Case | Python | This crate |
|---|---|---|
| A tick (the number before the code) | any size | 64-bit; a larger one is an error |
| A time stamp `nan` | its place among the other events depends on how the sorting goes | after all others |
| A protocol of the caller makes a row that does not fit the codebook | an error when the lines before it are in the file; an earlier log there is gone | an error before anything is written |
| Digits of other scripts, such as full-width ones, in `split_code` and in `R<n>` in a file name | read as digits | not digits |
| A name ending in a point (`Subject S4.`) as the source of the subject | depends on the version: `S4.` before Python 3.14, then `S4` | `S4` |

## The Python package of this repository

The package in [`python`](../../python) is this crate behind the names of the
Python package. Values are converted as there (in an `int` column `2.7` is
written as `2`), `on_unknown="warn"` warns, a file that does not exist is an
error, and `OklSink.lines` and closing at the end of the program are there too.
These are left:

| Case | Python | The package of this repository |
|---|---|---|
| Integers | any size | 64-bit; a larger one is an `OverflowError` when written, and a `ValueError` when read |
| Digits of other scripts | read as digits | a `ValueError` |
| `session_start=0`, an `int` | written as `0` | written as `0.0`, as for a `float` |
| A state that does not exist, or a `response` without an `id` | `KeyError` | `ValueError` |
| The text of an error about a value or a header line | such as `could not convert string to float` | some say more, such as the name of the column |
| A last line cut inside a character | `UnicodeDecodeError` | dropped like any incomplete last line |
| U+2028 and other Unicode line ends in a text | end the line, so that the log is refused | part of the text |
| `iter_records` and bytes that are not UTF-8 | an error before the first record | the records before them are returned first |
| `on_unknown="warn"` with several types | warned of in the order of the lines | `read_log` warns in the order of the names, and not at all if a line after them is broken |
| A log file that is moved during the session | `OklSink` begins a second file without a header | `OklSink` goes on in the file that was moved |
| A log file that is deleted during the session | `OklSink` begins a second file without a header, or is an error if the directory is gone too | the lines are lost without an error |
| `pickle` and `copy` of an `OklSink` | possible | `TypeError` |
| A process forked while a `BackgroundOklSink` is open | the lines of the child are lost without an error | `RuntimeError` in the child |
| A `Protocol` for MED-PC files that makes a row that does not fit | see above | an error before anything is written |

What is said above of `BackgroundOklSink` when its file is gone, and of `close`
while writing fails, holds for the package too; its second `close` says nothing.

## Tests

```bash
cargo test
```

The conformance tests read the files of OperantKitLog from a checkout beside
one of the parent directories, or from `OKL_CONFORMANCE_ROOT` (the directory
holding `valid/` and `invalid/`). Without either they print `SKIP` and pass;
`cargo test -- --nocapture` shows it. When `OKL_CONFORMANCE_ROOT` is set, a file
that is not found makes them fail.

Those of the Python package need it installed:

```bash
pip install "./python[test]"
pytest python/tests
```

They fail if the links in its docstrings are not to the present source. After a
change of `src/`, commit it, run `python scripts/python_links.py`, and commit what
that writes.
