# Aether Studio user guide

Aether Studio (`aether-studio`) is a desktop app for building, checking,
and running Aether pipelines visually. It opens and saves ordinary
[spec files](../aether/spec-format.md), so anything you build can also be
loaded with `aether::spec::from_file`, and any spec you write by hand can
be opened in the studio.

The studio has no code for any particular block. Its palette, ports,
param editors, and checks all come from the block catalog, so it always
matches the `aether` it was built with.

![Aether Studio after running a pipeline](../studio.png)

## Installing and launching

The studio is an optional crate in the workspace. A plain `cargo build`
doesn't compile it. From the repository root:

```sh
cargo run -p aether-studio                                   # new, empty flowgraph
cargo run -p aether-studio -- path/to/pipeline.json          # open a spec (.json, .toml, .xml)
cargo run -p aether-studio --release                         # faster runs of large graphs
cargo run -p aether-studio -- --catalog                      # print the block catalog as JSON and exit
```

Install the binary with `cargo install --path crates/aether-studio`.

The studio needs a desktop with OpenGL or a GPU (through eframe). On
Linux it also needs the usual X11 or Wayland libraries. Open and save
dialogs use the system's native dialog. If none is available, the studio
asks you to type a path instead.

## The window

| Area | What it does |
|------|--------------|
| **Menu bar** | File, Edit, View, and Run menus. |
| **Toolbar** | The breadcrumb of the scope you are editing (click to go back up), Undo/Redo, the problem count (click to show or hide the bottom panel), and **Run**. |
| **Palette** (left) | Every block kind, grouped into Sources, Transforms, and Sinks, with a filter box. Hover a kind for its summary, params, and ports. Below that are the structural kinds and the **Scopes** tree. |
| **Canvas** (center) | The blocks of the current scope as nodes, and their connections as wires. |
| **Inspector** (right) | Edits whatever is selected: a block, a wire, or, with nothing selected, the flowgraph header and the current scope. |
| **Bottom panel** | The result of the last run, and the live list of problems. Click a problem to jump to its block. |
| **Status bar** | Messages such as "Saved" or a run failure. |

## Building a pipeline

**Add blocks** by clicking a kind in the palette, which adds it near the
middle of the view, or by right-clicking empty canvas, which adds it at
the pointer. A new block gets a unique id (`scale`, `scale_2`, …) and its
required params pre-filled with suggested values.

**Move** a block by dragging its header. **Pan** by dragging empty canvas
or scrolling. **Zoom** with Ctrl+scroll or a pinch, between 25% and
300%. **View → Fit to window** frames everything, and
**View → Auto-arrange this scope** lays the blocks out in columns from
sources to sinks.

**Connect** by dragging from an output port (right side of a node) to an
input port (left side), or the other way. While you drag, compatible
ports are highlighted. Ports show their type:

- **Data ports** are circles, colored by item type. Hover a port to see
  its type and label (for example `a: f32`).
- **Message ports** are orange diamonds, and their wires are dashed.

The studio refuses a connection, and says why in the status bar, when:

- the types differ;
- the connection would join a block to itself;
- the connection already exists;
- an `entry` or `exit` already has its one connection, or an `entry` is
  connected straight to an `exit`;
- a message connection touches `entry`, `exit`, or `scope_ref`.

An output can feed any number of inputs, and each one receives a copy
of every item.

**Select** a wire by clicking the dot at its midpoint. Delete it with
Del, from its right-click menu, or from the inspector. Right-click a
block for **Duplicate** and **Delete**. Clicking empty canvas clears the
selection.

## Editing blocks

Selecting a block shows it in the inspector. A block whose type is a
`$name` (a `string` variable that picks the kind when the spec loads)
shows the kind it resolves to next to its heading, and its ports and
params come from that kind.

- **id**: rename the block. Connections that use it are updated.
- **enabled**: a condition that decides when the spec loads whether
  the block is built: `true`, `false`, `$name`, or `!$name`, where
  `name` is a `bool` variable. Leave it empty to always build the block.
  A disabled block is faded on the canvas, and its connections are
  skipped. `entry` and `exit` blocks can't be disabled.
  See [Choosing at load time](../aether/spec-format.md#choosing-at-load-time).
- **Parameters**: one field per param the kind declares, with its type,
  whether it's required, its default, and its documentation (hover the
  name). Values are checked as you type. Some fields have extra
  controls:
  - **bool** params are checkboxes.
  - **path** params have a file-picker button.
  - Scalar params have a **`$`** menu listing the variables visible from
    this scope that have a matching type. Choose one to bind the param
    to that variable.
  - An optional param that you leave empty uses its default.
  - Params the kind doesn't declare (for example, from an older spec) are
    listed with a button to remove them.
- **Settings**: `message_buffer` for blocks with message inputs.
- **Ports**: every port with its full type.
- **Last run**: the block's report after a run, with a plot when it
  collected numbers.

## Variables and the flowgraph header

With nothing selected, the inspector shows:

- **Flowgraph**: name, version, description, author, and license.
- **This scope**: its id (except for the root), its `message_buffer`,
  and its **Variables** table. Add, rename, retype, or delete variables
  there, and edit their value and access. Tick **live** to let the
  variable change while the flowgraph runs (see
  [Live control](../aether/live-control.md)): every param bound to it
  must then be a live param. A live variable's **writers** say who may
  set it while it runs: code and setter blocks (the default), only code
  (`external`), or only setter blocks (`graph`). Renaming a variable updates every
  `$reference` to it in this scope and the scopes inside it, including
  `$name` types, `enabled` conditions, and setter targets. Renaming a
  block likewise updates the setters that change it.

## Scopes

