"""OKL v1 (OperantKitLog v1) wire format.

OKL v1 is a plain UTF-8 text format with the ``.txt`` extension. The
file consists of three parts:

1. Magic line: ``# OKL v1``
2. Header block: ``#`` prefixed lines carrying session metadata and an
   event codebook, terminated by a single ``# ---`` line.
3. Body: one TAB separated event line per record.
   ``timestamp<TAB>type<TAB>...payload-cols``

Newlines are LF (writer) but the reader also accepts CRLF (it strips
trailing ``\\r`` before parsing).

The codebook in the header declares, for every event type the file
contains, the names and types of the positional payload columns. This
makes the file *self describing*: a reader that has never heard of a
given event type can still (a) tell how many columns to consume per
line and (b) know what each column means.

Field types supported in the codebook:

- ``int``     — base 10 signed integer
- ``float``   — fixed or scientific notation real
- ``str``     — TSV escaped string
- ``bool``    — ``true`` / ``false``

Any field name may be suffixed ``?`` to mark it optional. An optional
value that is absent is written as a single ``-``.

Strings are TSV escaped: ``\\``, ``\\t``, ``\\n``, ``\\r``. The literal
single-character value ``-`` is escaped as ``\\-`` so it cannot be
confused with the absent marker.

The Rust crate ``session-recorder`` writes and reads the format; the functions
here hand the values to it. Integers have at most 64 bits.
"""

from __future__ import annotations

import warnings
from collections.abc import Iterable
from dataclasses import dataclass
from datetime import datetime
from typing import Any, Final

from . import _core
from .events import SessionEvent, SessionMeta

MAGIC: Final = _core.MAGIC
HEADER_TERMINATOR: Final = _core.HEADER_TERMINATOR
ABSENT: Final = _core.ABSENT

EVENT_TYPE_RESPONSE: Final = _core.RESPONSE
EVENT_TYPE_REINFORCER_START: Final = _core.REINFORCER_START
EVENT_TYPE_REINFORCER_END: Final = _core.REINFORCER_END
EVENT_TYPE_STATE_CHANGE: Final = _core.STATE_CHANGE
EVENT_TYPE_COMPONENT_CHANGE: Final = _core.COMPONENT_CHANGE
EVENT_TYPE_PHASE_ENTER: Final = _core.PHASE_ENTER
EVENT_TYPE_PHASE_EXIT: Final = _core.PHASE_EXIT

EVENT_TYPE_STIMULUS_ON: Final = _core.STIMULUS_ON
EVENT_TYPE_STIMULUS_OFF: Final = _core.STIMULUS_OFF

# Extension types (not canonical), about the port to the apparatus. A file
# that can contain them declares them.
EVENT_TYPE_APPARATUS_DISCONNECTED: Final = _core.APPARATUS_DISCONNECTED
EVENT_TYPE_APPARATUS_RECONNECTED: Final = _core.APPARATUS_RECONNECTED
EVENT_TYPE_APPARATUS_RESUMED: Final = _core.APPARATUS_RESUMED
EVENT_TYPE_REINFORCER_UNDELIVERED: Final = _core.REINFORCER_UNDELIVERED

# Extension type (not canonical): a pulse sent to other recording devices.
EVENT_TYPE_SYNC_PULSE: Final = _core.SYNC_PULSE

PHASE_RECORD_TYPES: Final = frozenset({EVENT_TYPE_PHASE_ENTER, EVENT_TYPE_PHASE_EXIT})
# Stimulus presentations name no theory's role; they have no
# SessionEvent counterpart and stay in ``SessionLog.raw_records``.
STIMULUS_RECORD_TYPES: Final = frozenset({EVENT_TYPE_STIMULUS_ON, EVENT_TYPE_STIMULUS_OFF})


@dataclass(frozen=True)
class Field:
    """One positional column declaration in the codebook."""

    name: str
    ty: str  # "int" | "float" | "str" | "bool"
    optional: bool


CANONICAL_CODEBOOK: Final[dict[str, tuple[Field, ...]]] = _core.canonical_codebook()
"""The nine canonical event types and their columns.

Rust source (CANONICAL): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L116
"""

