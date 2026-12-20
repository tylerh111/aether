/*
 * aether.h: the C API of the Aether dataflow library.
 *
 * Build pipelines from Aether's built-in blocks (by catalog kind name),
 * implement blocks in C, load spec files, and run them.
 *
 * Link against libaether_c (shared or static), built with
 *     cargo build -p aether-c --release
 *
 * Conventions
 * -----------
 * - Functions returning int return 0 on success and -1 on error, except
 *   where noted (the pop and recv functions return 1 / 0 / -1). Functions
 *   returning a pointer return NULL on error. After an error,
 *   aether_last_error() describes it.
 * - Strings are NUL-terminated UTF-8. Strings and buffers the library
 *   allocates for you are freed with aether_string_free / aether_bytes_free.
 * - A flowgraph and everything it hands out belong to one thread at a time.
 *   Different flowgraphs may be used on different threads. The exception is
 *   an AetherHandle, which any thread may use at any time, including while
 *   aether_flowgraph_run is going.
 * - While a flowgraph runs, a block's callbacks may be called from a thread
 *   other than the one that called aether_flowgraph_run: work on the
 *   calling thread, handle_messages on the control plane's own thread.
 *   A block is never called from two threads at once, but user_data must
 *   not rely on staying on one thread.
 * - Port indices start at 0.
 *
 * See docs/c/guide.md in the repository for a walkthrough.
 */
#ifndef AETHER_H
#define AETHER_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ------------------------------------------------------------------------ */
/* Types                                                                    */
/* ------------------------------------------------------------------------ */

/** A flowgraph: blocks, the connections between them, and a scheduler. */
typedef struct AetherFlowgraph AetherFlowgraph;

/** The ports of one C block, passed to its callbacks. Only valid during the
 *  callback it was passed to. */
typedef struct AetherPorts AetherPorts;

/** What a block reports about itself after a run. */
typedef struct AetherReport AetherReport;

/** Changes a running flowgraph from any thread: see aether_flowgraph_handle. */
typedef struct AetherHandle AetherHandle;

/** Changes to a flowgraph's shape, applied together or not at all: see
 *  aether_flowgraph_edit. */
typedef struct AetherEdit AetherEdit;

/** Item types a port can carry. They match the Rust types f32, i32, f64,
 *  bool, String, and Vec<u8>, so C ports connect to built-in blocks. */
typedef enum AetherType {
    AETHER_F32 = 0,    /* float */
    AETHER_I32 = 1,    /* int32_t */
    AETHER_F64 = 2,    /* double */
    AETHER_BOOL = 3,   /* bool */
    AETHER_STRING = 4, /* UTF-8 text */
    AETHER_BYTES = 5   /* arbitrary bytes */
} AetherType;

/** What a block's work callback returns. */
typedef enum AetherWorkStatus {
    /** Consumed or produced something, and may have more to do. */
    AETHER_WORK_OK = 0,
    /** Nothing to do right now (for example, an open but empty input). */
    AETHER_WORK_IDLE = 1,
    /** Finished for good. work won't be called again. Close the outputs
     *  first (aether_ports_close_all). */
    AETHER_WORK_DONE = 2,
    /** Failed. The block stops, its outputs are closed, and
     *  aether_flowgraph_run returns -1. Describe the failure first with
     *  aether_ports_set_error. */
    AETHER_WORK_ERROR = -1
} AetherWorkStatus;

/** What a block's set_param callback returns. */
typedef enum AetherParamResult {
    /** The param was changed. */
    AETHER_PARAM_OK = 0,
    /** The block has no param by that name that can change while it runs. */
    AETHER_PARAM_UNKNOWN = 1,
    /** The value was refused. */
    AETHER_PARAM_INVALID = -1
} AetherParamResult;

/** Describes a block implemented in C, for aether_flowgraph_add_block.
 *  The library copies everything it needs; the struct and its arrays may
 *  be freed after the call. */
