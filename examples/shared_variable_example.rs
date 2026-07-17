//! Demonstrates `SharedVar`: a live, thread-safe handle a background
//! thread can write to while the main thread reads it concurrently.
//! `ThreadedSource::with_progress_counter` uses exactly this pattern to
//! report how many items it has produced so far, for both the
//! mutex-backed (`Access::Safe`) and atomic-backed (`Access::Unsafe`)
//! strategies.
//!
//! ```text
//! cargo run --example shared_variable_example
//! ```

use std::{thread, time::Duration};

use aether::Flowgraph;
use aether::blocks::{ThreadedSource, VectorSink};
use aether::variable::{Access, SharedVar};

fn run_with(access: Access) {
    let counter = SharedVar::new(0, access);
    let reader_counter = counter.clone();

    // Poll the counter from another thread while the flowgraph's
    // background generator thread is still producing, printing a live
    // readout -- this is the concurrent, cross-thread read/write this
    // example exists to show off.
    let watcher = thread::spawn(move || {
        loop {
            let n = reader_counter.get();
            println!("  ({access:?}) progress so far: {n}");
            if n >= 5 {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
    });

    let mut count = 0;
    let mut fg = Flowgraph::new();
    let source = fg.add(ThreadedSource::with_progress_counter(
        "gen",
        move || {
            thread::sleep(Duration::from_millis(10));
            count += 1;
            (count <= 5).then_some(count)
        },
        counter.clone(),
    ));
    let sink = fg.add(VectorSink::<i32>::new("out"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    watcher.join().unwrap();
    println!(
        "  final counter value: {}, items collected: {:?}",
        counter.get(),
        fg.get::<VectorSink<i32>>(sink).unwrap().data()
    );
}

fn main() {
    println!("Access::Safe (mutex-backed):");
    run_with(Access::Safe);
    println!("Access::Unsafe (atomic-backed, Ordering::Relaxed):");
    run_with(Access::Unsafe);
}