APPARATUS_CODEBOOK: Final[dict[str, tuple[Field, ...]]] = _core.apparatus_codebook()
"""The codebook of a log written from an apparatus on a port: the canonical
types plus those that say when the port was gone and what was lost by it.

- ``apparatus_disconnected``: ``operation`` is what failed, ``"read"`` or
  ``"write"``; ``host_time`` is on the host clock when the failure was seen;
  ``device_time`` is the last time stamped by the apparatus that reached the
  host; ``connection`` is ``"both"``, ``"responses"`` or ``"reinforcers"``.
- ``apparatus_reconnected``: ``outage`` is the seconds since the disconnect on
  the host clock.
- ``apparatus_resumed`` is known only once the apparatus has sent something, so
  it is not a part of ``apparatus_reconnected``, which is written when the port
  is back.
- ``reinforcer_undelivered``: ``id`` is that of the ``reinforcer_start``;
  ``reason`` is ``"disconnected"`` or ``"write_failed"``.

Rust source (APPARATUS): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L132
"""

SYNC_PULSE_CODEBOOK: Final[dict[str, tuple[Field, ...]]] = _core.sync_pulse_codebook()
"""The codebook of a log that says when sync pulses were sent to other recording
devices. Merge it with :data:`APPARATUS_CODEBOOK` to declare both.

``id`` is the number of the pulse, from 1, and ``device_time`` its onset on the
clock of the sender.

Rust source (PULSE): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L149
"""


# --------------------------------------------------------------------------- #
# TSV escape / unescape
# --------------------------------------------------------------------------- #


def encode_str(value: str) -> str:
    """Escape a string for use as a TSV column.

    Rust source (encode_str): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L373
    """
    return _core.encode_str(value)


def decode_str(token: str) -> str:
    """Inverse of :func:`encode_str`. Unknown ``\\X`` escapes pass through.

    Rust source (decode_str): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L391
    """
    return _core.decode_str(token)


# --------------------------------------------------------------------------- #
# Header
# --------------------------------------------------------------------------- #


def write_header(
    file: Any,
    *,
    session_name: str,
    clock_type: str,
    session_start: float,
    subject_id: str | None = None,
    replication_index: int | None = None,
    experiment_name: str | None = None,
    protocol_id: str | None = None,
    task_file_hash: str | None = None,
    wall_clock_start: datetime | None = None,
    notes: list[str] | None = None,
    metadata: dict[str, Any] | None = None,
    codebook: dict[str, tuple[Field, ...]] | None = None,
) -> None:
    """Write the OKL v1 magic + header block + terminator.

    Parameters
    ----------
    file:
        Anything with a ``write(str)`` method.
    session_name, clock_type, session_start:
        Required producer-supplied identity.
    subject_id, replication_index, experiment_name, protocol_id, task_file_hash:
        Optional :class:`session_recorder.SessionMeta` fields. Each is
        emitted as a top-level ``# key = value`` line when not ``None``.
    wall_clock_start:
        Optional timezone-aware datetime; serialised as an ISO 8601
        basic-string.
    notes:
        Optional list of free-form post-hoc annotations. Each item is
        emitted as one ``#   "<note>"`` line under a ``# notes:`` block.
    metadata:
        Optional flat dict of free-form key/value pairs (str/int/float/bool).
    codebook:
        Optional override of the event codebook. Defaults to
        :data:`CANONICAL_CODEBOOK`.

    Rust source (write_header): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L484
    """
    meta = SessionMeta(
        timestamp=session_start,
        clock_type=clock_type,
        session_name=session_name,
        subject_id=subject_id,
        replication_index=replication_index,
        experiment_name=experiment_name,
        protocol_id=protocol_id,
        task_file_hash=task_file_hash,
        wall_clock_start=wall_clock_start,
        notes=list(notes or ()),
        metadata=dict(metadata or {}),
    )
    file.write(_core.encode_header(meta, dict(codebook or {})))


@dataclass(frozen=True)
class ParsedHeader:
    """Result of :func:`parse_header`.

    The fields mirror :class:`session_recorder.SessionMeta` so a
    consumer can do ``SessionMeta(**parsed.as_session_meta_kwargs())``
    or call :meth:`session_meta` directly.
    """

    session_name: str
    clock_type: str
    session_start: float
    subject_id: str | None
    replication_index: int | None
    experiment_name: str | None
    protocol_id: str | None
    task_file_hash: str | None
    wall_clock_start: datetime | None
    notes: list[str]
    metadata: dict[str, Any]
    codebook: dict[str, tuple[Field, ...]]

    def session_meta(self) -> SessionMeta:
        """Build a :class:`session_recorder.SessionMeta` from the parsed
        header. Note that ``timestamp`` on ``SessionMeta`` corresponds
        to ``session_start`` here."""
        return SessionMeta(
            timestamp=self.session_start,
            clock_type=self.clock_type,
            session_name=self.session_name,
            subject_id=self.subject_id,
            replication_index=self.replication_index,
            experiment_name=self.experiment_name,
            protocol_id=self.protocol_id,
            task_file_hash=self.task_file_hash,
            wall_clock_start=self.wall_clock_start,
            notes=list(self.notes),
            metadata=dict(self.metadata),
        )


