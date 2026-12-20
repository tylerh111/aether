/*
 * Tests for the Aether C API. Compiled and run by `cargo test -p aether-c`.
 * Every function declared in aether.h is called at least once.
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "aether.h"

static int failures = 0;

#define CHECK(cond)                                                          \
    do {                                                                     \
        if (!(cond)) {                                                       \
            fprintf(stderr, "%s:%d: CHECK(%s) failed (last error: %s)\n",    \
                    __FILE__, __LINE__, #cond,                               \
                    aether_last_error() ? aether_last_error() : "none");     \
            failures++;                                                      \
        }                                                                    \
    } while (0)

#define OK(call) CHECK((call) == 0)

static int error_contains(const char *needle) {
    const char *e = aether_last_error();
    return e && strstr(e, needle) != NULL;
}

static const AetherType F32[] = {AETHER_F32};
static const AetherType STRING[] = {AETHER_STRING};

/* ---- A C transform: doubles f32 samples -------------------------------- */

static AetherWorkStatus double_work(void *user, AetherPorts *ports) {
    (void)user;
    float x;
    int did = 0;
    while (aether_ports_pop_f32(ports, 0, &x) == 1) {
        aether_ports_push_f32(ports, 0, 2 * x);
        did = 1;
    }
    if (aether_ports_inputs_done(ports)) {
        CHECK(aether_ports_close(ports, 1) == -1); /* only output 0 exists */
        OK(aether_ports_close(ports, 0));
        return AETHER_WORK_DONE;
    }
    return did ? AETHER_WORK_OK : AETHER_WORK_IDLE;
}

static void test_catalog_and_c_blocks(void) {
    CHECK(strcmp(aether_version(), "0.0.0") == 0);
    char *catalog = aether_catalog_json();
    CHECK(catalog && strstr(catalog, "\"kind\": \"scale\""));
    aether_string_free(catalog);
    aether_string_free(NULL);

    AetherFlowgraph *fg = aether_flowgraph_new();
    OK(aether_flowgraph_add(fg, "vector_source_f32", "src", "{\"items_f32\": [1, 2, 3]}", 0));
    AetherBlockDef def = {
        .name = "double", .inputs = F32, .num_inputs = 1,
        .outputs = F32, .num_outputs = 1, .work = double_work,
    };
    OK(aether_flowgraph_add_block(fg, &def));
    OK(aether_flowgraph_add(fg, "scale", "half", "{\"gain\": 0.5}", 0));
    OK(aether_flowgraph_add(fg, "vector_sink_f32", "dst", NULL, 0));
    OK(aether_flowgraph_connect(fg, "src", 0, "double", 0));
    OK(aether_flowgraph_connect(fg, "double", 0, "half", 0));
    OK(aether_flowgraph_connect(fg, "half", 0, "dst", 0));
    OK(aether_flowgraph_run(fg));

    CHECK(aether_flowgraph_num_blocks(fg) == 4);
    CHECK(strcmp(aether_flowgraph_block_name(fg, 1), "double") == 0);
    CHECK(aether_flowgraph_block_name(fg, 9) == NULL);
    CHECK(aether_flowgraph_has_block(fg, "dst") == 1);
    CHECK(aether_flowgraph_has_block(fg, "nope") == 0);

    AetherReport *r = aether_flowgraph_report(fg, "dst");
    CHECK(r != NULL);
    size_t n = 0;
    const double *series = aether_report_series(r, &n);
    CHECK(strcmp(aether_report_summary(r), "3 items") == 0);
    CHECK(n == 3 && series[0] == 1.0 && series[2] == 3.0);
    aether_report_free(r);
    CHECK(aether_flowgraph_report(fg, "half") == NULL); /* reports nothing */
    aether_flowgraph_free(fg);
    aether_flowgraph_free(NULL);
}

static void test_errors(void) {
    AetherFlowgraph *fg = aether_flowgraph_new();
    CHECK(aether_flowgraph_add(fg, "nope", "x", NULL, 0) == -1);
    CHECK(error_contains("unknown type 'nope'"));
    CHECK(aether_flowgraph_add(fg, "scale", "x", "{\"gian\": 1}", 0) == -1);
    CHECK(error_contains("unknown param 'gian'"));
    CHECK(aether_flowgraph_add(fg, "scale", "x", "[1]", 0) == -1);
    CHECK(error_contains("not a JSON object"));
    CHECK(aether_flowgraph_add(fg, "scale", NULL, NULL, 0) == -1);
    CHECK(error_contains("name is NULL"));

    OK(aether_flowgraph_add(fg, "vector_source_i32", "ints", "{\"items_i32\": \"1, 2\"}", 0));
    OK(aether_flowgraph_add(fg, "vector_sink_f32", "floats", NULL, 0));
    CHECK(aether_flowgraph_add(fg, "vector_sink_f32", "floats", NULL, 0) == -1);
    CHECK(error_contains("already exists"));
    CHECK(aether_flowgraph_connect(fg, "ints", 0, "floats", 0) == -1);
    CHECK(error_contains("type mismatch"));
    CHECK(aether_flowgraph_connect(fg, "ints", 3, "floats", 0) == -1);
    CHECK(error_contains("no output 3"));
    CHECK(aether_flowgraph_connect(fg, "ghost", 0, "floats", 0) == -1);
    CHECK(error_contains("no block named 'ghost'"));
    CHECK(aether_flowgraph_connect_message(fg, "ints", 0, "floats", 0) == -1);
    CHECK(error_contains("no emitter 0"));

    AetherType bad[] = {(AetherType)42};
    AetherBlockDef def = {.name = "bad", .inputs = bad, .num_inputs = 1, .work = double_work};
    CHECK(aether_flowgraph_add_block(fg, &def) == -1);
    CHECK(error_contains("42 is not an AetherType"));
    AetherBlockDef nowork = {.name = "nowork"};
    CHECK(aether_flowgraph_add_block(fg, &nowork) == -1);
    CHECK(error_contains("no work callback"));
    CHECK(aether_flowgraph_run(NULL) == -1);
    CHECK(error_contains("fg is NULL"));
    aether_flowgraph_free(fg);
}

