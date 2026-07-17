//! Integration tests for [`aether::blocks::ThreadedSource`] and
//! [`aether::blocks::TcpLineSource`], exercised entirely through the
//! public API.

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::thread;

use aether::Flowgraph;
use aether::blocks::{TcpLineSource, ThreadedSource, VectorSink};
use aether::variable::{Access, SharedVar};

#[test]
fn threaded_source_delivers_items_from_a_background_thread() {
    let mut remaining = vec![3, 2, 1]; // .pop() yields 1, then 2, then 3
    let mut fg = Flowgraph::new();
    let source = fg.add(ThreadedSource::new("gen", move || remaining.pop()));
    let sink = fg.add(VectorSink::<i32>::new("out"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();
    assert_eq!(fg.get::<VectorSink<i32>>(sink).unwrap().data(), &[1, 2, 3]);
}

#[test]
fn threaded_source_closes_when_generator_is_exhausted() {
    // A source with nothing downstream still has to report Done so
    // Flowgraph::run terminates instead of hanging.
    let mut count = 0;
    let mut fg = Flowgraph::new();
    let source = fg.add(ThreadedSource::new("gen", move || {
        count += 1;
        (count <= 5).then_some(count)
    }));
    let sink = fg.add(VectorSink::<i32>::new("out"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();
    assert_eq!(
        fg.get::<VectorSink<i32>>(sink).unwrap().data(),
        &[1, 2, 3, 4, 5]
    );
}

#[test]
fn threaded_source_progress_counter_reaches_final_count_safe() {
    threaded_source_progress_counter_reaches_final_count(Access::Safe);
}

#[test]
fn threaded_source_progress_counter_reaches_final_count_unsafe() {
    threaded_source_progress_counter_reaches_final_count(Access::Unsafe);
}

fn threaded_source_progress_counter_reaches_final_count(access: Access) {
    let counter = SharedVar::new(0, access);
    let mut count = 0;
    let mut fg = Flowgraph::new();
    let source = fg.add(ThreadedSource::with_progress_counter(
        "gen",
        move || {
            count += 1;
            (count <= 10).then_some(count)
        },
        counter.clone(),
    ));
    let sink = fg.add(VectorSink::<i32>::new("out"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    assert_eq!(fg.get::<VectorSink<i32>>(sink).unwrap().data().len(), 10);
    // The background thread has exited (the source reported Done) by
    // the time run() returns, so its last write is already visible.
    assert_eq!(counter.get(), 10);
}

#[test]
fn tcp_line_source_reads_lines_from_a_local_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.write_all(b"first\nsecond\nthird\n").unwrap();
        // Dropping `stream` here closes the connection, which is what
        // signals EOF (and therefore Done) to the reading side.
    });

    let mut fg = Flowgraph::new();
    let source = fg.add(TcpLineSource::connect("tcp", addr).unwrap());
    let sink = fg.add(VectorSink::<String>::new("lines"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    assert_eq!(
        fg.get::<VectorSink<String>>(sink).unwrap().data(),
        &[
            "first".to_string(),
            "second".to_string(),
            "third".to_string()
        ]
    );
    server.join().unwrap();
}

#[test]
fn tcp_line_source_from_an_already_connected_stream() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.write_all(b"only line\n").unwrap();
    });

    let stream = TcpStream::connect(addr).unwrap();
    let mut fg = Flowgraph::new();
    let source = fg.add(TcpLineSource::new("tcp", stream));
    let sink = fg.add(VectorSink::<String>::new("lines"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    assert_eq!(
        fg.get::<VectorSink<String>>(sink).unwrap().data(),
        &["only line".to_string()]
    );
    server.join().unwrap();
}