def parse_header(lines: Iterable[str]) -> tuple[ParsedHeader, int]:
    """Parse the magic + header block out of an iterable of lines.

    Returns a tuple of the :class:`ParsedHeader` and the **count of
    lines consumed** (including magic and terminator). The caller is
    expected to feed the remaining lines through :func:`parse_event_line`.

    Unknown top-level keys produce a :class:`UserWarning` (once per
    key) and the value is preserved under the same key inside
    ``metadata`` so the file still round-trips. Required keys missing
    raises :class:`ValueError`.

    Rust source (parse_header): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L659
    """
    header, consumed, unknown_keys = _core.parse_header(lines)
    _warn_unknown_keys(unknown_keys, stacklevel=3)
    return header, consumed


def _warn_unknown_keys(keys: Iterable[str], *, stacklevel: int) -> None:
    """Warn of header keys that the format does not define."""
    for key in keys:
        warnings.warn(
            f"OKL v1 header: unknown top-level key {key!r} "
            "(preserved under metadata; check for typos)",
            UserWarning,
            stacklevel=stacklevel,
        )


# --------------------------------------------------------------------------- #
# Event line: encode
# --------------------------------------------------------------------------- #


def encode_record(
    timestamp: float,
    type_name: str,
    args: dict[str, Any],
    codebook: dict[str, tuple[Field, ...]] | None = None,
) -> str:
    """Encode one body line of any type declared in ``codebook``
    (defaults to :data:`CANONICAL_CODEBOOK`). Use this for extension
    types that have no :class:`SessionEvent` counterpart.

    Rust source (encode_record): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L830
    """
    return _core.encode_record(timestamp, type_name, args, codebook or None)


def encode_event(event: SessionEvent) -> str:
    """Encode a :class:`SessionEvent` as a single OKL v1 body line
    (no trailing newline).

    Rust source (encode_event): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L862
    """
    return _core.encode_event(event)


def encode_phase_enter(
    *,
    timestamp: float,
    label: str,
    context: dict[str, Any] | None = None,
) -> str:
    """Encode the start of a phase (``phase_enter``).

    ``context`` may have ``name``, ``time``, ``location`` and ``cue``.

    Rust source (encode_phase_enter): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L913
    """
    return _core.encode_phase_enter(timestamp, label, context)


def encode_phase_exit(*, timestamp: float, label: str, ended_by: str | None = None) -> str:
    """Encode the end of a phase (``phase_exit``).

    ``ended_by`` is what ended it: ``"experimenter"``, ``"time"``,
    ``"responses"``, ``"reinforcers"``, or another word for a reason
    outside these. ``None`` leaves the column absent.

    Rust source (encode_phase_exit_ended_by): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L936
    """
    return _core.encode_phase_exit(timestamp, label, ended_by)


def encode_stimulus_on(*, timestamp: float, stimulus: str) -> str:
    """Encode the onset of a stimulus presentation (``stimulus_on``).

    Rust source (encode_stimulus_on): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L946
    """
    return _core.encode_stimulus_on(timestamp, stimulus)


def encode_stimulus_off(*, timestamp: float, stimulus: str) -> str:
    """Encode the offset of a stimulus presentation (``stimulus_off``).

    Rust source (encode_stimulus_off): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L955
    """
    return _core.encode_stimulus_off(timestamp, stimulus)


# --------------------------------------------------------------------------- #
# Event line: decode
# --------------------------------------------------------------------------- #


@dataclass(frozen=True)
class ParsedRecord:
    """Result of :func:`parse_event_line`. ``args`` is keyed by the
    codebook field name."""

    timestamp: float
    type: str
    args: dict[str, Any]


def parse_event_line(
    line: str, codebook: dict[str, tuple[Field, ...]]
) -> ParsedRecord:
    """Parse one body line according to ``codebook``.

    Raises :class:`KeyError` if the type is not in the codebook and
    :class:`ValueError` if the column count / types do not match.

    Rust source (parse_event_line): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L1019
    """
    return _core.parse_event_line(line, codebook)


def materialise(record: ParsedRecord) -> SessionEvent:
    """Build a :class:`SessionEvent` from a :class:`ParsedRecord` of one
    of the five canonical event types that have a :class:`SessionEvent`
    counterpart.

    Raises :class:`ValueError` for phase markers (use the dedicated
    accessor), stimulus presentations (read them from ``raw_records``)
    or unknown types.

    Rust source (materialise): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L1055
    """
    return _core.materialise(record)
