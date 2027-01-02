"""The Rust crate ``session-recorder``.

``session_recorder`` wraps this module; a program uses that. Each entry links to
what it calls in the crate.
"""

from collections.abc import Callable, Iterable, Mapping
from pathlib import Path
from typing import Any, Final, Self, final

from .events import SessionEvent, SessionMeta
from .format import Field, ParsedHeader, ParsedRecord
from .medpc.parse import MedPcSession
from .medpc.to_okl import Converted
from .reader import SessionLog

__all__ = [
    "ABSENT",
    "APPARATUS_DISCONNECTED",
    "APPARATUS_RECONNECTED",
    "APPARATUS_RESUMED",
    "COMPONENT_CHANGE",
    "HEADER_TERMINATOR",
    "HEAD_ENTRY",
    "HEAD_EXIT",
    "MAGIC",
    "PHASE_ENTER",
    "PHASE_EXIT",
    "REINFORCER_END",
    "REINFORCER_START",
    "REINFORCER_UNDELIVERED",
    "RESPONSE",
    "Records",
    "STATE_CHANGE",
    "STIMULUS_OFF",
    "STIMULUS_ON",
    "SYNC_PULSE",
    "Sink",
    "apparatus_codebook",
    "canonical_codebook",
    "convert_medpc",
    "decode_str",
    "encode_event",
    "encode_header",
    "encode_phase_enter",
    "encode_phase_exit",
    "encode_record",
    "encode_stimulus_off",
    "encode_stimulus_on",
    "encode_str",
    "guess_protocol",
    "materialise",
    "medpc_codebook",
    "medpc_to_okl",
    "parse_event_line",
    "parse_header",
    "phase_sections",
    "protocol_names",
    "provenance",
    "read_log",
    "read_medpc",
    "read_provenance",
    "schedule_sections",
    "split_code",
    "sync_pulse_codebook",
]

MAGIC: Final[str]
"""
Rust source (MAGIC): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L11
"""
HEADER_TERMINATOR: Final[str]
"""
Rust source (HEADER_TERMINATOR): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L13
"""
ABSENT: Final[str]
"""
Rust source (ABSENT): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L15
"""
RESPONSE: Final[str]
"""
Rust source (RESPONSE): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L18
"""
REINFORCER_START: Final[str]
"""
Rust source (REINFORCER_START): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L20
"""
REINFORCER_END: Final[str]
"""
Rust source (REINFORCER_END): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L22
"""
STATE_CHANGE: Final[str]
"""
Rust source (STATE_CHANGE): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L24
"""
COMPONENT_CHANGE: Final[str]
"""
Rust source (COMPONENT_CHANGE): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L26
"""
PHASE_ENTER: Final[str]
"""
Rust source (PHASE_ENTER): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L28
"""
PHASE_EXIT: Final[str]
"""
Rust source (PHASE_EXIT): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L30
"""
STIMULUS_ON: Final[str]
"""
Rust source (STIMULUS_ON): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L32
"""
STIMULUS_OFF: Final[str]
"""
Rust source (STIMULUS_OFF): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L34
"""
APPARATUS_DISCONNECTED: Final[str]
"""
Rust source (APPARATUS_DISCONNECTED): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L39
"""
APPARATUS_RECONNECTED: Final[str]
"""
Rust source (APPARATUS_RECONNECTED): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L41
"""
APPARATUS_RESUMED: Final[str]
"""
Rust source (APPARATUS_RESUMED): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L44
"""
REINFORCER_UNDELIVERED: Final[str]
"""
Rust source (REINFORCER_UNDELIVERED): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L46
"""
SYNC_PULSE: Final[str]
"""
Rust source (SYNC_PULSE): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L48
"""
HEAD_ENTRY: Final[str]
"""
Rust source (HEAD_ENTRY): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L15
"""
HEAD_EXIT: Final[str]
"""
Rust source (HEAD_EXIT): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L17
"""

def canonical_codebook() -> dict[str, tuple[Field, ...]]:
    """The nine canonical event types and their columns.

    Rust source (canonical_codebook): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L168
    """

def apparatus_codebook() -> dict[str, tuple[Field, ...]]:
    """The canonical types and those about the port to the apparatus.

    Rust source (apparatus_codebook): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L174
    """

