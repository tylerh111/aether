use std::any::Any;
use std::io::{self, BufRead, BufReader};
use std::net::{TcpStream, ToSocketAddrs};

use crate::block::{Block, WorkStatus};
use crate::port::{InputPort, OutputPort};

use super::threaded_source::ThreadedSource;

/// Reads newline-delimited text from a TCP connection on a background
/// thread, yielding each line as a `String` data item — a concrete
/// example of a source that waits for data from a network socket,
/// without blocking [`crate::Flowgraph`]'s scheduler while it does so.
///
/// A line that fails to read (a genuine I/O error, not just EOF) is
/// treated the same as a clean disconnect: the source closes its
/// output. Implemented as a thin wrapper around
/// [`ThreadedSource`], the way [`crate::blocks::Scale`] wraps
/// [`crate::blocks::Map`].
pub struct TcpLineSource {
    inner: ThreadedSource<String>,
}

impl TcpLineSource {
    /// Reads lines from an already-connected `stream` on a background
    /// thread.
    pub fn new(name: impl Into<String>, stream: TcpStream) -> Self {
        let mut lines = BufReader::new(stream).lines();
        Self {
            inner: ThreadedSource::new(name, move || lines.next().and_then(Result::ok)),
        }
    }

    /// Connects to `addr` and reads lines from it on a background
    /// thread. Fails if the connection itself can't be established;
    /// I/O errors afterward just close the source (see the type docs).
    pub fn connect(name: impl Into<String>, addr: impl ToSocketAddrs) -> io::Result<Self> {
        let stream = TcpStream::connect(addr)?;
        Ok(Self::new(name, stream))
    }
}

impl Block for TcpLineSource {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn num_inputs(&self) -> usize {
        0
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        self.inner.input(idx)
    }

    fn output(&self, idx: usize) -> &OutputPort {
        self.inner.output(idx)
    }

    fn work(&mut self) -> WorkStatus {
        self.inner.work()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
