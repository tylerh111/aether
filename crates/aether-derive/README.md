# aether-derive

`#[derive(BlockParams)]` for Aether blocks: declare a block's params on its struct fields.
This is an optional add-on: the code it generates refers to `aether`, and `aether` never depends on it.

```rust
use aether::catalog::BlockParams;
use aether_derive::BlockParams;

#[derive(BlockParams)]
struct Clip {
    name: String,
    /// The largest magnitude passed through.
    #[param(live, value = 1.0, at_least = 0.0)]
    limit: f32,
    // ports and other state need no attribute
}
```

The attributes are a spec variable's fields (`id`, `type`, `value`, `live`, `writers`, `doc`, `at_least`, `at_most`, `one_of`), so `limit` reads like this variable:

```json
{ "id": "limit", "type": "f32", "value": "1.0", "live": true, "at_least": 0.0 }
```

Three more are for params only: `owned` (shorthand for `writers = ["owner"]`), `suggested`, and `on_change`.

The derive implements `aether::catalog::BlockParams`, which gives the block:

- its params as `ParamDescriptor`s, typed from the fields and documented from their `///` comments, for a catalog entry (`BlockDescriptor::with_params`) or `Flowgraph::add_tunable`;
- `read_params(ctx)`, which sets every param from a `BuildContext`;
- `param_value(name)`, which reports a param's value;
- `apply_param(name, value)`, which applies a live change, converted to the field's type and checked against the param's limits. Forward `Block::set_param` to it.

`cargo test -p aether-derive` builds a block with it and checks it in a flowgraph.

See [Deriving params](../../docs/aether/live-control.md#deriving-params) for the attributes.
