# Aether

Aether is a small dataflow library for Rust, modeled on GNU Radio's block/flowgraph design.
You build a **flowgraph** out of independent **blocks**.
Blocks connect through typed ports, and a cooperative scheduler drives them.
You can wire a flowgraph up in code, or describe it in a JSON, TOML, or XML **spec file** and load it at runtime.

- **Sources** produce data (vectors, sine tones, files, stdin, TCP sockets).
- **Transforms** reshape it (map, scale, moving average, arithmetic, thresholds).
- **Sinks** consume it (vectors, printing, files, stdout, message logs).

Blocks can also exchange **messages** over a second channel that is separate from the data stream.
A blocking producer can run on its own thread without stalling the scheduler.

Every block kind a spec can use is described by the **block catalog** (`aether::catalog`): its params, port types, and docs.
An optional studio for building and running pipelines, **`aether-studio`**, is built entirely from the catalog, so new blocks show up in it automatically.
The same goes for the optional **Python** and **C** bindings, which can also implement blocks in those languages.

![aether-studio showing a pipeline after a run](docs/studio.png)

> Status: early development (`0.0.0`).
> The API and spec format may still change in breaking ways.
> See [CHANGES.md](CHANGES.md).

**Documentation:** [docs/](docs/README.md) has guides to the [core concepts](docs/aether/concepts.md), [spec files](docs/aether/spec-format.md), [blocks](docs/aether/blocks.md), [writing blocks](docs/aether/custom-blocks.md), [file formats](docs/aether/file-formats.md), the [studio](docs/studio/user-guide.md), and the [Python](docs/python/guide.md) and [C](docs/c/guide.md) bindings.

## Features

