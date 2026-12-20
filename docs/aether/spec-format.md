# Spec files

A **spec file** describes a flowgraph as data instead of code. You can
write one by hand, generate one, or build one visually in the
[studio](../studio/user-guide.md). Aether reads and writes three
equivalent formats: **JSON**, **TOML**, and **XML**. The format is
chosen from the file extension.

Every example on this page that has a `version` field is loaded and run
by the test suite, so the examples always match the loader.

## A first spec

```json
{
  "version": "0.0.0",
  "name": "doubler",
  "description": "Scales a few numbers and collects them.",
  "scope": {
    "id": "global",
    "blocks": [
      { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0, 2.0, 3.0] } },
      { "id": "gain", "type": "scale", "params": { "gain": 2.0 } },
      { "id": "dst", "type": "vector_sink_f32" }
    ],
    "connections": [
      { "from_block": "src", "to_block": "gain" },
      { "from_block": "gain", "to_block": "dst" }
    ]
  }
}
```

Load and run it from Rust:

```rust
use aether::blocks::VectorSink;

# let path = std::env::temp_dir().join(format!("aether-doc-{}.json", std::process::id()));
# std::fs::write(&path, r#"{ "version": "0.0.0", "name": "doubler", "scope": { "id": "global",
#   "blocks": [
#     { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0, 2.0, 3.0] } },
#     { "id": "gain", "type": "scale", "params": { "gain": 2.0 } },
#     { "id": "dst", "type": "vector_sink_f32" } ],
#   "connections": [ { "from_block": "src", "to_block": "gain" }, { "from_block": "gain", "to_block": "dst" } ] } }"#).unwrap();
let mut loaded = aether::spec::from_file(&path).unwrap();
loaded.run();
let out = loaded.get::<VectorSink<f32>>("dst").unwrap();
assert_eq!(out.data(), &[2.0, 4.0, 6.0]);
# std::fs::remove_file(&path).ok();
```

## The header

| Field | Required | Meaning |
|-------|----------|---------|
| `version` | yes | Must equal the version of the `aether` crate reading it (currently `0.0.0`). A mismatch is a `LoadError::VersionMismatch`. |
| `name` | yes | The flowgraph's name. |
| `description`, `author`, `license` | no | Free text. Kept on `LoadedFlowgraph`. |
| `scope` | yes | The root scope, which holds everything else. Its `id` is conventionally `global`. |

## Scopes

A scope holds the following fields. Every list is optional.

