"""Base class and ready-made helper blocks for writing Aether blocks in Python.

A Python block is any object with:

- ``name``: its unique name in the flowgraph;
- ``inputs`` / ``outputs``: lists of item type names (see ``aether.ITEM_TYPES``);
- optionally ``message_inputs`` / ``message_outputs`` (lists of type names)
  and ``message_buffer`` (an inbox capacity);
- ``work(ports)``, returning an :class:`aether.WorkStatus`;
- optionally ``handle_messages(ports)``, ``report()``, and
  ``set_param(name, value)`` (to let a param change while it runs: raise
  ``KeyError`` for a name it doesn't support, or any other exception to
  refuse the value).

:class:`Block` provides sensible defaults for all of these.
"""

from __future__ import annotations

from collections.abc import Callable, Iterable, Sequence
from typing import Any

from ._aether import Ports, Report, WorkStatus

__all__ = ["Block", "Collect", "IterSource", "Map"]


class Block:
    """Base class for blocks written in Python.

    Subclasses set ``inputs`` and ``outputs`` (as class attributes or in
    ``__init__``) and implement :meth:`work`. Ports are read once, when the
    block is added to a flowgraph.
    """

    inputs: Sequence[str] = ()
    outputs: Sequence[str] = ()
    message_inputs: Sequence[str] = ()
    message_outputs: Sequence[str] = ()
    message_buffer: int | None = None

    def __init__(self, name: str | None = None) -> None:
        self.name: str = name if name is not None else type(self).__name__.lower()

    def work(self, ports: Ports) -> WorkStatus:
        """Do a bounded amount of work: pop what's waiting, push results.

        Return ``WorkStatus.OK`` if anything happened, ``IDLE`` if there was
        nothing to do, and ``DONE`` once finished for good (close the
        outputs first, for example with ``ports.close()``). Never block
        waiting for input.
        """
        raise NotImplementedError(f"{type(self).__name__} must implement work()")

    def __repr__(self) -> str:
        return f"<{type(self).__name__} {self.name!r}>"


class Collect(Block):
    """A sink that keeps every item it receives in :attr:`items`."""

    def __init__(self, name: str | None = None, item_type: str = "f32") -> None:
        super().__init__(name)
        self.inputs = [item_type]
        self.items: list[Any] = []

    def work(self, ports: Ports) -> WorkStatus:
        items = ports.pop_all()
        self.items.extend(items)
        if ports.inputs_done():
            return WorkStatus.DONE
        return WorkStatus.OK if items else WorkStatus.IDLE

    def report(self) -> Report:
        n = len(self.items)
        numeric = all(isinstance(v, (int, float)) and not isinstance(v, bool) for v in self.items)
        return Report(f"{n} item{'s' if n != 1 else ''}", [float(v) for v in self.items] if numeric else [])


class IterSource(Block):
    """A source that emits the items of an iterable, ``batch`` per call."""

    def __init__(
        self,
        name: str | None = None,
        items: Iterable[Any] = (),
        item_type: str = "f32",
        batch: int = 64,
    ) -> None:
        super().__init__(name)
        self.outputs = [item_type]
        self._items = iter(items)
        self._batch = batch

    def work(self, ports: Ports) -> WorkStatus:
        for _ in range(self._batch):
            try:
                ports.push(next(self._items))
            except StopIteration:
                ports.close()
                return WorkStatus.DONE
        return WorkStatus.OK


class Map(Block):
    """A transform that applies ``func`` to every item."""

    def __init__(
        self,
        name: str | None = None,
        func: Callable[[Any], Any] = lambda x: x,
        input_type: str = "f32",
        output_type: str | None = None,
    ) -> None:
        super().__init__(name)
        self.inputs = [input_type]
        self.outputs = [output_type or input_type]
        self._func = func

    def work(self, ports: Ports) -> WorkStatus:
        items = ports.pop_all()
        for item in items:
            ports.push(self._func(item))
        if ports.inputs_done():
            ports.close()
            return WorkStatus.DONE
        return WorkStatus.OK if items else WorkStatus.IDLE
