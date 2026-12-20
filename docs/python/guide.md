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
| `handle_messages(ports)` | no | Called when messages arrive, to read message inputs. It runs on the control plane's thread, which takes the GIL for each call. Without it, incoming messages are discarded. |
| `report()` | no | Returns `None`, a `Report`, a summary string, or a `(summary, series)` tuple. |
| `set_param(name, value)` | no | Changes a param while the block runs (see [Changing a running flowgraph](#changing-a-running-flowgraph)). Raise `KeyError` for a name it doesn't support, or any other exception to refuse the value. |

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

`connect_message` joins one message output to one message input.
`listen` instead lets a message input hear every message output its
filters admit, as blocks come and go. A filter is a name or a dict
written as in a spec's [`listen` entries](../aether/spec-format.md#listening):

```python
import aether

fg = aether.Flowgraph()
fg.add("signal_source", "tone", frequency_hz=5.0, sample_rate_hz=100.0, amplitude=1.0, num_samples=20)
fg.add("threshold", "watch", threshold=0.9)
fg.add("message_log", "log")
fg.connect("tone", "watch")

fg.listen("log", {"from": ["watch"]})     # one block's messages
fg.listen("log", ["upstream", "everything"], port=0)  # a list: any of them
assert fg.route_warnings() == []          # every listener hears something
fg.unlisten("log")                        # hear nothing again
fg.listen("log", "everything")
fg.run()
```

`handle_messages` runs on the control plane's thread, so when messages
arrive relative to the data varies from run to run. For one
deterministic sequence of rounds, put messages on the data plane:
`fg.override_channel("messages", plane="data")`. `override_channel`
also takes `lifecycle`, `loss`, `execution`, and `unrouted` policies,
each a name or `{"kind": ..., "params": {...}}`, and
`fg.channel_overrides` lists what is overridden. Errors go to the
`errors` channel: `fg.add("error_log", "errors")` and
`fg.listen("errors", "everything")` collect them.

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

To choose between variants of a spec without editing it, give its variables new values when loading.
They work like values written in the spec, so they can pick which blocks exist (`enabled`) and which kind a block is (`"type": "$name"`); see [Choosing at load time](../aether/spec-format.md#choosing-at-load-time).

```python
import aether

fg = aether.Flowgraph.from_spec_file(
    "crates/aether/examples/specs/scoped_pipeline.json", variables={"stage2.factor": 3.0}
)
fg.run()
assert fg.report("dst").series == [6.0, 12.0, 18.0]
```

## Changing a running flowgraph

Params marked **Live** in the [Block reference](../aether/blocks.md) can change after the flowgraph is built.
`set_param` changes one now:

```python
import aether

fg = aether.Flowgraph()
fg.add(aether.IterSource("src", [1.0, 2.0]))
fg.add("scale", "amp", gain=1.0)
out = aether.Collect("out")
fg.add(out)
fg.connect("src", "amp")
fg.connect("amp", out)

fg.set_param("amp", "gain", 3)
fg.run()
assert out.items == [3.0, 6.0]
```

While `run()` is going, use a `Handle` from `fg.handle()` instead.
It works from any Python thread, and from inside a Python block.
Its changes are applied at the start of the scheduler's next round, and `stop()` ends the run.
`run()` releases the GIL, so other Python threads keep running while it does:

```python
import threading
import time

import aether

fg = aether.Flowgraph()
fg.add("signal_source", "tone", frequency_hz=5.0, sample_rate_hz=100.0, amplitude=1.0,
       num_samples=2**62)  # practically endless
fg.add("scale", "amp", gain=1.0)
fg.add("vector_sink_f32", "dst")
fg.connect("tone", "amp")
fg.connect("amp", "dst")
handle = fg.handle()

def controller():
    time.sleep(0.01)
    handle.set_param("amp", "gain", 0.5)
    time.sleep(0.01)
    handle.stop()

thread = threading.Thread(target=controller)
thread.start()
fg.run()  # returns once the controller calls stop()
thread.join()
```

A **live variable** is a value any number of params follow.
In a spec, mark a variable `"live": true`; in code, use `add_variable` and `bind_variable`:

```python
import aether

fg = aether.Flowgraph()
fg.add(aether.IterSource("src", [1.0]))
fg.add("scale", "left", gain=1.0)
fg.add("scale", "right", gain=1.0)
out = aether.Collect("out")
fg.add(out)
fg.connect("src", "left")
fg.connect("left", "right")
fg.connect("right", out)

fg.add_variable("volume", 2.0)
fg.bind_variable("volume", "left", "gain")
fg.bind_variable("volume", "right", "gain")
fg.handle().set_variable("volume", 3.0)
fg.run()
assert out.items == [9.0]
```

Values convert to the param's or variable's type: an `int` works for an `f32` param, a `list` for an `f32_list`, and text works for anything.
An unknown block or variable raises `KeyError`, and a param that can't change or a bad value raises `AetherError`.
A param that follows a live variable can only change through it: setting it directly raises `AetherError` ("set the variable instead").

`add_variable` takes the same options as a spec variable: `type=`, `writers=` (`["external"]` for a variable only code may set, `["graph"]` for one only setter blocks may set), and the limits `at_least=`, `at_most=`, and `one_of=`.
A write that a variable's writers don't allow, or a value outside its limits, raises `AetherError`.

`set(target, value)` and `value(target)` take either kind of target, on the flowgraph or a handle: `"block:param"` for a param (`"stage.amp:gain"` in a scope instance), or a variable's name.
`value` reports what the block last accepted, not a change still queued:

```python
import aether

fg = aether.Flowgraph()
fg.add(aether.IterSource("src", [1.0]))
fg.add("scale", "amp", gain=1.0)
fg.add("vector_sink_f32", "dst")
fg.connect("src", "amp")
fg.connect("amp", "dst")
fg.add_variable("volume", 2.0)
fg.bind_variable("volume", "amp", "gain")

fg.set("volume", 4)
assert fg.value("amp:gain") == 4.0
assert fg.param("amp", "gain") == 4.0
```
A Python block's `set_param` is called when the change is applied, so a refusal from a queued change shows up in `fg.take_control_errors()` after the run.

`Handle.subscribe(target, callback)` calls `callback(target, value)` after every change to a live param or live variable, once per change, and returns an id for `Handle.unsubscribe(id)`:

```python
import aether

fg = aether.Flowgraph()
fg.add("scale", "amp", gain=1.0)
fg.add_variable("volume", 1.0)

handle = fg.handle()
heard = []
handle.subscribe("volume", lambda _, value: handle.set("amp:gain", value * 2))
handle.subscribe("amp:gain", lambda target, value: heard.append((target, value)))

handle.set("volume", 3.0)
fg.run()
assert heard == [("amp:gain", 6.0)]
```

Callbacks run on the thread that runs the flowgraph, between rounds, after the change is applied (at once, for a change made directly on the `Flowgraph`).
Make changes from a callback through a `Handle`: the `Flowgraph` itself is busy while it runs.
The changes a callback makes are applied in the same step, and an exception it raises is kept for `fg.take_control_errors()`.
See [Reacting to changes](../aether/live-control.md#reacting-to-changes) for the rules.

The `select_f32` / `select_i32`, `route_f32` / `route_i32`, `param_setter`, and `variable_setter` blocks build switching and message-driven changes out of these; see [Changing a running flowgraph](../aether/live-control.md).

### Changing the graph

Blocks and connections can change too.
`fg.edit()` returns an `aether.Edit`; fill it and `fg.apply(edit)` makes every change, or, raising `AetherError`, none:

```python
import aether

fg = aether.Flowgraph()
fg.add(aether.IterSource("src", [1.0, 2.0]))
out = fg.add(aether.Collect("out"))
fg.connect("src", out)

edit = fg.edit()
edit.add("scale", "amp", gain=10)
edit.disconnect("src", out)
edit.connect("src", "amp")
edit.connect("amp", out)
fg.apply(edit)
assert fg.connections == [("src", 0, "amp", 0), ("amp", 0, "out", 0)]

fg.run()
assert fg.report(out).series == [10.0, 20.0]
```

`fg.replace(block, new, **params)` swaps a block for a catalog kind or a Python block, keeping its name and connections; `fg.remove(block)`, `fg.disconnect`, and `fg.disconnect_message` take blocks away.
Removing a block never ends the stream downstream of it: those inputs wait for a new upstream.

While a flowgraph runs, use the `Handle`: `handle.edit()` and `handle.apply(edit)`, or one change at a time with `handle.add(kind, name, **params)`, `replace`, `remove`, `connect`, and `disconnect`.
A handle only takes catalog kinds; add Python blocks on the `Flowgraph` between runs.
`fg.run_until_stopped()` keeps running, sleeping while nothing has work, until `handle.stop()`.
`handle.on_finished(block, callback)` calls `callback(block)` each time a block finishes, so a callback can replace a source that ran out:

```python
import aether

fg = aether.Flowgraph()
fg.add("vector_source_f32", "src", items_f32=[1.0])
out = aether.Collect("out")
fg.add(out)
fg.connect("src", "out")

handle = fg.handle()
def refill(block):
    if len(out.items) < 3:
        handle.replace(block, "vector_source_f32", items_f32=[len(out.items) + 1.0])
    else:
        handle.stop()

handle.on_finished("src", refill)
fg.run_until_stopped()
assert out.items == [1.0, 2.0, 3.0]
```

See [Changing the graph while it runs](../aether/live-control.md#changing-the-graph-while-it-runs) for what happens to items in flight and to blocks that had finished.

## Notes and limits

- **Threads:** a `Flowgraph` belongs to the thread that created it, but a `Handle` can be used from any thread.
  `run()` releases the GIL, and each Python block takes it back while it runs.
- **Performance:** each `work()` call crosses into Python.
  Prefer `pop_all` and `push_all` over item-by-item calls, and keep heavy numeric work in built-in blocks.
- **`f32` precision:** `f32` values become Python floats, so `0.1` comes back as `0.10000000149011612`.
  Use `f64` ports between Python blocks if that matters.
- **Code-only Rust blocks:** blocks outside the catalog, such as `Map` and `ThreadedSource`, are available from Rust only.
  Use their Python equivalents here.
