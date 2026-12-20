# Flows, channels and policies

This guide covers how blocks reach each other: the two **flows**, the
**channels** they run on, and the **policies** that set a channel's
rules. It's for both kinds of users:

- **Spec authors** build flowgraphs, in spec files or in Rust code. They
  wire ports and override a channel's policies for one flowgraph.
- **Extension authors** write blocks, channels and policies.

## Terms

| Term | What it is |
|------|------------|
| **Flow** | How a sender reaches a receiver. **Direct**: an output wired to an input. **Indirect**: an emitter heard by listeners. |
| **Channel** | A named set of rules on one flow, run by one plane. Every port is on exactly one channel. |
| **Policy** | One rule of a channel: its *lifecycle* (when a receiving port closes), its *loss* (what happens when a queue is full), or its *execution* (when a block's function for it is called). |
| **Plane** | A scheduling domain that runs the functions of the channels on it: `data` on the thread that calls `run`, `control` on a thread of its own. |
| **Port** | An endpoint on a block: an input or output (direct), or a listener or emitter (indirect). |
| **Stream** | One link between a sending port and a receiving port. An output wired to three inputs has three streams. |

## The core's channels

| Channel | Flow | Plane | Lifecycle | Loss | Execution | Unrouted |
|---------|------|-------|-----------|------|-----------|----------|
| `data` | direct | `data` | `all_closed`: an input closes once all its streams have ended | `lossless` | `every_round`: until the function returns `Done` | — |
| `messages` | indirect | `control` | `none`: a listener never closes | `lossless` | `on_arrival`: when something arrived since the last call | `drop` |
| `errors` | indirect | `control` | `none` | `lossless` | `on_arrival` | `log`: written to standard error |

Every input and output is on `data`, and every listener and emitter on
`messages`, unless its block says otherwise. These are the behaviors the
other guides describe. `errors` is described [below](#errors).

## Policies

| Aspect | Built-in policies |
|--------|-------------------|
| Lifecycle | `all_closed`, `any_closed`, `none` |
| Loss | `lossless`, `drop_oldest` (with a `capacity`), `drop_newest` (with a `capacity`) |
| Execution | `every_round`, `on_arrival` (with an optional `budget`, which the function reads from `cx.budget()`) |
| Unrouted | `drop`, `log`: what happens to an item sent on an indirect channel that no listener hears |

An indirect channel's lifecycle is always `none`: listeners don't close.

A listener given a capacity of its own (`Listener::with_capacity`, or
`settings.message_buffer` in a spec) drops its oldest message once full,
whatever its channel's loss policy is.

## Overriding a channel (spec authors)

Spec authors can't define channels, but can change a channel's plane and
policies for one flowgraph. Every port on the channel follows, including
ports of blocks added later.

```rust
use aether::blocks::{VectorSink, VectorSource};
use aether::channel::{DropOldest, Override};
use aether::Flowgraph;

let mut fg = Flowgraph::new();
let src = fg.add(VectorSource::new("src", vec![1.0_f32, 2.0, 3.0]));
let dst = fg.add(VectorSink::<f32>::new("dst"));
fg.connect(src, 0, dst, 0).unwrap();

fg.override_channel("data", Override::new().loss(DropOldest { capacity: 64 }))
    .unwrap();
assert_eq!(fg.channel("data").unwrap().loss_policy().name(), "drop_oldest");
assert_eq!(fg.channel_overrides()[0].1.aspects(), vec!["loss"]);

fg.run();
assert_eq!(fg.get::<VectorSink<f32>>(dst).unwrap().data(), &[1.0, 2.0, 3.0]);
```

A spec overrides channels in its root scope's `channels` section, by
channel name, with a `plane`, `policies`, or both (see
[Spec files](spec-format.md#channels)):

```json
"channels": {
  "messages": { "plane": "data" },
  "errors": { "policies": { "loss": { "kind": "drop_oldest", "params": { "capacity": 64 } } } }
}
```

Python has `fg.override_channel("messages", plane="data")`, and C
`aether_flowgraph_override_channel(fg, "messages", "{\"plane\": \"data\"}")`.

Overriding a channel the core defines changes behavior the other guides
describe, so the studio warns about it: "overrides built-in channel
'errors': loss".

## Defining a channel (extension authors)

A channel is defined once, for every flowgraph, with
`aether::channel::define`. A port joins it with `on`:

```rust
use aether::channel::{self, Channel, DropOldest, Flow};
use aether::{InputPort, OutputPort};

channel::define(
    Channel::new("preview", Flow::Direct).loss(DropOldest { capacity: 1 }),
)
.unwrap();

// In a block's constructor:
let input = InputPort::new::<f32>().on("preview");
let output = OutputPort::new::<f32>().on("preview");
assert_eq!(input.channel(), "preview");
# let _ = output;
```

A flowgraph refuses a block whose port is on a channel that isn't
defined, or on a channel of the other flow: an edit fails with
`EditError::Channel`, and `Flowgraph::add` panics.

## Planes

Every channel is on a plane, and a block's function for a channel runs
on that channel's plane.

| Plane | Runs | Thread |
|-------|------|--------|
| `data` | `data` by default | the one that calls `run`, in rounds |
| `control` | `messages` and `errors` by default | its own, asleep until something is sent |

Streams never cross planes: both ends of a stream are on one channel.
Blocks cross them. `Threshold`'s `work` runs on the data plane and sends
on `messages`, which wakes the control plane to deliver it.

- A block whose functions are all on one plane is only called by that
  plane. A block with functions on several (`MessageLog`: `work` and
  `handle_messages`) is locked for each call, so its functions never
  run at once.
- Changes to the graph and to params are applied while every plane is
  paused, between rounds.
- A run ends once the data plane has nothing to do, the other planes
  are asleep with nothing waiting, and no changes are queued.
- Blocks must be `Send`, and items and messages too.

When a message is handled, relative to the data, is up to the threads.
To get one deterministic sequence of rounds, put messages on the data
plane:

```rust
use aether::channel::Override;
use aether::Flowgraph;

let mut fg = Flowgraph::new();
fg.override_channel("messages", Override::new().plane("data")).unwrap();
assert_eq!(fg.channel("messages").unwrap().plane_name(), "data");
```

Extension authors add planes with `plane::define("audio")`, and put a
channel on one with `Channel::new(..).plane("audio")`. Every plane other
than `data` runs on a thread of its own, like `control`.

## Routing indirect flow (spec authors)

A wire names both ends. A listener instead names what it wants to hear,
with **filters**, and hears every emitter they admit: one stream per
emitter. The streams follow the graph: a block added later that the
filters admit is heard at once, and one removed stops being heard.

An emitter is heard only if it's on the listener's channel and sends a
type the listener accepts. A typed listener (`Listener::new::<M>()`)
accepts `M`. An untyped one (`Listener::any()`) accepts every type, and
its block reads each message as an `Envelope` and asks what it holds.

| Filter | Admits emitters… |
|--------|------------------|
| `Filter::everything()` | of every block |
| `Filter::from(["watch"])` | of these blocks |
| `Filter::ports(["alerts"])` | with these port names (`emit0` for an unnamed one) |
| `Filter::emitter("watch", 0)` | this one port |
| `Filter::of_type::<i32>()` | sending this type |
| `Filter::scope("stage")` | of blocks inside this scope |
| `Filter::Upstream(n)` | of blocks with a data path of at most `n` wires into the listener's block. `UPSTREAM` is `Upstream(1)`. |
| `Filter::Downstream(n)` | of blocks the listener's block feeds within `n` wires |
| `Filter::SameScope` | of blocks in the listener's block's scope |
| `Filter::payload(test)` | whose messages pass `test`, checked per message as it's sent |

`a.and(b)`, `a.or(b)` and `a.not()` combine them. A list of filters
admits what **any** of them admits, so each filter adds streams.

```rust
use aether::blocks::{MessageLog, Threshold, VectorSource};
use aether::filter::{Filter, UPSTREAM};
use aether::Flowgraph;

let mut fg = Flowgraph::new();
let src = fg.add(VectorSource::new("src", vec![0.5_f32, 2.0]));
let watch = fg.add(Threshold::new("watch", 1.0));
let log = fg.add(MessageLog::new("log"));
fg.connect(src, 0, watch, 0).unwrap();
// `log` hears `watch`, and any block wired straight into it.
fg.listen(log, 0, [Filter::from(["watch"]), UPSTREAM]).unwrap();
assert_eq!(fg.streams().len(), 1);
assert!(fg.route_warnings().is_empty());
fg.run();
```

`connect_message(src, port, dst, port)` is the same as listening with
`Filter::emitter(src, port)`, and `unlisten` takes all of a listener's
filters away. `route_warnings()` names each listener whose filters
admit nothing, which is usually a typo.

Filters given by name, such as `"upstream"`, come from a table that
extension authors add to with `filter::register`. The core's are
`everything`, `upstream` and `downstream` (with a `depth` param, 1 if
left out), and `same_scope`. [Spec files](spec-format.md#listening)
use the same filters, by name or written out.

## Errors

The `errors` channel carries `ErrorReport`s: an `origin` (the block's
name, or `flowgraph`) and a `message`. An error nobody hears is written
to standard error instead of being lost.

- **Blocks** report errors through an emitter made with
  `Emitter::errors()`, by calling `report(message)`. The report's
  origin is the block's name in the flowgraph.
- **The flowgraph** reports its own: every change queued through a
  `Handle` that failed, and every error a block records with
  `Handle::report_error`. `take_control_errors()` still returns them.
  Those nobody hears aren't logged, since the flowgraph keeps them.
- **Spec authors** choose who hears them, the same way as messages. The
  `error_log` block keeps and prints what it hears. `Filter::Flowgraph`
  (`"flowgraph"` in a spec) admits only the flowgraph's own errors.
  `everything` admits them along with every block's.

```rust
use aether::blocks::ErrorLog;
use aether::control::ControlError;
use aether::filter::Filter;
use aether::Flowgraph;

let mut fg = Flowgraph::new();
let log = fg.add(ErrorLog::new("log").quiet());
fg.listen(log, 0, [Filter::everything()]).unwrap();
fg.handle().report_error(ControlError::UnknownBlock("ghost".into()));
fg.run();
let reports = fg.get::<ErrorLog>(log).unwrap().reports();
assert_eq!(reports[0].to_string(), "flowgraph: no block named 'ghost'");
```

In a spec:

```json
"blocks": [{ "id": "errors", "type": "error_log" }],
"listen": [{ "block": "errors", "filters": ["everything"] }]
```

## A function per channel (extension authors)

The scheduler calls one of a block's functions per channel: `handlers`
lists them, and `handle` calls one by its index in that list. By
default, `work` is the `data` channel's function and `handle_messages`
the `messages` channel's. A block with a receiving port on any other
channel needs a function for it, or the flowgraph refuses the block.

```rust
use std::any::Any;
use aether::channel::{self, Channel, Flow};
use aether::indirect::Listener;
use aether::{Block, ChannelCx, Flowgraph, Handler, InputPort, OutputPort, WorkStatus};

channel::define(Channel::new("commands", Flow::Indirect)).unwrap();

struct Gate {
    commands: Listener,
    open: bool,
}

impl Block for Gate {
    fn name(&self) -> &str { "gate" }
    fn num_inputs(&self) -> usize { 0 }
    fn num_outputs(&self) -> usize { 0 }
    fn input(&self, i: usize) -> &InputPort { panic!("no input {i}") }
    fn output(&self, i: usize) -> &OutputPort { panic!("no output {i}") }
    fn num_listeners(&self) -> usize { 1 }
    fn listener(&self, _: usize) -> &Listener { &self.commands }
    fn work(&mut self) -> WorkStatus { WorkStatus::Done }

    fn handlers(&self) -> Vec<Handler> {
        vec![Handler::direct(channel::DATA), Handler::indirect("commands")]
    }

    fn handle(&mut self, handler: usize, cx: &mut ChannelCx) -> WorkStatus {
        match handler {
            0 => self.work(),
            _ => {
                assert_eq!(cx.name(), "commands");
                while let Some(open) = self.commands.try_recv::<bool>() {
                    self.open = open;
                }
                WorkStatus::Ok
            }
        }
    }

    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}

let mut fg = Flowgraph::new();
fg.add(Gate { commands: Listener::new::<bool>().on("commands"), open: false });
fg.run();
```

`#[aether_derive::block]` writes `handlers` and `handle` from
`#[on(direct, "data")]` / `#[on(indirect, "commands")]` attributes on the
block's functions; see the `aether-derive` crate.

A function gets a `ChannelCx`: the channel (with this flowgraph's
overrides), the execution policy's `budget`, and which of the block's
ports on the channel have items `waiting`. On a direct channel,
returning `Done` finishes the function; the block is done once all its
direct functions are. An indirect channel's function never finishes.

## Writing a policy (extension authors)

A policy is a type implementing `Lifecycle` or `Loss`. Registering it by
name lets specs use it:

```rust
use std::sync::Arc;
use aether::channel::policy::{self, Admit, Loss};
use aether::spec::Params;

/// Keeps every other item once more than 8 are waiting.
#[derive(Debug)]
struct Thin;

impl Loss for Thin {
    fn name(&self) -> &str {
        "thin"
    }
    fn admit(&self, len: usize) -> Admit {
        if len > 8 && len % 2 == 1 { Admit::DropNew } else { Admit::Keep }
    }
}

policy::register_loss("thin", |_args: &Params| Ok(Arc::new(Thin)));
assert_eq!(policy::loss("thin", &Params::new()).unwrap().name(), "thin");
```
