/*
 * Builds a pipeline from built-in blocks and a block written in C, runs it,
 * and prints the results.
 *
 *     cargo build -p aether-c
 *     cc crates/aether-c/examples/pipeline.c -Icrates/aether-c/include \
 *        -Ltarget/debug -laether_c -Wl,-rpath,target/debug -o pipeline
 *     ./pipeline
 */
#include <stdio.h>
#include <stdlib.h>

#include "aether.h"

/* A C transform: clips every sample to [-limit, limit] and counts how many
 * it changed. */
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
    return 1;
}

static void check(int status) {
    if (status != 0) {
        fprintf(stderr, "aether: %s\n", aether_last_error());
        exit(1);
    }
}

int main(void) {
    AetherFlowgraph *fg = aether_flowgraph_new();

    check(aether_flowgraph_add(fg, "signal_source", "tone",
                               "{\"frequency_hz\": 5, \"sample_rate_hz\": 100,"
                               " \"amplitude\": 1, \"num_samples\": 20}",
                               0));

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
    check(aether_flowgraph_add(fg, "vector_sink_f32", "capture", NULL, 0));

    check(aether_flowgraph_connect(fg, "tone", 0, "clip", 0));
    check(aether_flowgraph_connect(fg, "clip", 0, "capture", 0));
    check(aether_flowgraph_run(fg));

    for (size_t i = 0; i < aether_flowgraph_num_blocks(fg); i++) {
        const char *name = aether_flowgraph_block_name(fg, i);
        AetherReport *report = aether_flowgraph_report(fg, name);
        if (report) {
            size_t n;
            const double *series = aether_report_series(report, &n);
            printf("%s: %s", name, aether_report_summary(report));
            if (n > 0) printf(" (first %.3f, last %.3f)", series[0], series[n - 1]);
            printf("\n");
            aether_report_free(report);
        }
    }
    aether_flowgraph_free(fg);
    return 0;
}