typedef struct AetherBlockDef {
    /** Unique name in the flowgraph. Required. */
    const char *name;

    /** Port types. Each array may be NULL when its count is 0. */
    const AetherType *inputs;
    size_t num_inputs;
    const AetherType *outputs;
    size_t num_outputs;
    const AetherType *message_inputs;
    size_t num_message_inputs;
    const AetherType *message_outputs;
    size_t num_message_outputs;

    /** Most messages each message input holds before dropping the oldest.
     *  0 means unbounded. */
    size_t message_buffer;

    /** Passed to every callback. Owned by you (see destroy). */
    void *user_data;

    /** Required. Called repeatedly by the scheduler. Do a bounded amount of
     *  work: pop what is waiting, push results, and return. Never block. */
    AetherWorkStatus (*work)(void *user_data, AetherPorts *ports);

    /** Optional. Called when messages arrive, on the control plane's
     *  thread, to read message inputs. Return 0, or -1 to fail the block
     *  (see AETHER_WORK_ERROR). If NULL, incoming messages are discarded. */
    int (*handle_messages)(void *user_data, AetherPorts *ports);

    /** Optional. Fill in report (aether_report_set_summary,
     *  aether_report_push) and return 1, or return 0 to report nothing. */
    int (*report)(void *user_data, AetherReport *report);

    /** Optional. Called once when the flowgraph is freed, to release
     *  user_data. */
    void (*destroy)(void *user_data);

    /** Optional. Changes param `name` to `value` (as text) while the block
     *  runs. Called between scheduler rounds, never during work. Return an
     *  AetherParamResult. If NULL, every param is refused. */
    int (*set_param)(void *user_data, const char *name, const char *value);
} AetherBlockDef;

/* ------------------------------------------------------------------------ */
/* Library                                                                  */
/* ------------------------------------------------------------------------ */

/** The Aether version, such as "0.0.0". Spec files must declare it. Static;
 *  don't free. */
const char *aether_version(void);

/** A description of the most recent error on this thread, or NULL if there
 *  hasn't been one. Valid until the next failing call on this thread. */
const char *aether_last_error(void);

/** The block catalog as JSON: every built-in kind, its params, and its
 *  ports. Free with aether_string_free. */
char *aether_catalog_json(void);

/** Frees a string the library allocated. NULL is ignored. */
void aether_string_free(char *s);

/** Frees a buffer the library allocated, given its length. NULL is
 *  ignored. */
void aether_bytes_free(uint8_t *data, size_t len);

/* ------------------------------------------------------------------------ */
/* Flowgraphs                                                               */
/* ------------------------------------------------------------------------ */

/** A new, empty flowgraph. Free with aether_flowgraph_free. */
AetherFlowgraph *aether_flowgraph_new(void);

/** Builds a flowgraph from spec text. format is "json", "toml", or "xml".
 *  More blocks can be added afterwards. NULL on error. */
AetherFlowgraph *aether_flowgraph_from_spec(const char *text, const char *format);

/** Builds a flowgraph from a .json, .toml, or .xml spec file. NULL on
 *  error. */
AetherFlowgraph *aether_flowgraph_from_spec_file(const char *path);

/** aether_flowgraph_from_spec, with spec variables given new values at
 *  load time. variables_json is a JSON object such as
 *  "{\"use_file\": true, \"stage.factor\": 2.5}" (dotted ids reach
 *  variables inside scope instances), or NULL for none. Naming a variable
 *  the spec doesn't declare is an error. */
AetherFlowgraph *aether_flowgraph_from_spec_with(const char *text, const char *format,
                                                 const char *variables_json);

/** aether_flowgraph_from_spec_file, with variables_json as above. */
AetherFlowgraph *aether_flowgraph_from_spec_file_with(const char *path,
                                                      const char *variables_json);

/** Frees a flowgraph, its blocks, and their reports' strings. Calls each C
 *  block's destroy callback. NULL is ignored. */
void aether_flowgraph_free(AetherFlowgraph *fg);

