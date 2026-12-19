# aether-python

Python bindings for the Aether core library, imported as `aether`.
This is an optional add-on: it depends on `aether`, and `aether` never depends on it.

- Build pipelines from every built-in block by its catalog kind name, with keyword params.
- Write blocks in Python and connect them to Rust blocks, with typed ports.
- Load, extend, and run spec files.
- Fully typed: `_aether.pyi` stubs and a `py.typed` marker.

```python
import aether

fg = aether.Flowgraph()
fg.add("vector_source_f32", "src", items_f32=[1, 2, 3])
fg.add("scale", "gain", gain=0.5)
out = aether.Collect("out", "f32")
fg.add(out)
fg.connect("src", "gain")
fg.connect("gain", out)
fg.run()
print(out.items)  # [0.5, 1.0, 1.5]
```

Build and install it into the current virtual environment with [maturin](https://www.maturin.rs/):

```sh
cd crates/aether-python
maturin develop            # or: maturin build --release
```

`cargo test -p aether-python` builds the extension and runs the Python test suite in `tests/python/`.

See the [Python guide](../../docs/python/guide.md) for the full API.
