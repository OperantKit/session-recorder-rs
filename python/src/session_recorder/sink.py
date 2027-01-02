"""OKL v1 :class:`~session_recorder.EventSink` implementation.

:class:`OklSink` accepts :class:`~session_recorder.SessionEvent`
instances via :meth:`emit` and writes each as a single TSV body line in
the OKL v1 wire format (:mod:`session_recorder.format`). Nothing is
buffered: a line is in the file when the call returns, and stays there
if the program stops.

The header (magic line + session metadata + event codebook) must be
written exactly once via :meth:`write_header` *before* the first
``emit()``. Phase markers and stimulus presentations are emitted via
dedicated helpers since they are not :class:`SessionEvent` instances.
"""

from __future__ import annotations

from collections.abc import Mapping
from datetime import datetime
from pathlib import Path
from typing import Any

from . import _core
from .events import SessionEvent, SessionMeta
from .format import Field


class OklSink:
    """OKL v1 file sink.

    Implements the :class:`session_recorder.EventSink` Protocol: any
    caller that wants to fan out events to a file simply hands an
    :class:`OklSink` to the producer.

    Parameters
    ----------
    output_path:
        Destination ``.txt`` file. Parent directories are created on
        demand when the sink is constructed.

    Rust source (OklSink): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L445
    """

    def __init__(self, output_path: str | Path) -> None:
        self.output_path = Path(output_path)
        self._sink = _core.Sink.file(self.output_path)

    @property
    def lines(self) -> list[str]:
        """In-memory mirror of every line this sink wrote (no trailing
        newlines), in emission order. Returns a fresh copy."""
        return self._sink.lines()

    def write_header(
        self,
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
        """Write the OKL v1 magic + header + codebook + terminator.

        Must be called exactly once per file, before any
        :meth:`emit`-ted body line. Refuses to write into a file that
        already has any content on disk (the header MUST be at byte 0
        per the OKL v1 spec). The keyword-only fields mirror
        :class:`session_recorder.SessionMeta`; see also
        :meth:`write_header_from_meta` for a one-shot variant.

        ``codebook`` replaces :data:`CANONICAL_CODEBOOK` in the header;
        it must contain the canonical types. Pass
        :data:`APPARATUS_CODEBOOK` for a log that is to say when the port
        to the apparatus was gone (:meth:`write_apparatus_disconnected`
        and the three methods after it), and one that declares a type of
        your own to write its lines with :meth:`write_custom`.

        Rust source (OklWriter::write_header_with_codebook): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L48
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
        self._sink.write_header(meta, dict(codebook or {}))

    def write_header_from_meta(self, meta: SessionMeta) -> None:
        """Write the OKL v1 header from a :class:`SessionMeta` object."""
        self.write_header(
            session_name=meta.session_name,
            clock_type=meta.clock_type,
            session_start=meta.timestamp,
            subject_id=meta.subject_id,
            replication_index=meta.replication_index,
            experiment_name=meta.experiment_name,
            protocol_id=meta.protocol_id,
            task_file_hash=meta.task_file_hash,
            wall_clock_start=meta.wall_clock_start,
            notes=list(meta.notes) if meta.notes else None,
            metadata=dict(meta.metadata) if meta.metadata else None,
        )

    def emit(self, event: SessionEvent) -> None:
        """Serialise ``event`` and append it as one OKL v1 body line.

        Rust source (encode_event): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/format.rs#L862
        """
        self._sink.emit(event)

    def write_phase_enter(
        self,
        *,
        timestamp: float,
        label: str,
        context: dict[str, Any] | None = None,
    ) -> None:
        """Append a ``phase_enter`` body line.

        Rust source (OklWriter::write_phase_enter): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L67
        """
        self._sink.write_phase_enter(timestamp, label, context)

    def write_phase_exit(
        self, *, timestamp: float, label: str, ended_by: str | None = None
    ) -> None:
        """Append a ``phase_exit`` body line.

        ``ended_by`` is what ended the phase: ``"experimenter"`` (an
        operation by the person running the session), ``"time"``,
        ``"responses"`` or ``"reinforcers"`` (a duration or count set in
        advance was reached), or another word for a reason outside these.

        Rust source (OklWriter::write_phase_exit_ended_by): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L83
        """
        self._sink.write_phase_exit(timestamp, label, ended_by)

    def write_stimulus_on(self, *, timestamp: float, stimulus: str) -> None:
        """Append a ``stimulus_on`` body line (onset of a stimulus
        presentation, named without a theory's role).

        Rust source (OklWriter::write_stimulus_on): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L95
        """
        self._sink.write_stimulus_on(timestamp, stimulus)

    def write_stimulus_off(self, *, timestamp: float, stimulus: str) -> None:
        """Append a ``stimulus_off`` body line (offset of a stimulus
        presentation).

        Rust source (OklWriter::write_stimulus_off): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L100
        """
        self._sink.write_stimulus_off(timestamp, stimulus)

    def write_custom(self, *, timestamp: float, type: str, args: Mapping[str, Any]) -> None:
        """Append one body line of a type that is not canonical.

        ``type`` must be declared in the ``codebook`` given to
        :meth:`write_header`, and ``args`` holds its fields by name; an
        optional field may be left out. Raises :class:`ValueError` for a
        type the header does not declare, for a canonical type (those have
        :meth:`emit` and methods of their own) and for a name that is not a
        field of the type. Nothing is written then.

        Rust source (OklWriter::write_custom): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L132
        """
        self._sink.write_custom(timestamp, type, dict(args))

    def write_apparatus_disconnected(
        self,
        *,
        timestamp: float,
        operation: str,
        host_time: float,
        cause: str,
        connection: str,
        device_time: float | None = None,
    ) -> None:
        """Append an ``apparatus_disconnected`` body line: the port to the
        apparatus failed.

        ``timestamp`` is on the log's own clock. ``operation`` is what
        failed (``"read"`` or ``"write"``). ``host_time`` is the host clock
        when the failure was seen, and ``device_time`` the last time stamped
        by the apparatus that reached the host. ``connection`` says what the
        port carried: ``"responses"``, ``"reinforcers"`` or ``"both"``.

        This and the other lines about the port raise :class:`ValueError`
        unless the header was written with :data:`APPARATUS_CODEBOOK`.

        Rust source (OklWriter::write_apparatus_disconnected): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L153
        """
        self._sink.write_apparatus_disconnected(
            timestamp, operation, host_time, device_time, cause, connection
        )

    def write_apparatus_reconnected(
        self, *, timestamp: float, connection: str, host_time: float, outage: float
    ) -> None:
        """Append an ``apparatus_reconnected`` body line: the port that
        carried ``connection`` is open again, ``outage`` seconds of the host
        clock after its ``apparatus_disconnected``.

        Rust source (OklWriter::write_apparatus_reconnected): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L174
        """
        self._sink.write_apparatus_reconnected(timestamp, connection, host_time, outage)

    def write_apparatus_resumed(
        self,
        *,
        timestamp: float,
        device_time: float,
        device_restarted: bool | None = None,
        lost_lines: int | None = None,
    ) -> None:
        """Append an ``apparatus_resumed`` body line: the first thing the
        apparatus sent after a reconnection has arrived, stamped
        ``device_time`` by its clock. Leave out what is not known.

        Rust source (OklWriter::write_apparatus_resumed): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L192
        """
        self._sink.write_apparatus_resumed(
            timestamp, device_time, device_restarted, lost_lines
        )

    def write_reinforcer_undelivered(
        self, *, timestamp: float, id: int, reason: str, operandum: int | None = None
    ) -> None:
        """Append a ``reinforcer_undelivered`` body line: the command for the
        reinforcer whose ``reinforcer_start`` has this ``id`` did not go out.

        ``reason`` is ``"disconnected"`` when the port was already gone, and
        ``"write_failed"`` when sending the command is what failed, in which
        case it may still have reached the apparatus.

        Rust source (OklWriter::write_reinforcer_undelivered): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sink.rs#L213
        """
        self._sink.write_reinforcer_undelivered(timestamp, id, operandum, reason)
