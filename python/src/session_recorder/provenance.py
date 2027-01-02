"""Header metadata that says which software and which seeds made a log.

The names are those of OperantKitLog ``spec/header.md`` section 5.1.
"""

from __future__ import annotations

import re
from collections.abc import Iterator, Mapping
from dataclasses import dataclass, field
from importlib import metadata as installed
from typing import Any

from . import _core

__all__ = ["Provenance", "installed_versions", "provenance", "read_provenance"]

_REQUIREMENT_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*")


@dataclass(frozen=True)
class Provenance:
    """What a log says about its origin. An absent fact is ``None`` or missing."""

    versions: dict[str, str] = field(default_factory=dict)
    seed: int | None = None
    schedule_seed: int | None = None


def installed_versions(*packages: str) -> dict[str, str | None]:
    """Return the versions of ``packages`` and of all that they require.

    The names are those of the distributions, in lower case with ``-``. The
    optional extras of a package are not followed: name the packages that they
    bring. One that is not installed has the version ``None``.
    """
    versions: dict[str, str | None] = {}
    pending = list(packages)
    while pending:
        name = re.sub(r"[-_.]+", "-", pending.pop()).lower()
        if name in versions:
            continue
        try:
            distribution = installed.distribution(name)
        except installed.PackageNotFoundError:
            versions[name] = None
            continue
        versions[name] = distribution.version
        pending.extend(_required(distribution))
    return dict(sorted(versions.items()))


def _required(distribution: installed.Distribution) -> Iterator[str]:
    for requirement in distribution.requires or ():
        match = _REQUIREMENT_NAME.match(requirement)
        if match and "extra ==" not in requirement:
            yield match.group()


def provenance(
    versions: Mapping[str, str | None] | None = None,
    *,
    seed: int | None = None,
    schedule_seed: int | None = None,
) -> dict[str, str | int]:
    """Return the ``metadata`` entries for the given versions and seeds.

    ``versions`` maps the name of a distribution to its version; a ``None``
    version (not installed) is left out. Pass a seed only when the session
    draws from it.

    Rust source (Provenance::to_metadata): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/events.rs#L227
    """
    known = [(name, v) for name, v in (versions or {}).items() if v is not None]
    return _core.provenance(known, seed, schedule_seed)


def read_provenance(metadata: Mapping[str, Any]) -> Provenance:
    """Return what the ``metadata`` of a log says.

    Nothing is filled in; a value of another type than the format gives
    counts as absent.

    Rust source (Provenance::from_metadata): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/events.rs#L247
    """
    versions, seed, schedule_seed = _core.read_provenance(dict(metadata))
    return Provenance(dict(versions), seed, schedule_seed)