/** Adds a built-in block of catalog kind `kind` (such as "scale") called
 *  `name`. params_json is a JSON object of its params, such as
 *  "{\"gain\": 0.5}", or NULL for none. message_buffer caps its message
 *  inputs (0 = unbounded). */
int aether_flowgraph_add(AetherFlowgraph *fg, const char *kind, const char *name,
                         const char *params_json, size_t message_buffer);

/** Adds a block implemented in C, described by def (copied). If this
 *  fails, destroy is not called: user_data is still yours to free. Once
 *  added, the flowgraph calls destroy when it is freed. */
int aether_flowgraph_add_block(AetherFlowgraph *fg, const AetherBlockDef *def);

/** Connects data output src_port of block src to input dst_port of block
 *  dst. Fails if the item types differ. */
int aether_flowgraph_connect(AetherFlowgraph *fg, const char *src, size_t src_port,
                             const char *dst, size_t dst_port);

/** Connects message output src_port of src to message input dst_port of
 *  dst. */
int aether_flowgraph_connect_message(AetherFlowgraph *fg, const char *src, size_t src_port,
                                     const char *dst, size_t dst_port);

/** Makes message input `port` of `block` hear every message output that one
 *  of the filters admits. filters_json is JSON, as in a spec's listen
 *  entries: a filter's name ("everything", "upstream", "flowgraph"), an
 *  object ({"from": ["watch"]}), or an array of them. */
int aether_flowgraph_listen(AetherFlowgraph *fg, const char *block, size_t port,
                            const char *filters_json);

/** Takes away everything message input `port` of `block` was made to hear,
 *  message connections included. */
int aether_flowgraph_unlisten(AetherFlowgraph *fg, const char *block, size_t port);

/** One line per message input whose filters admit nothing, or "" if none.
 *  Free with aether_string_free. NULL on error. */
char *aether_flowgraph_route_warnings(const AetherFlowgraph *fg);

/** Overrides channel `channel`'s plane or policies for this flowgraph.
 *  override_json is JSON, as in a spec's channels section:
 *  {"plane": "data", "policies": {"loss": {"kind": "drop_oldest",
 *  "params": {"capacity": 8}}}}. Putting "messages" on plane "data"
 *  delivers messages in the same rounds as data, on one thread. */
int aether_flowgraph_override_channel(AetherFlowgraph *fg, const char *channel,
                                      const char *override_json);

/** Disconnects data output src_port of src from input dst_port of dst. The
 *  input doesn't close: with no upstream left, it waits for a new one. */
int aether_flowgraph_disconnect(AetherFlowgraph *fg, const char *src, size_t src_port,
                                const char *dst, size_t dst_port);

/** Disconnects a message output from a message input. */
int aether_flowgraph_disconnect_message(AetherFlowgraph *fg, const char *src, size_t src_port,
                                        const char *dst, size_t dst_port);

/** Removes block `name` and its connections. Blocks downstream of it don't
 *  finish: their inputs wait for a new upstream. A C block's destroy is
 *  called now. */
int aether_flowgraph_remove(AetherFlowgraph *fg, const char *name);

/** Replaces block `name` with a new block of catalog kind `kind` (params as
 *  in aether_flowgraph_add). The new block keeps the name and connections,
 *  so it needs the ports they use, with the same types; items waiting on
 *  the old block's inputs move to it. */
int aether_flowgraph_replace(AetherFlowgraph *fg, const char *name, const char *kind,
                             const char *params_json);

/** Replaces block `name` with a C block, as aether_flowgraph_replace does.
 *  If it fails, def's destroy is not called; if it succeeds, the old
 *  block's destroy is called now. */
int aether_flowgraph_replace_block(AetherFlowgraph *fg, const char *name,
                                   const AetherBlockDef *def);

/** Every connection as a JSON array of objects with "kind" ("data" or
 *  "message"), "src", "src_port", "dst", and "dst_port". Free with
 *  aether_string_free. */
