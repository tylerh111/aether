# C guide

The `aether-c` crate builds `libaether_c`, a C library over the core.
Its API is declared in [`crates/aether-c/include/aether.h`](../../crates/aether-c/include/aether.h).
With it you can:

- build pipelines from every built-in block, by catalog kind name;
- implement blocks in C and connect them to Rust blocks;
- load spec files, extend them, and run them.

The header works from C99 and C++.
The complete, runnable program used on this page is [`crates/aether-c/examples/pipeline.c`](../../crates/aether-c/examples/pipeline.c), and the tests compile and run it.

## Building and linking

```sh
cargo build -p aether-c --release
# target/release/libaether_c.so (libaether_c.dylib on macOS, aether_c.dll on Windows) and libaether_c.a
```

Link against the shared library:

```sh
cc app.c -Icrates/aether-c/include -Ltarget/release -laether_c \
   -Wl,-rpath,"$PWD/target/release" -o app
```

To link the static library instead, add the system libraries Rust needs.
On Linux, that's `-lpthread -ldl -lm`.

## Conventions

- Functions that return `int` return `0` on success and `-1` on error.
  The pop and recv functions are the exception: they return `1` (got an item), `0` (empty), or `-1`.
- Functions that return a pointer return `NULL` on error.
- After an error, `aether_last_error()` describes it.
  The message is per-thread and stays valid until the next failing call on that thread.