| Area | Feature | Details |
|------|---------|---------|
| Core | `Block` trait | Implement `work()` to write your own block. `WorkStatus` is `Ok`, `Idle`, or `Done`. |
| Core | `Flowgraph` scheduler | Cooperative. Runs blocks' `work` in insertion order until no progress is made, while a control-plane thread delivers messages. Look blocks up by type with `get` / `get_mut`. |
| Core | Typed ports | Item types are checked when you connect. `InputPort` / `OutputPort` with any item type `T: Clone`. |
| Core | Live control | Change live params and live variables while a flowgraph runs, from the flowgraph, a thread-safe `control::Handle`, or `setter` blocks, naming either as a target (`"amp:gain"` or `"volume"`). The flowgraph tracks every live param's current value, and a param that follows a live variable changes only through it. Each live value says who may set it (code, setter blocks, or its own block), and spec variables can carry limits. `Handle::subscribe` runs a hook after a value changes. `Handle::stop` ends a run from another thread. See [Live control](docs/aether/live-control.md). |
| Core | Live editing | Add, remove, and replace blocks and connections between runs or while running, with an all-or-nothing `Edit` from the flowgraph or a `Handle`. Taking a block's upstream away never ends its stream: the input waits for a new one. `run_until_stopped` keeps a flowgraph running for changes, and `Handle::on_finished` can replace a source that ran out. See [Changing the graph while it runs](docs/aether/live-control.md#changing-the-graph-while-it-runs). |
| Core | Fan-out | One output can feed any number of inputs. Each input receives a clone of every item. |
| Core | Multi-input blocks | Inputs are paired element-wise, and the extra items on the longer stream are dropped when the shorter one closes. |
| Messages | Indirect flow | Typed `Emitter` → `Listener` connections, separate from direct flow, handled in their own pass each round. |
| Messages | Listener capacity | Optional bounded listener that drops the oldest message when full. Configured with `settings.message_buffer`. |
| Sources | In-memory and signal | `VectorSource`, `SignalSource` (sine tone). |
| Sources | Files and streams | `BinaryFileSource`, `CsvFileSource`, `AetherFileSource`, `StdinSource`. |
| Sources | Threaded / network | `ThreadedSource` (any blocking generator on a background thread), `TcpLineSource`. |
| Transforms | Element-wise | `Map` (closure), `Scale`, `MovingAverage`, `Threshold` (passes data through and emits alert messages). |
| Transforms | Switching | `Select` passes one of two inputs and `Route` sends to one of two outputs. Each has a live `active` param. |
| Transforms | Scalar arithmetic | `Add`, `Subtract`, `Multiply`, `Divide`, `Max`, `Min`, or the generic `BinaryOp`. |
| Transforms | Vector arithmetic | `VecAdd` … `VecMin` over `Vec<f32>` frames, or the generic `VecBinaryOp`. |
| Sinks | Collection and display | `VectorSink`, `PrintSink`, `MessageLog`, `ErrorLog`. |
| Sinks | Files and streams | `BinaryFileSink`, `CsvFileSink`, `AetherFileSink`, `StdoutSink`. |
| I/O | File formats | Raw little-endian binary, single-column CSV, and Aether's self-describing `.dat` format, which carries a type header. |
| I/O | Conversion | `io::convert` plus `binary_to_csv`, `csv_to_binary`, `csv_to_aether`, `aether_to_csv`. |
| I/O | Wire types | `WireFormat` trait, implemented for `i32` and `f32`. |
| Specs | Formats | JSON, TOML, and XML through `spec::from_json` / `from_toml` / `from_xml` / `from_file`. |
| Specs | Header | `version` (checked against the crate version), `name`, `description`, `author`, `license`. |
| Specs | Variables | Typed with the same types params have (`i32`, `f32`, `usize`, `bool`, `string`, `path`, `f32_list`, `i32_list`) and referenced from params as `$name`. Type-checked, and checked against the param's limits, at load time. |
| Specs | Load-time choices | `enabled` conditions on blocks and connections, `"type": "$name"` to pick a block kind, `$name` scope references, and variable values passed in with `spec::LoadOptions`. |
| Specs | Live variables | `"live": true` keeps a variable changeable while running, and every param bound to it follows it. |
| Specs | Scopes | Reusable, nestable subgraphs with `entry` / `exit` boundaries, `scope_ref` instantiation, `variable_overrides`, lexical lookup, and dotted-path access (`"stage.capture"`). |
| Specs | Message wiring | `message_connections`, plus per-scope and per-block `settings`. |
| Specs | Errors | Structured `LoadError` variants for every failure mode, such as unknown block kinds, type mismatches, and bad scope wiring. |
| Specs | Params | Values may be strings or plain numbers/booleans. Unknown params are rejected. |
| Specs | Editing | `spec::parse` / `serialize` / `write_file` read and write specs without building them, round-tripping exactly in all three formats. |
| Catalog | `aether::catalog` | One `BlockDescriptor` per block kind (params with kinds, defaults, and docs; typed data and message ports; summary). The loader builds through it, and `catalog::to_json()` exports it. |
| Catalog | Reports | `Block::report` lets a block describe its state after a run (summary plus a plottable series). `LoadedFlowgraph::reports()` collects them. |
| Studio | `aether-studio` | Optional node editor: catalog-driven palette, typed connections, generated param editors, scopes, variables, undo/redo, static checks (including load-time conditions and live variables), and Run and Stop with results drawn on the nodes. |
| Bindings | `aether-python` | Optional Python package `aether`: build pipelines from catalog kinds, write blocks in Python with typed ports, load and extend specs with variable values, and change a running flowgraph, its blocks and connections included, through a `Handle`. The GIL is released while it runs. Ships `.pyi` stubs. |
| Bindings | `aether-c` | Optional C library with `aether.h`: build pipelines from catalog kinds, write blocks in C, load and extend specs with variable values, and change a running flowgraph, its blocks and connections included, through an `AetherHandle`. Shared and static builds. |
| Blocks | `aether-derive` | Optional `#[derive(BlockParams)]`: declare a block's params on its struct fields (the same fields as a spec variable: id, type, value, live, writers, docs, and limits), and get its catalog descriptors, param reading, and checked live changes generated. |
| Bindings | `aether::dynamic` | Runtime-typed ports (`f32`, `i32`, `f64`, `bool`, `string`, `bytes`) that let blocks in other languages connect to built-in blocks. |
| Variables | `SharedVar<T>` | A live, thread-shareable value, mutex-backed (`Access::Safe`) or lock-free atomic (`Access::Atomic`). A live spec variable with an `access` is shared this way, and `LoadedFlowgraph::shared` reads it from any thread. |

### Spec block kinds

The [Block reference](docs/aether/blocks.md) lists every kind with its params and ports.
It is generated from the catalog and checked by the tests, so it is always current.
`cargo run -p aether-studio -- --catalog` prints the same information as JSON.
There are sources (vectors, sine tones, TCP lines, and CSV/binary/`.dat` files), transforms (scale, moving average, the two-input arithmetic operators, threshold, select, and route), sinks (vectors, printing, message log, files, and the `setter` blocks that change a running flowgraph), and the structural kinds `entry`, `exit`, and `scope_ref`.

### Adding a block kind

Write the block (implement `Block`), then add **one** entry to `crates/aether/src/catalog/builtin.rs`:

```rust
BlockDescriptor::new("scale", Transform, "Multiplies every sample by a constant gain.")
    .param(ParamDescriptor::required("gain", DataType::F32, "0.5", "The factor to multiply by."))
    .input::<f32>()
    .output::<f32>()
    .build_with(|ctx| Ok(Box::new(Scale::new(ctx.name(), ctx.f32("gain")?)))),
```