/* ---- A failing block --------------------------------------------------- */

static AetherWorkStatus fail_work(void *user, AetherPorts *ports) {
    (void)user;
    aether_ports_set_error(ports, "sensor unplugged");
    return AETHER_WORK_ERROR;
}

static void test_block_failure(void) {
    AetherFlowgraph *fg = aether_flowgraph_new();
    AetherBlockDef def = {.name = "flaky", .outputs = F32, .num_outputs = 1, .work = fail_work};
    OK(aether_flowgraph_add_block(fg, &def));
    OK(aether_flowgraph_add(fg, "vector_sink_f32", "dst", NULL, 0));
    OK(aether_flowgraph_connect(fg, "flaky", 0, "dst", 0));
    CHECK(aether_flowgraph_run(fg) == -1);
    CHECK(error_contains("block 'flaky' failed in work: sensor unplugged"));
    /* The failed block closed its output, so the sink still finished. */
    AetherReport *r = aether_flowgraph_report(fg, "dst");
    CHECK(r && strcmp(aether_report_summary(r), "0 items") == 0);
    aether_report_free(r);
    aether_flowgraph_free(fg);
}

/* ---- Every item type round-trips through C ----------------------------- */

typedef struct {
    int sent;
    int received;
    int destroyed;
} Counters;

static AetherWorkStatus all_types_source(void *user, AetherPorts *ports) {
    Counters *c = user;
    const uint8_t bytes[] = {0, 255, 7};
    CHECK(aether_ports_num_outputs(ports) == 6);
    OK(aether_ports_push_f32(ports, 0, 1.5f));
    OK(aether_ports_push_i32(ports, 1, -7));
    OK(aether_ports_push_f64(ports, 2, 0.1));
    OK(aether_ports_push_bool(ports, 3, true));
    OK(aether_ports_push_string(ports, 4, "h\xc3\xa9llo"));
    OK(aether_ports_push_bytes(ports, 5, bytes, sizeof bytes));
    CHECK(aether_ports_push_i32(ports, 0, 1) == -1); /* port 0 is f32 */
    CHECK(error_contains("output 0 carries f32, not i32"));
    CHECK(aether_ports_push_f32(ports, 9, 1) == -1);
    CHECK(error_contains("no output 9"));
    c->sent++;
    OK(aether_ports_close_all(ports));
    return AETHER_WORK_DONE;
}

static AetherWorkStatus all_types_sink(void *user, AetherPorts *ports) {
    Counters *c = user;
    float f; int32_t i; double d; bool b; char *s; uint8_t *bytes; size_t len;
    CHECK(aether_ports_num_inputs(ports) == 6);
    if (aether_ports_input_len(ports, 0) == 0) {
        return aether_ports_inputs_done(ports) ? AETHER_WORK_DONE : AETHER_WORK_IDLE;
    }
    CHECK(aether_ports_pop_f32(ports, 0, &f) == 1 && f == 1.5f);
    CHECK(aether_ports_pop_f32(ports, 0, &f) == 0); /* now empty */
    CHECK(aether_ports_pop_i32(ports, 1, &i) == 1 && i == -7);
    CHECK(aether_ports_pop_f64(ports, 2, &d) == 1 && d == 0.1);
    CHECK(aether_ports_pop_bool(ports, 3, &b) == 1 && b);
    CHECK(aether_ports_pop_string(ports, 4, &s) == 1 && strcmp(s, "h\xc3\xa9llo") == 0);
    aether_string_free(s);
    CHECK(aether_ports_pop_bytes(ports, 5, &bytes, &len) == 1 && len == 3 && bytes[1] == 255);
    aether_bytes_free(bytes, len);
    CHECK(aether_ports_pop_i32(ports, 0, &i) == -1);
    CHECK(error_contains("input 0 carries f32, not i32"));
    CHECK(aether_ports_is_closed(ports, 0) == 1);
    CHECK(aether_ports_is_closed(ports, 8) == -1);
    c->received++;
    return AETHER_WORK_OK;
}

static void destroy_counter(void *user) { ((Counters *)user)->destroyed++; }

