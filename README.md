# Aether

Aether is a small dataflow library for Rust, modeled on GNU Radio's
block/flowgraph design. You build a **flowgraph** out of independent
**blocks**. Blocks connect through typed ports, and a cooperative
scheduler drives them. You can wire a flowgraph up in code, or describe
it in a JSON, TOML, or XML **spec file** and load it at runtime.

- **Sources** produce data (vectors, sine tones, files, stdin, TCP sockets).
- **Transforms** reshape it (map, scale, moving average, arithmetic, thresholds).
- **Sinks** consume it (vectors, printing, files, stdout, message logs).

Blocks can also exchange **messages** over a second channel that is
separate from the data stream. A blocking producer can run on its own
thread without stalling the scheduler.

Every block kind a spec can use is described by the **block catalog**
(`aether::catalog`): its params, port types, and docs. An optional
studio for building and running pipelines, **`aether-studio`**, is built
entirely from the catalog, so new blocks show up in it automatically.

![aether-studio showing a pipeline after a run](docs/studio.png)

> Status: early development (`0.0.0`). The API and spec format may still
> change in breaking ways. See [CHANGES.md](CHANGES.md).

**Documentation:** [docs/](docs/README.md) has guides to the
[core concepts](docs/aether/concepts.md), [spec files](docs/aether/spec-format.md),
[blocks](docs/aether/blocks.md), [writing blocks](docs/aether/custom-blocks.md),
[file formats](docs/aether/file-formats.md), and the
[studio](docs/studio/user-guide.md).

## Features

| Area | Feature | Details |
|------|---------|---------|
| Core | `Block` trait | Implement `work()` to write your own block. `WorkStatus` is `Ok`, `Idle`, or `Done`. |
| Core | `Flowgraph` scheduler | Single-threaded and cooperative. Runs blocks in insertion order until no progress is made. Look blocks up by type with `get` / `get_mut`. |
| Core | Typed ports | Item types are checked when you connect. `InputPort` / `OutputPort` with any item type `T: Clone`. |
| Core | Fan-out | One output can feed any number of inputs. Each input receives a clone of every item. |
| Core | Multi-input blocks | Inputs are paired element-wise, and the extra items on the longer stream are dropped when the shorter one closes. |
| Messages | Message ports | Typed `MessageOutbox` → `MessageInbox` connections, separate from data ports, handled in their own pass each round. |
| Messages | Inbox capacity | Optional bounded inbox that drops the oldest message when full. Configured with `settings.message_buffer`. |
| Sources | In-memory and signal | `VectorSource`, `SignalSource` (sine tone). |
| Sources | Files and streams | `BinaryFileSource`, `CsvFileSource`, `AetherFileSource`, `StdinSource`. |
| Sources | Threaded / network | `ThreadedSource` (any blocking generator on a background thread), `TcpLineSource`. |
| Transforms | Element-wise | `Map` (closure), `Scale`, `MovingAverage`, `Threshold` (passes data through and emits alert messages). |
| Transforms | Scalar arithmetic | `Add`, `Subtract`, `Multiply`, `Divide`, `Max`, `Min`, or the generic `BinaryOp`. |
| Transforms | Vector arithmetic | `VecAdd` … `VecMin` over `Vec<f32>` frames, or the generic `VecBinaryOp`. |
| Sinks | Collection and display | `VectorSink`, `PrintSink`, `MessageLog`. |
| Sinks | Files and streams | `BinaryFileSink`, `CsvFileSink`, `AetherFileSink`, `StdoutSink`. |
| I/O | File formats | Raw little-endian binary, single-column CSV, and Aether's self-describing `.dat` format, which carries a type header. |
| I/O | Conversion | `io::convert` plus `binary_to_csv`, `csv_to_binary`, `csv_to_aether`, `aether_to_csv`. |
| I/O | Wire types | `WireFormat` trait, implemented for `i32` and `f32`. |
| Specs | Formats | JSON, TOML, and XML through `spec::from_json` / `from_toml` / `from_xml` / `from_file`. |
| Specs | Header | `version` (checked against the crate version), `name`, `description`, `author`, `license`. |
| Specs | Variables | Typed (`i32`, `f32`, `bool`, `string`) and referenced from params as `$name`. Type-checked at load time. |
| Specs | Scopes | Reusable, nestable subgraphs with `entry` / `exit` boundaries, `scope_ref` instantiation, `variable_overrides`, lexical lookup, and dotted-path access (`"stage.capture"`). |
| Specs | Message wiring | `message_connections`, plus per-scope and per-block `settings`. |
| Specs | Errors | Structured `LoadError` variants for every failure mode, such as unknown block kinds, type mismatches, and bad scope wiring. |
| Specs | Params | Values may be strings or plain numbers/booleans. Unknown params are rejected. |
| Specs | Editing | `spec::parse` / `serialize` / `write_file` read and write specs without building them, round-tripping exactly in all three formats. |
| Catalog | `aether::catalog` | One `BlockDescriptor` per block kind (params with kinds, defaults, and docs; typed data and message ports; summary). The loader builds through it, and `catalog::to_json()` exports it. |
| Catalog | Reports | `Block::report` lets a block describe its state after a run (summary plus a plottable series). `LoadedFlowgraph::reports()` collects them. |
| Studio | `aether-studio` | Optional node editor: catalog-driven palette, typed connections, generated param editors, scopes, variables, undo/redo, static checks, and Run with results drawn on the nodes. |
| Variables | `SharedVar<T>` | A live, thread-shareable value, mutex-backed (`Access::Safe`) or lock-free atomic (`Access::Unsafe`). |

