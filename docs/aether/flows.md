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
| **Policy** | One rule of a channel: its *lifecycle* (when a receiving port closes) or its *loss* (what happens when a queue is full). |
| **Plane** | The part of the scheduler that runs a channel. |
| **Port** | An endpoint on a block: an input or output (direct), or a listener or emitter (indirect). |
| **Stream** | One link between a sending port and a receiving port. An output wired to three inputs has three streams. |

## The core's channels

| Channel | Flow | Plane | Lifecycle | Loss |
|---------|------|-------|-----------|------|
| `data` | direct | `data` | `all_closed`: an input closes once all its streams have ended | `lossless` |
| `messages` | indirect | `control` | `none`: a listener never closes | `lossless` |

Every input and output is on `data`, and every listener and emitter on
`messages`, unless its block says otherwise. These are the behaviors the
other guides describe.

## Policies

| Aspect | Built-in policies |
|--------|-------------------|
| Lifecycle | `all_closed`, `any_closed`, `none` |
| Loss | `lossless`, `drop_oldest` (with a `capacity`), `drop_newest` (with a `capacity`) |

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

Overriding a channel the core defines changes behavior the other guides
describe, so tools such as the studio warn about it.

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