static void test_all_types(void) {
    const AetherType types[] = {AETHER_F32, AETHER_I32, AETHER_F64,
                                AETHER_BOOL, AETHER_STRING, AETHER_BYTES};
    Counters c = {0, 0, 0};
    AetherFlowgraph *fg = aether_flowgraph_new();
    AetherBlockDef src = {.name = "src", .outputs = types, .num_outputs = 6,
                          .user_data = &c, .work = all_types_source, .destroy = destroy_counter};
    AetherBlockDef dst = {.name = "dst", .inputs = types, .num_inputs = 6,
                          .user_data = &c, .work = all_types_sink, .destroy = destroy_counter};
    OK(aether_flowgraph_add_block(fg, &src));
    OK(aether_flowgraph_add_block(fg, &dst));
    for (size_t p = 0; p < 6; p++) OK(aether_flowgraph_connect(fg, "src", p, "dst", p));
    OK(aether_flowgraph_run(fg));
    CHECK(c.sent == 1 && c.received == 1);
    CHECK(c.destroyed == 0);
    aether_flowgraph_free(fg);
    CHECK(c.destroyed == 2);
}

/* ---- Messages between C and Rust blocks -------------------------------- */

typedef struct {
    int alerts;
    char last[128];
} Alerts;

static AetherWorkStatus done_work(void *user, AetherPorts *ports) {
    (void)user; (void)ports;
    return AETHER_WORK_DONE;
}

static int alerts_handle(void *user, AetherPorts *ports) {
    Alerts *a = user;
    char *m;
    CHECK(aether_ports_num_message_inputs(ports) == 1);
    while (aether_ports_recv_string(ports, 0, &m) == 1) {
        a->alerts++;
        snprintf(a->last, sizeof a->last, "%s", m);
        aether_string_free(m);
    }
    return 0;
}

static int alerts_report(void *user, AetherReport *report) {
    Alerts *a = user;
    OK(aether_report_set_summary(report, "counted"));
    OK(aether_report_push(report, a->alerts));
    return 1;
}

static AetherWorkStatus announce_work(void *user, AetherPorts *ports) {
    (void)user;
    CHECK(aether_ports_num_message_outputs(ports) == 1);
    OK(aether_ports_send_string(ports, 0, "hello from C"));
    return AETHER_WORK_DONE;
}

static void test_messages(void) {
    AetherFlowgraph *fg = aether_flowgraph_new();
    OK(aether_flowgraph_add(fg, "signal_source", "tone",
                            "{\"frequency_hz\": 5.0, \"sample_rate_hz\": 100.0,"
                            " \"amplitude\": 1.0, \"num_samples\": 20}", 0));
    OK(aether_flowgraph_add(fg, "threshold", "watch", "{\"threshold\": 0.9}", 0));
    Alerts a = {0, ""};
    AetherBlockDef alerts = {.name = "alerts", .message_inputs = STRING, .num_message_inputs = 1,
                             .user_data = &a, .work = done_work,
                             .handle_messages = alerts_handle, .report = alerts_report};
    OK(aether_flowgraph_add_block(fg, &alerts));
    AetherBlockDef announce = {.name = "announce", .message_outputs = STRING,
                               .num_message_outputs = 1, .work = announce_work};
    OK(aether_flowgraph_add_block(fg, &announce));
    OK(aether_flowgraph_add(fg, "message_log", "log", NULL, 0));
    OK(aether_flowgraph_connect(fg, "tone", 0, "watch", 0));
    OK(aether_flowgraph_connect_message(fg, "watch", 0, "alerts", 0));
    OK(aether_flowgraph_connect_message(fg, "announce", 0, "log", 0));
    OK(aether_flowgraph_run(fg));
    CHECK(a.alerts > 0 && strstr(a.last, "exceeded threshold"));

    AetherReport *r = aether_flowgraph_report(fg, "alerts");
    size_t n;
    CHECK(r && strcmp(aether_report_summary(r), "counted") == 0);
    CHECK(aether_report_series(r, &n)[0] == a.alerts && n == 1);
    aether_report_free(r);
    r = aether_flowgraph_report(fg, "log");
    CHECK(r && strcmp(aether_report_summary(r), "1 message, last: hello from C") == 0);
    aether_report_free(r);
    aether_flowgraph_free(fg);
}

static AetherWorkStatus burst_work(void *user, AetherPorts *ports) {
    (void)user;
    for (int i = 0; i < 5; i++) {
        OK(aether_ports_send_i32(ports, 0, i));
        OK(aether_ports_send_f32(ports, 1, (float)i));
        OK(aether_ports_send_f64(ports, 2, i));
        OK(aether_ports_send_bool(ports, 3, i % 2));
        OK(aether_ports_send_bytes(ports, 4, (const uint8_t *)"ab", 2));
    }
    return AETHER_WORK_DONE;
}

static int keep_handle(void *user, AetherPorts *ports) {
    int *seen = user;
    int32_t i; float f; double d; bool b; uint8_t *data; size_t len;
    while (aether_ports_recv_i32(ports, 0, &i) == 1) *seen = *seen * 10 + i;
    while (aether_ports_recv_f32(ports, 1, &f) == 1) {}
    while (aether_ports_recv_f64(ports, 2, &d) == 1) {}
    while (aether_ports_recv_bool(ports, 3, &b) == 1) {}
    while (aether_ports_recv_bytes(ports, 4, &data, &len) == 1) aether_bytes_free(data, len);
    return 0;
}

