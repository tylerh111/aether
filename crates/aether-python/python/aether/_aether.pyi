"""Type stubs for the native ``aether._aether`` extension module."""

from collections.abc import Callable, Iterable
from os import PathLike
from typing import Any, ClassVar, Final, Literal, Protocol, Sequence, final

__all__ = [
    "ITEM_TYPES",
    "AetherError",
    "Edit",
    "Flowgraph",
    "Handle",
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
_Value = int | float | bool | str | list[int] | list[float]
"""A variable's or param's value, as Python gives it back. A ``usize``
is an ``int``, a ``path`` a ``str``, and an ``f32_list`` or ``i32_list``
a ``list``."""
_ValueIn = int | float | bool | str | PathLike[str] | Sequence[int] | Sequence[float]
"""A value as Python can pass it in: also any path-like object, and
tuples as well as lists. Converted to the param's or variable's type: an
``int`` works for an ``f32``, and text works for anything."""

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
    ``message_buffer``, ``handle_messages``, ``report``, and ``set_param``
    are optional.
    """

    name: str
    def work(self, ports: Ports, /) -> WorkStatus: ...

_BlockRef = str | _BlockLike
_FilterDict = dict[str, Any]
_Filters = str | _FilterDict | Sequence[str | _FilterDict]
_Policy = str | dict[str, Any]
"""A block given by name, or the Python block object itself."""

@final
class Handle:
    """Changes a running flowgraph, from any thread or from inside a block.

    Changes are queued and applied at the start of the scheduler's next
    round. Blocks are named as in :attr:`Flowgraph.blocks` (dotted paths
    for a spec). Get one from :meth:`Flowgraph.handle`.

    A *target* names anything that can be set: ``"block:param"`` for a
    live param (``"stage.amp:gain"`` in a scope instance), or a live
    variable's name."""

    def set(self, target: str, value: _ValueIn) -> None:
        """Queue a change to a target: :meth:`set_param` or :meth:`set_variable`.
        Raises ``ValueError`` for text that isn't a target."""
    def value(self, target: str) -> _Value | None:
        """A target's current value: what the block last accepted, not a
        change still queued. ``None`` for a param whose value isn't known yet;
        ``KeyError`` for an unknown block or variable."""
    def param(self, block: str, param: str) -> _Value | None:
        """The value a live param last took, or ``None`` if it isn't known
        (a block that doesn't declare its params, before the param is set)."""
    def set_param(self, block: str, param: str, value: _ValueIn) -> None:
        """Queue a change to a live param. Raises ``KeyError`` for an unknown
        block, and ``AetherError`` for a param that can't change or a bad value."""
    def set_variable(self, name: str, value: _ValueIn) -> None:
        """Set a live variable and queue a change to every param bound to it."""
    def variable(self, name: str) -> _Value | None:
        """The current value of a live variable, or ``None``."""
    def variables(self) -> dict[str, _Value]:
        """Every live variable and its current value."""
    def stop(self) -> None:
        """End the current run before its next round (or the next run at once)."""
    def subscribe(self, target: str, callback: Callable[[str, _Value], object]) -> int:
        """Call ``callback(target, value)`` after every change to a live param or
        live variable, once per change. Returns an id for :meth:`unsubscribe`.

        Callbacks run on the thread that runs the flowgraph, between rounds,
        after the change is applied (at once, for a change made directly on
        the :class:`Flowgraph`). Make changes from a callback through a
        :class:`Handle`, not the :class:`Flowgraph`, which is busy running.
        An exception is kept for :meth:`Flowgraph.take_control_errors`."""
    def unsubscribe(self, id: int) -> bool:
        """Stop a callback from :meth:`subscribe`. Returns whether it was
        still subscribed."""
    def on_finished(self, block: str, callback: Callable[[str], object]) -> int:
        """Call ``callback(block)`` each time a block finishes, between
        rounds, like :meth:`subscribe`'s callbacks. Changes it queues are
        applied before the next round, so it can replace a source that ran
        out. Returns an id for :meth:`unsubscribe`."""
    def edit(self) -> Edit:
        """An empty :class:`Edit`, to queue with :meth:`apply`."""
    def apply(self, edit: Edit) -> None:
        """Queue an edit, applied between rounds: all of it, or, if any
        change fails, none (the error goes to
        :meth:`Flowgraph.take_control_errors`)."""
    def add(self, kind: str, name: str, /, **params: _ParamValue) -> None:
        """Queue adding a block of catalog kind ``kind`` called ``name``.
        Raises ``AetherError`` at once for an unknown kind or a taken name."""
    def replace(self, block: str, kind: str, /, **params: _ParamValue) -> None:
        """Queue replacing a block with a new block of catalog kind ``kind``,
        which keeps its name and connections."""
    def remove(self, block: str) -> None:
        """Queue removing a block and its connections."""
    def connect(self, src: str, dst: str, *, src_port: int = 0, dst_port: int = 0) -> None:
        """Queue connecting a data output to an input."""
    def disconnect(self, src: str, dst: str, *, src_port: int = 0, dst_port: int = 0) -> None:
        """Queue disconnecting a data output from an input."""
    def connect_message(
        self, src: str, dst: str, *, src_port: int = 0, dst_port: int = 0
    ) -> None:
        """Queue connecting a message output to a message input."""
    def disconnect_message(
        self, src: str, dst: str, *, src_port: int = 0, dst_port: int = 0
    ) -> None:
        """Queue disconnecting a message output from a message input."""

@final
class Edit:
    """Changes to a flowgraph's shape, applied together or not at all, with
    :meth:`Flowgraph.apply` (now) or :meth:`Handle.apply` (while it runs).
    Blocks are named by name; a block the edit adds by the name it's added
    with. An edit can be applied once."""

    def add(self, kind: str, name: str, /, **params: _ParamValue) -> None:
        """Add a block of catalog kind ``kind`` called ``name``."""
    def replace(self, block: str, kind: str, /, **params: _ParamValue) -> None:
        """Replace a block with a new block of catalog kind ``kind``."""
    def remove(self, block: str) -> None:
        """Remove a block and its connections."""
    def connect(self, src: str, dst: str, *, src_port: int = 0, dst_port: int = 0) -> None: ...
    def disconnect(self, src: str, dst: str, *, src_port: int = 0, dst_port: int = 0) -> None: ...
    def connect_message(
        self, src: str, dst: str, *, src_port: int = 0, dst_port: int = 0
    ) -> None: ...
    def disconnect_message(
        self, src: str, dst: str, *, src_port: int = 0, dst_port: int = 0
    ) -> None: ...
    def __len__(self) -> int: ...

@final
class Flowgraph:
    """A flowgraph: blocks (built-in or written in Python), the connections
    between them, and a scheduler to run them."""

    def __init__(self) -> None: ...
    @staticmethod
    def from_spec(
        text: str, format: _SpecFormat = "json", *, variables: dict[str, _ParamValue] | None = None
    ) -> Flowgraph:
        """Build a flowgraph from spec text. More blocks can be added after.

        ``variables`` gives spec variables new values (dotted ids for ones
        inside scope instances), as if they were written in the spec."""
    @staticmethod
    def from_spec_file(
        path: str | PathLike[str], *, variables: dict[str, _ParamValue] | None = None
    ) -> Flowgraph:
        """Build a flowgraph from a ``.json``, ``.toml``, or ``.xml`` spec file."""
    def add(
        self,
        block: str | _BlockLike,
        name: str | None = None,
        /,
        *,
        message_buffer: int | None = None,
        **params: _ParamValue,
    ) -> str:
        """Add a block and return its name.

        ``block`` is a catalog kind such as ``"scale"`` configured by keyword
        ``params``, or a Python block object. ``name`` defaults to the kind
        (made unique) or the object's ``name``. Both are positional, so
        catalog params called ``block`` or ``name`` can be passed by keyword.
        """
    def connect(self, src: _BlockRef, dst: _BlockRef, *, src_port: int = 0, dst_port: int = 0) -> None:
        """Connect data output ``src_port`` of ``src`` to input ``dst_port`` of ``dst``."""
    def connect_message(
        self, src: _BlockRef, dst: _BlockRef, *, src_port: int = 0, dst_port: int = 0
    ) -> None:
        """Connect message output ``src_port`` of ``src`` to message input ``dst_port`` of ``dst``."""
    def listen(
        self, block: _BlockRef, filters: _Filters, *, port: int | str | None = None
    ) -> None:
        """Make listener ``port`` of ``block`` hear every emitter any of ``filters`` admits.

        A filter is a name (``"everything"``, ``"upstream"``, ``"flowgraph"``) or a
        dict written as in a spec's ``listen`` entries (``{"from": ["watch"]}``).
        """
    def unlisten(self, block: _BlockRef, *, port: int | str | None = None) -> None:
        """Take away everything listener ``port`` of ``block`` was made to hear."""
    def route_warnings(self) -> list[str]:
        """Listeners whose filters admit no emitter."""
    def override_channel(
        self,
        channel: str,
        *,
        plane: str | None = None,
        lifecycle: _Policy | None = None,
        loss: _Policy | None = None,
        execution: _Policy | None = None,
        unrouted: _Policy | None = None,
    ) -> None:
        """Override channel ``channel``'s plane or policies for this flowgraph.

        A policy is a name (``"drop_oldest"``) or ``{"kind": ..., "params": {...}}``.
        ``plane="data"`` delivers that channel's messages in the same rounds as data.
        """
    @property
    def channel_overrides(self) -> list[tuple[str, list[str]]]:
        """Each overridden channel and what it overrides, such as ``("messages", ["plane"])``."""
    def replace(
        self,
        block: _BlockRef,
        new: str | _BlockLike,
        /,
        *,
        message_buffer: int | None = None,
        **params: _ParamValue,
    ) -> None:
        """Replace a block with a catalog kind configured by keyword
        ``params``, or a Python block object. The new block keeps the old
        one's name and connections, so it needs the ports they use; items
        waiting on the old block's inputs move to it."""
    def remove(self, block: _BlockRef) -> None:
        """Remove a block and its connections. Blocks downstream of it don't
        finish: their inputs wait for a new upstream."""
    def disconnect(self, src: _BlockRef, dst: _BlockRef, *, src_port: int = 0, dst_port: int = 0) -> None:
        """Disconnect data output ``src_port`` of ``src`` from input ``dst_port`` of ``dst``."""
    def disconnect_message(
        self, src: _BlockRef, dst: _BlockRef, *, src_port: int = 0, dst_port: int = 0
    ) -> None:
        """Disconnect a message output from a message input."""
    @property
    def connections(self) -> list[tuple[str, int, str, int]]:
        """Every data connection, as ``(src, src_port, dst, dst_port)``."""
    @property
    def message_connections(self) -> list[tuple[str, int, str, int]]:
        """Every message connection, as ``(src, src_port, dst, dst_port)``."""
    def edit(self) -> Edit:
        """An empty :class:`Edit`, for :meth:`apply` or :meth:`Handle.apply`."""
    def apply(self, edit: Edit) -> None:
        """Apply an edit now: all of it, or, raising ``AetherError``, none."""
    def is_done(self, name: _BlockRef) -> bool:
        """Whether a block has finished."""
    def run(self) -> None:
        """Run until the flowgraph settles, or until :meth:`Handle.stop`.
        Re-raises the first exception a Python block raised, with a note
        naming the block. Other Python threads keep running meanwhile."""
    def run_until_stopped(self) -> None:
        """Run until :meth:`Handle.stop` is called, sleeping while nothing
        has work, for a flowgraph changed through a :class:`Handle` while it
        runs."""
    def set(self, target: str, value: _ValueIn) -> None:
        """Set a target now: ``"block:param"`` for a live param, or a live
        variable's name. Raises ``AetherError`` for a param that follows a
        live variable: set the variable instead."""
    def value(self, target: str) -> _Value | None:
        """A target's current value: a live param, or any variable (one a
        spec resolved at load time included)."""
    def param(self, block: _BlockRef, param: str) -> _Value | None:
        """The value a live param last took, or ``None`` if it isn't known."""
    def set_param(self, block: _BlockRef, param: str, value: _ValueIn) -> None:
        """Change a live param now. Raises ``KeyError`` for an unknown block
        and ``AetherError`` if the param can't change or the value is refused."""
    def add_variable(
        self,
        name: str,
        value: _ValueIn,
        *,
        type: str | None = None,
        writers: Sequence[str] | None = None,
        at_least: float | None = None,
        at_most: float | None = None,
        one_of: Sequence[str] | None = None,
    ) -> None:
        """Declare a live variable. Its type is ``type`` (any spec type name,
        such as ``"usize"`` or ``"f32_list"``) if given, otherwise the type of
        ``value``. The other options match a spec variable's fields:
        ``writers`` says who may set it (``"external"`` for code,
        ``"graph"`` for setter blocks; both if left out), and ``at_least``,
        ``at_most``, and ``one_of`` limit its values."""
    def bind_variable(self, variable: str, block: _BlockRef, param: str) -> None:
        """Make a live param follow a live variable, starting now."""
    def set_variable(self, name: str, value: _ValueIn) -> None:
        """Set a live variable, and every param bound to it, now."""
    def variable(self, name: str) -> _Value | None:
        """The current value of a variable, or ``None``."""
    def handle(self) -> Handle:
        """A :class:`Handle` for changing this flowgraph while it runs."""
    def take_control_errors(self) -> list[str]:
        """Messages for queued changes that failed when applied (a Python
        block refusing a value, or a setter block's failed change)."""
    def report(self, name: _BlockRef) -> Report | None:
        """The report of one block, or ``None`` if it reports nothing."""
    def reports(self) -> list[tuple[str, Report]]:
        """Every block's report, in block order. Blocks without one are left out."""
    def ports(self, name: _BlockRef) -> dict[str, list[str]]:
        """The type names of a block's ``inputs``, ``outputs``,
        ``message_inputs``, and ``message_outputs``."""
    @property
    def blocks(self) -> list[str]:
        """Block names, in the order they were added (and run). Removed
        blocks are left out."""
    @property
    def variables(self) -> dict[str, _Value]:
        """Every variable: a spec's (current values for live ones) and live
        variables added with :meth:`add_variable`."""
    def __contains__(self, name: str, /) -> bool: ...
    def __len__(self) -> int: ...

def version() -> str:
    """The Aether library version. Spec files must declare the same version."""

def catalog_json() -> str:
    """The block catalog as JSON text."""
