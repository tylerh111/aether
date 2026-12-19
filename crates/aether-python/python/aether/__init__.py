"""Python bindings for Aether, a typed dataflow library.

Build pipelines from Aether's built-in blocks (by catalog kind name) and
from blocks written in Python, then run them::

    import aether

    fg = aether.Flowgraph()
    fg.add("signal_source", "tone", frequency_hz=5.0, sample_rate_hz=100.0,
           amplitude=1.0, num_samples=20)
    fg.add("scale", "gain", gain=0.5)
    out = aether.Collect("out", "f32")
    fg.add(out)
    fg.connect("tone", "gain")
    fg.connect("gain", out)
    fg.run()
    print(out.items)

See ``docs/python/guide.md`` in the repository for the full guide.
"""

from __future__ import annotations

import json
from typing import Any

from ._aether import (
    ITEM_TYPES,
    AetherError,
    Edit,
    Flowgraph,
    Handle,
    Ports,
    Report,
    WorkStatus,
    catalog_json,
    version,
)
from .blocks import Block, Collect, IterSource, Map

__all__ = [
    "ITEM_TYPES",
    "AetherError",
    "Block",
    "Collect",
    "Edit",
    "Flowgraph",
    "Handle",
    "IterSource",
    "Map",
    "Ports",
    "Report",
    "WorkStatus",
    "catalog",
    "catalog_json",
    "kinds",
    "version",
]

__version__ = version()


def catalog() -> dict[str, Any]:
    """The block catalog: every built-in block kind with its params and ports.

    Returns the parsed form of :func:`catalog_json`: a dict with ``version``,
    ``blocks`` (one dict per kind), ``structural``, and ``variable_types``.
    """
    data: dict[str, Any] = json.loads(catalog_json())
    return data


def kinds() -> list[str]:
    """The names of every built-in block kind, for :meth:`Flowgraph.add`."""
    return [block["kind"] for block in catalog()["blocks"]]