static AetherWorkStatus burst_one_work(void *user, AetherPorts *ports) {
    (void)user;
    for (int i = 1; i <= 4; i++) OK(aether_ports_send_i32(ports, 0, i));
    return AETHER_WORK_DONE;
}

static int keep_one(void *user, AetherPorts *ports) {
    int *seen = user;
    int32_t i;
    while (aether_ports_recv_i32(ports, 0, &i) == 1) *seen = *seen * 10 + i;
    return 0;
}

static void test_message_buffer(void) {
    const AetherType types[] = {AETHER_I32, AETHER_F32, AETHER_F64, AETHER_BOOL, AETHER_BYTES};
    int seen = 0;
    AetherFlowgraph *fg = aether_flowgraph_new();
    AetherBlockDef burst = {.name = "burst", .message_outputs = types,
                            .num_message_outputs = 5, .work = burst_work};
    AetherBlockDef keep = {.name = "keep", .message_inputs = types, .num_message_inputs = 5,
                           .message_buffer = 2, .user_data = &seen,
                           .work = done_work, .handle_messages = keep_handle};
    OK(aether_flowgraph_add_block(fg, &burst));
    OK(aether_flowgraph_add_block(fg, &keep));
    for (size_t p = 0; p < 5; p++) OK(aether_flowgraph_connect_message(fg, "burst", p, "keep", p));
    /* On the data plane, the whole burst arrives before keep reads it. */
    OK(aether_flowgraph_override_channel(fg, "messages", "{\"plane\": \"data\"}"));
    OK(aether_flowgraph_run(fg));
    CHECK(seen == 34); /* only the last two messages, 3 and 4, were kept */
    aether_flowgraph_free(fg);
}

static void test_listen(void) {
    AetherFlowgraph *fg = aether_flowgraph_new();
    const AetherType types[] = {AETHER_I32};
    int seen = 0;
    AetherBlockDef burst = {.name = "burst", .message_outputs = types,
                            .num_message_outputs = 1, .work = burst_one_work};
    AetherBlockDef keep = {.name = "keep", .message_inputs = types, .num_message_inputs = 1,
                           .user_data = &seen, .work = done_work, .handle_messages = keep_one};
    OK(aether_flowgraph_add_block(fg, &burst));
    OK(aether_flowgraph_add_block(fg, &keep));
    OK(aether_flowgraph_listen(fg, "keep", 0, "[{\"from\": [\"burst\"]}]"));
    char *warnings = aether_flowgraph_route_warnings(fg);
    CHECK(warnings && strcmp(warnings, "") == 0);
    aether_string_free(warnings);
    OK(aether_flowgraph_run(fg));
    CHECK(seen == 1234);

    CHECK(aether_flowgraph_listen(fg, "keep", 0, "\"nope\"") == -1);
    CHECK(strstr(aether_last_error(), "no filter named 'nope'") != NULL);
    CHECK(aether_flowgraph_listen(fg, "keep", 0, "{not json") == -1);
    CHECK(aether_flowgraph_override_channel(fg, "messages", "{\"plane\": \"moon\"}") == -1);
    CHECK(strstr(aether_last_error(), "plane 'moon'") != NULL);

    OK(aether_flowgraph_unlisten(fg, "keep", 0));
    OK(aether_flowgraph_listen(fg, "keep", 0, "{\"not\": \"everything\"}"));
    warnings = aether_flowgraph_route_warnings(fg);
    CHECK(warnings && strstr(warnings, "listener 'keep:listen0' hears nothing") != NULL);
    aether_string_free(warnings);
    aether_flowgraph_free(fg);
}

/* ---- Specs ------------------------------------------------------------- */

static void test_specs(const char *specs_dir) {
    char path[1024];
    snprintf(path, sizeof path, "%s/scoped_pipeline.json", specs_dir);
    AetherFlowgraph *fg = aether_flowgraph_from_spec_file(path);
    CHECK(fg != NULL);
    CHECK(aether_flowgraph_has_block(fg, "stage2.mul") == 1);
    /* Extend the loaded spec with a C block. */
    AetherBlockDef def = {.name = "double", .inputs = F32, .num_inputs = 1,
                          .outputs = F32, .num_outputs = 1, .work = double_work};
    OK(aether_flowgraph_add_block(fg, &def));
    OK(aether_flowgraph_add(fg, "vector_sink_f32", "tap", NULL, 0));
    OK(aether_flowgraph_connect(fg, "stage2.mul", 0, "double", 0));
    OK(aether_flowgraph_connect(fg, "double", 0, "tap", 0));
    OK(aether_flowgraph_run(fg));
    AetherReport *r = aether_flowgraph_report(fg, "tap");
    size_t n;
    const double *s = aether_report_series(r, &n);
    CHECK(n == 3 && s[0] == 40.0 && s[2] == 120.0);
    aether_report_free(r);
    aether_flowgraph_free(fg);

    const char *text = "{\"version\": \"0.0.0\", \"name\": \"t\", \"scope\": {\"id\": \"global\","
                       " \"blocks\": [{\"id\": \"src\", \"type\": \"vector_source_i32\","
                       " \"params\": {\"items_i32\": [1]}}]}}";
    fg = aether_flowgraph_from_spec(text, "json");
    CHECK(fg && aether_flowgraph_num_blocks(fg) == 1);
    aether_flowgraph_free(fg);
    CHECK(aether_flowgraph_from_spec(text, "yaml") == NULL);
    CHECK(error_contains("unknown spec format 'yaml'"));
    CHECK(aether_flowgraph_from_spec("{}", "json") == NULL);
    CHECK(error_contains("failed to parse"));
    CHECK(aether_flowgraph_from_spec_file("/nonexistent.json") == NULL);
    CHECK(aether_last_error() != NULL);

    /* A spec variable may say who sets it, and limit its values. */
    const char *writers = "{\"version\": \"0.0.0\", \"name\": \"t\", \"scope\": {\"id\": \"global\","
                          " \"variables\": [{\"id\": \"v\", \"type\": \"f32\", \"value\": \"1\","
                          " \"live\": true, \"writers\": [\"graph\"]},"
                          " {\"id\": \"w\", \"type\": \"f32\", \"value\": \"1\","
                          " \"live\": true, \"at_most\": 2}]}}";
    fg = aether_flowgraph_from_spec(writers, "json");
    CHECK(fg != NULL);
    CHECK(aether_flowgraph_set(fg, "v", "2") == -1);
    CHECK(error_contains("can't be set by external; its writers are: graph"));
    CHECK(aether_flowgraph_set(fg, "w", "3") == -1);
    CHECK(error_contains("more than the maximum, 2"));
    OK(aether_flowgraph_set(fg, "w", "2"));
    aether_flowgraph_free(fg);
}