- Strings are NUL-terminated UTF-8.
- Free strings and buffers the library allocates with `aether_string_free` and `aether_bytes_free`, and reports with `aether_report_free`.
- A flowgraph belongs to one thread at a time.
  Separate flowgraphs can run on separate threads.
  An `AetherHandle` is the exception: any thread can use it at any time (see [Changing a running flowgraph](#changing-a-running-flowgraph)).
- No Rust panic ever unwinds into C: an internal failure becomes an error return.

A small helper keeps error handling short:

```c
static void check(int status) {
    if (status != 0) {
        fprintf(stderr, "aether: %s\n", aether_last_error());
        exit(1);
    }
}
```

## Building a pipeline from built-in blocks

`aether_flowgraph_add(fg, kind, name, params_json, message_buffer)` adds a catalog kind.
Params are a JSON object, in the same format a spec file uses, so values can be numbers, strings, booleans, or arrays.
The [Block reference](../aether/blocks.md) lists every kind and its params.

```c
AetherFlowgraph *fg = aether_flowgraph_new();
check(aether_flowgraph_add(fg, "signal_source", "tone",
      "{\"frequency_hz\": 5, \"sample_rate_hz\": 100, \"amplitude\": 1, \"num_samples\": 20}", 0));
check(aether_flowgraph_add(fg, "scale", "gain", "{\"gain\": 0.5}", 0));
check(aether_flowgraph_add(fg, "vector_sink_f32", "capture", NULL, 0));

check(aether_flowgraph_connect(fg, "tone", 0, "gain", 0));
check(aether_flowgraph_connect(fg, "gain", 0, "capture", 0));
check(aether_flowgraph_run(fg));

AetherReport *report = aether_flowgraph_report(fg, "capture");
size_t n;
const double *values = aether_report_series(report, &n);
printf("%s, last %.3f\n", aether_report_summary(report), values[n - 1]);
aether_report_free(report);
aether_flowgraph_free(fg);
```

`aether_catalog_json()` returns the whole catalog as JSON, so a C program can discover kinds at runtime.
There is no per-block code in the bindings: a block kind added to the Rust catalog is available from C as soon as the library is rebuilt.

## Writing blocks in C

Describe a block with an `AetherBlockDef`:

- its port types;
- a `user_data` pointer for your state;
- callbacks: `work` is required, and `handle_messages`, `report`, `destroy`, and `set_param` are optional.

The library copies the definition, so it can live on the stack.

```c
typedef struct {
    float limit;
    int clipped;
} Clip;

static AetherWorkStatus clip_work(void *user, AetherPorts *ports) {
    Clip *clip = user;
    float x;
    int did_work = 0;
    while (aether_ports_pop_f32(ports, 0, &x) == 1) {
        float y = x > clip->limit ? clip->limit : x < -clip->limit ? -clip->limit : x;
        if (y != x) clip->clipped++;
        aether_ports_push_f32(ports, 0, y);
        did_work = 1;
    }
    if (aether_ports_inputs_done(ports)) {
        aether_ports_close_all(ports);
        return AETHER_WORK_DONE;
    }
    return did_work ? AETHER_WORK_OK : AETHER_WORK_IDLE;
}

static int clip_report(void *user, AetherReport *report) {
    char summary[64];
    snprintf(summary, sizeof summary, "%d clipped", ((Clip *)user)->clipped);
    aether_report_set_summary(report, summary);
    return 1; /* 1: filled in, 0: nothing to report */
}

/* ... */
Clip clip = {.limit = 0.5f, .clipped = 0};
AetherType f32[] = {AETHER_F32};
AetherBlockDef def = {
    .name = "clip",
    .inputs = f32, .num_inputs = 1,
    .outputs = f32, .num_outputs = 1,
    .user_data = &clip,
    .work = clip_work,
    .report = clip_report,
};
check(aether_flowgraph_add_block(fg, &def));
```

`work` follows the same rules as in Rust (see [Core concepts](../aether/concepts.md#the-scheduler)):

- Do a bounded amount of work, and never block waiting for input.
- Return `AETHER_WORK_OK` if anything happened and `AETHER_WORK_IDLE` if not.
- Return `AETHER_WORK_DONE` once finished, after closing the outputs.

### Item types

| `AetherType` | C type in pop/push | Rust type |
|--------------|--------------------|-----------|
| `AETHER_F32` | `float` | `f32` |
| `AETHER_I32` | `int32_t` | `i32` |
| `AETHER_F64` | `double` | `f64` |
| `AETHER_BOOL` | `bool` | `bool` |
| `AETHER_STRING` | `char *` (popped strings are yours to free) | `String` |
| `AETHER_BYTES` | `uint8_t *` plus a length (popped buffers are yours to free) | `Vec<u8>` |

These are the Rust types the built-in blocks use, so a C `AETHER_F32` port connects directly to a Rust `f32` port.
Calling the wrong typed function for a port, such as `pop_i32` on an `f32` input, returns `-1`.
So does using a port index that doesn't exist.

### Port functions

| Functions | Does |
|-----------|------|
| `aether_ports_pop_<type>`, `aether_ports_push_<type>` | Data items. |
| `aether_ports_recv_<type>`, `aether_ports_send_<type>` | Messages. |
| `aether_ports_input_len`, `aether_ports_is_closed`, `aether_ports_inputs_done` | Inspect inputs. |
| `aether_ports_close`, `aether_ports_close_all` | Close outputs. |
| `aether_ports_num_inputs` (and `_outputs`, `_message_inputs`, `_message_outputs`) | Port counts. |
| `aether_ports_set_error` | Describe a failure before returning `AETHER_WORK_ERROR`. |

`<type>` is `f32`, `i32`, `f64`, `bool`, `string`, or `bytes`.

### Messages

Declare `message_inputs` and `message_outputs` in the definition.
Read inboxes in `handle_messages`, which is called when messages arrive.
It runs on the control plane's own thread, not the one that called `aether_flowgraph_run`, so `user_data` it shares with `work` sees both threads (never at the same time).
Without a `handle_messages` callback, incoming messages are discarded.
Set `message_buffer` to cap each inbox; once it's full, the oldest message is dropped.

```c
static int alerts_handle(void *user, AetherPorts *ports) {
    int *count = user;
    char *message;
    while (aether_ports_recv_string(ports, 0, &message) == 1) {
        (*count)++;
        aether_string_free(message);
    }
    return 0; /* -1 fails the block */
}
```

`aether_flowgraph_connect_message` joins one message output to one
message input. `aether_flowgraph_listen(fg, "keep", 0, filters_json)`
instead lets a message input hear every message output its filters
admit. `filters_json` is JSON, as in a spec's
[`listen` entries](../aether/spec-format.md#listening): `"\"upstream\""`,
`"{\"from\": [\"watch\"]}"`, or an array of them.
`aether_flowgraph_unlisten` takes them away, and
`aether_flowgraph_route_warnings` lists inputs that hear nothing.

For one deterministic sequence of rounds, put messages on the data
plane: `aether_flowgraph_override_channel(fg, "messages",
"{\"plane\": \"data\"}")`. The JSON is a spec's
[`channels` entry](../aether/spec-format.md#channels), so policies can
be overridden too.

### Failing and cleaning up

To fail a block, call `aether_ports_set_error(ports, "why")` and return `AETHER_WORK_ERROR`, or `-1` from `handle_messages`.
The block stops and its outputs close, so downstream blocks still finish.
Then `aether_flowgraph_run` returns `-1`, with an error such as `block 'clip' failed in work: why`.

`destroy(user_data)` is called once, when the flowgraph is freed.
If `aether_flowgraph_add_block` itself fails, `destroy` isn't called, and `user_data` is still yours.

## Spec files

`aether_flowgraph_from_spec_file(path)` and `aether_flowgraph_from_spec(text, "json" | "toml" | "xml")` build a flowgraph from a [spec file](../aether/spec-format.md).
The result is an ordinary flowgraph, so you can add C blocks and connect them to the spec's blocks by their dotted names before running.

```c
AetherFlowgraph *fg = aether_flowgraph_from_spec_file("pipeline.json");
if (!fg) {
    fprintf(stderr, "%s\n", aether_last_error());
    return 1;
}
for (size_t i = 0; i < aether_flowgraph_num_blocks(fg); i++)
    printf("%s\n", aether_flowgraph_block_name(fg, i));
```

To choose between variants of a spec without editing it, give its variables new values as a JSON object when loading (see [Choosing at load time](../aether/spec-format.md#choosing-at-load-time)):

```c
AetherFlowgraph *fg = aether_flowgraph_from_spec_file_with(
    "pipeline.json", "{\"use_file\": true, \"stage.factor\": 2.5}");
```

`aether_flowgraph_from_spec_with(text, format, variables_json)` does the same for spec text.

## Changing a running flowgraph

Params marked **Live** in the [Block reference](../aether/blocks.md) can change after the flowgraph is built.
Every value is passed as text and converted to the param's type.

```c
check(aether_flowgraph_set_param(fg, "amp", "gain", "0.5"));     /* now */

AetherHandle *h = aether_flowgraph_handle(fg);                  /* while running */
check(aether_handle_set_param(h, "amp", "gain", "2"));
check(aether_handle_stop(h));
aether_handle_free(h);
```

An `AetherHandle` can be used from any thread, including while `aether_flowgraph_run` is going on another.
Its changes are applied at the start of the scheduler's next round, and `aether_handle_stop` makes the run return before its next round.
A C block can keep a handle in its `user_data` and use it from its callbacks.

Live variables are values that any number of params follow:

```c
check(aether_flowgraph_add_variable(fg, "volume", "f32", "1.0"));
check(aether_flowgraph_bind_variable(fg, "volume", "left", "gain"));
check(aether_flowgraph_bind_variable(fg, "volume", "right", "gain"));
check(aether_handle_set_variable(h, "volume", "0.25"));
char *now = aether_handle_variable(h, "volume");               /* "0.25" */
aether_string_free(now);
```

A spec declares them with `"live": true`.
A param that follows a live variable can only change through it; setting it directly fails ("set the variable instead").

`aether_flowgraph_set` and `aether_handle_set` take a *target*: `"block:param"` for a param (`"stage.amp:gain"` in a scope instance), or a live variable's name.
`aether_flowgraph_value` and `aether_handle_value` read one back as text, reporting what the block last accepted rather than a change still queued:

```c
check(aether_handle_set(h, "volume", "0.5"));                  /* a variable */
check(aether_flowgraph_set(fg, "avg:window", "8"));            /* a param */
char *gain = aether_flowgraph_value(fg, "left:gain");
aether_string_free(gain);
```

To let a C block's param change, give it a `set_param` callback.
It receives the param name and the new value as text, and returns `AETHER_PARAM_OK`, `AETHER_PARAM_UNKNOWN` (no such live param), or `AETHER_PARAM_INVALID` (value refused):

```c
static int clip_set_param(void *user, const char *name, const char *value) {
    if (strcmp(name, "limit") != 0) return AETHER_PARAM_UNKNOWN;
    char *end;
    float limit = strtof(value, &end);
    if (*end != '\0' || limit < 0) return AETHER_PARAM_INVALID;
    ((Clip *)user)->limit = limit;
    return AETHER_PARAM_OK;
}
```

Changes to built-in blocks are checked when they're made.
A C block's `set_param` only runs when the change is applied, so a refusal of a queued change is kept: `aether_flowgraph_take_control_errors(fg)` returns those errors, one per line.

To react to a change, subscribe a hook to a target.
It's called after every change, once the change is applied, with your `user` pointer, the target, and the new value as text:

```c
static int on_gain(void *user, const char *target, const char *value) {
    printf("%s is now %s\n", target, value);
    return 0; /* anything else is reported as a failure */
}

int64_t sub = aether_handle_subscribe(h, "left:gain", on_gain, NULL);
/* ... */
aether_handle_unsubscribe(h, sub);
```

Hooks run on the thread that runs the flowgraph, between rounds (or before `aether_flowgraph_set` and friends return, for a change made directly).
`user` must stay valid until the hook is unsubscribed or the flowgraph is freed.
See [Reacting to changes](../aether/live-control.md#reacting-to-changes) for the rules.
See [Changing a running flowgraph](../aether/live-control.md) for the `select`, `route`, and setter blocks.

### Changing the graph

An `AetherEdit` collects changes to the graph's shape and applies them all, or, if any fails, none:

```c
AetherEdit *edit = aether_flowgraph_edit(fg);
aether_edit_add(edit, "scale", "amp", "{\"gain\": 10}");
aether_edit_disconnect(edit, "src", 0, "dst", 0);
aether_edit_connect(edit, "src", 0, "amp", 0);
aether_edit_connect(edit, "amp", 0, "dst", 0);
if (aether_flowgraph_apply(fg, edit) != 0)   /* frees the edit either way */
    fprintf(stderr, "%s\n", aether_last_error());
```

`aether_flowgraph_remove`, `aether_flowgraph_replace` (a catalog kind), `aether_flowgraph_replace_block` (a C block), and `aether_flowgraph_disconnect` make one change now.
A replacement keeps the block's name and connections; a removed or replaced C block's `destroy` is called at once, and a refused replacement's isn't called at all.
Removing a block never ends the stream downstream of it: those inputs wait for a new upstream.
`aether_flowgraph_connections_json` lists the connections.

While the flowgraph runs, use a handle: `aether_handle_edit` and `aether_handle_apply`, or `aether_handle_add`, `_replace`, `_remove`, `_connect`, and `_disconnect`.
They're queued for between rounds; one that fails shows up in `aether_flowgraph_take_control_errors`.
A handle only adds catalog kinds.
`aether_flowgraph_run_until_stopped` keeps running, sleeping while nothing has work, until `aether_handle_stop`.
`aether_handle_on_finished(h, "src", hook, user)` calls `hook(user, "src")` each time the block finishes, so a hook can replace a source that ran out:

```c
static int refill(void *user, const char *block) {
    return aether_handle_replace(user, block, "vector_source_f32", "{\"items_f32\": [1, 2]}");
}

aether_handle_on_finished(h, "src", refill, h);
```

See [Changing the graph while it runs](../aether/live-control.md#changing-the-graph-while-it-runs) for what happens to items in flight.

## Testing

`cargo test -p aether-c` checks the bindings in three ways:

- It compiles and runs [`tests/c/test_api.c`](../../crates/aether-c/tests/c/test_api.c), which calls every function in the header, and the example program.
- It checks that the header compiles as C++.
- It checks that `aether.h` declares exactly the functions the library exports.
  This keeps the header and the library from drifting apart.

The compilers are `$CC` and `$CXX`, falling back to `cc` and `c++`.
