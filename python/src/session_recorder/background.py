"""An :class:`~session_recorder.OklSink` that does not wait for the disk.

``OklSink`` returns once the line is in the file. On a busy disk that takes
up to seconds, and a program that reads responses and delivers reinforcers
in the same thread is late by as much. :class:`BackgroundOklSink` hands the
lines to a thread of its own instead.
"""

from __future__ import annotations

import atexit
from collections.abc import Callable
from pathlib import Path
from types import TracebackType

from . import _core
from .sink import OklSink


class BackgroundOklSink(OklSink):
    """Write the same file as :class:`OklSink`, from a thread of its own.

    No method waits for a write. A line is in the file shortly after the
    call, or after the disk takes writes again; a process that is killed
    loses the lines that were still waiting, which ``OklSink`` does not.

    When writing fails (a full disk, a volume that is gone), the lines are
    kept and written later, in order, and the caller is not interrupted.
    :meth:`close` must be called at the end: it waits for the last line and
    raises if some could not be written. The sink is a context manager that
    does so. A program that ends without it closes the sink on its way out,
    unless it is killed.

    Parameters
    ----------
    output_path:
        As in :class:`OklSink`. A path that cannot be opened is refused by
        :meth:`write_header`, in the caller's thread.
    on_failure:
        Called with the error when writing begins to fail.
    on_recovery:
        Called when everything that was kept has been written after that.
    retry_interval:
        Seconds between two attempts while writing fails.
    give_up_after:
        Seconds for which :meth:`close` goes on trying while writing fails.
        A write that does not return is waited for without a limit.

    Both callbacks run in the writing thread; what they raise is ignored.

    Rust source (BackgroundOklSink): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/background.rs#L54
    Rust source (write_lines): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/background.rs#L474
    """

    def __init__(
        self,
        output_path: str | Path,
        *,
        on_failure: Callable[[Exception], None] | None = None,
        on_recovery: Callable[[], None] | None = None,
        retry_interval: float = 1.0,
        give_up_after: float = 5.0,
    ) -> None:
        # Not the constructor of OklSink, which makes a sink of the other kind.
        self.output_path = Path(output_path)
        self._sink = _core.Sink.background(
            self.output_path, on_failure, on_recovery, retry_interval, give_up_after
        )
        atexit.register(self.close)

    def __enter__(self) -> BackgroundOklSink:
        return self

    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc: BaseException | None,
        tb: TracebackType | None,
    ) -> None:
        self.close()

    def close(self) -> None:
        """Wait until every line is in the file; nothing is taken afterwards.

        Raises :class:`OSError` with the number of lines that could not be
        written, once. They are still in :attr:`lines`.

        Rust source (BackgroundOklSink::close): https://github.com/OperantKit/session-recorder-rs/blob/deae997018e090b7f14bb4015b0ad46225f751f9/src/background.rs#L309
        """
        self._sink.close()
        atexit.unregister(self.close)
