# Changelog

All notable changes to Aether are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Aether has not
had a tagged release yet, so everything sits under Unreleased.

## [Unreleased]
### Added

- Core dataflow engine modeled on GNU Radio: the `Block` trait, `WorkStatus` (`Ok` / `Idle` / `Done`), typed `Port` queues, and a cooperative, insertion-order `Flowgraph` scheduler with `add`, `connect`, `run`, and typed `get` / `get_mut` lookups.
- Sample blocks: `VectorSource`, `SignalSource` (sine tone), `Map`, `Scale`, `MovingAverage`, `VectorSink`, `PrintSink`.
- Examples `vector_pipeline` and `signal_pipeline`.
- `spec` module: build a flowgraph from a JSON, TOML, or XML file (`from_json`, `from_toml`, `from_xml`, `from_file`) into a `LoadedFlowgraph` that looks blocks up by their spec `id`.
- `Flowgraph::add_boxed` for adding blocks whose concrete type is only known at runtime, and a `Debug` impl for `Flowgraph`.
- Example `from_spec` plus `signal_pipeline` specs in all three formats.
- `variable` module: named `Variable`s with an explicit `DataType` (`i32`, `f32`, `bool`, `string`) and a typed `Value`.
- Spec `variables` list; scalar block params can reference a variable with `$name`, with type-checked resolution and dedicated `LoadError` variants.
- Spec `scopes`: reusable subgraphs instantiated with `scope_ref` blocks, with virtual `entry` / `exit` boundary blocks, per-instance variables, `variable_overrides`, and dotted-path lookup (`"stage.capture"`).
- Example `scoped_pipeline`.
- Output fan-out: one `OutputPort` may feed any number of `InputPort`s, each receiving a clone of every item.
- `Add` transform, the first multi-input block.
- Spec header fields (`version`, `name`, `description`, `author`, `license`) with a crate-version check (`LoadError::VersionMismatch`).
- Nested scope definitions with lexical (outward-walking) variable and scope lookup, plus reserved `settings` and `flows` keys on every scope.
- `io` module with three on-disk formats (raw little-endian binary, single-column CSV, and Aether's self-describing `.dat` format with a type header), the `WireFormat` trait, and `convert` / `binary_to_csv` / `csv_to_binary` / `csv_to_aether` / `aether_to_csv` helpers.
- File blocks `BinaryFileSource`/`Sink`, `CsvFileSource`/`Sink`, `AetherFileSource`/`Sink`, and stream blocks `StdinSource` / `StdoutSink` for piping between processes.
- I/O examples and `generate_binary.py` for producing test input.
- Scalar arithmetic transforms `Subtract`, `Multiply`, `Divide`, `Max`, `Min`, built on a generic two-input `BinaryOp`.
- Vectorized `Vec<f32>` counterparts `VecAdd`, `VecSubtract`, `VecMultiply`, `VecDivide`, `VecMax`, `VecMin`, built on `VecBinaryOp`.
- Spec block kinds `subtract`, `multiply`, `divide`, `max`, `min`.
- `message` module: typed `MessageInbox` / `MessageOutbox` ports, a channel separate from data ports, wired with `Flowgraph::connect_message` and handled in a separate `Block::handle_messages` pass on each scheduler round.
- `Threshold` transform (passes data through and sends alerts as messages) and `MessageLog` sink.
- Spec `message_connections`, plus a `settings.message_buffer` (per scope, overridable per block) that caps inbox size by dropping the oldest message.
- Examples `message_pipeline` and `threshold_message`.
- `SharedVar<T>`: a live, thread-shareable variable handle that is either mutex-backed (`Access::Safe`) or lock-free atomic (`Access::Unsafe`, `Relaxed`), via the `AtomicBacked` trait for `i32`, `f32`, and `bool`.
- Optional spec variable `access` field (`"safe"` / `"unsafe"`), validated at load time.
- Examples `threaded_tcp_source_example` and `shared_variable_example` (a `ThreadedSource` reporting progress through a `SharedVar` under both access modes).
- `ThreadedSource`: runs a blocking generator on a background thread and relays items to the single-threaded scheduler over an `mpsc` channel, with an optional `SharedVar` progress counter.
- `TcpLineSource`: reads newline-delimited text from a TCP socket. Also available in specs as `tcp_line_source` with an `address` param (string variables are accepted).
- README with an overview, feature table, quick start, and roadmap.
- `catalog` module: a `BlockDescriptor` for every spec block kind, recording its category, summary, params (`ParamDescriptor`: name, `ParamKind`, required or optional, default, doc), typed data and message ports, and how to build it. `catalog::find`, `catalog::blocks`, `STRUCTURAL_KINDS`, and `catalog::to_json` for non-Rust front ends.
- Spec block kinds for file I/O: `csv_file_source_*`, `binary_file_source_*`, `dat_file_source_*` and the matching `*_sink_*` kinds, for `i32` and `f32`, each taking a `path` param.
- `spec::parse` / `parse_file` (read a spec without building it), `spec::serialize` / `write_file` (write one in any format, round-tripping exactly), `spec::build`, and `SpecFormat`. Every schema type is now `Serialize + Clone + PartialEq`.
- `LoadError::UnknownParam`: a param the block kind does not declare is now an error instead of being silently ignored.
- `DataType::ALL`, `Access::ALL`, and the `spec::ENTRY_KIND` / `EXIT_KIND` / `SCOPE_REF_KIND` / `SCOPE_PARAM` constants.
- `Block::report` (default: none) and `BlockReport { summary, series }`: a block can describe its state after a run. `VectorSink` reports its item count and, for `f32`/`i32`/`f64`, the values. `MessageLog` reports how many messages it received and the last one. Read them with `LoadedFlowgraph::reports` or `Flowgraph::block`.
- `aether-studio`, an optional visual pipeline editor (egui) in its own add-on crate (`crates/aether-studio/`). It has no per-block code: the palette, node ports and type colors, inspector param editors, `$variable` pickers, and static checks all come from `aether::catalog`, so new block kinds appear automatically. It can open and save JSON/TOML/XML specs (node positions go in a `*.layout.json` sidecar), edit nested scopes, variables, and message connections, undo and redo, check without building, and run on a background thread with the real loader, drawing each block's `report` (summary and sparkline) on its node.
- GUI interaction tests (`crates/aether-studio/tests/canvas.rs`): simulated mouse drags connect ports (and reject mismatched types), move nodes, undo, clear the selection, and add blocks from the catalog-built right-click menu, with no GPU needed.
- README sections on the block catalog (including how to add a block kind) and the visual editor, with a screenshot (`docs/studio.png`). The roadmap is updated.
- Guides in `docs/`: core concepts, spec files, a block reference, writing blocks, and file formats for `aether`; a user guide and an architecture overview for `aether-studio`. Each crate has a short README pointing to them.
- `tests/docs.rs` keeps the guides correct: `docs/aether/blocks.md` is generated from the catalog and must match it (regenerate with `AETHER_BLESS=1 cargo test --test docs`), and every complete spec example in the docs and README must load and run. The Rust examples in the guides run as doctests.
- `aether::dynamic`: runtime-typed ports for blocks whose item types are only known at runtime (such as blocks written in other languages). `ItemType` (`f32`, `i32`, `f64`, `bool`, `string`, `bytes`) creates real typed ports and message boxes, and `pop` / `push` / `recv` / `send` move `Item` values through them, so they connect to built-in blocks with the usual type checks.
- `BlockDescriptor::instantiate` and `catalog::instantiate(kind, name, params, message_buffer)` build a catalog block directly from `Params`, outside a spec file, with the same unknown-param check as the loader.
- `LoadedFlowgraph::blocks()` and `variables()` iterate over every block id and resolved variable.
- `aether-python` (`crates/aether-python`), Python bindings imported as `aether`. `Flowgraph.add("scale", gain=0.5)` builds any catalog kind by name with keyword params, so new blocks need no binding code. Python blocks (subclass `aether.Block`, or any object with `name`, typed `inputs`/`outputs`, and `work(ports)`) connect to Rust blocks through typed ports (`f32`, `i32`, `f64`, `bool`, `string`, `bytes`, plus `object` between Python blocks), can send and receive messages, and report results. Exceptions raised in a Python block are re-raised from `run()` with a note naming the block. Spec files load into the same `Flowgraph`, which can then be extended. Ships `_aether.pyi` stubs (checked with mypy `stubtest`), `py.typed`, the `Collect` / `IterSource` / `Map` helper blocks, a maturin `pyproject.toml`, and a unittest suite that `cargo test -p aether-python` runs.
- `BlockId` is ordered by insertion and has `index()`.
- `aether-c` (`crates/aether-c`), C bindings declared in `include/aether.h` (C99 and C++). `aether_flowgraph_add(fg, "scale", "gain", "{\"gain\": 0.5}", 0)` builds any catalog kind with params as JSON, so new blocks need no binding code. C blocks are described by an `AetherBlockDef` (typed port arrays, `user_data`, and `work` / `handle_messages` / `report` / `destroy` callbacks) and move items with typed `aether_ports_pop_*` / `push_*` / `recv_*` / `send_*` functions for `f32`, `i32`, `f64`, `bool`, strings, and bytes. Specs load into the same flowgraph. Errors are return codes plus `aether_last_error()`; panics never cross into C, and enum values from C are validated. Builds `libaether_c` as shared and static libraries. `cargo test -p aether-c` compiles and runs a C test program that calls every function in the header, compiles the header as C++, and checks the header against the exported symbols.
- Python and C guides (`docs/python/guide.md`, `docs/c/guide.md`), plus binding sections in the README and docs index. The Python guide and README examples run as part of the Python test suite.
- Load-time choices in specs: an `enabled` condition on blocks, connections, and message connections (`true`, `false`, `"$name"`, or negated with `!`) leaves them out, along with every connection to a left-out block. A block's `type` and a `scope_ref`'s `scope` may be a `"$name"` string variable. `spec::LoadOptions` sets variable values at load time (dotted paths reach scope instances) through `build_with` and `from_file_with`. New `LoadError::Condition` and `LoadError::UnknownVariableOverride`.
- `aether::control`: changing a flowgraph while it runs. `Block::set_param` (refuses everything by default) lets a block change a param between rounds, and `ParamDescriptor::live()` marks such params in the catalog (shown in the block reference and catalog JSON). `Flowgraph::set_param` changes one now; `Flowgraph::handle()` returns a `Handle` (`Clone + Send + Sync`) whose `set_param`, `set_variable`, and `stop` are queued and applied at the start of the next round, checked against the block's catalog entry when queued. Blocks can be addressed by `BlockId` or name (`Flowgraph::find`; a spec's dotted paths). Errors are `ControlError`s; changes refused after queuing are kept for `Flowgraph::take_control_errors`.
- Live variables: `Flowgraph::add_variable` / `bind_variable` / `set_variable` / `variable(s)`, and `"live": true` on spec variables, which binds every param that references them (`LoadError::LiveParam` if one can't follow). `LoadedFlowgraph` gains `set_param`, `set_variable`, `handle`, and `is_live`.
- Live params: `scale.gain`, `threshold.threshold`, `moving_average.window`, and `signal_source.frequency_hz` / `amplitude` (frequency changes keep the phase continuous).
- Blocks `select_f32` / `select_i32` (`Select<T>`: pass one of two inputs, drop the other, finish when every connected input has) and `route_f32` / `route_i32` (`Route<T>`: send to one of two outputs), each with a live `active` param.
- Blocks `param_setter` and `variable_setter` (`ParamSetter`): each message sets another block's live param or a live variable, to a fixed `value` or the message text.
- `Flowgraph::add_kind` builds a catalog kind and gives it the flowgraph's handle (`BuildContext::handle`, `block_path`, `live_variable`, `with_handle`). `InputPort::is_connected`. `BlockDescriptor::output_labeled`. `Value` gains `coerce`, `to_f32` / `to_i32` / `to_usize` / `to_bool`, `Display`, and `From` conversions. `ParamKind::coerce`.
- Guide `docs/aether/live-control.md` (Changing a running flowgraph), with doctested examples.
- Python: `Flowgraph.from_spec` / `from_spec_file` take `variables={...}` (load-time values). `Flowgraph.set_param`, `add_variable`, `bind_variable`, `set_variable`, `variable`, `handle`, and `take_control_errors`; an `aether.Handle` class (`set_param`, `set_variable`, `variable(s)`, `stop`) usable from any thread; Python blocks may define `set_param(name, value)`. Catalog kinds are added with `add_kind`, so setter blocks work. Stubs updated.
- C: `AetherHandle` (`aether_flowgraph_handle`, `aether_handle_set_param` / `set_variable` / `variable` / `stop` / `free`, callable from any thread), `aether_flowgraph_set_param` / `add_variable` / `bind_variable` / `set_variable` / `variable` / `take_control_errors`, `aether_flowgraph_from_spec_with` / `from_spec_file_with` (variables as a JSON object), and an optional `set_param` callback (with `AetherParamResult`) at the end of `AetherBlockDef`.
- Python and C guide sections on load-time variables and changing a running flowgraph.
- Studio: an **enabled** field on blocks, `$name` block types (the resolved kind drives ports, params, and checks), `$name` scope references in the `scope_ref` picker, and a **live** column in the Variables table. Disabled blocks are faded on the canvas. New checks: bad `enabled` conditions (on blocks and connections) and `$name` types, `enabled` on `entry`/`exit`, params bound to a live variable that can't change while running, and `variable_setter` targets that aren't visible live variables. Renaming a variable also renames it in types, conditions, and setter targets.
- Studio **Stop** button (Shift+F5, **Run → Stop**) for runs that never end. `Run::stop` works even before the flowgraph has finished building, and `RunOutcome::Finished` records whether the run was stopped.
- Variables and params share one set of types, `variable::DataType`: `i32`, `f32`, `usize`, `bool`, `string`, `path`, `f32_list`, and `i32_list`. Spec variables can have any of them, so any param, lists included, can take a `$name` (a `usize` param also takes an `i32` variable, a `path` a `string`, and an `f32_list` an `i32_list`). `Value` gains `Usize`, `F32List`, and `I32List`, and the `ValueType` trait maps Rust types to data types (`Value::get::<T>()`).
- Param limits: `ParamDescriptor::at_least`, `at_most`, and `one_of`, checked in specs, at load time (including values from variables), and on live changes. `moving_average.window` is at least 1, and `select`/`route` `active` at most 1. The block reference and the studio show them, and the studio checks them.
- `BuildContext::value` and `get::<T>`, and `BlockDescriptor::with_params`.
- Python values may be lists (an `i32_list` or `f32_list`), path-like objects, and ints past the `i32` range (a `usize`). `Flowgraph.add_variable` takes `type=`.
- The flowgraph's control registry is the source of truth for live params: `Flowgraph::param` / `Handle::param` / `LoadedFlowgraph::param` read the value a block last accepted. A catalog block's live params are known from the start.
- A param that follows a live variable can only change through it: setting it directly is refused with `ControlError::Follows`, and a param follows at most one variable.
- `ParamDescriptor::owned()` for params a block sets itself: readable, but setting or binding them is refused with `ControlError::Owned`. The block reports new values with `Handle::publish_param`.
- `catalog::BlockParams` lets a block declare its params and report their values; `Flowgraph::add_tunable` adds such a block so its changes are checked like a catalog block's.
- Targets: `control::Target` names a param (`"block:param"`, `"stage.amp:gain"`) or a live variable (`"volume"`). `set(target, value)` and `value(target)` on `Flowgraph`, `Handle`, and `LoadedFlowgraph` take either.
- A `setter` block kind whose `target` is a param or a live variable; `param_setter` and `variable_setter` remain as the split-up forms. The studio checks setter targets and updates them when a block or variable is renamed.
- Python: `Flowgraph.set` / `value` / `param` and `Handle.set` / `value` / `param`. C: `aether_flowgraph_set` / `value` / `param` and `aether_handle_set` / `value`.
- New optional crate `aether-derive` with `#[derive(BlockParams)]`: declare a block's params on its struct fields (type from the field, docs from `///`, plus `live`, `owned`, `default`, `suggested`, `at_least`, `at_most`, `one_of`, `name`, `doc`, and `on_change`), and get its param descriptors, `read_params`, `param_value`, and checked `apply_param` generated.
- `variable::Limits`, the limits a param or variable may put on its values, with `check` and a short text form. `ParamDescriptor::limits` returns a param's.
- Writers: every live param and live variable says who may set it while it runs (`control::Writer`: `external` for code, `graph` for setter blocks, `owner` for the block itself), as a `control::Writers` set. One permission check covers every write; `Handle::writer` says whose a handle's changes are. `ParamDescriptor::writers` names a param's writers (`.live()` and `.owned()` are shorthand), and `writable_by` / `is_settable` read them.
- Spec variables take `writers` (`["external"]`, `["graph"]`), `doc`, and limits (`at_least`, `at_most`, `one_of`), checked when loading (including values given at load time) and whenever a live variable is set. A setter whose target variable doesn't allow `graph` fails to load. In code, `Flowgraph::declare_variable(LiveVariable::new(..).at_least(..).writers(..))`; in Python, `add_variable(..., writers=, at_least=, at_most=, one_of=)`.
- The studio's variable table has a writers column, and its checker reports bad writers, values outside a variable's limits, and setters that target something setter blocks may not set.
- `#[param(type = "path")]` gives a param a type other than its field's (checked when it compiles), and `#[param(writers = ["external"])]` names its writers.

### Changed

- New dependencies: `serde`, `serde_json`, `toml`, and `quick-xml`, used by the spec loader.
- **Breaking:** `Port` is split into `InputPort` / `OutputPort`. `connect` now subscribes an input to an output instead of sharing a queue. `Map` now requires `Out: Clone`.
- **Breaking:** the spec format puts everything under a single root `scope` (with `name` as an alias for `id`). Example specs are updated.
- Unit tests moved out of `src/` into the `tests/` integration suite (`flowgraph.rs`, `spec.rs`).
- Split the monolithic `port`, `flowgraph`, `spec`, `variable`, and `blocks/*` modules into one file per type. The public API is unchanged.
- `Add` moved into the shared operator module as a `BinaryOp` wrapper.
- `Flowgraph::run` now stops only when a round makes no data progress *and* delivers no messages.
- `Settings` gains its first field. `BlockSpec` gains its own `settings` override.
- **Breaking:** `spec::Params` is now an ordered, generic name → `ParamValue` map instead of a struct with one field per param, so adding a param never touches the schema. Existing spec files load unchanged, and param values may now also be written as plain numbers or booleans (`0.5` as well as `"0.5"`).
- The spec loader builds every block through the catalog. `registry.rs` is a thin lookup, and adding a block kind means adding one catalog entry.
- TOML output keeps key order (the `toml` crate's `preserve_order` feature).
- The repository is now a Cargo workspace. `default-members` is only the core crate, so `cargo build` / `cargo test` never compile the GUI. Use `cargo run -p aether-studio`.
- Reorganized into a virtual workspace: the core library moved to `crates/aether/` (with its tests and examples), and the GUI moved to `crates/aether-studio/`, renamed from `aether-gui` (package, binary, and `aether_studio` lib). `aether` is the only required crate; every other crate under `crates/` is an optional first-party add-on, picked up by the `crates/*` glob and kept out of the default build by `default-members`. Shared version, edition, and common dependencies live in `[workspace.package]` / `[workspace.dependencies]`.
- Examples locate their spec and data files through `CARGO_MANIFEST_DIR`, so `cargo run --example …` works from any directory.
- `cargo doc` builds without warnings: the docs for `ThreadedSource`, `OutputPort`, and `MessageOutbox` no longer link to private items.
- The README links the guides, points to the generated block reference instead of a hand-kept list, and says palette blocks are added by clicking (not dragging).
- The README roadmap is now a short list of overarching directions instead of a detailed checklist, and the README puts each sentence on its own line, with a blank line after every heading.
- The README states the MIT license (from `LICENSE.md`), and every crate declares `license = "MIT"` through `[workspace.package]`.
- The roadmap no longer lists Python and C bindings as future work.
- The README roadmap is triaged into 18 small, concrete tasks grouped under four categories: core engine, blocks and data, specs and extensibility, and tools and distribution.
- **Breaking:** `LoadedFlowgraph::variable` returns `Option<Value>` (the current value of a live variable) and `variables()` returns a sorted `Vec<(String, Value)>`.
- `Scale` keeps its gain as a field instead of wrapping `Map`. `Flowgraph::run` applies queued changes and checks for a stop at the start of each round.
- Python `Flowgraph.run()` releases the GIL while it runs; Python blocks take it back for each call. `Flowgraph.add`'s first two arguments are positional-only, so catalog params named `block` or `name` can be passed by keyword.
- `cargo test -p aether-python` and `cargo test -p aether-c` build their library first. `cargo test` doesn't rebuild a cdylib for integration tests, so they could test a stale build.
- **Breaking:** `catalog::ParamKind` is replaced by `variable::DataType`, and `ParamDescriptor::kind()` by `data_type()` (`"type"` in the catalog JSON). `ParamKind::coerce` and `validate_literal` moved to `ParamDescriptor`, which also checks limits. A `usize` param's `set_param` receives a `Value::Usize`. The list types are named `f32_list` and `i32_list` in docs and messages.
- **Breaking:** `blocks::SetterTarget` is replaced by `control::Target`; `ParamSetter::new` takes a `Target`.
- The control registry keeps one record per live param or live variable (its type, limits, value, and what it follows or what follows it), instead of separate tables for each.
- **Breaking:** `ControlError::Follows` and `ControlError::Owned` are replaced by `ControlError::NotPermitted { target, writer, allowed, follows }`. A param that follows a variable still says "set the variable instead".
- **Breaking:** `#[derive(BlockParams)]`'s attributes match a spec variable's fields: `name` is now `id`, and `default` is now `value` (which also takes plain literals, as in `value = 1.0` or `value = [1, 2]`). The old spellings are compile errors that say what to write instead.
- `BuildContext::get` reads a `path` param as a `String` as well as a `PathBuf`.
