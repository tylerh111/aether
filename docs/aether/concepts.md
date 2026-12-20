# Core concepts

Aether models a processing pipeline as a **flowgraph**: a set of
**blocks** joined by typed **connections**. The vocabulary comes from
GNU Radio. The scheduler is much simpler: it runs on one thread, it is
cooperative, and it is deterministic.

This page covers the runtime model, from blocks and ports to
connections, the scheduler, messages, and threads. For the file format,
see [Spec files](spec-format.md). For writing your own blocks, see
[Writing blocks](custom-blocks.md).

## Blocks

A block is any type that implements the `Block` trait. It declares its
ports when it's constructed, and its `work` method is called repeatedly
to move data. Blocks fall into three informal categories:

| Category | Data inputs | Data outputs | Examples |
|----------|-------------|--------------|----------|
| Source | 0 | 1 or more | `VectorSource`, `SignalSource`, `CsvFileSource`, `TcpLineSource` |
| Transform | 1 or more | 1 or more | `Map`, `Scale`, `MovingAverage`, `Add`, `Threshold` |
| Sink | 1 or more (or only listeners) | 0 | `VectorSink`, `PrintSink`, `CsvFileSink`, `MessageLog` |

Every block has a name, which is used in error messages and as its `id`
in spec files. The built-in blocks live in `aether::blocks`. The ones
that a spec file can create are listed in the
[Block reference](blocks.md).

## Ports and connections