def sync_pulse_codebook() -> dict[str, tuple[Field, ...]]:
    """The canonical types and the sync pulse.

    Rust source (sync_pulse_codebook): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L191
    """

def encode_str(value: str) -> str:
    """Escape a string for a column.

    Rust source (encode_str): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L373
    """

def decode_str(token: str) -> str:
    """Undo :func:`encode_str`.

    Rust source (decode_str): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L391
    """

def encode_header(meta: SessionMeta, codebook: dict[str, tuple[Field, ...]] | None) -> str:
    """The header as text; without a codebook, with the canonical one.

    Rust source (write_header): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L484
    """

def parse_header(lines: Iterable[str]) -> tuple[ParsedHeader, int, list[str]]:
    """The header, the number of its lines, and its unknown keys.

    Rust source (parse_header): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L659
    """

def encode_record(
    timestamp: float,
    type_name: str,
    args: dict[str, Any],
    codebook: Mapping[str, tuple[Field, ...]] | None,
) -> str:
    """One line of a type that ``codebook``, or else the canonical one, declares.

    Rust source (encode_record): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L830
    """

def encode_event(event: SessionEvent) -> str:
    """One line for an event.

    Rust source (encode_event): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L862
    """

def encode_phase_enter(timestamp: float, label: str, context: dict[str, Any] | None) -> str:
    """The line that starts a phase.

    Rust source (encode_phase_enter): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L913
    """

def encode_phase_exit(timestamp: float, label: str, ended_by: str | None) -> str:
    """The line that ends a phase.

    Rust source (encode_phase_exit_ended_by): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L936
    """

def encode_stimulus_on(timestamp: float, stimulus: str) -> str:
    """The line for the onset of a stimulus.

    Rust source (encode_stimulus_on): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L946
    """

def encode_stimulus_off(timestamp: float, stimulus: str) -> str:
    """The line for the offset of a stimulus.

    Rust source (encode_stimulus_off): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L955
    """

def parse_event_line(line: str, codebook: Mapping[str, tuple[Field, ...]]) -> ParsedRecord:
    """Read one line.

    Rust source (parse_event_line): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L1019
    """

def materialise(record: ParsedRecord) -> SessionEvent:
    """The event that a record stands for.

    Rust source (materialise): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L1055
    """

def read_log(path: Path, skip_unknown: bool) -> tuple[SessionLog, list[str]]:
    """A whole log, and the unknown keys of its header.

    Rust source (read_log): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/reader.rs#L85
    """

@final
class Records:
    """The records of a log, each read when it is asked for.

    Rust source (Records): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/reader.rs#L236
    """

    def __new__(cls, path: Path, skip_unknown: bool) -> Self: ...
    def __iter__(self) -> Self: ...
    def __next__(self) -> ParsedRecord: ...
    def unknown_keys(self) -> list[str]:
        """The unknown keys of the header."""
    def unknown_types(self) -> set[str]:
        """The types of the lines skipped so far."""

def schedule_sections(
    log: SessionLog,
) -> list[tuple[int | None, int | None, tuple[int, int], tuple[int, int]]]:
    """For each section, indices in ``log``: the records that start and end it, and
    the first and the one after the last of its events and of its records.

    Rust source (schedule_sections): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sections.rs#L69
    """

def phase_sections(
    log: SessionLog,
) -> list[tuple[int, int | None, bool | None, tuple[int, int], tuple[int, int]]]:
    """For each phase, indices in ``log``: the markers that start and end it, whether
    a schedule was in effect, and its events and records as in
    :func:`schedule_sections`.

    Rust source (phase_sections): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sections.rs#L108
    """

def provenance(
    versions: list[tuple[str, str]], seed: int | None, schedule_seed: int | None
) -> dict[str, str | int]:
    """The entries for the metadata of a header.

    Rust source (Provenance::to_metadata): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/events.rs#L227
    """

def read_provenance(
    metadata: dict[str, Any],
) -> tuple[list[tuple[str, str]], int | None, int | None]:
    """The versions and the two seeds that the metadata of a log states.

    Rust source (Provenance::from_metadata): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/events.rs#L247
    """