char *aether_flowgraph_connections_json(const AetherFlowgraph *fg);

/** Runs every block until the flowgraph settles. Returns -1 if a C block
 *  failed (the rest of the graph still finishes). */
int aether_flowgraph_run(AetherFlowgraph *fg);

/** Runs until aether_handle_stop is called (from another thread or a
 *  hook), sleeping while nothing has work, for a flowgraph changed through
 *  a handle while it runs. Returns -1 if a C block failed. */
int aether_flowgraph_run_until_stopped(AetherFlowgraph *fg);

/** Whether block `name` has finished: 1 or 0, or -1 on error. */
int aether_flowgraph_is_done(const AetherFlowgraph *fg, const char *name);

/** How many blocks the flowgraph has. */
size_t aether_flowgraph_num_blocks(const AetherFlowgraph *fg);

/** The name of block `index`, in the order blocks were added (and run).
 *  Valid until blocks are added or removed, or the flowgraph is freed. NULL
 *  if index is out of range. */
const char *aether_flowgraph_block_name(const AetherFlowgraph *fg, size_t index);

/** Whether the flowgraph has a block called name: 1 or 0. */
int aether_flowgraph_has_block(const AetherFlowgraph *fg, const char *name);

/** The report of block `name`. Free with aether_report_free. Returns NULL
 *  if the block reports nothing (aether_last_error() is then unchanged)
 *  or on error. */
AetherReport *aether_flowgraph_report(AetherFlowgraph *fg, const char *name);

/* ------------------------------------------------------------------------ */
/* Live changes                                                             */
/* ------------------------------------------------------------------------ */

/* Some params can change while a flowgraph runs: the catalog marks them
 * "live", and a C block opts in with its set_param callback. Values are
 * given as text and converted to the param's or variable's type. Blocks are
 * named as in aether_flowgraph_block_name (dotted paths for a spec). */

/** Changes a live param of block `block` now. */
int aether_flowgraph_set_param(AetherFlowgraph *fg, const char *block, const char *param,
                               const char *value);

/** Declares a live variable called `name`. type is any spec type name:
 *  "i32", "f32", "usize", "bool", "string", "path", "f32_list", or
 *  "i32_list"; value is its starting value as text (a list is
 *  comma-separated, such as "1.0, 2.5"). */
int aether_flowgraph_add_variable(AetherFlowgraph *fg, const char *name, const char *type,
                                  const char *value);

/** Makes live param `param` of block `block` follow live variable
 *  `variable`, and sets it to the variable's current value. */
int aether_flowgraph_bind_variable(AetherFlowgraph *fg, const char *variable,
                                   const char *block, const char *param);

/** Sets a target now. A target is "block:param" for a live param
 *  ("stage.amp:gain" in a scope instance) or a live variable's name.
 *  Fails for a param that follows a live variable (set the variable
 *  instead), and for a target whose writers don't include code, such as
 *  a spec variable with "writers": ["graph"]. */
int aether_flowgraph_set(AetherFlowgraph *fg, const char *target, const char *value);

/** A target's current value as text: a live param's last accepted value,
 *  or any variable's. Free with aether_string_free. NULL (with the reason
 *  in aether_last_error) if it's unknown. */
char *aether_flowgraph_value(const AetherFlowgraph *fg, const char *target);

/** The value live param `param` of `block` last took, as text. Free with
 *  aether_string_free. NULL if it isn't known. */
char *aether_flowgraph_param(const AetherFlowgraph *fg, const char *block, const char *param);

/** Sets live variable `name`, and every param bound to it, now. */
int aether_flowgraph_set_variable(AetherFlowgraph *fg, const char *name, const char *value);

/** The value of a variable (live or from a spec) as text. Free with
 *  aether_string_free. NULL if there is no such variable. */
char *aether_flowgraph_variable(const AetherFlowgraph *fg, const char *name);