Scopes are reusable sub-pipelines (see
[Reusable scopes](../aether/spec-format.md#reusable-scopes)). In the
studio:

1. Click **+ new** next to **Scopes** in the palette. This creates a
   definition inside the current scope, with an `entry` and an `exit`
   already in it, and opens it.
2. Build its contents between `entry` and `exit`. Add more `entry` or
   `exit` blocks for more ports. Each becomes one port of the scope, in
   order.
3. Go back to the parent using the breadcrumb, and add a **`scope_ref`**
   block (under **Scope structure** in the palette). In the inspector,
   pick which scope it instantiates, or a `$name` string variable that
   picks one when the spec loads. Its ports match the definition's
   entries and exits, and their types are inferred from what those
   entries and exits connect to.
4. Optionally, add **variable overrides** on the `scope_ref` to give
   this instance different variable values.

Double-click a `scope_ref`, or use its right-click menu, to open its
definition. The breadcrumb shows where you are. The **Scopes** tree
lists every definition. **Delete this scope** removes the one you are
in.

## Checking

The studio checks the flowgraph continuously, without building it, so
nothing opens files or sockets while you edit. The toolbar shows the
error and warning counts, and the bottom panel lists them. Problem
blocks get a red (error) or yellow (warning) border. The checks include:

- unknown block kinds, duplicate ids, and missing or unknown params;
- param values that don't parse, `$references` to unknown variables or
  to variables of the wrong type, and lists bound to variables;
- connections to missing ports or between mismatched types;
- data inputs that aren't connected, which is a warning: such a block
  never receives end-of-stream;
- `entry`/`exit` misuse, unknown or cyclic `scope_ref` targets, and
  bad overrides;
- `enabled` conditions that aren't `true`, `false`, or a visible
  `bool` variable, and `$name` types that aren't a `string` variable
  naming a known kind;
- params bound to a live variable that can't change while running (or
  that their block sets itself), and setter targets that aren't a
  visible live variable setter blocks may set (an error) or a live param
  of a block in the same scope that setter blocks may set (a warning,
  since the loader only finds out when the setter fires);
- invalid variables (including values outside their `at_least`,
  `at_most`, or `one_of` limits, and bad `writers`) and a spec `version`
  that doesn't match this build;
- `channels` overrides: an unknown channel, plane or policy, or one
  outside the root scope, is an error; overriding a channel the core
  defines (`data`, `messages`, `errors`) is a warning, such as
  "overrides built-in channel 'errors': loss", since it changes
  behavior the guides describe;
- `listen` entries for an unknown block or with an unknown filter.

Disabled blocks aren't warned about for unconnected inputs.

A variable used inside a scope definition but declared nowhere above it
is only a warning, because it may be supplied where the scope is used.

## Running

Press **Run** (F5 or Ctrl+R). The studio builds the spec with the real
`aether` loader and runs it on a background thread, so the window stays
responsive.

- Relative `path` params are resolved against the spec file's
  directory, so a spec finds the same files whether you run it from the
  studio or from its own folder. Save a new spec first if it uses
  relative paths.
- When the run finishes, every block that reports something shows its
  summary on its node (for example `20 items`), with a sparkline if it
  collected numbers. The inspector's **Last run** section shows a larger
  plot.
- If loading fails, the bottom panel and status bar show the loader's
  error message.
- Printed output, from `print_sink_*` and `message_log`, goes to the
  terminal that launched the studio.
- While a run is going, the toolbar's **Run** button becomes **Stop**
  (also Shift+F5 or **Run → Stop**). The flowgraph stops after the
  scheduler's current round, and the bottom panel shows "stopped
  after", with whatever the blocks reported so far. This is how to end a
  flowgraph that never finishes on its own, such as a
  `tcp_line_source` whose server stays open.

## Files

- **File → Open** reads `.json`, `.toml`, or `.xml`. **File → Open
  examples/specs…** starts in the bundled examples folder.
- **Save** writes back in the file's own format. **Save as** picks the
  format from the extension you choose, so it also converts between
  formats.
- Node positions are stored next to the spec, in `name.layout.json`,
  keyed by scope and block id. The spec itself stays free of editor
  data. Commit the layout file if you want others to see the same
  arrangement. Without it, the studio arranges the blocks automatically.
- The title bar shows `•` when there are unsaved changes. New, Open, and
  closing the window ask before discarding them.

## Keyboard shortcuts

| Keys | Action |
|------|--------|
| Ctrl+N | New flowgraph |
| Ctrl+O | Open |
| Ctrl+S | Save |
| Ctrl+Shift+S | Save as |
| Ctrl+Z | Undo |
| Ctrl+Shift+Z or Ctrl+Y | Redo |
| Ctrl+D | Duplicate the selected block |
| Del or Backspace | Delete the selection |
| Esc | Clear the selection |
| F5 or Ctrl+R | Run |
| Shift+F5 | Stop the run |

On macOS, use Cmd instead of Ctrl. Undo keeps the last 200 edits.

## Troubleshooting

| Symptom | Cause |
|---------|-------|
| A new block kind isn't in the palette | The studio was built against an older `aether`. Rebuild it. It reads the catalog at compile time. |
| "spec version … does not match" | The spec was written for a different `aether` version. Update `version` in the inspector's Flowgraph section if the spec is otherwise compatible. |
| A file block fails with "No such file" on Run | Relative paths are resolved against the spec's folder. Save the spec, or use an absolute path. |
| The run finishes but a sink is empty | Check for "input is not connected" warnings and for type mismatches upstream. |
| A typed path prompt appears instead of a dialog | No native file dialog is available, for example in a minimal Linux session or a container. |
