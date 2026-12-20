# Writing blocks

There are three levels of custom block, from least to most work:

1. **A closure**, with `Map` (one input) or `BinaryOp` (two inputs). This
   works in code only.
2. **A type that implements `Block`.** This also works in code only.
3. **A catalog entry**, which makes the block usable from spec files and
   the [studio](../studio/user-guide.md) with no other changes.

## 1. Closures

`Map` applies a function to every item and can change the item type.
`BinaryOp` pairs items from two inputs.

```rust
use aether::blocks::{BinaryOp, Map, VectorSink, VectorSource};
use aether::Flowgraph;

let mut fg = Flowgraph::new();
let a = fg.add(VectorSource::new("a", vec![1, 2, 3]));
let b = fg.add(VectorSource::new("b", vec![10, 20, 30]));
let hyp = fg.add(BinaryOp::new("hyp", |x: i32, y: i32| x * x + y * y));
let text = fg.add(Map::new("fmt", |v: i32| format!("<{v}>")));
let out = fg.add(VectorSink::<String>::new("out"));

fg.connect(a, 0, hyp, 0).unwrap();
fg.connect(b, 0, hyp, 1).unwrap();
fg.connect(hyp, 0, text, 0).unwrap();
fg.connect(text, 0, out, 0).unwrap();
fg.run();

assert_eq!(fg.get::<VectorSink<String>>(out).unwrap().data(), &["<101>", "<404>", "<909>"]);
```

`VecBinaryOp` and `VecAdd` / `VecSubtract` / … do the same for
`Vec<f32>` frames.

## 2. Implementing `Block`

A block owns its ports, created once in its constructor, and implements
`work`. The usual shape of `work` for a transform:

1. Pop everything available on the inputs.
2. Push results to the outputs.
3. If the input is closed, close the outputs and return `Done`.
   Otherwise return `Ok` if anything happened and `Idle` if not.

Returning `Idle` instead of `Ok` when nothing happened matters. That's
how the scheduler knows the graph has settled and `run` can return.

```rust
use std::any::Any;

use aether::{Block, BlockReport, Flowgraph, InputPort, OutputPort, WorkStatus};
use aether::blocks::{VectorSink, VectorSource};

/// Limits every sample to `[-limit, limit]` and counts how many it changed.
pub struct Clip {
    name: String,
    limit: f32,
    clipped: usize,
    input: InputPort,
    output: OutputPort,
}

impl Clip {
    pub fn new(name: impl Into<String>, limit: f32) -> Self {
        Self {
            name: name.into(),
            limit,
            clipped: 0,
            input: InputPort::new::<f32>(),
            output: OutputPort::new::<f32>(),
        }
    }
}

impl Block for Clip {
    fn name(&self) -> &str { &self.name }
    fn num_inputs(&self) -> usize { 1 }
    fn num_outputs(&self) -> usize { 1 }
    fn input(&self, idx: usize) -> &InputPort {
        assert_eq!(idx, 0);
        &self.input
    }
    fn output(&self, idx: usize) -> &OutputPort {
        assert_eq!(idx, 0);
        &self.output
    }

    fn work(&mut self) -> WorkStatus {
        let mut did_work = false;
        while let Some(x) = self.input.pop::<f32>() {
            let y = x.clamp(-self.limit, self.limit);
            if y != x {
                self.clipped += 1;
            }
            self.output.push(y);
            did_work = true;
        }
        if self.input.is_closed() {
            self.output.close();
            WorkStatus::Done
        } else if did_work {
            WorkStatus::Ok
        } else {
            WorkStatus::Idle
        }
    }

    // Optional: shown by tools such as the studio after a run.
    fn report(&self) -> Option<BlockReport> {
        Some(BlockReport { summary: format!("{} clipped", self.clipped), series: Vec::new() })
    }

    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}

let mut fg = Flowgraph::new();
let src = fg.add(VectorSource::new("src", vec![-3.0_f32, 0.5, 2.0]));
let clip = fg.add(Clip::new("clip", 1.0));
let out = fg.add(VectorSink::<f32>::new("out"));
fg.connect(src, 0, clip, 0).unwrap();
fg.connect(clip, 0, out, 0).unwrap();
fg.run();

assert_eq!(fg.get::<VectorSink<f32>>(out).unwrap().data(), &[-1.0, 0.5, 1.0]);
assert_eq!(fg.get::<Clip>(clip).unwrap().clipped, 2);
```

Some notes:

- **Sources** have no inputs. They push an item, or a batch, per call
  (the built-in sources emit one per call). When finished, they close
  their outputs and return `Done`.
- **Sinks** have no outputs. `output()` can simply panic, since it is
  never called when `num_outputs()` is 0.
- **Item types** need `Clone + 'static`, because fan-out clones each item.
  The pop and push type must match the type the port was created with.
  A mismatch panics, but `connect` catches the mismatch between blocks
  long before that.
- **Messages:** declare `Listener` / `Emitter` fields,
  override `num_listeners` / `listener` (or `num_emitters` / `emitter`),
  and read listeners in `handle_messages`. Messages must be
  `Clone + Send + Sync`. `Listener::any()` accepts every type: read it
  with `try_recv_envelope` and check what each `Envelope` holds.
  `.named("alerts")` gives a port a name that filters can use. A message-only block returns
  `Done` from its first `work()` call. `Threshold` (sends) and
  `MessageLog` (receives) are complete examples in
  `crates/aether/src/blocks/`.