/** Takes the errors from changes that failed after they were queued (a C
 *  block refusing a value, or a setter block's failed change), one per
 *  line, or "" if there were none. Free with aether_string_free. */
char *aether_flowgraph_take_control_errors(AetherFlowgraph *fg);

/** A handle for changing the flowgraph while it runs. Its functions may be
 *  called from any thread, at any time; changes are applied at the start
 *  of the scheduler's next round. It stays valid after the flowgraph is
 *  freed (its changes then go nowhere). Free with aether_handle_free. */
AetherHandle *aether_flowgraph_handle(const AetherFlowgraph *fg);

/** Frees a handle. NULL is ignored. */
void aether_handle_free(AetherHandle *handle);

/** Queues a change to a live param. Fails at once for an unknown block, a
 *  param a built-in block can't change, or a value of the wrong type. */
int aether_handle_set_param(const AetherHandle *handle, const char *block, const char *param,
                            const char *value);

/** Queues a change to a target ("block:param" or a live variable's name;
 *  see aether_flowgraph_set). */
int aether_handle_set(const AetherHandle *handle, const char *target, const char *value);

/** A target's current value as text: what the block last accepted, not a
 *  change still queued. Free with aether_string_free. NULL if unknown. */
char *aether_handle_value(const AetherHandle *handle, const char *target);

/** Sets a live variable and queues a change to every param bound to it. */
int aether_handle_set_variable(const AetherHandle *handle, const char *name,
                               const char *value);

/** The current value of a live variable as text. Free with
 *  aether_string_free. NULL if there is no such variable. */
char *aether_handle_variable(const AetherHandle *handle, const char *name);

/** Asks the flowgraph to stop: a running aether_flowgraph_run returns
 *  before its next round, or the next one returns at once. Blocks keep
 *  their state, so running again carries on. */
int aether_handle_stop(const AetherHandle *handle);

/** Called after a subscribed target changes, with the user pointer given
 *  to aether_handle_subscribe, the target ("amp:gain" or "volume"), and
 *  its new value as text. Both strings live until it returns. Return 0,
 *  or anything else to report a failure (see
 *  aether_flowgraph_take_control_errors). */
typedef int (*AetherHook)(void *user, const char *target, const char *value);

/** Calls `hook` after every change to `target`, a live param or live
 *  variable, once per change. Hooks run on the thread that runs the
 *  flowgraph, between rounds, after the change is applied (or before the
 *  call returns, for a change made with aether_flowgraph_set and
 *  friends). A hook may make changes of its own through a handle; they
 *  are applied in the same step, up to 8 rounds of hooks deep. `user` must
 *  stay valid until aether_handle_unsubscribe or aether_flowgraph_free.
 *  Returns an id for aether_handle_unsubscribe, or -1. */
int64_t aether_handle_subscribe(const AetherHandle *handle, const char *target,
                                AetherHook hook, void *user);

/** Stops a hook. Returns 1 if it was subscribed, 0 if not, -1 on error. */
int aether_handle_unsubscribe(const AetherHandle *handle, int64_t id);

/** Called each time a block finishes, with the user pointer given to
 *  aether_handle_on_finished and the block's name, which lives until it
 *  returns. Return 0, or anything else to report a failure. */
typedef int (*AetherFinishedHook)(void *user, const char *block);

/** Calls `hook` each time block `block` finishes, between rounds, like a
 *  subscribed hook. Changes it queues through a handle are applied before
 *  the next round, so it can replace a source that ran out. Returns an id
 *  for aether_handle_unsubscribe, or -1. */
int64_t aether_handle_on_finished(const AetherHandle *handle, const char *block,
                                  AetherFinishedHook hook, void *user);

/* The handle's changes to the graph are queued and applied between
 * rounds. A queued change that fails is reported by
 * aether_flowgraph_take_control_errors. Only catalog kinds can be added
 * through a handle; add C blocks on the flowgraph between runs. */

/** Queues adding a block of catalog kind `kind` called `name`. Fails at
 *  once for an unknown kind or a name that's taken. */