/* ---- Live changes ------------------------------------------------------ */

typedef struct {
    float offset;
} Offset;

static AetherWorkStatus offset_work(void *user, AetherPorts *ports) {
    Offset *o = user;
    float x;
    int got = 0;
    while (aether_ports_pop_f32(ports, 0, &x) == 1) {
        OK(aether_ports_push_f32(ports, 0, x + o->offset));
        got = 1;
    }
    if (aether_ports_inputs_done(ports) == 1) {
        OK(aether_ports_close_all(ports));
        return AETHER_WORK_DONE;
    }
    return got ? AETHER_WORK_OK : AETHER_WORK_IDLE;
}

static int offset_set_param(void *user, const char *name, const char *value) {
    Offset *o = user;
    char *end;
    float v;
    if (strcmp(name, "offset") != 0) return AETHER_PARAM_UNKNOWN;
    v = strtof(value, &end);
    if (*end != '\0' || v < 0) return AETHER_PARAM_INVALID;
    o->offset = v;
    return AETHER_PARAM_OK;
}

typedef struct {
    float n;
    AetherHandle *handle;
} Ticker;

/* Emits 1, 2, 3, ... forever; sets the offset to 10 after item 2 and
 * stops the run after every 4th item. */
static AetherWorkStatus ticker_work(void *user, AetherPorts *ports) {
    Ticker *t = user;
    t->n += 1;
    OK(aether_ports_push_f32(ports, 0, t->n));
    if (t->n == 2) OK(aether_handle_set_param(t->handle, "offset", "offset", "10"));
    if ((int)t->n % 4 == 0) OK(aether_handle_stop(t->handle));
    return AETHER_WORK_OK;
}

static int is(char *s, const char *expected) {
    int same = s != NULL && strcmp(s, expected) == 0;
    aether_string_free(s);
    return same;
}

typedef struct {
    int count;
    char last[64];
} Heard;

static int record_hook(void *user, const char *target, const char *value) {
    Heard *heard = user;
    heard->count++;
    snprintf(heard->last, sizeof heard->last, "%s=%s", target, value);
    return 0;
}

static int failing_hook(void *user, const char *target, const char *value) {
    (void)user;
    (void)target;
    (void)value;
    return 3;
}