- **Errors:** declare an `Emitter::errors()` and call `report(message)`
  on it. Spec authors decide who hears it; an error nobody hears is
  written to standard error. See [Errors](flows.md#errors).
- **Blocking I/O** belongs in a `ThreadedSource` closure, not in `work`.
- **Live params:** override `set_param` to let a param change while the
  block runs (see
  [Making your own blocks tunable](live-control.md#making-your-own-blocks-tunable)).
- **Files:** for a new item type in the file blocks and stdin/stdout,
  implement `aether::io::WireFormat` (see [File formats](file-formats.md)).

## 3. Making a block available to specs and the studio

Spec files, the studio, and `catalog::to_json()` all read one list: the
**block catalog** in `crates/aether/src/catalog/builtin.rs`. To publish a
block, add one `BlockDescriptor` there:

```rust,ignore
BlockDescriptor::new("clip", Transform, "Limits every sample to [-limit, limit].")
    .param(ParamDescriptor::required(
        "limit",              // name used in spec files
        DataType::F32,        // how it's parsed and validated
        "1.0",                // value pre-filled for new blocks
        "The largest magnitude passed through.",
    ))
    .input::<f32>()
    .output::<f32>()
    .build_with(|ctx| Ok(Box::new(Clip::new(ctx.name(), ctx.f32("limit")?)))),
```

That is the whole change. The block can now be used in spec files:

- In spec files: `{ "id": "c", "type": "clip", "params": { "limit": 0.8 } }`
  loads, with `$variable` support and error messages for free.
- In the studio: it appears in the palette and the right-click menu,
  with typed ports, a param editor (type, default, docs, inline
  validation, and a `$` picker), and static checks.
- In the docs: the [Block reference](blocks.md) is regenerated from the
  catalog (`AETHER_BLESS=1 cargo test --test docs`), and the docs test
  fails until it has been regenerated.

### The descriptor API

| Builder method | Declares |
|----------------|----------|
| `.param(ParamDescriptor::required(name, kind, suggested, doc))` | A required param. `suggested` pre-fills new blocks. |
| `.param(ParamDescriptor::optional(name, kind, default, doc))` | An optional param and the value used when it's left out. |
| `.param(ParamDescriptor::required(..).live())` | A param that can change while the block runs. The block's `set_param` must accept it. |
| `.param(ParamDescriptor::required(..).at_least(1.0))` | Limits: `.at_least(min)`, `.at_most(max)` (numbers, and every number in a list), and `.one_of(&["a", "b"])` (strings). Checked wherever a value arrives, before the block sees it. |
| `.with_params(list)` | Every param in a list, such as the one `#[derive(Params)]` generates. |
| `.input::<T>()` / `.input_labeled::<T>("a")` | An input, optionally labeled. |
| `.output::<T>()` / `.output_labeled::<T>("a")` | An output, optionally labeled. |
| `.listener::<M>()` / `.emitter::<M>()` | A listener or an emitter, for messages. |
| `.opens_resources()` | Building opens a file or socket, so tools won't build it just to inspect it. |
| `.build_with(fn)` | The constructor. It receives a `BuildContext` and returns `Result<Box<dyn Block>, LoadError>`. |

To declare params on the block's struct fields instead of writing
descriptors by hand, use `#[derive(BlockParams)]` from the optional
`aether-derive` crate and `.with_params(MyBlock::param_descriptors())`;
see [Deriving params](live-control.md#deriving-params).

The type is an `aether::variable::DataType`, the same type variables
have: `I32`, `F32`, `Usize`, `Bool`, `String`, `Path` (a string the
studio offers a file picker for), `F32List`, or `I32List`.

Inside `build_with`, read params through the `BuildContext`:
`ctx.f32("gain")?`, `ctx.usize(..)`, `ctx.bool(..)`, `ctx.string(..)`,
`ctx.path(..)`, `ctx.f32_list(..)`, `ctx.i32_list(..)`, or generically
`ctx.get::<T>(..)` and `ctx.value(..)`. These resolve `$variables`,
apply defaults, check limits, and produce precise `LoadError`s.
`ctx.name()` is the block's id, and `ctx.message_capacity()` is the
`message_buffer` setting that applies to it. A block that changes other
blocks gets the flowgraph's handle from `ctx.handle()?`, and names them
with `ctx.block_path(id)` and `ctx.live_variable(name)`. For a resource that fails
to open, return `LoadError::BlockIo`.

### Mistakes the tests catch

`crates/aether/tests/catalog.rs` builds every catalog entry and fails if:

- `build_with` reads a param the descriptor doesn't declare, or reads
  it as the wrong kind;
- the declared ports (count or types) differ from the built block's;
- kinds or param names repeat, or a default doesn't parse as its kind;
- a param marked `.live()` is refused by the block's `set_param`, or one
  that isn't is accepted.

So a descriptor can't silently drift from the block it builds.

## Limitations

- The catalog is compiled in. An application can't yet register its own
  block kinds at runtime for its specs. A `Catalog::register` API is on
  the roadmap. Until then, application-specific blocks are used from
  code, or added to `builtin.rs`.
- Closure-based blocks (`Map`, `BinaryOp`) can't be described by data,
  so they have no catalog entries.