int aether_handle_add(const AetherHandle *handle, const char *kind, const char *name,
                      const char *params_json);

/** Queues replacing block `name` with a block of catalog kind `kind`. */
int aether_handle_replace(const AetherHandle *handle, const char *name, const char *kind,
                          const char *params_json);

/** Queues removing block `name`. */
int aether_handle_remove(const AetherHandle *handle, const char *name);

/** Queue connecting or disconnecting data or message ports. */
int aether_handle_connect(const AetherHandle *handle, const char *src, size_t src_port,
                          const char *dst, size_t dst_port);
int aether_handle_disconnect(const AetherHandle *handle, const char *src, size_t src_port,
                             const char *dst, size_t dst_port);
int aether_handle_connect_message(const AetherHandle *handle, const char *src, size_t src_port,
                                  const char *dst, size_t dst_port);
int aether_handle_disconnect_message(const AetherHandle *handle, const char *src,
                                     size_t src_port, const char *dst, size_t dst_port);

/* ------------------------------------------------------------------------ */
/* Edits                                                                    */
/* ------------------------------------------------------------------------ */

/* An edit collects changes to a flowgraph's shape and applies them all, or,
 * if any fails, none. Blocks are named by name; a block the edit adds by
 * the name it's added with. */

/** An empty edit, to apply with aether_flowgraph_apply. Free an edit you
 *  don't apply with aether_edit_free. */
AetherEdit *aether_flowgraph_edit(const AetherFlowgraph *fg);

/** An empty edit, to queue with aether_handle_apply. */
AetherEdit *aether_handle_edit(const AetherHandle *handle);

/** Frees an edit that wasn't applied. NULL is ignored. */
void aether_edit_free(AetherEdit *edit);

/** Applies `edit` now, and frees it (also on failure). */
int aether_flowgraph_apply(AetherFlowgraph *fg, AetherEdit *edit);

/** Queues `edit` for between rounds, and frees it. */
int aether_handle_apply(const AetherHandle *handle, AetherEdit *edit);

/** Adds a block of catalog kind `kind` called `name` to the edit. */
int aether_edit_add(AetherEdit *edit, const char *kind, const char *name,
                    const char *params_json);

/** Replaces block `name` with a block of catalog kind `kind`. */
int aether_edit_replace(AetherEdit *edit, const char *name, const char *kind,
                        const char *params_json);

/** Removes block `name`. */
int aether_edit_remove(AetherEdit *edit, const char *name);

/** Connect or disconnect data or message ports. */
int aether_edit_connect(AetherEdit *edit, const char *src, size_t src_port, const char *dst,
                        size_t dst_port);
int aether_edit_disconnect(AetherEdit *edit, const char *src, size_t src_port, const char *dst,
                           size_t dst_port);
int aether_edit_connect_message(AetherEdit *edit, const char *src, size_t src_port,
                                const char *dst, size_t dst_port);
int aether_edit_disconnect_message(AetherEdit *edit, const char *src, size_t src_port,
                                   const char *dst, size_t dst_port);

/* ------------------------------------------------------------------------ */
/* Reports                                                                  */
/* ------------------------------------------------------------------------ */

/** A report's summary, such as "20 items". Valid while the report lives. */
const char *aether_report_summary(const AetherReport *report);

/** A report's numbers, oldest first. *len receives the count. Valid while
 *  the report lives. May be NULL when the count is 0. */
const double *aether_report_series(const AetherReport *report, size_t *len);

/** Frees a report from aether_flowgraph_report. NULL is ignored. */
void aether_report_free(AetherReport *report);

/** In a report callback: sets the summary. */
int aether_report_set_summary(AetherReport *report, const char *summary);

/** In a report callback: appends one number to the series. */
int aether_report_push(AetherReport *report, double value);

/* ------------------------------------------------------------------------ */
/* Ports (inside block callbacks)                                           */
/* ------------------------------------------------------------------------ */