| Field | Contents |
|-------|----------|
| `id` | The scope's name (`name` is accepted as an alias). |
| `settings` | Scope settings. Currently only `message_buffer` (see [Messages](#message-connections)). |
| `variables` | Named, typed values that params can reference. |
| `blocks` | The blocks in this scope. |
| `connections` | Data connections between them. |
| `message_connections` | Message connections between them. |
| `listen` | Listeners and the filters that choose what they hear. |
| `channels` | Overrides of channels' planes and policies (root scope only). |
| `scopes` | Child scope **definitions**, which are instantiated with `scope_ref`. |
| `flows` | Reserved for future use. Loaded and ignored. |

## Blocks

```json
{ "id": "gain", "type": "scale", "params": { "gain": "0.5" } }
```

- `id` must be unique within its scope. In the studio it also can't
  contain `.`, `$`, `/`, or whitespace, because ids become parts of
  dotted paths and `$` references.
- `type` is a block kind from the [Block reference](blocks.md), or one
  of the structural kinds `entry`, `exit`, and `scope_ref` described in
  [Reusable scopes](#reusable-scopes). It can also be `"$name"`, a
  `string` variable holding the kind (see
  [Choosing at load time](#choosing-at-load-time)).
- `params` sets the kind's params. Required params must be present.
  Optional ones fall back to their defaults. A param the kind doesn't
  declare is an error (`LoadError::UnknownParam`), so typos don't pass
  silently.
- `settings` can override the scope's `message_buffer` for one block.
- `enabled` leaves the block out when it is false (see
  [Choosing at load time](#choosing-at-load-time)).

### Param values

- **Scalars** can be strings or plain values: `"0.5"`, `0.5`, `"20"`,
  `20`, `"true"`, and `true` all work.
- **Lists** (`items_f32`, `items_i32`) can be an array (`[1.0, 2.0]`) or
  a comma-separated string (`"1.0, 2.0"`). In XML, repeat the element
  once per item.
- **Variable references**: a value written as `"$name"` takes its value
  from a variable visible to the block (see [Variables](#variables)).
  Params and variables share one set of types, so any param, lists
  included, can take a variable. The variable's type must match the
  param's, except that a `usize` param also takes an `i32` variable
  (if it isn't negative), a `path` param a `string` variable, and an
  `f32_list` param an `i32_list` variable.
- **Limits**: some params have limits, shown with their type in the
  [Block reference](blocks.md), such as `usize (≥ 1)`. A value outside
  them is a load error, whether it's written in the spec or comes from
  a variable, and it's refused when it's set while running.
- **Paths** are used as given. A relative path is resolved against the
  process's working directory, not against the spec file. The studio's
  Run button resolves them against the spec file's directory instead.

## Connections

```json
{ "from_block": "src", "from_port": 0, "to_block": "sum", "to_port": 1 }
```

`from_port` and `to_port` default to `0`, which covers every block with
a single input or output. Multi-input blocks use `to_port` to pick an
input: for `add`, `subtract`, and the other two-input operators, input
0 is `a` and input 1 is `b`. A block may appear as `from_block` in
several connections. Each connection receives a copy of everything it
produces.

The ports' item types must match, or loading fails with a
`LoadError::Connect` that names both types.

```json
{
  "version": "0.0.0",
  "name": "difference",
  "scope": {
    "id": "global",
    "blocks": [
      { "id": "a", "type": "vector_source_f32", "params": { "items_f32": "10, 20, 30" } },
      { "id": "b", "type": "vector_source_f32", "params": { "items_f32": "1, 2, 3" } },
      { "id": "diff", "type": "subtract" },
      { "id": "out", "type": "vector_sink_f32" },
      { "id": "copy", "type": "vector_sink_f32" }
    ],
    "connections": [
      { "from_block": "a", "to_block": "diff", "to_port": 0 },
      { "from_block": "b", "to_block": "diff", "to_port": 1 },
      { "from_block": "diff", "to_block": "out" },
      { "from_block": "diff", "to_block": "copy" }
    ]
  }
}
```

## Message connections

Message connections have the same shape as direct connections, but they
live in `message_connections` and address emitters and listeners, which
are numbered separately. They connect blocks within one scope instance and
don't pass through `entry`/`exit` boundaries. Each one makes the listener
hear exactly that emitter; [`listen`](#listening) entries choose emitters
by filter instead.

`settings.message_buffer` caps how many waiting messages each listener in
the scope holds. Once a listener is full, the oldest message is dropped.
Leave it out for no limit. A block's own `settings.message_buffer`
overrides the scope's value.

```json
{
  "version": "0.0.0",
  "name": "alerts",
  "scope": {
    "id": "global",
    "settings": { "message_buffer": 8 },
    "blocks": [
      {
        "id": "tone",
        "type": "signal_source",
        "params": { "frequency_hz": 5.0, "sample_rate_hz": 100.0, "amplitude": 1.0, "num_samples": 20 }
      },
      { "id": "watch", "type": "threshold", "params": { "threshold": 0.9 } },
      { "id": "capture", "type": "vector_sink_f32" },
      { "id": "log", "type": "message_log" }
    ],
    "connections": [
      { "from_block": "tone", "to_block": "watch" },
      { "from_block": "watch", "to_block": "capture" }
    ],
    "message_connections": [{ "from_block": "watch", "to_block": "log" }]
  }
}
```

## Listening

A `listen` entry lets a listener hear every emitter its `filters` admit,
instead of one emitter at a time. Each entry names the listening `block`
and its `port` (an index or a name, `0` if left out). A filter is either
the name of a registered filter or a map. The list admits what any of
its filters admits.

| Filter field | Admits emitters… |
|--------------|------------------|
| `use` (with `params`) | that the registered filter of that name admits: `everything`, `upstream`, `downstream` (`depth`, default 1), `same_scope`, or one an extension adds |
| `from` | of these blocks (ids or dotted paths in this scope) |
| `ports` | with these port names |
| `types` | sending these types (`f32`, `i32`, `string`, …) |
| `scope` | of blocks inside this scope instance |
| `upstream` / `downstream` | within this many wires of the listener's block, against or along the data flow |
| `any` / `all` / `not` | combine other filters |

Every field a map gives must admit an emitter for the map to admit it.
`policies.loss` overrides the listener's loss policy (`lossless`,
`drop_oldest` or `drop_newest`, the last two with a `capacity` param).
`enabled` works as it does on connections.

```json
"listen": [
  { "block": "log", "filters": ["upstream", { "from": ["stage.watch"], "types": ["f32"] }] },
  {
    "block": "audit",
    "port": "listen0",
    "filters": ["everything"],
    "policies": { "loss": { "kind": "drop_oldest", "params": { "capacity": 64 } } }
  }
]
```

See [Flows, channels and policies](flows.md#routing-indirect-flow-spec-authors)
for how filters choose streams.

## Channels

The root scope's `channels` section overrides [channels](flows.md) for
this flowgraph, by name. Each entry sets a `plane`, `policies`, or both.
A policy is a registered name, or a map with its `kind` and `params`.
Only the root scope may have `channels`, and only channels that exist
can be overridden; spec authors can't define new ones.

| Policy | Built-in choices |
|--------|------------------|
| `lifecycle` | `all_closed`, `any_closed`, `none` (indirect channels must keep `none`) |
| `loss` | `lossless`, `drop_oldest`, `drop_newest` (both with a `capacity`) |
| `execution` | `every_round`, `on_arrival` (with an optional `budget`) |
| `unrouted` | `drop`, `log` |

```json
"channels": {
  "messages": { "plane": "data" },
  "errors": {
    "policies": {
      "loss": { "kind": "drop_oldest", "params": { "capacity": 64 } },
      "unrouted": "drop"
    }
  }
}
```

In TOML, `[scope.channels.messages]` with `plane = "data"`; in XML,
`<channels><messages><plane>data</plane></messages></channels>`.
`"messages": { "plane": "data" }` delivers messages in the same rounds
as data, one deterministic sequence instead of a thread of their own.

## Variables

```json
{ "id": "gain_var", "type": "f32", "value": "0.5", "access": "safe" }
```

| Field | Meaning |
|-------|---------|
| `id` | Unique within its scope. Referenced as `$id`. |
| `type` | One of `i32`, `f32`, `usize`, `bool`, `string`, `path`, `f32_list`, `i32_list`: the same types params have. There is no type inference. |
| `value` | Text, parsed according to `type`. A list is comma-separated, optionally in brackets (`"1.0, 2.5"` or `"[1.0, 2.5]"`). An invalid value is a load error. |
| `live` | `true` makes the variable changeable while the flowgraph runs. Every param that references it follows it, so each must be a live param. Without it, a `$name` reference is resolved once, when the spec loads. See [Live variables](live-control.md#live-variables). |
| `writers` | For a live variable, who may set it while it runs: `["external"]` (code), `["graph"]` (setter blocks), or both, the default. See [Who may set a value](live-control.md#who-may-set-a-value). |
| `access` | For a live variable, shares its value so other threads can read it directly: `safe` (under a lock, any type) or `atomic` (lock-free, for `i32`, `f32`, `usize`, and `bool`; `unsafe` is the older name). See [Sharing a variable between threads](live-control.md#sharing-a-variable-between-threads). Checked, but without effect, on a variable that isn't live. |
| `doc` | What the variable is for. Optional. |
| `at_least`, `at_most` | Limits on a number, or on every number in a list. Checked when the spec loads (including values given at load time) and whenever a live variable is set. |
| `one_of` | The allowed strings, as a list. Checked like the limits above. |

These fields are the same ones `#[derive(BlockParams)]` takes for a
block's params (see [Deriving params](live-control.md#deriving-params)).

**Lookup** walks outward. A block can use a variable declared in its own
scope or in any enclosing scope. A closer declaration shadows a farther
one with the same name.

After loading, `loaded.variable("gain_var")` returns its `Value`: the
current value for a live variable, and the loaded value otherwise.

## Choosing at load time

A spec can describe several variants of a pipeline and pick one when it
loads.
Three things can depend on variables:

| Field | Takes | Effect |
|-------|-------|--------|
| `enabled` on a block or connection | `true`, `false`, `"$name"` (a `bool` variable), or any of those negated with `!` | When false, the block or connection is left out. Every connection to or from a left-out block is left out too. |
| A block's `type` | `"$name"` (a `string` variable) | The block's kind is the variable's value. |
| A `scope_ref`'s `scope` param | `"$name"` (a `string` variable) | The scope to instantiate is the variable's value. |

This spec reads from a file or from a generated tone, depending on
`use_file`:

```json
{
  "version": "0.0.0",
  "name": "pick_a_source",
  "scope": {
    "id": "global",
    "variables": [
      { "id": "use_file", "type": "bool", "value": "false" },
      { "id": "sink", "type": "string", "value": "vector_sink_f32" }
    ],
    "blocks": [
      { "id": "file", "type": "csv_file_source_f32", "params": { "path": "in.csv" }, "enabled": "$use_file" },
      {
        "id": "tone",
        "type": "signal_source",
        "params": { "frequency_hz": 5.0, "sample_rate_hz": 100.0, "amplitude": 1.0, "num_samples": 20 },
        "enabled": "!$use_file"
      },
      { "id": "dst", "type": "$sink" }
    ],
    "connections": [
      { "from_block": "file", "to_block": "dst" },
      { "from_block": "tone", "to_block": "dst" }
    ]
  }
}
```

A left-out block is never built, so the missing `in.csv` doesn't matter
unless `use_file` is true.
It also has no entry in the loaded flowgraph: `loaded.block_id("file")`
returns `None`.
`entry` and `exit` blocks can't have an `enabled` condition, because
leaving one out would renumber the scope's ports.

To choose without editing the file, give variable values when loading.
They are parsed as each variable's declared type, and they win over a
`scope_ref`'s `variable_overrides` and over the declared value.
A variable inside a scope instance takes its dotted path:

```rust,no_run
use aether::spec::{self, LoadOptions};

let options = LoadOptions::new()
    .variable("use_file", true)
    .variable("sink", "print_sink_f32")
    .variable("stage.factor", 2.5);
let mut loaded = spec::from_file_with("pipeline.json", &options).unwrap();
loaded.run();
```

Naming a variable the spec doesn't declare is a
`LoadError::UnknownVariableOverride`, so a typo can't go unnoticed.

## Reusable scopes

A scope listed under `scopes` is a **definition**, like a function. It
does nothing until a `scope_ref` block instantiates it, and it can be
instantiated any number of times. Each instance gets fresh copies of its
blocks and variables.

Inside a definition, two structural block kinds mark where data crosses
the boundary:

- **`entry`**: one input port of the scope. Its single outgoing
  connection says where incoming data goes.
- **`exit`**: one output port of the scope. Its single incoming
  connection says what leaves.

The *n*th `entry` (in declaration order) becomes input port *n* of every
`scope_ref` to that scope, and the *n*th `exit` becomes output port *n*.
`entry` and `exit` are virtual. They are spliced away at load time and
cost nothing at runtime.

A `scope_ref` has one required param, `scope`, which names a definition
visible from where it's used: one in the same scope's `scopes`, or in
an enclosing scope's. It may also set `variable_overrides`, which
replaces the *value* (not the type) of the definition's own variables
for that one instance.

```json
{
  "version": "0.0.0",
  "name": "scoped",
  "scope": {
    "id": "global",
    "scopes": [
      {
        "id": "double_it",
        "variables": [{ "id": "factor", "type": "f32", "value": "2.0" }],
        "blocks": [
          { "id": "in", "type": "entry" },
          { "id": "mul", "type": "scale", "params": { "gain": "$factor" } },
          { "id": "out", "type": "exit" }
        ],
        "connections": [
          { "from_block": "in", "to_block": "mul" },
          { "from_block": "mul", "to_block": "out" }
        ]
      }
    ],
    "blocks": [
      { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0, 2.0, 3.0] } },
      { "id": "stage1", "type": "scope_ref", "params": { "scope": "double_it" } },
      {
        "id": "stage2",
        "type": "scope_ref",
        "params": { "scope": "double_it", "variable_overrides": [{ "id": "factor", "value": "10.0" }] }
      },
      { "id": "dst", "type": "vector_sink_f32" }
    ],
    "connections": [
      { "from_block": "src", "to_block": "stage1" },
      { "from_block": "stage1", "to_block": "stage2" },
      { "from_block": "stage2", "to_block": "dst" }
    ]
  }
}
```

Rules the loader enforces, each a `LoadError::Scope`:

- `entry` and `exit` only appear inside a definition, never in the root
  scope.
- Each `entry` and `exit` has exactly one internal connection, to a
  concrete block. An `entry` can't connect straight to an `exit`.
- A scope can't reference itself, directly or through its descendants.
- `variable_overrides` can only name variables the definition declares.
- A `scope_ref` port index must exist (input *n* needs an *n*th
  `entry`).

**Blocks are not inherited.** Variables and scope definitions are
visible from nested scopes, but blocks are not. A scope's connections
can only name blocks declared in that same scope, including its
`scope_ref`s.

**Dotted ids.** Blocks and variables inside an instance are reachable by
path: in the spec above, `loaded.get::<VectorSink<f32>>("dst")`
gives the root sink, `loaded.variable("stage2.factor")` returns `10.0`,
and a block inside a nested instance would be `"stage1.mul"`.

## TOML and XML

The three formats share one schema. This TOML spec is the same as the
first example on this page:

```toml
version = "0.0.0"
name = "doubler"

[scope]
id = "global"

[[scope.blocks]]
id = "src"
type = "vector_source_f32"
params = { items_f32 = [1.0, 2.0, 3.0] }

[[scope.blocks]]
id = "gain"
type = "scale"
params = { gain = 2.0 }

[[scope.blocks]]
id = "dst"
type = "vector_sink_f32"

[[scope.connections]]
from_block = "src"
to_block = "gain"

[[scope.connections]]
from_block = "gain"
to_block = "dst"
```

In XML, the root element is `<flowgraph>`, and each list item is a
repeated element named after its list:

```xml
<flowgraph>
  <version>0.0.0</version>
  <name>doubler</name>
  <scope>
    <id>global</id>
    <blocks>
      <id>src</id>
      <type>vector_source_f32</type>
      <params>
        <items_f32>1.0</items_f32>
        <items_f32>2.0</items_f32>
        <items_f32>3.0</items_f32>
      </params>
    </blocks>
    <blocks>
      <id>gain</id>
      <type>scale</type>
      <params>
        <gain>2.0</gain>
      </params>
    </blocks>
    <blocks>
      <id>dst</id>
      <type>vector_sink_f32</type>
    </blocks>
    <connections>
      <from_block>src</from_block>
      <to_block>gain</to_block>
    </connections>
    <connections>
      <from_block>gain</from_block>
      <to_block>dst</to_block>
    </connections>
  </scope>
</flowgraph>
```

## Reading, editing, and converting specs

`aether::spec` separates parsing from building, so tools can work with
specs as data:

| Function | Does |
|----------|------|
| `parse(text, format)` / `parse_file(path)` | Text or a file to a `FlowgraphSpec`, without building anything. |
| `serialize(&spec, format)` / `write_file(&spec, path)` | A `FlowgraphSpec` back to text or a file. `parse` reads the output back to an equal spec. |
| `build(spec)` | A `FlowgraphSpec` to a runnable `LoadedFlowgraph`. |
| `build_with(spec, &options)` / `from_file_with(path, &options)` | The same, with variable values chosen at load time (see [Choosing at load time](#choosing-at-load-time)). |
| `from_json` / `from_toml` / `from_xml` / `from_file` | Parse and build in one step. |
| `SpecFormat::from_path(path)` | Picks the format from `.json`, `.toml`, or `.xml`. |

Because a spec round-trips, converting between formats takes two
calls:

```rust
use aether::spec::{self, SpecFormat};

let json = r#"{ "version": "0.0.0", "name": "tiny", "scope": { "id": "global",
  "blocks": [{ "id": "src", "type": "vector_source_i32", "params": { "items_i32": [1, 2] } }] } }"#;

let parsed = spec::parse(json, SpecFormat::Json).unwrap();
let toml = spec::serialize(&parsed, SpecFormat::Toml).unwrap();
assert_eq!(spec::parse(&toml, SpecFormat::Toml).unwrap(), parsed);

// Edit as data, then build.
let mut edited = parsed.clone();
edited.name = "renamed".into();
let loaded = spec::build(edited).unwrap();
assert_eq!(loaded.name, "renamed");
```

## Load errors

Every way a spec can fail to load is a `LoadError` variant with a
readable `Display` message that names the block, param, or scope
involved. The main groups:

| Group | Variants |
|-------|----------|
| Reading | `Parse`, `Io`, `UnsupportedExtension`, `VersionMismatch` |
| Blocks and params | `UnknownBlockKind`, `UnknownParam`, `MissingParam`, `InvalidParamValue`, `DuplicateBlockId`, `UnknownBlockId` |
| Variables | `InvalidVariableType`, `InvalidVariableValue`, `InvalidVariableAccess`, `DuplicateVariableId`, `UnknownVariable`, `VariableTypeMismatch` |
| Wiring and scopes | `Connect` (type mismatch), `Scope` |
| Load-time choices | `Condition` (a bad `enabled` value), `UnknownVariableOverride` |
| Live variables | `LiveParam` (a param that can't follow a live variable) |
| Resources | `BlockIo` (a file or socket failed to open while building) |