static void test_live_changes(void) {
    AetherFlowgraph *fg = aether_flowgraph_new();
    AetherHandle *h = aether_flowgraph_handle(fg);
    Ticker ticker = {0, h};
    Offset offset = {0};
    AetherBlockDef tick = {.name = "tick", .outputs = F32, .num_outputs = 1,
                           .user_data = &ticker, .work = ticker_work};
    AetherBlockDef add = {.name = "offset", .inputs = F32, .num_inputs = 1,
                          .outputs = F32, .num_outputs = 1, .user_data = &offset,
                          .work = offset_work, .set_param = offset_set_param};
    AetherReport *r;
    size_t n;
    const double *s;
    CHECK(h != NULL);
    OK(aether_flowgraph_add_block(fg, &tick));
    OK(aether_flowgraph_add_block(fg, &add));
    OK(aether_flowgraph_add(fg, "vector_sink_f32", "dst", NULL, 0));
    OK(aether_flowgraph_connect(fg, "tick", 0, "offset", 0));
    OK(aether_flowgraph_connect(fg, "offset", 0, "dst", 0));

    /* A C block's set_param. */
    OK(aether_flowgraph_set_param(fg, "offset", "offset", "0.5"));
    CHECK(aether_flowgraph_set_param(fg, "offset", "scale", "1") == -1);
    CHECK(error_contains("can change while it runs"));
    CHECK(aether_flowgraph_set_param(fg, "offset", "offset", "-1") == -1);
    CHECK(error_contains("refused the value"));
    CHECK(aether_flowgraph_set_param(fg, "ghost", "offset", "1") == -1);
    CHECK(error_contains("no block named 'ghost'"));

    /* A change made through the handle mid-run, and a stop. */
    OK(aether_flowgraph_run(fg));
    r = aether_flowgraph_report(fg, "dst");
    s = aether_report_series(r, &n);
    CHECK(n == 4 && s[0] == 1.5 && s[1] == 2.5 && s[2] == 13.0 && s[3] == 14.0);
    aether_report_free(r);

    /* The handle can't check a C block's values, so a refusal is kept. */
    OK(aether_handle_set_param(h, "offset", "offset", "-5"));
    OK(aether_flowgraph_run(fg)); /* runs until the ticker's next stop */
    CHECK(is(aether_flowgraph_take_control_errors(fg), "block 'offset' param 'offset': block 'offset' refused the value"));
    CHECK(is(aether_flowgraph_take_control_errors(fg), ""));

    /* Catalog blocks are checked when the change is queued. */
    OK(aether_flowgraph_add(fg, "scale", "amp", "{\"gain\": 1}", 0));
    CHECK(aether_handle_set_param(h, "amp", "gain", "loud") == -1);
    CHECK(error_contains("not a valid f32"));
    CHECK(aether_handle_set_param(h, "amp", "volume", "1") == -1);
    CHECK(error_contains("can change while it runs"));

    /* Live variables. */
    OK(aether_flowgraph_add_variable(fg, "volume", "f32", "2"));
    CHECK(aether_flowgraph_add_variable(fg, "loud", "f64", "2") == -1);
    CHECK(error_contains("unknown data type 'f64'"));
    OK(aether_flowgraph_bind_variable(fg, "volume", "amp", "gain"));
    CHECK(aether_flowgraph_bind_variable(fg, "nope", "amp", "gain") == -1);
    CHECK(error_contains("no live variable named 'nope'"));
    CHECK(is(aether_flowgraph_variable(fg, "volume"), "2.0"));
    OK(aether_flowgraph_set_variable(fg, "volume", "3"));
    CHECK(is(aether_handle_variable(h, "volume"), "3.0"));
    OK(aether_handle_set_variable(h, "volume", "4"));
    CHECK(is(aether_flowgraph_variable(fg, "volume"), "4.0"));
    CHECK(aether_handle_set_variable(h, "volume", "true") == -1);
    CHECK(error_contains("not a valid f32"));
    CHECK(aether_handle_variable(h, "nope") == NULL);
    CHECK(aether_flowgraph_variable(fg, "nope") == NULL);

    /* Targets: "block:param" or a variable's name. */
    CHECK(is(aether_flowgraph_param(fg, "amp", "gain"), "3.0"));
    CHECK(aether_flowgraph_set(fg, "amp:gain", "1") == -1);
    CHECK(error_contains("set the variable instead"));
    OK(aether_flowgraph_set(fg, "volume", "5"));
    CHECK(is(aether_flowgraph_value(fg, "amp:gain"), "5.0"));
    CHECK(is(aether_flowgraph_value(fg, "volume"), "5.0"));
    CHECK(is(aether_handle_value(h, "amp:gain"), "5.0"));
    OK(aether_handle_set(h, "volume", "6"));
    CHECK(is(aether_handle_value(h, "volume"), "6.0"));
    CHECK(aether_handle_set(h, ":gain", "1") == -1);
    CHECK(error_contains("is not a target"));
    CHECK(aether_flowgraph_param(fg, "dst", "nothing") == NULL);
    CHECK(error_contains("isn't known yet"));
    CHECK(aether_flowgraph_value(fg, "nope") == NULL);
    CHECK(error_contains("no live variable named 'nope'"));
    CHECK(aether_handle_stop(NULL) == -1);

    /* Hooks hear each change once it's applied. */
    {
        Heard heard = {0, ""};
        int64_t sub = aether_handle_subscribe(h, "amp:gain", record_hook, &heard);
        CHECK(sub > 0);
        OK(aether_flowgraph_set(fg, "volume", "7"));
        CHECK(heard.count == 1 && strcmp(heard.last, "amp:gain=7.0") == 0);
        OK(aether_handle_set(h, "volume", "8"));
        CHECK(heard.count == 1); /* queued until the next run */
        CHECK(aether_handle_unsubscribe(h, sub) == 1);
        CHECK(aether_handle_unsubscribe(h, sub) == 0);
        CHECK(aether_handle_subscribe(h, "nope", record_hook, &heard) == -1);
        CHECK(error_contains("no live variable named 'nope'"));
        CHECK(aether_handle_subscribe(h, "volume", NULL, &heard) == -1);
        CHECK(error_contains("hook is NULL"));
        /* A failing hook is reported. */
        sub = aether_handle_subscribe(h, "volume", failing_hook, NULL);
        CHECK(sub > 0);
        OK(aether_flowgraph_set(fg, "volume", "9"));
        char *errors = aether_flowgraph_take_control_errors(fg);
        CHECK(errors && strstr(errors, "a hook on 'volume' failed: the hook returned 3"));
        aether_string_free(errors);
    }

    aether_flowgraph_free(fg);
    /* The handle outlives the flowgraph harmlessly. */
    OK(aether_handle_stop(h));
    aether_handle_free(h);
    aether_handle_free(NULL);
}

