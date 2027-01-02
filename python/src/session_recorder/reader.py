"""Read OKL v1 session logs back into Python objects.

The reader is the canonical inverse of
:class:`session_recorder.sink.OklSink`. Downstream packages
(``session-analyzer``, ``aba-advisor``, ``session-visualizer``, ...)
consume session data through these helpers rather than re-parsing OKL
v1 by hand.

A record whose type the file's codebook does not declare makes the file
invalid, so by default it raises :class:`KeyError`. Set
``on_unknown="warn"`` to skip such records with one warning per type, or
``on_unknown="skip"`` to drop them silently.
"""

from __future__ import annotations

import warnings
from collections.abc import Iterator
from dataclasses import dataclass, field
from pathlib import Path
from typing import Literal

from . import _core
from .events import SessionEvent, SessionMeta
from .format import ParsedRecord, _warn_unknown_keys

OnUnknown = Literal["warn", "error", "skip"]


@dataclass(frozen=True)
class PhaseMarker:
    """One phase boundary (enter or exit).

    Attributes
    ----------
    kind : ``"enter"`` or ``"exit"``
    timestamp : float
    label : str
        Human-readable phase label (e.g. ``"Acquisition"``).
    context : dict[str, str]
        Foundations-of-context coordinates. Possible keys: ``name``,
        ``time``, ``location``, ``cue``. Empty for ``exit`` markers and
        for phases without associated context.
    ended_by : str or None
        What ended the phase (``"experimenter"``, ``"time"``,
        ``"responses"``, ``"reinforcers"``, or a word of the writer's
        own). ``None`` for ``enter`` markers and where the log does not
        say.
    position : int or None
        Number of :attr:`SessionLog.raw_records` before the marker in the
        file. Set by :func:`read_log`; not part of equality.
    """

    kind: str
    timestamp: float
    label: str
    context: dict[str, str]
    ended_by: str | None = None
    position: int | None = field(default=None, compare=False)


@dataclass(frozen=True)
class SessionLog:
    """All records read from an OKL v1 session log.

    Attributes
    ----------
    meta:
        The parsed header. Always present in OKL v1.
    events:
        Every :class:`~session_recorder.SessionEvent` in emission
        order. Records of extension types (declared in the codebook but
        not canonical) are not included.
    raw_records:
        Every body record (excluding phase markers and unknown skipped
        records) as a :class:`~session_recorder.format.ParsedRecord`,
        in emission order, including extension types.
    phase_markers:
        Every ``phase_enter`` / ``phase_exit`` record in emission
        order.
    unknown_types:
        Set of event types that were encountered but not declared in
        the codebook, and skipped.
    """

    meta: SessionMeta
    events: list[SessionEvent]
    raw_records: list[ParsedRecord]
    phase_markers: list[PhaseMarker]
    unknown_types: frozenset[str] = field(default_factory=frozenset)


def iter_records(
    path: str | Path,
    *,
    on_unknown: OnUnknown = "error",
) -> Iterator[ParsedRecord]:
    """Yield :class:`ParsedRecord` instances for every body line.

    The header is consumed transparently; consumers that need it should
    call :func:`read_log` instead.

    Lines whose type is not declared in the file's own codebook are
    handled per ``on_unknown``:

    - ``"error"`` (default): raise :class:`KeyError`.
    - ``"warn"``: emit a :class:`UserWarning` once per type and skip the
      record.
    - ``"skip"``: silently skip.

    A path that does not exist raises :class:`FileNotFoundError` when the
    first record is requested. A zero-byte or whitespace-only file yields
    no records.

    Rust source (iter_records): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/reader.rs#L223
    Rust source (Records): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/reader.rs#L236
    """
    _check_on_unknown(on_unknown)
    records = _core.Records(Path(path), on_unknown != "error")
    _warn_unknown_keys(records.unknown_keys(), stacklevel=3)
    if on_unknown != "warn":
        yield from records
        return
    warned: set[str] = set()
    while True:
        record = next(records, None)
        for type_name in sorted(records.unknown_types() - warned):
            warned.add(type_name)
            _warn_unknown_type(type_name)
        if record is None:
            return
        yield record


def read_log(
    path: str | Path,
    *,
    on_unknown: OnUnknown = "error",
) -> SessionLog:
    """Read an entire OKL v1 session log into a :class:`SessionLog`.

    A path that does not exist raises :class:`FileNotFoundError`. A
    zero-byte or whitespace-only file reads as a log with no events.
    Lines of an undeclared type are handled per ``on_unknown``, as in
    :func:`iter_records`.

    Rust source (read_log): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/reader.rs#L85
    Rust source (read_str): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/reader.rs#L106
    """
    _check_on_unknown(on_unknown)
    log, unknown_keys = _core.read_log(Path(path), on_unknown != "error")
    _warn_unknown_keys(unknown_keys, stacklevel=3)
    if on_unknown == "warn":
        for type_name in sorted(log.unknown_types):
            _warn_unknown_type(type_name)
    return log


def _check_on_unknown(on_unknown: str) -> None:
    if on_unknown not in ("warn", "skip", "error"):
        raise ValueError(f"on_unknown must be 'warn'|'skip'|'error', got {on_unknown!r}")


def _warn_unknown_type(type_name: str) -> None:
    warnings.warn(
        f"OKL v1 reader: skipping unknown event type {type_name!r}",
        UserWarning,
        stacklevel=3,
    )


__all__ = [
    "OnUnknown",
    "PhaseMarker",
    "SessionLog",
    "SessionMeta",
    "iter_records",
    "read_log",
]
