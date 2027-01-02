"""Parse MED-PC IV / V data files.

Two of the four disk formats described in Appendix F of the MED-PC IV
User's Manual (Med Associates, DOC-010) are supported:

- **FORMAT 1, Annotated** — ``File:`` line, labelled header
  (``Start Date:`` ... ``MSN:``), simple variables as ``X: value`` in
  alphabetical order, arrays as ``X:`` followed by ``<index>: v v v``
  rows. A file may hold several sessions; each starts at ``Start Date:``.
- **FORMAT 4, Stripped with Variable Identification** — one value per
  line: 16 header lines, the number of simple variables, the number of
  arrays, a ``.3`` marker, the 26 element counts for A..Z, then the
  values of A..Z in order. Sessions may follow one another.

FORMAT 2 / 3 (stripped without identification) and the CONDENSED header
are rejected with :class:`ValueError`: the variable letters cannot be
recovered without the MSN program.

Values are kept as the text MED-PC wrote. Event codes are usually
packed into the fractional part (``3829.678`` = tick 3829, code
``678``); converting to float first would merge codes such as ``.1``
and ``.11`` under rounding, so use :func:`split_code` on the text.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path
from typing import Literal

from .. import _core

MedPcFormat = Literal["annotated", "stripped-varid"]


@dataclass(frozen=True)
class MedPcSession:
    """One session read from a MED-PC data file.

    Attributes
    ----------
    format:
        ``"annotated"`` (FORMAT 1) or ``"stripped-varid"`` (FORMAT 4).
    header:
        Header fields as text, keyed ``file`` (FORMAT 1 only),
        ``start_date``, ``end_date``, ``subject``, ``experiment``,
        ``group``, ``box``, ``start_time``, ``end_time``, ``msn``
        (FORMAT 1 only). Dates are ``M/D/YY``, times ``H:MM:SS``.
    scalars:
        Simple variables, letter -> value text.
    arrays:
        Arrays, letter -> tuple of value text. In FORMAT 4 every letter
        with more than one element is an array; a one-element array is
        indistinguishable from a simple variable and appears in
        ``scalars``.
    source:
        Path the session was read from.
    declared:
        How many ``scalars`` and ``arrays`` the file says it has
        (FORMAT 4 only).
    """

    format: MedPcFormat
    header: dict[str, str]
    scalars: dict[str, str]
    arrays: dict[str, tuple[str, ...]]
    source: Path
    declared: dict[str, int] = field(default_factory=dict)


def split_code(token: str) -> tuple[int, str]:
    """Split ``"3829.678"`` into ``(3829, "678")``.

    The code is the fractional digits as written (``DISKFORMAT`` decides
    how many). Values without a fractional part return code ``""``.

    Rust source (split_code): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/parse.rs#L169
    """
    return _core.split_code(token)


def read_medpc(path: str | Path) -> list[MedPcSession]:
    """Read every session in a MED-PC FORMAT 1 or FORMAT 4 data file.

    Rust source (read_medpc): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/parse.rs#L184
    """
    return _core.read_medpc(Path(path))