### Spec block kinds

The [Block reference](docs/aether/blocks.md) lists every kind with its
params and ports. It is generated from the catalog and checked by the
tests, so it is always current. `cargo run -p aether-studio -- --catalog`
prints the same information as JSON. There are sources (vectors, sine
tones, TCP lines, and CSV/binary/`.dat` files), transforms (scale, moving
average, the two-input arithmetic operators, and threshold), sinks
(vectors, printing, message log, and files), and the structural kinds
`entry`, `exit`, and `scope_ref`.

### Adding a block kind

Write the block (implement `Block`), then add **one** entry to
`crates/aether/src/catalog/builtin.rs`:

```rust
BlockDescriptor::new("scale", Transform, "Multiplies every sample by a constant gain.")
    .param(ParamDescriptor::required("gain", ParamKind::F32, "0.5", "The factor to multiply by."))
    .input::<f32>()
    .output::<f32>()
    .build_with(|ctx| Ok(Box::new(Scale::new(ctx.name(), ctx.f32("gain")?)))),
```

That one entry is all it takes:
- **Spec files** can use the new kind, with params checked and `$variables` resolved.
- **`aether-studio`** lists it in the palette, draws its ports, generates its param editor, and checks it. There is no GUI code to change.
- **`crates/aether/tests/catalog.rs`** builds it and fails if the declared ports or params don't match what the block actually does.

Override `Block::report` too if the studio should show something after a run. See
[Writing blocks](docs/aether/custom-blocks.md) for the whole process.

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
let mut loaded = aether::spec::from_file("examples/specs/message_pipeline.json")?;
loaded.run();
let samples = loaded.get::<aether::blocks::VectorSink<f32>>("capture").unwrap().data();
```

## Studio (`aether-studio`)

The studio is an optional add-on crate (`crates/aether-studio/`), so the
core crate never depends on it, and a plain `cargo build` / `cargo test`
doesn't compile it.

```sh
cargo run -p aether-studio                                # empty flowgraph
cargo run -p aether-studio -- crates/aether/examples/specs/scoped_pipeline.json
cargo run -p aether-studio -- --catalog                   # print the block catalog as JSON
```

- **Build:** click a block in the palette or right-click the canvas, then
  drag between ports to connect them. Data ports are circles colored by
  type, and message ports are orange diamonds. Mismatched types are refused.
- **Edit:** the inspector generates a field for every param from the catalog,
  with its type, default, docs, inline validation, and a `$` picker
  showing variables of the matching type. With nothing selected, it edits the
  spec header, scope settings, and variables.
- **Scopes:** create scope definitions, open one by double-clicking a
  `scope_ref` (or from the Scopes list), and use the breadcrumb to go back.
  `scope_ref` ports follow the definition's `entry`/`exit` blocks.
- **Check and run:** problems appear live without building anything.
  **Run** (F5) builds with the real loader on a background thread and draws
  each block's report (item counts, a sparkline of collected values) on its node.
- **Files:** opens and saves `.json`, `.toml`, and `.xml`, so Save As also
  converts between formats. Node positions are stored next to the spec in
  `name.layout.json`, which keeps the spec itself clean.
- **Shortcuts:** Ctrl+Z/Ctrl+Shift+Z undo/redo, Ctrl+D duplicate, Del delete,
  Ctrl+S/Ctrl+O/Ctrl+N, F5 run.

See the [studio user guide](docs/studio/user-guide.md) for details.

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

Examples find their files relative to the crate, so they run from any
directory. File examples write to `crates/aether/examples/data/`, which is
gitignored.

## Repository layout

```
Cargo.toml              # virtual workspace: members = crates/*, default = crates/aether
crates/
  aether/               # the core library (required): src/, tests/, examples/
  aether-studio/        # optional add-on: visual studio for building and running pipelines
