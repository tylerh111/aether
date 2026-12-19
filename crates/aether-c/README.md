# aether-c

C bindings for the Aether core library, declared in [`include/aether.h`](include/aether.h).
This is an optional add-on: it depends on `aether`, and `aether` never depends on it.

- Build pipelines from every built-in block by catalog kind name, with params as a JSON object.
- Implement blocks in C with typed ports that connect to built-in blocks.
- Load, extend, and run spec files.
- Works from C99 and C++.

```sh
cargo build -p aether-c --release        # target/release/libaether_c.{so,a}
cc app.c -Icrates/aether-c/include -Ltarget/release -laether_c -o app
```

`cargo test -p aether-c` compiles and runs `tests/c/test_api.c` and `examples/pipeline.c` against the library, checks that the header compiles as C++, and checks that `aether.h` declares exactly the functions the library exports.

See the [C guide](../../docs/c/guide.md) for the full API.
