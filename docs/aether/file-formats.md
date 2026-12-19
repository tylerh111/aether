# File formats

The file blocks and `aether::io` read and write streams of items in
three formats. All three hold a flat sequence of items of one type
(currently `f32` or `i32`).

| Format | Blocks (spec `type`) | Extension (conventional) | Records the type? |
|--------|----------------------|--------------------------|-------------------|
| Raw binary | `binary_file_source_*`, `binary_file_sink_*` | `.bin` | no |
| CSV | `csv_file_source_*`, `csv_file_sink_*` | `.csv` | no |
| Aether `.dat` | `dat_file_source_*`, `dat_file_sink_*` | `.dat` | yes |

`*` is `f32` or `i32`. Each block takes a single required `path` param.
In Rust the blocks are `BinaryFileSource<T>` / `BinaryFileSink<T>`,
`CsvFileSource<T>` / `CsvFileSink<T>`, and `AetherFileSource<T>` /
`AetherFileSink<T>`. Each constructor returns a `Result`, because it
opens the file straight away.

## Raw binary

Fixed-width little-endian records, back to back, with no header. A file
of *n* `f32`s is exactly 4·*n* bytes. Any language can produce one,
for example Python's `struct.pack("<f", x)` (see
`crates/aether/examples/generate_binary.py`) or numpy's
`arr.astype("<f4").tofile(path)`.

Nothing in the file says what type it holds. Reading `i32` data as
`f32` succeeds but gives garbage. A file whose length isn't a multiple
of the record size is rejected.

## CSV

A single column, one item per line, with a `value` header when Aether
writes it:

```text
value
0.0
1.0
-2.5
```

When reading, an unparseable first line is treated as a header and
skipped, blank lines are ignored, and only the first comma-separated
field of each line is used. A bad value on any later line is an error
that gives the line number.

## Aether `.dat`

The same records as raw binary, preceded by a 6-byte header:

| Offset | Size | Contents |
|--------|------|----------|
| 0 | 4 | Magic: ASCII `AETH` |
| 4 | 1 | Format version: `1` |
| 5 | 1 | Type tag: `1` = `f32`, `2` = `i32` |
| 6 | … | Little-endian records |

Reading checks all three header fields, so reading an `f32` file as
`i32` fails with a clear `IoFormatError::TypeMismatch` instead of
returning garbage. Prefer `.dat` for files that Aether both writes and
reads back.

## Standard input and output

`StdinSource<T>` and `StdoutSink<T>` stream the raw binary encoding over
stdin and stdout, so flowgraphs in separate processes can be piped
together:

```sh
cargo run -q --example write_stdout | cargo run -q --example read_stdin
```

They are code-only, with no catalog entries, because a spec file can't
describe a process's standard streams.

## Converting files

`aether::io::convert::<T>(from_format, from, to_format, to)` decodes a
whole file and re-encodes it. There are shorthands for the common
cases: `binary_to_csv`, `csv_to_binary`, `csv_to_aether`, and
`aether_to_csv`. Lower-level `read` and `write` functions live in
`aether::io::binary`, `aether::io::csv`, and `aether::io::aether_format`.

```rust
use aether::io::{self, Format};

let dir = std::env::temp_dir().join(format!("aether-doc-io-{}", std::process::id()));
std::fs::create_dir_all(&dir).unwrap();
let (csv, dat) = (dir.join("in.csv"), dir.join("out.dat"));

io::csv::write(&csv, &[1.5_f32, -2.0, 3.25]).unwrap();
io::convert::<f32>(Format::Csv, &csv, Format::Aether, &dat).unwrap();

assert_eq!(io::aether_format::read::<f32>(&dat).unwrap(), vec![1.5, -2.0, 3.25]);
assert!(io::aether_format::read::<i32>(&dat).is_err()); // the type tag is checked
std::fs::remove_dir_all(&dir).ok();
```

## Adding an item type

Every format goes through the `aether::io::WireFormat` trait. Implement
it for a new type to use that type with the file blocks, stdin/stdout,
and `convert`:

| Item | Meaning |
|------|---------|
| `const SIZE: usize` | Encoded size in bytes. |
| `const TAG: u8` | The `.dat` header tag. It must be unique (1 and 2 are taken). |
| `const NAME: &str` | The name used in errors. |
| `write_bytes` / `read_bytes` | Little-endian encoding into or out of a `SIZE`-byte buffer. |
| `write_csv_field` / `read_csv_field` | Text encoding of one CSV field. |

To make the new type's file blocks usable from specs, add catalog
entries for them. `builtin.rs` already has a `file_blocks::<T>(…)`
helper that creates all six for one type.