def medpc_codebook() -> dict[str, tuple[Field, ...]]:
    """The canonical types and the entries into the food cup.

    Rust source (medpc_codebook): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L21
    """

def split_code(token: str) -> tuple[int, str]:
    """The number and the event code of a value.

    Rust source (split_code): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/parse.rs#L169
    """

def read_medpc(source: Path) -> list[MedPcSession]:
    """The sessions of a MED-PC data file.

    Rust source (read_medpc): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/parse.rs#L184
    """

def protocol_names() -> list[str]:
    """The names of the built-in protocols.

    Rust source (PROTOCOLS): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L110
    """

def guess_protocol(session: MedPcSession) -> str | None:
    """The built-in protocol for the MSN name of a session.

    Rust source (guess_protocol): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L137
    """

def convert_medpc(name: str, session: MedPcSession) -> Converted:
    """What the built-in protocol ``name`` makes of a session.

    Rust source (Protocol::named): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L91
    """

def medpc_to_okl(
    session: MedPcSession,
    out_path: Path,
    name: str,
    convert: Callable[[MedPcSession], Converted],
) -> Converted:
    """Write what ``convert`` makes of a session, and return that.

    Rust source (medpc_to_okl): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L573
    """

@final
class Sink:
    """The sink behind :class:`session_recorder.OklSink` or
    :class:`session_recorder.BackgroundOklSink`."""

    @staticmethod
    def file(path: Path) -> Sink:
        """A sink that writes each line before the call returns.

        Rust source (OklSink): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L445
        """
    @staticmethod
    def background(
        path: Path,
        on_failure: Callable[[Exception], None] | None,
        on_recovery: Callable[[], None] | None,
        retry_interval: float,
        give_up_after: float,
    ) -> Sink:
        """A sink that writes from a thread of its own.

        Rust source (BackgroundOklSink): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/background.rs#L54
        """
    def lines(self) -> list[str]:
        """The lines written so far."""
    def write_header(self, meta: SessionMeta, codebook: dict[str, tuple[Field, ...]] | None) -> None:
        """
        Rust source (OklWriter::write_header_with_codebook): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L48
        """
    def emit(self, event: SessionEvent) -> None:
        """
        Rust source (OklWriter::emit): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L287
        """
    def write_phase_enter(
        self, timestamp: float, label: str, context: dict[str, Any] | None
    ) -> None:
        """
        Rust source (OklWriter::write_phase_enter): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L67
        """
    def write_phase_exit(self, timestamp: float, label: str, ended_by: str | None) -> None:
        """
        Rust source (OklWriter::write_phase_exit_ended_by): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L83
        """
    def write_stimulus_on(self, timestamp: float, stimulus: str) -> None:
        """
        Rust source (OklWriter::write_stimulus_on): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L95
        """
    def write_stimulus_off(self, timestamp: float, stimulus: str) -> None:
        """
        Rust source (OklWriter::write_stimulus_off): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L100
        """
    def write_custom(self, timestamp: float, type_name: str, args: dict[str, Any]) -> None:
        """
        Rust source (OklWriter::write_custom): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L132
        """
    def write_apparatus_disconnected(
        self,
        timestamp: float,
        operation: str,
        host_time: float,
        device_time: float | None,
        cause: str,
        connection: str,
    ) -> None:
        """
        Rust source (OklWriter::write_apparatus_disconnected): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L153
        """
    def write_apparatus_reconnected(
        self, timestamp: float, connection: str, host_time: float, outage: float
    ) -> None:
        """
        Rust source (OklWriter::write_apparatus_reconnected): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L174
        """
    def write_apparatus_resumed(
        self,
        timestamp: float,
        device_time: float,
        device_restarted: bool | None,
        lost_lines: int | None,
    ) -> None:
        """
        Rust source (OklWriter::write_apparatus_resumed): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L192
        """
    def write_reinforcer_undelivered(
        self, timestamp: float, id: int, operandum: int | None, reason: str
    ) -> None:
        """
        Rust source (OklWriter::write_reinforcer_undelivered): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L213
        """
    def close(self) -> None:
        """
        Rust source (BackgroundOklSink::close): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/background.rs#L309
        """
