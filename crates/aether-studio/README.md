# aether-studio

An optional desktop app for building, checking, and running Aether
pipelines visually. It reads and writes ordinary spec files and is
built entirely from `aether`'s block catalog, so new block kinds appear
in it automatically.

```sh
cargo run -p aether-studio -- crates/aether/examples/specs/scoped_pipeline.json
```

- [User guide](../../docs/studio/user-guide.md)
- [Architecture](../../docs/studio/architecture.md)
