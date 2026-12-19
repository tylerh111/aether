//! Demonstrates `TcpLineSource`: a source that reads newline-delimited
//! text from a socket on a background thread (via `ThreadedSource`)
//! instead of stalling the single-threaded scheduler. Spawns its own
//! tiny local `TcpListener` so the example is self-contained -- in a
//! real program the other end of the socket would be some other
//! process.
//!
//! ```text
//! cargo run --example threaded_tcp_source_example
//! ```

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::thread;

use aether::Flowgraph;
use aether::blocks::{TcpLineSource, VectorSink};

fn main() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        for line in ["hello", "from", "a", "background", "socket"] {
            writeln!(stream, "{line}").unwrap();
        }
        // Dropping `stream` closes the connection, signaling EOF (and
        // therefore Done) to TcpLineSource's background reader thread.
    });

    let stream = TcpStream::connect(addr).unwrap();
    let mut fg = Flowgraph::new();
    let source = fg.add(TcpLineSource::new("tcp", stream));
    let sink = fg.add(VectorSink::<String>::new("lines"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    server.join().unwrap();

    println!("lines received over the socket:");
    for line in fg.get::<VectorSink<String>>(sink).unwrap().data() {
        println!("  {line}");
    }
}