That one entry is all it takes:

- **Spec files** can use the new kind, with params checked and `$variables` resolved.
- **`aether-studio`** lists it in the palette, draws its ports, generates its param editor, and checks it.
  There is no GUI code to change.
- **The Python and C bindings** can create it by name, with the same param checks.
- **`crates/aether/tests/catalog.rs`** builds it and fails if the declared ports or params don't match what the block actually does.

Override `Block::report` too if the studio should show something after a run.
See [Writing blocks](docs/aether/custom-blocks.md) for the whole process.

## Quick start

```toml
[dependencies]
aether = { git = "https://github.com/tylerh111/aether" }
```

### In code

```rust
use aether::blocks::{Map, VectorSink, VectorSource};
use aether::Flowgraph;

let mut fg = Flowgraph::new();

let source = fg.add(VectorSource::new("numbers", vec![1, 2, 3, 4, 5]));
let doubled = fg.add(Map::new("double", |x: i32| x * 2));
let sink = fg.add(VectorSink::<i32>::new("collector"));

fg.connect(source, 0, doubled, 0).unwrap();
fg.connect(doubled, 0, sink, 0).unwrap();

fg.run();

assert_eq!(fg.get::<VectorSink<i32>>(sink).unwrap().data(), &[2, 4, 6, 8, 10]);
```

### From a spec file

```json
{
  "version": "0.0.0",
  "name": "message_pipeline",
  "scope": {
    "id": "global",
    "settings": { "message_buffer": 8 },
    "blocks": [
      { "id": "tone", "type": "signal_source",
        "params": { "frequency_hz": "5.0", "sample_rate_hz": "100.0",
                    "amplitude": "1.0", "num_samples": "20" } },
      { "id": "watch", "type": "threshold", "params": { "threshold": "0.6" } },
      { "id": "capture", "type": "vector_sink_f32" },
      { "id": "log", "type": "message_log" }
    ],
    "connections": [
      { "from_block": "tone", "to_block": "watch" },
      { "from_block": "watch", "to_block": "capture" }
    ],
    "message_connections": [
      { "from_block": "watch", "to_block": "log" }
    ]
  }
}
```

```rust
let mut loaded = aether::spec::from_file("crates/aether/examples/specs/message_pipeline.json")?;
loaded.run();
let samples = loaded.get::<aether::blocks::VectorSink<f32>>("capture").unwrap().data();
```

## Studio (`aether-studio`)

The studio is an optional add-on crate (`crates/aether-studio/`).
The core crate never depends on it, and a plain `cargo build` / `cargo test` doesn't compile it.

```sh
cargo run -p aether-studio                                # empty flowgraph
cargo run -p aether-studio -- crates/aether/examples/specs/scoped_pipeline.json
cargo run -p aether-studio -- --catalog                   # print the block catalog as JSON
```

- **Build:** click a block in the palette or right-click the canvas, then drag between ports to connect them.
  Data ports are circles colored by type, and message ports are orange diamonds.
  Mismatched types are refused.
- **Edit:** the inspector generates a field for every param from the catalog, with its type, default, docs, inline validation, and a `$` picker showing variables of the matching type.
  With nothing selected, it edits the spec header, scope settings, and variables.
- **Scopes:** create scope definitions, open one by double-clicking a `scope_ref` (or from the Scopes list), and use the breadcrumb to go back.
  `scope_ref` ports follow the definition's `entry`/`exit` blocks.
- **Check and run:** problems appear live without building anything.
  **Run** (F5) builds with the real loader on a background thread and draws each block's report (item counts, a sparkline of collected values) on its node.
  **Stop** (Shift+F5) ends a run that never finishes on its own.
- **Files:** opens and saves `.json`, `.toml`, and `.xml`, so Save As also converts between formats.
  Node positions are stored next to the spec in `name.layout.json`, which keeps the spec itself clean.
- **Shortcuts:** Ctrl+Z/Ctrl+Shift+Z undo/redo, Ctrl+D duplicate, Del delete, Ctrl+S/Ctrl+O/Ctrl+N, F5 run, Shift+F5 stop.

See the [studio user guide](docs/studio/user-guide.md) for details.

## Bindings

The Python and C bindings are optional add-on crates.
Both create built-in blocks by catalog kind name, so they need no changes when blocks are added, and both can implement new blocks.

```python
import aether

fg = aether.Flowgraph()
fg.add("vector_source_f32", "src", items_f32=[1, 2, 3])
fg.add("scale", "gain", gain=0.5)
out = aether.Collect("out", "f32")  # a block written in Python
fg.add(out)
fg.connect("src", "gain")
fg.connect("gain", out)
fg.run()
assert out.items == [0.5, 1.0, 1.5]
```