static void test_load_time_variables(const char *specs_dir) {
    const char *text =
        "{\"version\": \"0.0.0\", \"name\": \"t\", \"scope\": {\"id\": \"global\","
        " \"variables\": [{\"id\": \"use_b\", \"type\": \"bool\", \"value\": \"false\"}],"
        " \"blocks\": ["
        " {\"id\": \"a\", \"type\": \"vector_source_i32\", \"params\": {\"items_i32\": [1]}, \"enabled\": \"!$use_b\"},"
        " {\"id\": \"b\", \"type\": \"vector_source_i32\", \"params\": {\"items_i32\": [2]}, \"enabled\": \"$use_b\"}]}}";
    char path[1024];
    AetherFlowgraph *fg = aether_flowgraph_from_spec_with(text, "json", "{\"use_b\": true}");
    AetherReport *r;
    size_t n;
    const double *s;
    CHECK(fg != NULL);
    CHECK(aether_flowgraph_has_block(fg, "a") == 0);
    CHECK(aether_flowgraph_has_block(fg, "b") == 1);
    CHECK(is(aether_flowgraph_variable(fg, "use_b"), "true"));
    aether_flowgraph_free(fg);
    CHECK(aether_flowgraph_from_spec_with(text, "json", "{\"nope\": 1}") == NULL);
    CHECK(error_contains("declares no such variable"));
    CHECK(aether_flowgraph_from_spec_with(text, "json", "[1]") == NULL);
    CHECK(error_contains("not a JSON object"));
    CHECK(aether_flowgraph_from_spec_with(text, "json", "{\"use_b\": [1]}") == NULL);
    CHECK(error_contains("must be a string, number, or boolean"));

    snprintf(path, sizeof path, "%s/scoped_pipeline.json", specs_dir);
    fg = aether_flowgraph_from_spec_file_with(path, "{\"stage2.factor\": 3}");
    CHECK(fg != NULL);
    OK(aether_flowgraph_run(fg));
    r = aether_flowgraph_report(fg, "dst");
    s = aether_report_series(r, &n);
    CHECK(n == 3 && s[0] == 6.0 && s[2] == 18.0);
    aether_report_free(r);
    aether_flowgraph_free(fg);
}

/* ---- Changing the graph ---------------------------------------------- */

static void count_destroy(void *user) { (*(int *)user)++; }

typedef struct Refill {
    AetherHandle *handle;
    int finished;
} Refill;

static int refill_hook(void *user, const char *block) {
    Refill *r = user;
    r->finished++;
    if (r->finished < 3) {
        char params[64];
        snprintf(params, sizeof params, "{\"items_f32\": [%d]}", r->finished + 1);
        return aether_handle_replace(r->handle, block, "vector_source_f32", params);
    }
    return aether_handle_stop(r->handle);
}

