"""Split a log that has been read into the sections an analysis counts over.

A log may hold more than the session proper: a habituation period before
it, a post-session period after it. Responses in those periods are
ordinary ``response`` lines, so counting every response in the file mixes
them with the responses made under the schedule.

- :func:`schedule_sections` returns the stretches in which a schedule was
  in effect, as the OKL v1 codebook defines them ("Phases without a
  schedule"): from a change to ``RUNNING`` to the next change to
  ``FINISHED`` or ``IDLE``. Reinforcer delivery (``REINFORCING``) and a
  pause (``PAUSED``) lie inside the stretch.
- :func:`phase_sections` returns the stretches enclosed by
  ``phase_enter`` and ``phase_exit``.

Both split by the order of the lines, not by their times: where one phase
ends and the next begins, several lines carry the same time.
"""

from __future__ import annotations

from dataclasses import dataclass

from . import _core
from .events import SessionEvent
from .format import ParsedRecord
from .reader import SessionLog


@dataclass(frozen=True)
class ScheduleSection:
    """A stretch of a log in which a schedule was in effect.

    Attributes
    ----------
    start_time : float or None
        Time of the change to ``RUNNING``. ``None`` if the log records no
        ``state_change``, so that it does not say when the schedule started.
    end_time : float or None
        Time of the change to ``FINISHED`` or ``IDLE``. ``None`` if the
        log has no such line (yet).
    events : list[SessionEvent]
        The events of the stretch in file order, including the state
        changes that start and end it.
    raw_records : list[ParsedRecord]
        The same stretch of :attr:`SessionLog.raw_records`, which also
        holds stimulus presentations and extension types.
    """

    start_time: float | None
    end_time: float | None
    events: list[SessionEvent]
    raw_records: list[ParsedRecord]


@dataclass(frozen=True)
class PhaseSection:
    """A phase of a log and what was recorded in it.

    Attributes
    ----------
    label : str
    start_time : float
        Time of the ``phase_enter`` line.
    end_time : float or None
        Time of the ``phase_exit`` line. ``None`` if the phase was not
        closed; it then runs to the end of the log.
    ended_by : str or None
        As in :attr:`PhaseMarker.ended_by`.
    context : dict[str, str]
        As in :attr:`PhaseMarker.context`.
    has_schedule : bool or None
        Whether a schedule was in effect during any part of the phase.
        ``None`` if the log records no ``state_change``, so that it does
        not say.
    events : list[SessionEvent]
        The events of the phase in file order.
    raw_records : list[ParsedRecord]
        The same stretch of :attr:`SessionLog.raw_records`.
    """

    label: str
    start_time: float
    end_time: float | None
    ended_by: str | None
    context: dict[str, str]
    has_schedule: bool | None
    events: list[SessionEvent]
    raw_records: list[ParsedRecord]


def schedule_sections(log: SessionLog) -> list[ScheduleSection]:
    """Return the stretches of ``log`` in which a schedule was in effect, in file order.

    - Each run from ``RUNNING`` to ``FINISHED`` or ``IDLE`` is one section.
      A log may hold several (for example one per phase). Compute
      inter-response times and post-reinforcement pauses within a section,
      not across two.
    - A session that has not finished (a log being written, or one cut
      short) gives a last section with ``end_time=None``.
    - A log without any ``state_change`` line does not say when a schedule
      was in effect. The whole log is returned as one section with
      ``start_time=None`` and ``end_time=None``. This includes a log being
      written whose session has not started yet.
    - A log with ``state_change`` lines but no change to ``RUNNING`` gives
      an empty list.

    ``log`` must come from :func:`read_log`; :class:`ValueError` otherwise.

    Rust source (schedule_sections): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sections.rs#L69
    """
    return [
        ScheduleSection(
            start_time=None if start is None else log.raw_records[start].timestamp,
            end_time=None if end is None else log.raw_records[end].timestamp,
            events=log.events[slice(*events)],
            raw_records=log.raw_records[slice(*records)],
        )
        for start, end, events, records in _core.schedule_sections(log)
    ]


def phase_sections(log: SessionLog) -> list[PhaseSection]:
    """Return the phases of ``log`` in the order they were entered.

    - A ``phase_exit`` closes the most recent open ``phase_enter`` of the
      same label. Phases may therefore overlap, and an event then belongs
      to each phase that encloses it.
    - A phase that is not closed runs to the end of the log, with
      ``end_time=None``, even if another phase is entered after it.
    - A ``phase_exit`` that closes nothing gives no section.
    - Events outside every phase are in no section. A log without phase
      lines gives an empty list.

    ``log`` must come from :func:`read_log`; :class:`ValueError` otherwise.

    Rust source (phase_sections): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/sections.rs#L108
    """
    sections: list[PhaseSection] = []
    for start, end, has_schedule, events, records in _core.phase_sections(log):
        enter_marker = log.phase_markers[start]
        exit_marker = None if end is None else log.phase_markers[end]
        sections.append(
            PhaseSection(
                label=enter_marker.label,
                start_time=enter_marker.timestamp,
                end_time=None if exit_marker is None else exit_marker.timestamp,
                ended_by=None if exit_marker is None else exit_marker.ended_by,
                context=dict(enter_marker.context),
                has_schedule=has_schedule,
                events=log.events[slice(*events)],
                raw_records=log.raw_records[slice(*records)],
            )
        )
    return sections


__all__ = ["PhaseSection", "ScheduleSection", "phase_sections", "schedule_sections"]
