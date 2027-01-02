"""Convert a :class:`MedPcSession` into an OKL v1 log.

MED-PC files carry no event semantics: what code ``.200`` or array
``B`` means is decided by the MSN program that wrote them. A
:class:`Protocol` supplies that meaning. Built-in protocols cover three
public datasets whose programs are published:

- ``bernardy-vdrl`` / ``bernardy-training`` — Bernardy (2025), nose-poke
  VDRL and VI training (array ``D`` / ``C``, 10 ms ticks).
- ``sosa-inh`` — Sosa et al. (2026), Pavlovian conditioned inhibition
  followed by DRL 10 s (array ``J``, 10 ms ticks).
- ``mccutcheon-prpr`` — McCutcheon (2022), FR / PR lever pressing
  (FORMAT 4, time stamps in seconds in ``B`` and ``D``).

Every source event becomes exactly one *primary* body line, or is
counted as unmapped. Lines the converter adds (session start/end that
the file does not record, phase and component boundaries) are
*synthesised* and counted separately, so that
``primary + unmapped == source`` can be checked against the file.
"""

from __future__ import annotations

from collections import Counter
from collections.abc import Callable
from dataclasses import dataclass
from functools import partial
from pathlib import Path
from typing import Any, Final

from .. import _core
from ..format import Field
from .parse import MedPcSession

EVENT_TYPE_HEAD_ENTRY: Final = _core.HEAD_ENTRY
EVENT_TYPE_HEAD_EXIT: Final = _core.HEAD_EXIT

MEDPC_CODEBOOK: Final[dict[str, tuple[Field, ...]]] = _core.medpc_codebook()
"""The canonical codebook with ``head_entry`` and ``head_exit``.

Rust source (medpc_codebook): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L21
"""


@dataclass(frozen=True)
class Row:
    """One OKL body line before encoding."""

    timestamp: float
    type: str
    args: dict[str, Any]
    synthesised: bool = False


@dataclass(frozen=True)
class Converted:
    """Rows and counts produced by a protocol for one session."""

    rows: list[Row]
    source_events: int
    unmapped: Counter[str]
    metadata: dict[str, str | int | float | bool]

    @property
    def primary(self) -> int:
        return sum(1 for r in self.rows if not r.synthesised)

    @property
    def synthesised(self) -> int:
        return sum(1 for r in self.rows if r.synthesised)


@dataclass(frozen=True)
class Protocol:
    """How to read one MSN program's output."""

    name: str
    convert: Callable[[MedPcSession], Converted]


PROTOCOLS: Final[dict[str, Protocol]] = {
    name: Protocol(name, partial(_core.convert_medpc, name)) for name in _core.protocol_names()
}
"""The protocols by name. Add one of your own to use its name in
:func:`medpc_to_okl`.

Rust source (bernardy_vdrl): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L255
Rust source (bernardy_training): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L286
Rust source (sosa_inh): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L320
Rust source (mccutcheon_prpr): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L397
"""


def guess_protocol(session: MedPcSession) -> str | None:
    """Return the built-in protocol name for an annotated session's MSN,
    or ``None``. FORMAT 4 files carry no MSN, so they always need an
    explicit protocol.

    Rust source (guess_protocol): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L137
    """
    return _core.guess_protocol(session)


def medpc_to_okl(
    session: MedPcSession,
    out_path: str | Path,
    protocol: str | None = None,
) -> Converted:
    """Write ``session`` as an OKL v1 log at ``out_path``.

    ``protocol`` names an entry of :data:`PROTOCOLS`; when omitted it is
    guessed from the MSN name (annotated files only). Returns the
    :class:`Converted` result so callers can check the event counts.

    Rust source (medpc_to_okl): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/medpc/to_okl.rs#L573
    """
    name = protocol or guess_protocol(session)
    if name is None:
        raise ValueError(
            f"{session.source}: cannot infer a protocol; pass one of {sorted(PROTOCOLS)}"
        )
    if name not in PROTOCOLS:
        raise ValueError(f"unknown protocol {name!r}; known: {sorted(PROTOCOLS)}")
    return _core.medpc_to_okl(session, Path(out_path), name, PROTOCOLS[name].convert)