Blocks reach each other in two ways. **Direct flow** is the data
stream: an output wired to an input, described in this section.
**Indirect flow** carries messages from emitters to listeners; see
[Messages](#messages).

A block's direct ports are `InputPort`s and `OutputPort`s. Each port
carries one Rust type, fixed when the port is created
(`InputPort::new::<f32>()`).

- `Flowgraph::connect(src, src_port, dst, dst_port)` wires an output to
  an input. Ports are numbered from 0. If the two item types differ,
  the call returns a `ConnectError` instead of connecting.
- **Fan-out:** an output can be connected to any number of inputs. Each
  item pushed to it is cloned into every connected input. Pushing to an
  output with no connections discards the item.
- **Queues:** each input owns an unbounded FIFO queue. Direct ports never
  drop items.
- **Closing:** when a block has nothing more to produce, it closes its
  outputs. An input counts as closed once *every* output connected to it
  has closed. That is how a downstream block knows the stream has ended.
  An input with nothing connected to it never closes: it waits, so a
  flowgraph can give it a new upstream while it runs (see
  [Changing the graph while it runs](live-control.md#changing-the-graph-while-it-runs)).

```rust
use aether::blocks::{Add, VectorSink, VectorSource};
use aether::Flowgraph;

let mut fg = Flowgraph::new();
let a = fg.add(VectorSource::new("a", vec![1.0_f32, 2.0, 3.0]));
let b = fg.add(VectorSource::new("b", vec![10.0_f32, 20.0, 30.0]));
let sum = fg.add(Add::new("sum"));
let out = fg.add(VectorSink::<f32>::new("out"));

fg.connect(a, 0, sum, 0).unwrap(); // input 0 ("a")
fg.connect(b, 0, sum, 1).unwrap(); // input 1 ("b")
fg.connect(sum, 0, out, 0).unwrap();

// A mismatched connection is refused.
let ints = fg.add(VectorSource::new("ints", vec![1_i32]));
assert!(fg.connect(ints, 0, out, 0).is_err());

fg.run();
assert_eq!(fg.get::<VectorSink<f32>>(out).unwrap().data(), &[11.0, 22.0, 33.0]);
```

Two-input operators such as `Add` pair up the *n*th item of each input.
If one stream is longer, its extra items are dropped once the shorter
one closes.

## The scheduler

`Flowgraph::run` runs two **planes** side by side:

- The **data plane**, on the thread that called `run`, works in
  **rounds**. Each round calls `work()` on every block that isn't done
  yet, **in the order the blocks were added**.
- The **control plane**, on a thread of its own, calls
  `handle_messages()` on every block that has received a message since
  it was last called, done or not (see [Messages](#messages)). It sleeps
  until a message is sent.

Between rounds, the flowgraph applies the changes queued through a
`Handle`, or returns if a stop was requested (see
[Changing a running flowgraph](live-control.md)). Both planes are paused
while it does.

Those are the defaults for the `data` and `messages` channels. A block
can have a function per channel, called as the channel's execution
policy says, on the channel's plane; see [Flows and channels](flows.md).
A block with functions on both planes is never called by both at once.

`work()` returns a `WorkStatus`:

| Status | Meaning |
|--------|---------|
| `Ok` | The block consumed or produced something. |
| `Idle` | Nothing to do right now, such as an empty input that is still open. |
| `Done` | Finished for good. `work()` is never called again. |

`run` returns after a round in which no block made progress (every
block was `Idle` or already `Done`), once the control plane has
delivered every message and no changes are waiting.
Because blocks run in insertion order, **add blocks upstream first**.
Then data a source produces in a round reaches its consumers in the same
round. Out-of-order graphs still finish correctly, they just take more
rounds.

Each `work()` call should do a bounded amount of work: drain what is
available, push the results, and return. It should never block waiting
for input. To wait on something slow (a socket, a device), use a
[threaded source](#threads).

The spec loader adds blocks in the order they appear in the file, so
keep spec files in upstream-first order too.

## Getting results out

`Flowgraph::add` returns a `BlockId`. After `run`, recover the concrete
block with `fg.get::<T>(id)` (or `get_mut`) and read its state, as with
`VectorSink::data` above. A flowgraph loaded from a spec file does the
same by name: `loaded.get::<VectorSink<f32>>("capture")`.

Blocks can also describe themselves generically through
`Block::report`, which returns a `BlockReport` with a short `summary`
and an optional numeric `series`. `VectorSink` reports its item count
and values, and `MessageLog` reports how many messages it received.
Tools such as the studio use reports to show results without knowing
any block types.

```rust
let mut loaded = aether::spec::from_json(r#"{
  "version": "0.0.0",
  "name": "report_demo",
  "scope": {
    "id": "global",
    "blocks": [
      { "id": "src", "type": "vector_source_i32", "params": { "items_i32": [4, 5, 6] } },
      { "id": "dst", "type": "vector_sink_i32" }
    ],
    "connections": [{ "from_block": "src", "to_block": "dst" }]
  }
}"#).unwrap();
loaded.run();

let reports = loaded.reports();
assert_eq!(reports[0].0, "dst");
assert_eq!(reports[0].1.summary, "3 items");
assert_eq!(reports[0].1.series, vec![4.0, 5.0, 6.0]);
```

## Messages

Besides the direct flow, blocks can exchange **messages** through
indirect flow. Use it for events and control, such as alerts,
parameter changes, and status.

- A block declares `Emitter`s and `Listener`s, and exposes
  them through `num_emitters` / `emitter` and
  `num_listeners` / `listener`. All of these default to
  "none", so most blocks never mention messages.
- `Flowgraph::connect_message(src, port, dst, port)` wires an emitter to
  a listener. Emitters and listeners are numbered separately from
  direct ports.
  Message types are checked the same way data types are.
- `Flowgraph::listen(dst, port, filters)` makes a listener hear every
  emitter its filters admit (from these blocks, of this type, upstream,
  and so on), as blocks come and go. See
  [Flows, channels and policies](flows.md#routing-indirect-flow-spec-authors).
- Messages are delivered by the control plane (`handle_messages`), never
  in the middle of the same block's `work()`. Since the control plane
  runs on its own thread, when a message arrives relative to the data is
  up to the threads. To deliver messages in the same rounds as data, one
  deterministic sequence, move them to the data plane:
  `fg.override_channel("messages", Override::new().plane("data"))`.
- A listener is unbounded by default. `Listener::with_capacity(Some(n))`,
  or `settings.message_buffer` in a spec, caps it. Once full, the oldest
  message is dropped. This is unlike direct ports, which never drop.
- A block that is `Done` with its data still receives messages, so a
  message-only block such as `MessageLog` returns `Done` from its first
  `work()` and handles messages from then on.

```rust
use aether::blocks::{MessageLog, SignalSource, Threshold, VectorSink};
use aether::Flowgraph;

let mut fg = Flowgraph::new();
let tone = fg.add(SignalSource::new("tone", 5.0, 100.0, 1.0, 20));
let watch = fg.add(Threshold::new("watch", 0.9));
let capture = fg.add(VectorSink::<f32>::new("capture"));
let log = fg.add(MessageLog::new("log"));

fg.connect(tone, 0, watch, 0).unwrap();
fg.connect(watch, 0, capture, 0).unwrap();
fg.connect_message(watch, 0, log, 0).unwrap(); // String alerts

fg.run(); // prints one line per sample above 0.9
assert_eq!(fg.get::<VectorSink<f32>>(capture).unwrap().data().len(), 20);
```

## Threads

A block's `work` runs on the thread that calls `run`, and its
`handle_messages` on the control plane's thread (see
[Planes](flows.md#planes)), never both at once. Blocks must be `Send`,
but never need to be `Sync`. Two pieces let you bring other threads in
safely.

**`ThreadedSource`** runs a blocking generator closure on its own
thread. Each item crosses over an `mpsc` channel, and `work()` on the
scheduler thread drains whatever has arrived. When the closure returns
`None`, the output closes. `TcpLineSource` is built this way.

```rust
use aether::blocks::{ThreadedSource, VectorSink};
use aether::Flowgraph;

let mut n = 0;
let mut fg = Flowgraph::new();
let src = fg.add(ThreadedSource::new("count", move || {
    n += 1;
    (n <= 3).then_some(n) // a real source might block on I/O here
}));
let out = fg.add(VectorSink::<i32>::new("out"));
fg.connect(src, 0, out, 0).unwrap();
fg.run();
assert_eq!(fg.get::<VectorSink<i32>>(out).unwrap().data(), &[1, 2, 3]);
```

The scheduler stops after a round in which nothing progresses. If a
threaded source is the *only* active block and it produces more slowly
than its 20 ms poll window, the run can end early. Anything faster than
that, or running alongside other active blocks, is unaffected.

**`SharedVar<T>`** is a cloneable handle to a value that several threads
read and write. It has two backings, chosen by an `Access` specifier:

| Access | Backing | Types |
|--------|---------|-------|
| `Safe` (default) | `Mutex` | any `Clone + Send + Sync` type |
| `Atomic` | relaxed atomic, lock-free | `i32`, `f32`, `usize`, `bool` |

`get` and `set` are the whole API. There is no read-modify-write,
because relaxed atomics don't compose into one.
`ThreadedSource::with_progress_counter` uses a `SharedVar<i32>` to
publish how many items it has produced so far.
A live spec variable with an `access` is shared the same way, so another
thread can read it directly (see
[Sharing a variable between threads](live-control.md#sharing-a-variable-between-threads)).

```rust
use aether::variable::{Access, SharedVar};

let counter = SharedVar::new(0_i32, Access::Atomic);
let writer = counter.clone();
std::thread::spawn(move || writer.set(42)).join().unwrap();
assert_eq!(counter.get(), 42);
```

## Where to go next

- [Spec files](spec-format.md): describe a flowgraph in JSON, TOML, or
  XML instead of code.
- [Block reference](blocks.md): every block kind available to specs.
- [Writing blocks](custom-blocks.md): implement `Block`, and make a block
  available to specs and the studio.
- [File formats](file-formats.md): the binary, CSV, and `.dat` formats
  used by the file blocks.