size_t aether_ports_num_inputs(const AetherPorts *ports);
size_t aether_ports_num_outputs(const AetherPorts *ports);
size_t aether_ports_num_message_inputs(const AetherPorts *ports);
size_t aether_ports_num_message_outputs(const AetherPorts *ports);

/** How many items are waiting on input `port`. 0 if it doesn't exist. */
size_t aether_ports_input_len(const AetherPorts *ports, size_t port);

/** Whether every output feeding input `port` has closed: 1, 0, or -1 if
 *  the port doesn't exist. An input that was never connected never
 *  closes. */
int aether_ports_is_closed(const AetherPorts *ports, size_t port);

/** 1 if every input is closed and empty (always 1 with no inputs), else
 *  0: the usual test for a transform or sink being finished. */
int aether_ports_inputs_done(const AetherPorts *ports);

/** Closes output `port`, telling downstream blocks no more items will
 *  come. */
int aether_ports_close(AetherPorts *ports, size_t port);

/** Closes every output. */
int aether_ports_close_all(AetherPorts *ports);

/** Records why the block is about to return AETHER_WORK_ERROR (or -1 from
 *  handle_messages). aether_flowgraph_run's error message includes it. */
int aether_ports_set_error(AetherPorts *ports, const char *message);

/* Pop: removes the oldest item on input `port` into *out.
 * Returns 1 if an item was popped, 0 if the input is empty, and -1 if the
 * port doesn't exist or has a different type. Strings and bytes are
 * allocated; free them with aether_string_free / aether_bytes_free. */
int aether_ports_pop_f32(AetherPorts *ports, size_t port, float *out);
int aether_ports_pop_i32(AetherPorts *ports, size_t port, int32_t *out);
int aether_ports_pop_f64(AetherPorts *ports, size_t port, double *out);
int aether_ports_pop_bool(AetherPorts *ports, size_t port, bool *out);
int aether_ports_pop_string(AetherPorts *ports, size_t port, char **out);
int aether_ports_pop_bytes(AetherPorts *ports, size_t port, uint8_t **data, size_t *len);

/* Push: sends one item to every input connected to output `port`.
 * Returns 0, or -1 if the port doesn't exist or has a different type. The
 * library copies strings and bytes. */
int aether_ports_push_f32(AetherPorts *ports, size_t port, float value);
int aether_ports_push_i32(AetherPorts *ports, size_t port, int32_t value);
int aether_ports_push_f64(AetherPorts *ports, size_t port, double value);
int aether_ports_push_bool(AetherPorts *ports, size_t port, bool value);
int aether_ports_push_string(AetherPorts *ports, size_t port, const char *value);
int aether_ports_push_bytes(AetherPorts *ports, size_t port, const uint8_t *data, size_t len);

/* Receive: like pop, for message input `port`. */
int aether_ports_recv_f32(AetherPorts *ports, size_t port, float *out);
int aether_ports_recv_i32(AetherPorts *ports, size_t port, int32_t *out);
int aether_ports_recv_f64(AetherPorts *ports, size_t port, double *out);
int aether_ports_recv_bool(AetherPorts *ports, size_t port, bool *out);
int aether_ports_recv_string(AetherPorts *ports, size_t port, char **out);
int aether_ports_recv_bytes(AetherPorts *ports, size_t port, uint8_t **data, size_t *len);

/* Send: like push, for message output `port`. */
int aether_ports_send_f32(AetherPorts *ports, size_t port, float value);
int aether_ports_send_i32(AetherPorts *ports, size_t port, int32_t value);
int aether_ports_send_f64(AetherPorts *ports, size_t port, double value);
int aether_ports_send_bool(AetherPorts *ports, size_t port, bool value);
int aether_ports_send_string(AetherPorts *ports, size_t port, const char *value);
int aether_ports_send_bytes(AetherPorts *ports, size_t port, const uint8_t *data, size_t len);

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* AETHER_H */
