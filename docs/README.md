# Aether documentation

## Aether (core library, `crates/aether`)

| Guide | Covers |
|-------|--------|
| [Core concepts](aether/concepts.md) | Blocks, ports, connections, the scheduler, messages, threads, and getting results out. **Start here.** |
| [Spec files](aether/spec-format.md) | Describing flowgraphs in JSON, TOML, or XML: blocks, params, connections, variables, reusable scopes, and load errors. |
| [Block reference](aether/blocks.md) | Every block kind a spec can use, with params and ports. Generated from the catalog. |
| [Changing a running flowgraph](aether/live-control.md) | Live params, handles, targets, live variables, stopping a run, `select` / `route`, the setter blocks, and making your own blocks tunable (including `#[derive(BlockParams)]`). |
| [Flows and channels](aether/flows.md) | Direct and indirect flow, channels, their lifecycle and loss policies, overriding a channel, and defining channels and policies. |
| [Writing blocks](aether/custom-blocks.md) | Closures, implementing `Block`, and publishing a block to specs and the studio through the catalog. |
| [File formats](aether/file-formats.md) | The raw binary, CSV, and `.dat` formats, stdin/stdout, and conversion. |

The API reference is generated with `cargo doc --open`.

## Aether Studio (optional add-on, `crates/aether-studio`)

| Guide | Covers |
|-------|--------|
| [User guide](studio/user-guide.md) | Launching, building, editing, scopes, checking, running, files, and shortcuts. |
| [Architecture](studio/architecture.md) | How the studio is built from the catalog, its modules, and its tests. For contributors. |

## Language bindings (optional add-ons)

| Guide | Covers |
|-------|--------|
| [Python](python/guide.md) | `aether-python`: building pipelines from built-in blocks, writing blocks in Python, messages, specs, and typing. |
| [C](c/guide.md) | `aether-c`: linking, building pipelines, writing blocks in C, messages, specs, and error handling. |

## Keeping these docs correct

`crates/aether/tests/docs.rs` checks these docs as part of `cargo test`:

- `aether/blocks.md` must match the block catalog. Regenerate it with
  `AETHER_BLESS=1 cargo test --test docs`.
- Every complete spec example (a `json`, `toml`, or `xml` block with a
  `version`) here and in the root README must parse, build, and run.

The Rust examples in `aether/` are compiled and run as doctests by
`cargo test --doc`, and the Python examples in `python/guide.md` are run
by `cargo test -p aether-python`. Mark a Rust block `rust,ignore` only if it can't run
on its own, like the `builtin.rs` excerpt in Writing blocks.
