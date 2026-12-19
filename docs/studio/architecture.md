# Aether Studio architecture

This page is for people changing the studio itself. To use it, see the
[user guide](user-guide.md).

## The rule: no per-block code

The studio must never mention a specific block kind. Everything
block-specific is read from `aether::catalog` at runtime:

| Studio feature | Catalog source |
|----------------|----------------|
| Palette, right-click menu, tooltips | `catalog::blocks()`: `kind`, `category`, `summary` |
| Node ports and their colors | `inputs`, `outputs`, `message_inputs`, `message_outputs` (`PortDescriptor::type_name`) |
| Inspector param editors | `params()`: `data_type`, `is_required`, `default`, `doc`, `constraint_text` |
| `$` variable picker | `DataType::accepts` |
| Inline validation | `ParamDescriptor::validate_literal` (type and limits) |
| File picker, path resolution on Run | `DataType::Path` |
| Structural kinds | `catalog::STRUCTURAL_KINDS` and the `spec::*_KIND` constants |

When a feature seems to need knowledge of a particular kind, add that
knowledge to the catalog as data (a new `DataType`, a descriptor flag)
and read it here. That keeps the studio current as blocks are added. The
same applies to the spec language: use the `aether::spec` types and
constants rather than string literals.

Running uses the real loader (`spec::build`), so a run behaves exactly
as `aether` does. The static checks are a fast preview, and the loader
has the final word.

## Crate layout

`crates/aether-studio/src/`:

| Module | Responsibility | Depends on egui? |
|--------|----------------|------------------|
| `document.rs` | `Document`: the `FlowgraphSpec` being edited, its `Layout`, file path, dirty tracking, and undo/redo (snapshots, up to 200). Every edit operation goes through it: add, remove, rename, duplicate blocks; connect and disconnect; scopes; variables (renames rewrite `$refs`); auto-layout. | no |
| `ports.rs` | `node_ports`: the ports of a block, from the catalog, or, for `entry`/`exit`/`scope_ref`, inferred from scope definitions and their connections. `check_wire` decides whether a connection is allowed. | no |
| `check.rs` | `check(&Document) -> Vec<Problem>`: static validation that never builds blocks. | no |
| `layout.rs` | `Layout`: node positions by scope key and block id, stored in the `*.layout.json` sidecar. `auto_positions` places blocks in longest-path columns. | no |
| `runner.rs` | `Run`: builds and runs a spec on a background thread and returns `RunOutcome` (elapsed time and `BlockReport`s, or the load error). `resolve_paths` makes `Path` params absolute. | no |
| `canvas.rs` | Draws and interacts with the node graph: pan and zoom, grid, wires, nodes, ports, drag-to-connect, the context menus, and sparklines. Holds `CanvasState` and `Selection`, and returns `CanvasEvent`s. | yes |
| `inspector.rs` | The right-hand panel: block, wire, and scope editors generated from descriptors. | yes |
| `app.rs` | `AetherApp`: the window, menus, toolbar, palette, bottom panel, dialogs, shortcuts, and the run lifecycle. `AetherApp::frame(ui)` draws one frame. | yes |
| `main.rs` | Argument handling (`--catalog`, `--help`, a spec path) and the eframe window. | yes |

The model (`document`, `ports`, `check`, `layout`, `runner`) has no UI
dependency and is tested directly. The UI modules only read the model
and call its operations.

### Data flow

```text
spec file ──parse_file──▶ Document.spec ◀── edits (canvas, inspector, menus)
                              │   ▲
            check::check ◀────┤   └── undo/redo snapshots
                              │
             Run::start ──────┴──▶ spec::build + run (thread) ──▶ RunOutcome
                                                                  └─▶ reports drawn on nodes
Document.layout ◀──▶ name.layout.json
```

Each frame, `AetherApp::frame`:

1. Polls a pending run.
2. Re-runs `check::check`, which is cheap.
3. Handles shortcuts.
4. Draws the panels.

Edits call `Document` methods, which take a checkpoint for undo first.

### Scopes in the editor

A `ScopePath` (`Vec<usize>`) indexes nested `scopes` lists from the
root, where `[]` is the root. `Document::scope_key` turns a path into a
stable string such as `global/double_it`, which the layout file uses.
Each scope has its own `CanvasState` (pan and zoom).

## Tests

```sh
cargo test -p aether-studio                                   # model and canvas tests
cargo test -p aether-studio --test screenshots -- --ignored   # render PNGs to target/aether-studio-screenshots/
```

- `tests/model.rs` covers the document, port inference, wire checks,
  static checks, and the layout sidecar. It also checks that every block
  kind added with the studio's defaults loads with the real loader. Tests iterate over
  `catalog::blocks()` instead of naming kinds wherever possible, so new
  blocks are covered automatically.
- `tests/canvas.rs` drives the real canvas through `egui_kittest` with
  simulated mouse input: it drags to connect in both directions, refuses
  mismatched types, moves nodes and undoes the move, clears the
  selection, and adds a block from the right-click menu. These run
  headless, with no GPU.
- `tests/screenshots.rs` is ignored by default because it needs a GPU
  through wgpu. It renders the example specs (before and after a run)
  and a scope view, for checking the UI by eye. `docs/studio.png` comes
  from it.

## Guidelines

- Use only glyphs that egui's default fonts contain. Emoji and symbols
  such as ▶ panic at runtime. The `…`, `›`, `•`, `—`, `→`, and `·`
  glyphs are known to work.
- Keep the model free of egui so it stays testable. If the canvas needs
  a new geometric or graph fact, compute it in `document` or `ports`.
- Every mutating `Document` method calls `checkpoint()` before changing
  anything, so the edit can be undone.
- Use `egui::Id::unique` for interactive ids (`Id::new` is deprecated in
  egui 0.38).
- The studio is an optional add-on. `aether` must never depend on it.
  See the repository layout in the root README.
