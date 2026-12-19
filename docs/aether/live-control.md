# Changing a running flowgraph

A flowgraph doesn't have to be fixed once it's built.
This guide covers what can change, and when:

| When | What | How |
|------|------|-----|
| Building in code | Anything | Ordinary Rust: `if` around `fg.add(...)` and `fg.connect(...)`. |
| Loading a spec | Which blocks and connections exist, a block's kind, a scope's target, any variable's value | `enabled`, `"type": "$name"`, and `spec::LoadOptions`. See [Choosing at load time](spec-format.md#choosing-at-load-time). |
| Running | Live params, live variables, which input or output a `select` or `route` uses, and stopping | This guide. |
| Running | The graph itself: adding, removing, and replacing blocks and connections | [Changing the graph while it runs](#changing-the-graph-while-it-runs). |

To switch between sources or sinks that are known in advance, connect
them all and pick one with a
[`select` or `route`](#switching-with-select-and-route) block.
To change what's in the graph, [edit it](#changing-the-graph-while-it-runs).

## Live params

A block can let some of its params change while it runs.
In the [Block reference](blocks.md) these are marked **Live**, for
example `scale`'s `gain`, `threshold`'s `threshold`, `moving_average`'s
`window`, and `signal_source`'s `frequency_hz` and `amplitude`.

Change one directly when the flowgraph isn't running:

```rust
use aether::blocks::{Scale, VectorSink, VectorSource};
use aether::Flowgraph;

let mut fg = Flowgraph::new();
let src = fg.add(VectorSource::new("src", vec![1.0_f32, 2.0]));
let amp = fg.add(Scale::new("amp", 1.0));
let dst = fg.add(VectorSink::<f32>::new("dst"));
fg.connect(src, 0, amp, 0).unwrap();
fg.connect(amp, 0, dst, 0).unwrap();

fg.set_param("amp", "gain", 3.0_f32).unwrap();
fg.run();
assert_eq!(fg.get::<VectorSink<f32>>(dst).unwrap().data(), &[3.0, 6.0]);
```

A block is named by its id (`amp`, or a `BlockId`), or for a spec by its
dotted path (`"stage.gain"`).
Values convert to the param's type: an `i32` works for an `f32` param,
and text works for anything.
A value outside the param's limits (shown in the
[Block reference](blocks.md), such as `usize (≥ 1)`) is refused.

The flowgraph keeps the current value of every live param, so you can
read one back with `fg.param(block, param)` (or `handle.param(..)`).
It reports the value the block last accepted, not a change still
queued:

```rust
use aether::spec::Params;
use aether::variable::Value;
use aether::Flowgraph;

let mut fg = Flowgraph::new();
fg.add_kind("scale", "amp", &Params::new().with("gain", "0.5"), None).unwrap();
assert_eq!(fg.param("amp", "gain"), Ok(Some(Value::F32(0.5))));
fg.set_param("amp", "gain", 2).unwrap();
assert_eq!(fg.param("amp", "gain"), Ok(Some(Value::F32(2.0))));
```

A catalog block's live params are known from the start.
A block added with plain `fg.add` declares nothing, so its params are
known once they're first set; see
[Making your own blocks tunable](#making-your-own-blocks-tunable) for
how a block declares its params.

## Handles

While `run()` is going, the flowgraph is busy, so changes go through a
`Handle` instead.
`fg.handle()` returns one.
It can be cloned, sent to other threads, and kept by blocks.

```rust
use std::time::Duration;

use aether::blocks::{Scale, SignalSource, VectorSink};
use aether::Flowgraph;

let mut fg = Flowgraph::new();
// A tone that would take a long time to finish on its own.
let tone = fg.add(SignalSource::new("tone", 5.0, 100.0, 1.0, usize::MAX));
let amp = fg.add(Scale::new("amp", 1.0));
let dst = fg.add(VectorSink::<f32>::new("dst"));
fg.connect(tone, 0, amp, 0).unwrap();
fg.connect(amp, 0, dst, 0).unwrap();

let handle = fg.handle();
let controller = std::thread::spawn(move || {
    std::thread::sleep(Duration::from_millis(5));
    handle.set_param("amp", "gain", 0.5_f32).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    handle.stop();
});
fg.run(); // returns once the controller calls stop()
controller.join().unwrap();
assert!(!fg.get::<VectorSink<f32>>(dst).unwrap().data().is_empty());
```

| Method | Does |
|--------|------|
| `set(target, value)` | Queues a change to a [target](#targets): a param or a live variable. |
| `value(target)` | A target's current value: what the block last accepted, not a change still queued. |
| `set_param(block, param, value)` | Queues a change to a live param. |
| `param(block, param)` | The value a live param last took. |
| `set_variable(name, value)` | Sets a live variable and queues a change to every param bound to it. |
| `variable(name)` / `variables()` | Reads live variables. |
| `find(name)` | Looks a block up by name. |
| `stop()` | Ends the current run before its next round. If no run is going, the next one returns at once. Blocks keep their state, so a later `run()` carries on. |
| `report_error(error)` | Records an error from a block that changes other blocks. |

Queued changes are applied by the scheduler at the **start of its next
round**, before any block's `work()` is called.
A block never sees a param change halfway through `work()`, and the
blocks after it in a round see the same values it did.

Most mistakes are caught when the change is queued: an unknown block,
a param its catalog entry doesn't mark as live, or a value of the wrong
type all return a `ControlError` straight away.
This works for blocks added from the catalog: by a spec, or with
`fg.add_kind(kind, name, &params, None)`.
A block added with `fg.add(...)` checks its own values when the change
is applied.
If it refuses, the error is kept, and `fg.take_control_errors()`
returns it after the run.

## Targets

Params and live variables can be named the same way, as a **target**:

| Target | Names |
|--------|-------|
| `"amp:gain"` | Param `gain` of block `amp`. |
| `"stage.amp:gain"` | The same, in scope instance `stage`. |
| `"volume"` | Live variable `volume`. |
| `"stage.factor"` | Live variable `factor` of scope instance `stage`. |

`set(target, value)` and `value(target)` take either kind, on the
flowgraph, a handle, or a loaded spec, so code that changes things
doesn't need to know which it's changing:

```rust
# let text = r#"{ "version": "0.0.0", "name": "t", "scope": { "id": "global",
#   "variables": [{ "id": "volume", "type": "f32", "value": "1.0", "live": true }],
#   "blocks": [
#     { "id": "amp", "type": "scale", "params": { "gain": "$volume" } },
#     { "id": "avg", "type": "moving_average", "params": { "window": 4 } } ] } }"#;
use aether::variable::Value;

let mut loaded = aether::spec::from_json(text).unwrap();
loaded.set("volume", 2).unwrap();
loaded.set("avg:window", 8).unwrap();
assert_eq!(loaded.value("amp:gain"), Ok(Some(Value::F32(2.0))));
assert_eq!(loaded.value("avg:window"), Ok(Some(Value::Usize(8))));
```

In code, `aether::control::Target` builds one without text:
`Target::param(block_id, "gain")` or `Target::variable("volume")`.

## Live variables

A live variable is a named value that any number of params follow.
Setting it sets all of them.

In a spec, add `"live": true` to a variable.
Every param that uses it with `$name` then follows it, so each of those
must be a live param; otherwise loading fails with
`LoadError::LiveParam`.
A variable without `live` is read once, when the spec loads.

```json
{
  "version": "0.0.0",
  "name": "two_gains",
  "scope": {
    "id": "global",
    "variables": [{ "id": "volume", "type": "f32", "value": "1.0", "live": true }],
    "blocks": [
      { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0, 2.0] } },
      { "id": "left", "type": "scale", "params": { "gain": "$volume" } },
      { "id": "right", "type": "scale", "params": { "gain": "$volume" } },
      { "id": "l_out", "type": "vector_sink_f32" },
      { "id": "r_out", "type": "vector_sink_f32" }
    ],
    "connections": [
      { "from_block": "src", "to_block": "left" },
      { "from_block": "src", "to_block": "right" },
      { "from_block": "left", "to_block": "l_out" },
      { "from_block": "right", "to_block": "r_out" }
    ]
  }
}
```

```rust
# let text = r#"{ "version": "0.0.0", "name": "two_gains", "scope": { "id": "global",
#   "variables": [{ "id": "volume", "type": "f32", "value": "1.0", "live": true }],
#   "blocks": [
#     { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0, 2.0] } },
#     { "id": "left", "type": "scale", "params": { "gain": "$volume" } },
#     { "id": "right", "type": "scale", "params": { "gain": "$volume" } },
#     { "id": "l_out", "type": "vector_sink_f32" },
#     { "id": "r_out", "type": "vector_sink_f32" } ],
#   "connections": [
#     { "from_block": "src", "to_block": "left" }, { "from_block": "src", "to_block": "right" },
#     { "from_block": "left", "to_block": "l_out" }, { "from_block": "right", "to_block": "r_out" } ] } }"#;
use aether::blocks::VectorSink;
use aether::variable::Value;

let mut loaded = aether::spec::from_json(text).unwrap();
loaded.set_variable("volume", 2.0_f32).unwrap(); // or loaded.handle().set_variable(..)
loaded.run();
assert_eq!(loaded.get::<VectorSink<f32>>("l_out").unwrap().data(), &[2.0, 4.0]);
assert_eq!(loaded.get::<VectorSink<f32>>("r_out").unwrap().data(), &[2.0, 4.0]);
assert_eq!(loaded.variable("volume"), Some(Value::F32(2.0)));
```

A live variable declared inside a scope has one copy per scope instance,
named by its dotted path (`"stage.factor"`), just like an ordinary
variable.

In code, declare one with `fg.add_variable(name, value)` and bind params
to it with `fg.bind_variable(name, block, param)`.
Binding sets the param to the variable's current value.
The variable's type is the type of its starting value.
For limits or writers (below), declare it with
`fg.declare_variable(LiveVariable::new(name, value).at_least(0.0).writers(Writers::EXTERNAL))`.

A param that follows a live variable changes only through it.
Setting the param directly is refused with `ControlError::NotPermitted`
("'amp:gain' follows live variable 'volume'; set the variable instead"),
so the variable and the params that follow it can't drift apart.
A param follows at most one variable.

## Who may set a value

Every live param and live variable has a set of **writers**: who may
change it while the flowgraph runs.

| Writer | Means |
|--------|-------|
| `external` | Code: `Flowgraph::set`, a `Handle` from `fg.handle()`, and the Python and C bindings. |
| `graph` | Blocks in the flowgraph, such as a `setter`, through the handle from `ctx.handle()`. |
| `owner` | The block a param belongs to, through `Handle::publish_param` (params only). |

A live param or variable may be set by `external` and `graph` unless it
says otherwise.
A spec variable can narrow that with `"writers"`:

```json
{ "id": "ceiling", "type": "f32", "value": "0.7", "live": true, "writers": ["external"] }
```

Code may now set `ceiling`, but a `setter` block that targets it fails
to load.
With `"writers": ["graph"]`, it's the other way around: only setter
blocks may set it, and `fg.set("ceiling", …)` is refused.

A param declares its writers on its `ParamDescriptor`: `.live()` is
`external` and `graph`, `.owned()` is `owner`, and
`.writers(Writers::EXTERNAL)` names them exactly.

Every refused write is a `ControlError::NotPermitted { target, writer,
allowed, follows }`: who tried (`writer`), who may (`allowed`), and, for
a param that follows a variable, which one.
Anyone may read any live value.

## Sharing a variable between threads

A live variable is normally read through the flowgraph
(`handle.variable(name)`), which takes the flowgraph's lock.
Give it an `access` and its value is also shared, so any thread can read
it directly:

```json
{ "id": "volume", "type": "f32", "value": "0.5", "live": true, "access": "atomic" }
```

| `access` | Reading costs | Types |
|----------|---------------|-------|
| `safe` | A lock of its own | any |
| `atomic` | One atomic load | `i32`, `f32`, `usize`, `bool` |

`"unsafe"` is the older name for `"atomic"`, and still loads.

```rust,ignore
let volume = loaded.shared::<f32>("volume")?; // a SharedReader<f32>
std::thread::spawn(move || println!("volume is {}", volume.get()));
```

A `SharedReader` only reads: changes still go through the flowgraph, so
they're checked, respect the variable's writers, and reach every param
that follows it.
A change shows in the reader as soon as it's made; the params that follow
the variable change between rounds, as always.
`T` is the type as Rust holds it (`String` for a `path`).
Asking for a variable without an access is `ControlError::NotShared`.
In code, declare one with `LiveVariable::new(name, value).access(Access::Atomic)`.

On a variable that isn't live, `access` is checked but does nothing.

## Reacting to changes

`handle.subscribe(target, hook)` runs a hook after every change to a live
param or live variable, so code can react to a change instead of polling
for it:

```rust
use std::sync::{Arc, Mutex};
use aether::control::Change;
use aether::spec::Params;
use aether::variable::Value;
use aether::Flowgraph;

let mut fg = Flowgraph::new();
fg.add_kind("scale", "amp", &Params::new().with("gain", "1"), None).unwrap();
fg.add_variable("volume", 1.0_f32).unwrap();

let handle = fg.handle();
// Keep the gain at twice the volume.
handle
    .subscribe("volume", |change: &Change, ctl| {
        ctl.set("amp:gain", change.value.to_f32().unwrap() * 2.0)
    })
    .unwrap();
let heard = Arc::new(Mutex::new(Vec::new()));
let log = heard.clone();
handle
    .subscribe("amp:gain", move |change: &Change, _| {
        log.lock().unwrap().push(change.value.clone());
        Ok(())
    })
    .unwrap();

handle.set("volume", 3.0_f32).unwrap();
fg.run();
assert_eq!(*heard.lock().unwrap(), [Value::F32(6.0)]);
```

The rules:

- A hook runs once per change, after the change is applied: for a
  param, once its block has accepted the value; for a variable, once
  it's set.
- Hooks run on the thread that runs the flowgraph, between rounds,
  where queued changes are applied, so no block sees a value change in
  the middle of `work()`.
  A change made directly on the flowgraph (`fg.set`, `fg.set_variable`)
  runs its hooks before the call returns.
- A hook gets a `Change { target, value }` and a handle.
  Changes it makes through the handle are queued and applied straight
  after it, in the same step, and run their own hooks, up to
  `HOOK_DEPTH` (8) rounds deep.
  A chain that goes deeper (a cycle of hooks, say) is stopped and
  reported as `ControlError::HookLoop`.
- A hook that returns an error is reported as `ControlError::HookFailed`.
  Both kinds of error are kept for `fg.take_control_errors()`.
- The handle a hook gets makes changes as the subscribing handle does,
  so it has the same [writers](#who-may-set-a-value).
  Prefer it to a handle the hook captures, which would keep the
  flowgraph's shared state alive until the hook is unsubscribed or the
  flowgraph is dropped.

`handle.unsubscribe(id)` stops a hook, using the id `subscribe` returned.
Python's `Handle.subscribe(target, callback)` and C's
`aether_handle_subscribe` work the same way.

## Switching with `select` and `route`

`select_f32` and `select_i32` pass one of two inputs (`a` and `b`)
through and drop whatever arrives on the other.
`route_f32` and `route_i32` send their input to one of two outputs.
Both have a live `active` param: 0 for `a`, 1 for `b`.
For more than two choices, chain them.

A `select` finishes once every connected input has closed; an input
left unconnected is ignored.
Because the inactive input is drained, a live source that isn't selected
doesn't pile up.
It does keep running, though, so a file source that isn't selected is
still read.

```json
{
  "version": "0.0.0",
  "name": "switchable",
  "scope": {
    "id": "global",
    "variables": [{ "id": "source", "type": "i32", "value": "0", "live": true }],
    "blocks": [
      { "id": "low", "type": "signal_source", "params": { "frequency_hz": 2.0, "sample_rate_hz": 100.0, "amplitude": 1.0, "num_samples": 50 } },
      { "id": "high", "type": "signal_source", "params": { "frequency_hz": 20.0, "sample_rate_hz": 100.0, "amplitude": 1.0, "num_samples": 50 } },
      { "id": "pick", "type": "select_f32", "params": { "active": "$source" } },
      { "id": "dst", "type": "vector_sink_f32" }
    ],
    "connections": [
      { "from_block": "low", "to_block": "pick" },
      { "from_block": "high", "to_block": "pick", "to_port": 1 },
      { "from_block": "pick", "to_block": "dst" }
    ]
  }
}
```

Setting `source` to 1 while it runs switches to the 20 Hz tone.

## Changing the graph while it runs

`select` and `route` switch between paths that are all built in advance.
To change the graph itself, add, remove, or replace blocks and
connections with an `Edit`:

```rust
use aether::blocks::{VectorSink, VectorSource};
use aether::spec::Params;
use aether::Flowgraph;

let mut fg = Flowgraph::new();
let src = fg.add(VectorSource::new("src", vec![1.0_f32, 2.0]));
let dst = fg.add(VectorSink::<f32>::new("dst"));
fg.connect(src, 0, dst, 0).unwrap();

// Put a gain between the two.
let mut edit = fg.edit();
let amp = edit.add_kind("scale", "amp", &Params::new().with("gain", "10")).unwrap();
edit.disconnect(src, 0, dst, 0)
    .connect(src, 0, amp, 0)
    .connect(amp, 0, dst, 0);
fg.apply(edit).unwrap();

fg.run();
assert_eq!(fg.get::<VectorSink<f32>>(dst).unwrap().data(), &[10.0, 20.0]);
```

An edit is applied whole or not at all.
All its new blocks are built, and every change is checked against the
graph as the changes before it leave it, before anything is applied.
So a failed edit (an unknown block, a missing port, mismatched types, a
replacement that doesn't fit) leaves the graph as it was, and the error
is an `EditError`.
A block an edit adds gets its id and name when it's added to the edit,
so later changes can name it; if the edit fails, or is dropped, the id
is never used.

| Change | `Edit` | Directly on `Flowgraph` |
|---|---|---|
| Add a catalog block | `add_kind(kind, name, params)` | `add_kind` |
| Add a block built in code | `add_with(name, \|\| block)` | `add` |
| Replace a block | `replace_kind(block, kind, params)`, `replace_with(block, \|\| block)` | `replace_kind`, `replace(block, new)` |
| Remove a block | `remove(block)` | `remove(block)` |
| Connect or disconnect | `connect`, `disconnect`, `connect_message`, `disconnect_message` | the same names |

Blocks are named by `BlockId` or by name, and `fg.connections()` lists
every connection.
A removed block's id is never reused, but its name is free for a new
block.

### From another thread

A `Handle` has the same changes: `handle.edit()` and
`handle.apply(edit)`, or one change at a time with `handle.add_kind`,
`handle.connect`, `handle.remove`, `handle.replace_kind`, and so on.
They are queued and applied between rounds, like param changes.
Blocks can't move between threads, so a handle only takes recipes: a
catalog kind and its params, or a closure (`add_with`,
`replace_with`) that builds the block on the thread running the
flowgraph.
A queued edit that fails is reported through
`take_control_errors()` as a `ControlError::Edit`.

`fg.run()` returns once a round makes no progress.
For a flowgraph that's changed from outside while it runs, use
`fg.run_until_stopped()`: when nothing has work, it sleeps until a change
is queued or `handle.stop()` is called.

### What happens to the stream

- An input closes once it has at least one upstream and every one of
  them has closed.
  An input with no upstream doesn't close; it waits.
  So removing or disconnecting a block never ends the stream downstream
  of it.
- A block that finished because its inputs closed starts again when an
  input opens: a new upstream is connected, or the finished one is taken
  away.
  Its outputs reopen, and the blocks downstream of it start again too.
  A source that ran out stays finished unless it's replaced.
- A replacement keeps the old block's id, name, and connections, so it
  must have the ports those connections use, with the same types.
  Items and messages waiting on the old block's inputs move to the
  replacement; whatever the old block held inside itself is lost.
  Params that followed a live variable follow it again, where the
  replacement has them.
- A removed block's waiting items are dropped with it.
  Items it already pushed downstream stay there.
- A block added while the flowgraph runs runs after the blocks already
  in it.
  If it's upstream of them, its items reach them a round later.

### Replacing a source that ran out

`handle.on_finished(block, hook)` runs a hook each time a block finishes,
between rounds.
Changes the hook makes are applied before the next round, so it can
replace a source before anything downstream finishes for good:

```rust
use aether::blocks::{VectorSink, VectorSource};
use aether::spec::Params;
use aether::Flowgraph;

let mut fg = Flowgraph::new();
let src = fg.add(VectorSource::new("src", vec![1.0_f32]));
let dst = fg.add(VectorSink::<f32>::new("dst"));
fg.connect(src, 0, dst, 0).unwrap();

let mut reopened = 0;
fg.handle()
    .on_finished("src", move |_, handle| {
        reopened += 1;
        if reopened <= 2 {
            let items = Params::new().with("items_f32", (reopened + 1).to_string());
            handle.replace_kind("src", "vector_source_f32", &items)?;
        }
        Ok(())
    })
    .unwrap();

fg.run();
assert_eq!(fg.get::<VectorSink<f32>>(dst).unwrap().data(), &[1.0, 2.0, 3.0]);
```

A device source that reopens its device would do the same in its hook,
or, if reopening is slow, from a thread of its own through a handle.

## Changing things from inside the graph

The `setter` block makes a change whenever a message arrives.
Its `target` is a [target](#targets): `block:param` for a param of a
block in the same scope, or the name of a live variable visible from
it (looked up like a `$name` reference), which also changes every param
following it.

`param_setter` (with `block` and `param`) and `variable_setter` (with
`variable`) do the same with the target split into params.

The new value is the `value` param if it is set, or otherwise the
message's text.
So a `threshold` alert, whose text isn't a number, can still set a gain
to a fixed value.
This mutes a tone from the round after it first goes above 0.9:

```json
{
  "version": "0.0.0",
  "name": "mute_on_peak",
  "scope": {
    "id": "global",
    "blocks": [
      { "id": "tone", "type": "signal_source", "params": { "frequency_hz": 5.0, "sample_rate_hz": 100.0, "amplitude": 1.0, "num_samples": 20 } },
      { "id": "watch", "type": "threshold", "params": { "threshold": 0.9 } },
      { "id": "gain", "type": "scale", "params": { "gain": 1.0 } },
      { "id": "dst", "type": "vector_sink_f32" },
      { "id": "mute", "type": "setter", "params": { "target": "gain:gain", "value": "0" } }
    ],
    "connections": [
      { "from_block": "tone", "to_block": "watch" },
      { "from_block": "watch", "to_block": "gain" },
      { "from_block": "gain", "to_block": "dst" }
    ],
    "message_connections": [{ "from_block": "watch", "to_block": "mute" }]
  }
}
```

A setter changes things through the flowgraph's handle, so its change
applies at the start of the next round.
A change that fails, such as message text that isn't a number, is kept
for `take_control_errors()`.
Setters need the flowgraph's handle when they are built, so they can be
used in specs and with `fg.add_kind`, but not built on their own with
`catalog::instantiate`.

## Making your own blocks tunable

The quickest way is `#[derive(BlockParams)]` from the `aether-derive`
crate (see [Deriving params](#deriving-params)).
By hand, override `Block::set_param`:

```rust,ignore
fn set_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError> {
    match name {
        "limit" => self.limit = value.to_f32()?,
        _ => return Err(ParamError::Unknown),
    }
    Ok(())
}
```

Return `ParamError::Unknown` for any param that can't change, and
`ParamError::Invalid(reason)` for a value you refuse.
`Value::to_f32`, `to_i32`, `to_usize`, and `to_bool` convert leniently
(text is parsed), so the block works whether or not it has a catalog
entry.
In the block's catalog entry, mark the param with `.live()`:

```rust,ignore
.param(ParamDescriptor::required("limit", DataType::F32, "1.0", "The largest magnitude.").live())
```

The catalog tests check that every live param is accepted by the built
block, and that every other param is refused.

### Deriving params

The optional `aether-derive` crate writes all of this from the struct.
Mark each param field with `#[param(...)]`; its type comes from the
field's Rust type (`f32`, `i32`, `usize`, `bool`, `String`, `PathBuf`,
`Vec<f32>`, or `Vec<i32>`) and its docs from the field's `///` comments:

```rust,ignore
use aether::catalog::BlockParams;
use aether_derive::BlockParams;

#[derive(BlockParams)]
struct Clip {
    name: String,
    /// The largest magnitude passed through.
    #[param(live, value = 1.0, at_least = 0.0, on_change = limit_changed)]
    limit: f32,
    /// How many samples it has clipped.
    #[param(owned, value = 0)]
    clipped: usize,
    input: InputPort,
    output: OutputPort,
}

impl Block for Clip {
    // ...
    fn set_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError> {
        self.apply_param(name, value)
    }
}
```

The attributes are the fields of a spec variable, so `limit` above
reads like the variable it could have been:

```json
{ "id": "limit", "type": "f32", "value": "1.0", "live": true, "at_least": 0.0 }
```

| Attribute | Spec variable field | Means |
|-----------|---------------------|-------|
| `id = "text"` | `"id"` | The param's name, if not the field's. |
| `type = "path"` | `"type"` | The param's type, if not the field's own (a `String` field can be a `path`). Checked against the field's type when it compiles. |
| `value = 1.0` | `"value"` | The param is optional, with this default. Without it, the param is required. |
| `live` | `"live": true` | The param can change while the block runs, by code and by blocks in the flowgraph. |
| `writers = ["external"]` | `"writers"` | Exactly who may change it while it runs (see [Who may set a value](#who-may-set-a-value)). Implies `live`. |
| `doc = "text"` | `"doc"` | The param's docs, if not the field's `///` comments. |
| `at_least = n`, `at_most = n` | `"at_least"`, `"at_most"` | Limits on a number, or on every number in a list. |
| `one_of = ["a", "b"]` | `"one_of"` | The allowed strings. |
| `owned` | — | The block changes it itself: shorthand for `writers = ["owner"]`. |
| `suggested = 0.5` | — | For a required param, the value a front end pre-fills. Defaults to a zero value of the type. |
| `on_change = method` | — | Calls `self.method()` after a live change is applied. |

Values may be Rust literals (`1.0`, `-3`, `true`, `"text"`, `[1, 2]`)
or the text a spec would hold (`"1.0"`).
A spec variable's `access` has no counterpart: a param's value is always
the block's own field.

The derive implements `BlockParams`: `param_descriptors()` lists the
params, `read_params(ctx)` sets every field from a `BuildContext`,
`param_value(name)` reads one, and `apply_param(name, value)` applies a
live change, converted to the field's type and checked against its
limits.
So a catalog entry is:

```rust,ignore
BlockDescriptor::new("clip", Transform, "Limits every sample to [-limit, limit].")
    .with_params(Clip::param_descriptors())
    .input::<f32>()
    .output::<f32>()
    .build_with(|ctx| {
        let mut clip = Clip::new(ctx.name());
        clip.read_params(ctx)?;
        Ok(Box::new(clip))
    })
```

Outside the catalog, `fg.add_tunable(Clip::new("clip"))` adds it with
the same checks.
The built-in blocks don't use the derive, because the core crate
doesn't depend on any add-on.

### Declaring params without a catalog entry

A block that implements `aether::catalog::BlockParams` declares its
params (types, limits, which are live) and reports their values.
Add it with `fg.add_tunable(block)` instead of `fg.add(block)`, and the
flowgraph checks changes to it before queuing them and knows its live
params' values from the start, exactly as for a catalog block.
The same declarations can fill a catalog entry with
`BlockDescriptor::with_params(MyBlock::param_descriptors())`.

### Params a block sets itself

Some params are changed by the block itself: an automatic gain control
adjusting its gain, say.
Declare such a param with `.owned()` (its only writer is `owner`).
It can be read while running, but setting it or binding it to a
variable is refused with `ControlError::NotPermitted`.
The block reports each new value with
`handle.publish_param(name, param, value)`, on the handle it got from
`ctx.handle()` (or `fg.handle()`), so `param` stays current.