docs/                   # images used by this README
```

`aether` is the base and the only required crate. Every other crate in
`crates/` is an optional first-party add-on: it depends on `aether`, and
`aether` never depends on it. `default-members` is just the core, so
`cargo build` / `cargo test` at the root never compile an add-on. Build
one with `-p <name>`, or everything with `--workspace`. A new add-on is a
new folder in `crates/`; the `crates/*` glob picks it up.

## Development

```sh
cargo test                       # core: unit, integration, and doc tests
cargo test -p aether-studio      # editor model and simulated-mouse canvas tests
cargo test -p aether-studio --test screenshots -- --ignored   # render PNGs (needs a GPU)
AETHER_BLESS=1 cargo test --test docs   # regenerate docs/aether/blocks.md after changing the catalog
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo doc --open
```

Commit messages start with a category tag, such as `[feature]`,
`[refactor]`, `[test]`, `[docs]`, `[fix]`, or `[build]`. Every change is
recorded in [CHANGES.md](CHANGES.md).

## Roadmap

### Near term: rounding out the core
- [ ] Fix early termination when a lone `ThreadedSource` produces more slowly than the poll timeout (blocking wait or wake notification instead of a fixed 20 ms poll)
- [ ] Automatic topological ordering in `Flowgraph::run`, so blocks no longer have to be added upstream-first
- [ ] Graph validation before running: unconnected inputs, cycles, and type mismatches reported up front
- [ ] More `WireFormat` item types: `i8`/`i16`/`i64`, `u8`/`u16`/`u32`/`u64`, `f64`, `bool`, complex `Complex<f32>`/`Complex<f64>`
- [ ] Generic spec block kinds instead of per-type names (`vector_source` with `"item_type": "f32"`)
- [x] File source/sink blocks registered as spec block kinds
- [ ] Stdio and vector-operator blocks registered as spec block kinds (and a `Vec<f32>` framing block so the vector operators are usable)
- [ ] `message_connections` spliced through scope `entry`/`exit` boundaries
- [ ] Spec variables bound to live `SharedVar`s so `access` takes effect without code
- [ ] `RwLock`-backed `Access` mode for read-heavy shared variables
- [ ] Typed, structured messages (key/value "PMT"-style payloads) besides plain `String`s
- [ ] Implement the reserved `flows` key (named or grouped signal paths spanning several connections)
- [ ] Publish to crates.io with a stable `0.1.0` and semver guarantees

### Mid term: performance and scheduling
- [ ] Multithreaded scheduler: one thread per block or a work-stealing pool, with backpressure
- [ ] Bounded data queues with configurable buffer sizes per connection
- [ ] Zero-copy, chunked processing (`work` over slices or ring buffers rather than item by item)
- [ ] SIMD-accelerated arithmetic and vector operators
- [ ] Stream tags: metadata attached to sample positions (timestamps, burst start/end)
- [ ] Rate-changing blocks: decimation, interpolation, and resampling with correct item accounting
- [ ] Async integration (`tokio` / `async-std` sources and sinks) as an optional feature
- [ ] Benchmarks (`criterion`) and throughput regression tracking in CI
- [ ] Graceful shutdown, cancellation, and pause/resume of a running flowgraph
- [ ] Runtime reconfiguration: change block parameters through messages or `SharedVar`s while running

### Long term: a full signal-processing and dataflow platform
- [ ] DSP block library: FIR/IIR filters, FFT/IFFT, windowing, correlation, AGC, mixers, and oscillators
- [ ] Modulation and demodulation blocks (AM, FM, PSK, QAM, OFDM) and clock and carrier recovery
- [ ] Hardware I/O: SDR devices (SoapySDR, UHD, RTL-SDR), audio (ALSA, CoreAudio, WASAPI), and serial or GPIO ports
- [ ] Network I/O: UDP, ZeroMQ, WebSocket, MQTT, and gRPC sources and sinks
- [ ] Standard data formats: WAV, SigMF, HDF5, Parquet, and Arrow
- [x] Machine-readable block catalog (`aether::catalog`, `catalog::to_json`)
- [ ] Runtime-extensible catalog (`Catalog::register`) so applications can add their own block kinds to specs and the GUI
- [ ] Plugin system: load third-party block libraries dynamically and register their spec kinds
- [ ] Hierarchical blocks defined in Rust code as well as in specs
- [ ] Distributed flowgraphs: split one graph across processes or machines with transparent transport
- [ ] GPU offload (wgpu, CUDA, or Vulkan compute) for heavy transforms
- [x] Visual flowgraph editor (desktop) that reads and writes spec files (`aether-studio`)
- [ ] Live view in the editor: stream values and counters from a running flowgraph instead of reporting only after it finishes
- [ ] Web build of `aether-studio` (egui runs on wasm) running flowgraphs in the browser
- [ ] Live introspection: per-block throughput, queue depths, and a debugging and tracing UI
- [ ] Python bindings (PyO3) and a C ABI for embedding in other languages
- [ ] WebAssembly target for running flowgraphs in the browser
- [ ] Embedded / `no_std` subset for microcontroller pipelines
- [ ] Spec schema published as JSON Schema (generated from the catalog), with editor autocompletion and a `aether lint` CLI
- [ ] Editor niceties: copy/paste across scopes, multi-select and box select, minimap, "extract selection into a scope", search
- [ ] `aether` command-line runner: `aether run pipeline.toml --set gain=0.5`

## License

No license has been chosen yet.