static void test_edits(void) {
    AetherFlowgraph *fg = aether_flowgraph_new();
    OK(aether_flowgraph_add(fg, "vector_source_f32", "src", "{\"items_f32\": [1, 2]}", 0));
    OK(aether_flowgraph_add(fg, "vector_sink_f32", "dst", NULL, 0));
    OK(aether_flowgraph_connect(fg, "src", 0, "dst", 0));

    /* Put a gain between the two, all at once. */
    AetherEdit *edit = aether_flowgraph_edit(fg);
    CHECK(edit != NULL);
    OK(aether_edit_add(edit, "scale", "amp", "{\"gain\": 10}"));
    OK(aether_edit_disconnect(edit, "src", 0, "dst", 0));
    OK(aether_edit_connect(edit, "src", 0, "amp", 0));
    OK(aether_edit_connect(edit, "amp", 0, "dst", 0));
    OK(aether_flowgraph_apply(fg, edit));
    char *json = aether_flowgraph_connections_json(fg);
    CHECK(json && strstr(json, "\"src\":\"amp\""));
    aether_string_free(json);
    CHECK(aether_flowgraph_num_blocks(fg) == 3);
    CHECK(strcmp(aether_flowgraph_block_name(fg, 2), "amp") == 0);

    /* A failed edit changes nothing, and is freed. */
    edit = aether_flowgraph_edit(fg);
    OK(aether_edit_add(edit, "scale", "extra", "{\"gain\": 1}"));
    OK(aether_edit_connect(edit, "extra", 0, "ghost", 0));
    CHECK(aether_flowgraph_apply(fg, edit) == -1);
    CHECK(error_contains("no block named 'ghost'"));
    CHECK(aether_flowgraph_has_block(fg, "extra") == 0);
    edit = aether_flowgraph_edit(fg);
    CHECK(aether_edit_add(edit, "nope", "x", NULL) == -1);
    CHECK(aether_edit_add(edit, "scale", "amp", NULL) == -1);
    CHECK(error_contains("already exists"));
    OK(aether_edit_remove(edit, "amp"));
    OK(aether_edit_replace(edit, "src", "vector_source_f32", NULL));
    OK(aether_edit_connect_message(edit, "a", 0, "b", 0));
    OK(aether_edit_disconnect_message(edit, "a", 0, "b", 0));
    aether_edit_free(edit);
    aether_edit_free(NULL);

    OK(aether_flowgraph_run(fg));
    CHECK(aether_flowgraph_is_done(fg, "dst") == 1);

    /* Replacing: a C block that doesn't fit isn't destroyed; one that
     * fits is, when it's removed. */
    int destroyed = 0;
    AetherBlockDef sink = {.name = "amp", .inputs = F32, .num_inputs = 1,
                           .user_data = &destroyed, .work = double_work,
                           .destroy = count_destroy};
    CHECK(aether_flowgraph_replace_block(fg, "amp", &sink) == -1);
    CHECK(error_contains("can't replace block 'amp'"));
    CHECK(destroyed == 0);
    AetherBlockDef dbl = {.name = "amp", .inputs = F32, .num_inputs = 1,
                          .outputs = F32, .num_outputs = 1, .user_data = &destroyed,
                          .work = double_work, .destroy = count_destroy};
    OK(aether_flowgraph_replace_block(fg, "amp", &dbl));
    OK(aether_flowgraph_replace(fg, "amp", "scale", "{\"gain\": 3}"));
    CHECK(destroyed == 1);

    /* Removing the finished source starts amp and dst again; they wait. */
    OK(aether_flowgraph_remove(fg, "src"));
    CHECK(aether_flowgraph_is_done(fg, "dst") == 0);
    CHECK(aether_flowgraph_remove(fg, "src") == -1);
    OK(aether_flowgraph_add(fg, "vector_source_f32", "more", "{\"items_f32\": [5]}", 0));
    OK(aether_flowgraph_connect(fg, "more", 0, "amp", 0));
    CHECK(aether_flowgraph_disconnect(fg, "more", 0, "dst", 0) == -1);
    CHECK(error_contains("isn't connected"));
    CHECK(aether_flowgraph_disconnect_message(fg, "more", 0, "dst", 0) == -1);
    OK(aether_flowgraph_run(fg));
    AetherReport *r = aether_flowgraph_report(fg, "dst");
    size_t n = 0;
    const double *s = aether_report_series(r, &n);
    CHECK(n == 3 && s[0] == 10.0 && s[1] == 20.0 && s[2] == 15.0);
    aether_report_free(r);
    aether_flowgraph_free(fg);

    /* Through a handle, while it runs: refill a source each time it runs
     * out, then stop. */
    fg = aether_flowgraph_new();
    AetherHandle *h = aether_flowgraph_handle(fg);
    Refill refill = {h, 0};
    OK(aether_flowgraph_add(fg, "vector_sink_f32", "dst", NULL, 0));
    edit = aether_handle_edit(h);
    OK(aether_edit_add(edit, "vector_source_f32", "src", "{\"items_f32\": [1]}"));
    OK(aether_edit_connect(edit, "src", 0, "dst", 0));
    OK(aether_handle_apply(h, edit));
    CHECK(aether_handle_on_finished(h, "src", refill_hook, &refill) > 0);
    CHECK(aether_handle_on_finished(h, "src", NULL, NULL) == -1);
    OK(aether_flowgraph_run_until_stopped(fg));
    r = aether_flowgraph_report(fg, "dst");
    s = aether_report_series(r, &n);
    CHECK(n == 3 && s[0] == 1.0 && s[2] == 3.0);
    aether_report_free(r);

    /* The single queued changes. */
    OK(aether_handle_add(h, "scale", "amp", "{\"gain\": 2}"));
    CHECK(aether_handle_add(h, "scale", "amp", NULL) == -1);
    OK(aether_handle_disconnect(h, "src", 0, "dst", 0));
    OK(aether_handle_connect(h, "src", 0, "amp", 0));
    OK(aether_handle_connect(h, "amp", 0, "dst", 0));
    OK(aether_handle_replace(h, "src", "vector_source_f32", "{\"items_f32\": [4]}"));
    OK(aether_handle_connect_message(h, "src", 0, "dst", 0));
    OK(aether_handle_disconnect_message(h, "src", 0, "dst", 0));
    OK(aether_handle_remove(h, "ghost"));
    OK(aether_flowgraph_run(fg));
    char *errors = aether_flowgraph_take_control_errors(fg);
    CHECK(errors && strstr(errors, "no emitter 0") && strstr(errors, "no block named 'ghost'"));
    aether_string_free(errors);
    r = aether_flowgraph_report(fg, "dst");
    s = aether_report_series(r, &n);
    CHECK(n == 4 && s[3] == 8.0);
    aether_report_free(r);
    aether_handle_free(h);
    aether_flowgraph_free(fg);
}

int main(int argc, char **argv) {
    if (argc < 2) {
        fprintf(stderr, "usage: %s SPECS_DIR\n", argv[0]);
        return 2;
    }
    test_catalog_and_c_blocks();
    test_errors();
    test_block_failure();
    test_all_types();
    test_messages();
    test_message_buffer();
    test_listen();
    test_specs(argv[1]);
    test_live_changes();
    test_load_time_variables(argv[1]);
    test_edits();
    if (failures) {
        fprintf(stderr, "%d check(s) failed\n", failures);
        return 1;
    }
    printf("all C API checks passed\n");
    return 0;
}
