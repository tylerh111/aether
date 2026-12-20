# Block reference

<!-- Generated from aether::catalog by crates/aether/tests/docs.rs. Do not edit by hand:
     run `AETHER_BLESS=1 cargo test --test docs` to regenerate. -->

Every block kind a spec file can use, with its params and ports. This page
is generated from the block catalog (`aether::catalog`), so it always
matches the code. The same information is available as JSON from
`aether::catalog::to_json()` or `cargo run -p aether-studio -- --catalog`.

Param values may be written as strings or plain numbers and booleans, and
lists as arrays or comma-separated text. Any param can also be a
`$variable` reference whose type matches the param's (a `usize` param also
takes an `i32` variable, a `path` a `string`, and an `f32_list` an
`i32_list`). Limits shown with a type, such as `usize (≥ 1)`, are checked
wherever a value arrives. See [Spec files](spec-format.md) for the file
format.

A param marked **Live** can also change while the flowgraph runs, set
directly or through a live variable. See
[Changing a running flowgraph](live-control.md).

| Kind | Category | Summary |
|------|----------|---------|
| [`vector_source_i32`](#vector_source_i32) | source | Emits a fixed list of i32 items, then finishes. |
| [`vector_source_f32`](#vector_source_f32) | source | Emits a fixed list of f32 items, then finishes. |
| [`signal_source`](#signal_source) | source | Generates a sine tone of a fixed number of samples. |
| [`tcp_line_source`](#tcp_line_source) | source | Connects to a TCP server and emits each line it sends as a String. |
| [`csv_file_source_i32`](#csv_file_source_i32) | source | Reads items from a single-column CSV file. |
| [`binary_file_source_i32`](#binary_file_source_i32) | source | Reads items from a raw little-endian binary file. |
| [`dat_file_source_i32`](#dat_file_source_i32) | source | Reads items from an Aether .dat file, checking its type header. |
| [`csv_file_source_f32`](#csv_file_source_f32) | source | Reads items from a single-column CSV file. |
| [`binary_file_source_f32`](#binary_file_source_f32) | source | Reads items from a raw little-endian binary file. |
| [`dat_file_source_f32`](#dat_file_source_f32) | source | Reads items from an Aether .dat file, checking its type header. |
| [`scale`](#scale) | transform | Multiplies every sample by a gain. |
| [`moving_average`](#moving_average) | transform | Averages each sample with the ones before it. |
| [`add`](#add) | transform | Adds the two inputs element-wise. |
| [`subtract`](#subtract) | transform | Subtracts input b from input a element-wise. |
| [`multiply`](#multiply) | transform | Multiplies the two inputs element-wise. |
| [`divide`](#divide) | transform | Divides input a by input b element-wise. |
| [`max`](#max) | transform | Takes the larger of the two inputs element-wise. |
| [`min`](#min) | transform | Takes the smaller of the two inputs element-wise. |
| [`threshold`](#threshold) | transform | Passes samples through unchanged and sends an alert message for each one above the threshold. |
| [`select_f32`](#select_f32) | transform | Passes one input through and drops the other. Finishes when every connected input has. |
| [`select_i32`](#select_i32) | transform | Passes one input through and drops the other. Finishes when every connected input has. |
| [`route_f32`](#route_f32) | transform | Sends its input to one of two outputs. |
| [`route_i32`](#route_i32) | transform | Sends its input to one of two outputs. |
| [`vector_sink_i32`](#vector_sink_i32) | sink | Collects every i32 item it receives in memory. |
| [`vector_sink_f32`](#vector_sink_f32) | sink | Collects every f32 item it receives in memory. |
| [`print_sink_i32`](#print_sink_i32) | sink | Prints every item it receives. |
| [`print_sink_f32`](#print_sink_f32) | sink | Prints every item it receives. |
| [`message_log`](#message_log) | sink | Prints every message it receives. |
| [`error_log`](#error_log) | sink | Keeps every error it hears on the errors channel, and prints each. |
| [`setter`](#setter) | sink | Sets a live param or variable whenever a message arrives. |
| [`param_setter`](#param_setter) | sink | Sets a live param of another block whenever a message arrives. Same as setter with target block:param. |
| [`variable_setter`](#variable_setter) | sink | Sets a live variable, and every param following it, whenever a message arrives. Same as setter with a variable target. |
| [`csv_file_sink_i32`](#csv_file_sink_i32) | sink | Writes every item it receives to a single-column CSV file. |
| [`binary_file_sink_i32`](#binary_file_sink_i32) | sink | Writes every item it receives to a raw little-endian binary file. |
| [`dat_file_sink_i32`](#dat_file_sink_i32) | sink | Writes every item it receives to an Aether .dat file with a type header. |
| [`csv_file_sink_f32`](#csv_file_sink_f32) | sink | Writes every item it receives to a single-column CSV file. |
| [`binary_file_sink_f32`](#binary_file_sink_f32) | sink | Writes every item it receives to a raw little-endian binary file. |
| [`dat_file_sink_f32`](#dat_file_sink_f32) | sink | Writes every item it receives to an Aether .dat file with a type header. |

## Sources

### `vector_source_i32`

Emits a fixed list of i32 items, then finishes.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `items_i32` | i32_list | yes | (suggested `1, 2, 3`) |  | The items to emit, in order. |

- Outputs: `i32`

### `vector_source_f32`

Emits a fixed list of f32 items, then finishes.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `items_f32` | f32_list | yes | (suggested `1.0, 2.0, 3.0`) |  | The items to emit, in order. |

- Outputs: `f32`

### `signal_source`

Generates a sine tone of a fixed number of samples.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `frequency_hz` | f32 | yes | (suggested `5.0`) | yes | Tone frequency in Hz. |
| `sample_rate_hz` | f32 | yes | (suggested `100.0`) |  | Samples per second. |
| `amplitude` | f32 | yes | (suggested `1.0`) | yes | Peak amplitude. |
| `num_samples` | usize | yes | (suggested `20`) |  | How many samples to emit before finishing. |

- Outputs: `f32`

### `tcp_line_source`

Connects to a TCP server and emits each line it sends as a String.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `address` | string | yes | (suggested `127.0.0.1:9000`) |  | host:port to connect to. |

- Outputs: `String`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

### `csv_file_source_i32`

Reads items from a single-column CSV file.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `path` | path | yes | (suggested `data.csv`) |  | The CSV file to read. |

- Outputs: `i32`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

### `binary_file_source_i32`

Reads items from a raw little-endian binary file.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `path` | path | yes | (suggested `data.bin`) |  | The binary file to read. |

- Outputs: `i32`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

### `dat_file_source_i32`

Reads items from an Aether .dat file, checking its type header.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `path` | path | yes | (suggested `data.dat`) |  | The .dat file to read. |

- Outputs: `i32`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

### `csv_file_source_f32`

Reads items from a single-column CSV file.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `path` | path | yes | (suggested `data.csv`) |  | The CSV file to read. |

- Outputs: `f32`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

### `binary_file_source_f32`

Reads items from a raw little-endian binary file.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `path` | path | yes | (suggested `data.bin`) |  | The binary file to read. |

- Outputs: `f32`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

### `dat_file_source_f32`

Reads items from an Aether .dat file, checking its type header.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `path` | path | yes | (suggested `data.dat`) |  | The .dat file to read. |

- Outputs: `f32`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

## Transforms

### `scale`

Multiplies every sample by a gain.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `gain` | f32 | yes | (suggested `0.5`) | yes | The factor to multiply by. |

- Inputs: `f32`
- Outputs: `f32`

### `moving_average`

Averages each sample with the ones before it.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `window` | usize (≥ 1) | yes | (suggested `4`) | yes | How many samples to average over. |

- Inputs: `f32`
- Outputs: `f32`

### `add`

Adds the two inputs element-wise.

No params.

- Inputs: `a: f32`, `b: f32`
- Outputs: `f32`

### `subtract`

Subtracts input b from input a element-wise.

No params.

- Inputs: `a: f32`, `b: f32`
- Outputs: `f32`

### `multiply`

Multiplies the two inputs element-wise.

No params.

- Inputs: `a: f32`, `b: f32`
- Outputs: `f32`

### `divide`

Divides input a by input b element-wise.

No params.

- Inputs: `a: f32`, `b: f32`
- Outputs: `f32`

### `max`

Takes the larger of the two inputs element-wise.

No params.

- Inputs: `a: f32`, `b: f32`
- Outputs: `f32`

### `min`

Takes the smaller of the two inputs element-wise.

No params.

- Inputs: `a: f32`, `b: f32`
- Outputs: `f32`

### `threshold`

Passes samples through unchanged and sends an alert message for each one above the threshold.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `threshold` | f32 | yes | (suggested `0.5`) | yes | Samples above this value trigger an alert. |

- Inputs: `f32`
- Outputs: `f32`
- Emitters: `String`

### `select_f32`

Passes one input through and drops the other. Finishes when every connected input has.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `active` | usize (≤ 1) | no | `0` | yes | The input to pass through: 0 for a, 1 for b. |

- Inputs: `a: f32`, `b: f32`
- Outputs: `f32`

### `select_i32`

Passes one input through and drops the other. Finishes when every connected input has.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `active` | usize (≤ 1) | no | `0` | yes | The input to pass through: 0 for a, 1 for b. |

- Inputs: `a: i32`, `b: i32`
- Outputs: `i32`

### `route_f32`

Sends its input to one of two outputs.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `active` | usize (≤ 1) | no | `0` | yes | The output to send to: 0 for a, 1 for b. |

- Inputs: `f32`
- Outputs: `a: f32`, `b: f32`

### `route_i32`

Sends its input to one of two outputs.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `active` | usize (≤ 1) | no | `0` | yes | The output to send to: 0 for a, 1 for b. |

- Inputs: `i32`
- Outputs: `a: i32`, `b: i32`

## Sinks

### `vector_sink_i32`

Collects every i32 item it receives in memory.

No params.

- Inputs: `i32`

### `vector_sink_f32`

Collects every f32 item it receives in memory.

No params.

- Inputs: `f32`

### `print_sink_i32`

Prints every item it receives.

No params.

- Inputs: `i32`

### `print_sink_f32`

Prints every item it receives.

No params.

- Inputs: `f32`

### `message_log`

Prints every message it receives.

No params.

- Listeners: `String`

### `error_log`

Keeps every error it hears on the errors channel, and prints each.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `quiet` | bool | no | `false` |  | Keep errors without printing them. |

- Listeners: `ErrorReport` on `errors`

### `setter`

Sets a live param or variable whenever a message arrives.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `target` | string | yes | (suggested `gain`) |  | What to change: block:param for a param of a block in the same scope, or the name of a live variable visible here. |
| `value` | string | no | `` |  | The value to set on every message. Leave empty to use each message's text. |

- Listeners: `String`

### `param_setter`

Sets a live param of another block whenever a message arrives. Same as setter with target block:param.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `block` | string | yes | (suggested `gain`) |  | The id of the block to change, in the same scope. |
| `param` | string | yes | (suggested `gain`) |  | The live param to change. |
| `value` | string | no | `` |  | The value to set on every message. Leave empty to use each message's text. |

- Listeners: `String`

### `variable_setter`

Sets a live variable, and every param following it, whenever a message arrives. Same as setter with a variable target.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `variable` | string | yes | (suggested `gain`) |  | The live variable to change, as named in this scope. |
| `value` | string | no | `` |  | The value to set on every message. Leave empty to use each message's text. |

- Listeners: `String`

### `csv_file_sink_i32`

Writes every item it receives to a single-column CSV file.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `path` | path | yes | (suggested `out.csv`) |  | The CSV file to write. |

- Inputs: `i32`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

### `binary_file_sink_i32`

Writes every item it receives to a raw little-endian binary file.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `path` | path | yes | (suggested `out.bin`) |  | The binary file to write. |

- Inputs: `i32`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

### `dat_file_sink_i32`

Writes every item it receives to an Aether .dat file with a type header.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `path` | path | yes | (suggested `out.dat`) |  | The .dat file to write. |

- Inputs: `i32`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

### `csv_file_sink_f32`

Writes every item it receives to a single-column CSV file.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `path` | path | yes | (suggested `out.csv`) |  | The CSV file to write. |

- Inputs: `f32`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

### `binary_file_sink_f32`

Writes every item it receives to a raw little-endian binary file.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `path` | path | yes | (suggested `out.bin`) |  | The binary file to write. |

- Inputs: `f32`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

### `dat_file_sink_f32`

Writes every item it receives to an Aether .dat file with a type header.

| Param | Type | Required | Default | Live | Description |
|-------|------|----------|---------|------|-------------|
| `path` | path | yes | (suggested `out.dat`) |  | The .dat file to write. |

- Inputs: `f32`
- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable.

## Scope structure

These kinds are part of the spec language rather than real blocks. See
[Scopes](spec-format.md#scopes).

| Kind | Summary |
|------|---------|
| `entry` | Where data enters a scope. Becomes one input port of every scope_ref to it. |
| `exit` | Where data leaves a scope. Becomes one output port of every scope_ref to it. |
| `scope_ref` | Instantiates a scope definition, with optional variable overrides. |

## Variable types

`i32`, `f32`, `usize`, `bool`, `string`, `path`, `f32_list`, `i32_list`
