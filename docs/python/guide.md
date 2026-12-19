# Python guide

The `aether-python` crate builds a Python package, `aether`, on top of the
core library.
With it you can:

- build pipelines from every built-in block, by catalog kind name;
- write blocks in Python and connect them to Rust blocks;
- load spec files, extend them, and run them.

The package is fully typed: it ships `_aether.pyi` stubs and a `py.typed` marker.

Every `python` example on this page is run by the binding's test suite, so the examples always work.

## Installing

Build the extension with [maturin](https://www.maturin.rs/) into your current virtual environment:

```sh
cd crates/aether-python
maturin develop --release        # or: maturin build --release, then pip install the wheel
```

The package needs Python 3.10 or newer.
`cargo test -p aether-python` builds the extension and runs the tests without installing anything.

## Building a pipeline from built-in blocks

`Flowgraph.add` takes a catalog kind and a block name, followed by the kind's params as keyword arguments.
Params accept Python values: numbers, booleans, strings, paths, and lists for list params.
The [Block reference](../aether/blocks.md) lists every kind and its params.

```python
import aether

fg = aether.Flowgraph()
fg.add("signal_source", "tone", frequency_hz=5.0, sample_rate_hz=100.0, amplitude=1.0, num_samples=20)
fg.add("scale", "gain", gain=0.5)
fg.add("vector_sink_f32", "capture")

fg.connect("tone", "gain")
fg.connect("gain", "capture")
fg.run()

report = fg.report("capture")
assert report.summary == "20 items"
assert max(report.series) == 0.5
```

`add` returns the block's name.
If you leave the name out, it defaults to the kind, made unique (`scale`, `scale_2`, …).
`connect(src, dst, src_port=0, dst_port=0)` wires data ports, and `connect_message` wires message ports.
Blocks are referred to by name, or by the Python block object itself.

The catalog is also available as data, so tools can discover kinds at runtime:

```python
import aether

assert "moving_average" in aether.kinds()
scale = next(b for b in aether.catalog()["blocks"] if b["kind"] == "scale")
assert scale["params"][0]["name"] == "gain"
```

There is no per-block code in the bindings.
A block kind added to the Rust catalog is available from Python as soon as the extension is rebuilt.

## Writing blocks in Python

A Python block declares its ports by item type and implements `work(ports)`.
Subclass `aether.Block`, which supplies defaults for everything else:

```python
import aether
from aether import Block, WorkStatus

class Clip(Block):
    inputs = ["f32"]
    outputs = ["f32"]

    def __init__(self, name, limit):
        super().__init__(name)
        self.limit = limit
        self.clipped = 0

    def work(self, ports):
        samples = ports.pop_all()
        for x in samples:
            y = max(-self.limit, min(self.limit, x))
            self.clipped += y != x
            ports.push(y)
        if ports.inputs_done():
            ports.close()
            return WorkStatus.DONE
        return WorkStatus.OK if samples else WorkStatus.IDLE

    def report(self):
        return f"{self.clipped} clipped"

fg = aether.Flowgraph()
fg.add("vector_source_f32", "src", items_f32=[-3.0, 0.5, 2.0])
clip = Clip("clip", 1.0)
fg.add(clip)
fg.add("vector_sink_f32", "dst")
fg.connect("src", clip)
fg.connect(clip, "dst")
fg.run()

assert fg.report("dst").series == [-1.0, 0.5, 1.0]
assert fg.report("clip").summary == "2 clipped"
```

`work` follows the same rules as in Rust (see [Core concepts](../aether/concepts.md#the-scheduler)):

- Do a bounded amount of work, and never block waiting for input.
- Return `OK` if anything happened and `IDLE` if not.
- Return `DONE` once finished, after closing the outputs.

### What a block can declare

| Attribute or method | Required | Meaning |
|---------------------|----------|---------|
| `name` | yes | Unique name in the flowgraph. `Block.__init__` defaults it to the lowercased class name. |
| `inputs`, `outputs` | no | Lists of item type names for the data ports. |
| `message_inputs`, `message_outputs` | no | Lists of item type names for the message ports. |
| `message_buffer` | no | The most messages each message input holds before dropping the oldest. |
| `work(ports)` | yes | Returns a `WorkStatus`. |
| `handle_messages(ports)` | no | Called once per round to read message inputs. Without it, incoming messages are discarded. |
| `report()` | no | Returns `None`, a `Report`, a summary string, or a `(summary, series)` tuple. |

Ports are read once, when the block is added.
Subclassing `Block` is optional: any object with these attributes works.

### Item types

| Type name | Python value | Rust type |
|-----------|--------------|-----------|
| `f32` | `float` | `f32` |
| `i32` | `int` | `i32` |
| `f64` | `float` | `f64` |
| `bool` | `bool` | `bool` |
| `string` (or `str`) | `str` | `String` |
| `bytes` | `bytes` (`bytearray` accepted) | `Vec<u8>` |
| `object` | any object | Python only |

The first six types are the Rust types the built-in blocks use, so a Python `f32` port connects directly to a Rust `f32` port.
`object` ports carry arbitrary Python objects between Python blocks, without conversion.
Connecting ports of different types raises `aether.AetherError`, just as it does in Rust.

### The `ports` object

| Method | Does |
|--------|------|
| `pop(port=0)`, `pop_all(port=0)` | Take one or all waiting items from a data input. `pop` returns `None` when the input is empty. |
| `input_len(port=0)`, `is_closed(port=0)` | Inspect a data input. |
| `inputs_done()` | True when every input is closed and empty. This is the usual test for being finished. |
| `push(value, port=0)`, `push_all(values, port=0)` | Send items to a data output. |
| `close(port=None)` | Close one output, or all of them. |
| `recv(port=0)`, `recv_all(port=0)`, `send(message, port=0)` | Message ports. |
| `num_inputs`, `num_outputs`, `num_message_inputs`, `num_message_outputs` | Port counts. |

### Ready-made helpers

`aether.Collect(name, item_type)` keeps every item it receives in `.items`.
`aether.IterSource(name, iterable, item_type)` emits the items of an iterable.
`aether.Map(name, func, input_type, output_type)` applies a function to every item.

```python
import aether

fg = aether.Flowgraph()
fg.add(aether.IterSource("words", ["a", "bb", "ccc"], "string"))
fg.add(aether.Map("length", len, "string", "i32"))
fg.add("print_sink_i32", "show")  # a Rust block
out = aether.Collect("out", "i32")
fg.add(out)
fg.connect("words", "length")
fg.connect("length", "show")
fg.connect("length", out)
fg.run()

assert out.items == [1, 2, 3]
```

### Errors

If a Python block raises, Aether stops that block, closes its outputs so downstream blocks still finish, and re-raises the exception from `run()`.
The exception carries a note naming the block.
A wrong-typed `push` raises `TypeError` in the same way.

```python
import aether
from aether import Block

class Flaky(Block):
    outputs = ["f32"]

    def work(self, ports):
        raise RuntimeError("sensor unplugged")

fg = aether.Flowgraph()
fg.add(Flaky("sensor"))
fg.add("vector_sink_f32", "dst")
fg.connect("sensor", "dst")
try:
    fg.run()
except RuntimeError as e:
    assert "raised in work() of block 'sensor'" in e.__notes__
assert fg.report("dst").summary == "0 items"
```

Loading problems, such as an unknown kind, a bad param, or a type mismatch, raise `aether.AetherError` with the same message the Rust loader gives.

## Messages

Python blocks can exchange messages with Rust blocks and with each other:

```python
import aether
from aether import Block, WorkStatus

class AlertCounter(Block):
    message_inputs = ["string"]

    def __init__(self):
        super().__init__("alerts")
        self.count = 0

    def work(self, ports):
        return WorkStatus.DONE  # a message-only block

    def handle_messages(self, ports):
        self.count += len(ports.recv_all())

fg = aether.Flowgraph()
fg.add("signal_source", "tone", frequency_hz=5.0, sample_rate_hz=100.0, amplitude=1.0, num_samples=20)
fg.add("threshold", "watch", threshold=0.9)  # sends a String message per sample above 0.9
counter = AlertCounter()
fg.add(counter)
fg.connect("tone", "watch")
fg.connect_message("watch", counter)
fg.run()

assert counter.count > 0
```

## Spec files

`Flowgraph.from_spec_file(path)` and `Flowgraph.from_spec(text, format)` build a flowgraph from a [spec file](../aether/spec-format.md).
The result is an ordinary `Flowgraph`, so you can add Python blocks to it before running.
Blocks inside scope instances keep their dotted names.

```python
import aether

fg = aether.Flowgraph.from_spec_file("crates/aether/examples/specs/scoped_pipeline.json")
assert fg.variables["stage2.factor"] == 10.0

tap = aether.Collect("tap", "f32")
fg.add(tap)
fg.connect("stage2.mul", tap)
fg.run()
assert tap.items == [20.0, 40.0, 60.0]
```

## Notes and limits

- **Threads:** a `Flowgraph` belongs to the thread that created it, and `run()` holds the GIL.
  Rust blocks such as `tcp_line_source` still run their own threads, and those threads don't need the GIL.
- **Performance:** each `work()` call crosses into Python.
  Prefer `pop_all` and `push_all` over item-by-item calls, and keep heavy numeric work in built-in blocks.
- **`f32` precision:** `f32` values become Python floats, so `0.1` comes back as `0.10000000149011612`.
  Use `f64` ports between Python blocks if that matters.
- **Code-only Rust blocks:** blocks outside the catalog, such as `Map` and `ThreadedSource`, are available from Rust only.
  Use their Python equivalents here.
