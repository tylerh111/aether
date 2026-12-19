"""Type stubs for the native ``aether._aether`` extension module."""

from collections.abc import Iterable
from os import PathLike
from typing import Any, ClassVar, Final, Literal, Protocol, Sequence, final

__all__ = [
    "ITEM_TYPES",
    "AetherError",
    "Flowgraph",
    "Ports",
    "Report",
    "WorkStatus",
    "catalog_json",
    "version",
]

ITEM_TYPES: Final[list[str]]
"""Every port type name a Python block can declare:
``f32``, ``i32``, ``f64``, ``bool``, ``string``, ``bytes``, and ``object``."""

_ItemTypeName = Literal["f32", "i32", "f64", "bool", "string", "str", "bytes", "object"]
_SpecFormat = Literal["json", "toml", "xml"]
_ParamValue = str | int | float | bool | PathLike[str] | Sequence[str | int | float]

class AetherError(Exception):
    """Raised when a spec or block fails to load, or a connection is refused."""

@final
class WorkStatus:
    """What a block's ``work()`` returns."""

    OK: ClassVar[WorkStatus]
    """Consumed or produced something, and may have more to do."""
    IDLE: ClassVar[WorkStatus]
    """Nothing to do right now (for example, an open but empty input)."""
    DONE: ClassVar[WorkStatus]
    """Finished for good. ``work()`` won't be called again."""

    def __int__(self) -> int: ...

@final
class Report:
    """What a block says about itself after a run."""

    summary: str
    """A short summary, such as ``"20 items"``."""
    series: list[float]
    """Numbers worth plotting, oldest first. Often empty."""

    def __new__(cls, summary: str, series: Sequence[float] = ...) -> Report: ...
    def __eq__(self, other: object, /) -> bool: ...

@final
class Ports:
    """The data and message ports of one Python block, passed to its
    ``work()`` and ``handle_messages()``. Port indices default to 0."""

    @property
    def num_inputs(self) -> int: ...
    @property
    def num_outputs(self) -> int: ...
    @property
    def num_message_inputs(self) -> int: ...
    @property
    def num_message_outputs(self) -> int: ...
    def pop(self, port: int = 0) -> Any | None:
        """Remove and return the oldest item on input ``port``, or ``None``."""
    def pop_all(self, port: int = 0) -> list[Any]:
        """Remove and return every waiting item on input ``port``."""
    def input_len(self, port: int = 0) -> int:
        """How many items are waiting on input ``port``."""
    def is_closed(self, port: int = 0) -> bool:
        """Whether every output feeding input ``port`` has closed."""
    def inputs_done(self) -> bool:
        """Whether every input is closed and empty (true with no inputs)."""
    def push(self, value: Any, port: int = 0) -> None:
        """Send ``value`` to output ``port``. It must match the port's type."""
    def push_all(self, values: Iterable[Any], port: int = 0) -> int:
        """Push every value of ``values`` to output ``port``; returns the count."""
    def close(self, port: int | None = None) -> None:
        """Close output ``port``, or every output if ``port`` is ``None``."""
    def recv(self, port: int = 0) -> Any | None:
        """Remove and return the oldest message on message input ``port``."""
    def recv_all(self, port: int = 0) -> list[Any]:
        """Remove and return every waiting message on message input ``port``."""
    def send(self, message: Any, port: int = 0) -> None:
        """Send ``message`` to every inbox connected to message output ``port``."""

class _BlockLike(Protocol):
    """What :meth:`Flowgraph.add` accepts as a Python block.

    ``inputs``, ``outputs``, ``message_inputs``, ``message_outputs``,
    ``message_buffer``, ``handle_messages``, and ``report`` are optional.
    """

    name: str
    def work(self, ports: Ports, /) -> WorkStatus: ...

_BlockRef = str | _BlockLike
"""A block given by name, or the Python block object itself."""

@final
class Flowgraph:
    """A flowgraph: blocks (built-in or written in Python), the connections
    between them, and a scheduler to run them."""

    def __init__(self) -> None: ...
    @staticmethod
    def from_spec(text: str, format: _SpecFormat = "json") -> Flowgraph:
        """Build a flowgraph from spec text. More blocks can be added after."""
    @staticmethod
    def from_spec_file(path: str | PathLike[str]) -> Flowgraph:
        """Build a flowgraph from a ``.json``, ``.toml``, or ``.xml`` spec file."""
    def add(
        self,
        block: str | _BlockLike,
        name: str | None = None,
        *,
        message_buffer: int | None = None,
        **params: _ParamValue,
    ) -> str:
        """Add a block and return its name.

        ``block`` is a catalog kind such as ``"scale"`` configured by keyword
        ``params``, or a Python block object. ``name`` defaults to the kind
        (made unique) or the object's ``name``.
        """
    def connect(self, src: _BlockRef, dst: _BlockRef, *, src_port: int = 0, dst_port: int = 0) -> None:
        """Connect data output ``src_port`` of ``src`` to input ``dst_port`` of ``dst``."""
    def connect_message(
        self, src: _BlockRef, dst: _BlockRef, *, src_port: int = 0, dst_port: int = 0
    ) -> None:
        """Connect message output ``src_port`` of ``src`` to message input ``dst_port`` of ``dst``."""
    def run(self) -> None:
        """Run until the flowgraph settles. Re-raises the first exception a
        Python block raised, with a note naming the block."""
    def report(self, name: _BlockRef) -> Report | None:
        """The report of one block, or ``None`` if it reports nothing."""
    def reports(self) -> list[tuple[str, Report]]:
        """Every block's report, in block order. Blocks without one are left out."""
    def ports(self, name: _BlockRef) -> dict[str, list[str]]:
        """The type names of a block's ``inputs``, ``outputs``,
        ``message_inputs``, and ``message_outputs``."""
    @property
    def blocks(self) -> list[str]:
        """Block names, in the order they were added (and run)."""
    @property
    def variables(self) -> dict[str, int | float | bool | str]:
        """The resolved variables of a flowgraph loaded from a spec."""
    def __contains__(self, name: str, /) -> bool: ...
    def __len__(self) -> int: ...

def version() -> str:
    """The Aether library version. Spec files must declare the same version."""

def catalog_json() -> str:
    """The block catalog as JSON text."""