```c
AetherFlowgraph *fg = aether_flowgraph_new();
aether_flowgraph_add(fg, "vector_source_f32", "src", "{\"items_f32\": [1, 2, 3]}", 0);
aether_flowgraph_add(fg, "scale", "gain", "{\"gain\": 0.5}", 0);
aether_flowgraph_add(fg, "vector_sink_f32", "out", NULL, 0);
aether_flowgraph_connect(fg, "src", 0, "gain", 0);
aether_flowgraph_connect(fg, "gain", 0, "out", 0);
aether_flowgraph_run(fg);
aether_flowgraph_free(fg);
```

See the [Python guide](docs/python/guide.md) and the [C guide](docs/c/guide.md).

## Examples

```sh
cargo run --example vector_pipeline
cargo run --example signal_pipeline
cargo run --example from_spec -- crates/aether/examples/specs/signal_pipeline.toml
cargo run --example scoped_pipeline
cargo run --example message_pipeline_example
cargo run --example threshold_message_example
cargo run --example threaded_tcp_source_example
cargo run --example shared_variable_example
cargo run --example csv_file_example
python3 crates/aether/examples/generate_binary.py && cargo run --example binary_file_example
cargo run --example aether_file_example
cargo run --example convert_formats_example
cargo run --example write_stdout -q | cargo run --example read_stdin -q
```

Examples find their files relative to the crate, so they run from any directory.
File examples write to `crates/aether/examples/data/`, which is gitignored.

## Repository layout

```text
Cargo.toml              # virtual workspace: members = crates/*, default = crates/aether
crates/
  aether/               # the core library (required): src/, tests/, examples/
  aether-studio/        # optional add-on: visual studio for building and running pipelines
  aether-python/        # optional add-on: Python bindings (the `aether` package)
  aether-c/             # optional add-on: C bindings (libaether_c and aether.h)
  aether-derive/        # optional add-on: #[derive(BlockParams)] for writing blocks
docs/                   # guides for both crates, and the README screenshot
```

`aether` is the base and the only required crate.
Every other crate in `crates/` is an optional first-party add-on: it depends on `aether` (or, for `aether-derive`, generates code that does), and `aether` never depends on it.
`default-members` is just the core, so `cargo build` / `cargo test` at the root never compile an add-on.
Build one with `-p <name>`, or everything with `--workspace`.
A new add-on is a new folder in `crates/`, and the `crates/*` glob picks it up.

## Development

```sh
cargo test                       # core: unit, integration, and doc tests
cargo test -p aether-studio      # editor model and simulated-mouse canvas tests
cargo test -p aether-studio --test screenshots -- --ignored   # render PNGs (needs a GPU)
cargo test -p aether-python      # build the extension and run the Python tests (needs Python 3.10+ headers)
cargo test -p aether-c           # compile and run the C tests (needs a C compiler)
AETHER_BLESS=1 cargo test --test docs   # regenerate docs/aether/blocks.md after changing the catalog
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo doc --open
```

Commit messages start with a category tag, such as `[feature]`, `[refactor]`, `[test]`, `[docs]`, `[fix]`, or `[build]`.
Every change is recorded in [CHANGES.md](CHANGES.md).

## Roadmap

- **Core engine**
  - [x] Count a round as progress only when messages arrive, so a block that ignores its messages can't hang a run.
  - [ ] Keep running while a threaded source is still alive, so a slow producer on its own isn't cut off early.
  - [ ] Order blocks upstream-first automatically instead of relying on the order they were added.
  - [ ] Check a graph before it runs and report unconnected inputs and outputs.
  - [x] Add a stop handle that cancels a running flowgraph from another thread.
  - [ ] Add a multithreaded scheduler with bounded queues for backpressure.
- **Blocks and data**
  - [ ] Add a complex-number item type with its wire format.
  - [ ] Add FIR filter, FFT, and oscillator blocks.
  - [ ] Add rate-changing blocks that decimate and interpolate.
  - [ ] Read and write WAV files and multi-column CSV.
- **Specs and extensibility**
  - [ ] Let applications and plugins register their own block kinds in the catalog.
  - [ ] Route message connections through scope `entry` and `exit` boundaries.
  - [x] Make a live variable's `access` setting choose how its value is shared between threads.
  - [ ] Publish a JSON Schema for spec files.
- **Tools and distribution**
  - [x] Add a Stop button to the studio for runs that never end.
  - [ ] Add an `aether run` command-line runner for spec files.
  - [x] Release the Python GIL while a flowgraph runs.
  - [ ] Publish the crates to crates.io and the Python package to PyPI.

## License

Aether is licensed under the [MIT License](LICENSE.md).
