use std::any::Any;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::block::{Block, WorkStatus};
use crate::port::{InputPort, OutputPort};
use crate::variable::SharedVar;

/// How long [`Block::work`] waits for the *first* item on an empty
/// channel before giving up for this round. See the comment in
/// [`ThreadedSource`]'s `work` impl for why this is needed at all.
const POLL_TIMEOUT: Duration = Duration::from_millis(20);

/// Runs a blocking generator on a dedicated background thread and
/// relays whatever it produces into the flowgraph — the way to write a
/// source that waits for data (a socket, a queue, anything blocking)
/// without stalling [`crate::Flowgraph`]'s single-threaded scheduler.
///
/// The generator runs entirely on its own thread; the *only* thing that
/// crosses the thread boundary is each produced item, over a plain
/// [`std::sync::mpsc`] channel. [`Block::work`] (always called on the
/// main thread, like every other block) drains whatever has arrived —
/// waiting briefly for the first item if none is ready yet, see
/// [`POLL_TIMEOUT`] — and pushes it into the ordinary (single-threaded)
/// [`OutputPort`] — nothing about the rest of the port/scheduler
/// architecture needs to know a thread is involved. The generator
/// returning `None`, or being dropped/panicking, closes the output.
///
/// Known limitation: [`crate::Flowgraph::run`]'s scheduler stops once a
/// full round makes no progress anywhere. If this source is the only
/// thing still active in the graph and it produces slower than
/// [`POLL_TIMEOUT`], the graph can stop before the generator is done —
/// the same way an unconnected input silently prevents a normal block
/// from ever finishing, this is a case the cooperative scheduler doesn't
/// fully solve. In practice this only bites a *lone*, slower-than-20ms
/// producer with nothing else in the graph doing any work; anything
/// producing faster than that, or running alongside other active
/// blocks, is unaffected.
///
/// This is the generic escape hatch for blocking sources — the
/// source-side counterpart to [`crate::blocks::Map`]. See
/// [`crate::blocks::TcpLineSource`] for a concrete example.
pub struct ThreadedSource<T: Send + 'static> {
    name: String,
    receiver: mpsc::Receiver<T>,
    // Retained so the background thread is joined (rather than
    // detached) when this block is dropped; its result is otherwise
    // unused (a panic there is observed as the channel disconnecting).
    _worker: JoinHandle<()>,
    output: OutputPort,
}

impl<T: Clone + Send + 'static> ThreadedSource<T> {
    /// Spawns a background thread that calls `generate` repeatedly,
    /// sending every `Some(item)` it returns into the flowgraph and
    /// stopping (closing the output) the first time it returns `None`.
    pub fn new(
        name: impl Into<String>,
        generate: impl FnMut() -> Option<T> + Send + 'static,
    ) -> Self {
        Self::spawn(name, generate, None)
    }

    /// Like [`ThreadedSource::new`], but the background thread also
    /// reports its live progress (how many items it has produced so
    /// far) through `counter`, with one write per item. This is a
    /// single-writer (the background thread), multi-reader (anything
    /// else calling [`SharedVar::get`]) pattern, which is sound and
    /// torn-free under either of `counter`'s access strategies — unlike
    /// e.g. multiple threads incrementing the same counter, there's no
    /// way for a concurrent read to observe a torn or stale-by-more-
    /// than-one-update value.
    pub fn with_progress_counter(
        name: impl Into<String>,
        generate: impl FnMut() -> Option<T> + Send + 'static,
        counter: SharedVar<i32>,
    ) -> Self {
        Self::spawn(name, generate, Some(counter))
    }

    fn spawn(
        name: impl Into<String>,
        mut generate: impl FnMut() -> Option<T> + Send + 'static,
        counter: Option<SharedVar<i32>>,
    ) -> Self {
        let name = name.into();
        let (sender, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name(format!("aether-threaded-source-{name}"))
            .spawn(move || {
                let mut produced: i32 = 0;
                while let Some(item) = generate() {
                    if sender.send(item).is_err() {
                        // Receiving end (this block) was dropped; stop.
                        break;
                    }
                    produced += 1;
                    if let Some(counter) = &counter {
                        counter.set(produced);
                    }
                }
            })
            .expect("aether: failed to spawn threaded source worker");
        Self {
            name,
            receiver,
            _worker: worker,
            output: OutputPort::new::<T>(),
        }
    }
}

impl<T: Clone + Send + 'static> Block for ThreadedSource<T> {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        0
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        panic!(
            "{}: no input port {idx} (source blocks have none)",
            self.name
        )
    }

    fn output(&self, idx: usize) -> &OutputPort {
        assert_eq!(idx, 0, "{}: only has output port 0", self.name);
        &self.output
    }

    fn work(&mut self) -> WorkStatus {
        // A plain non-blocking try_recv() here would race the
        // background thread: if it hasn't produced its first item yet
        // (or hasn't caught up between rounds), this call would see an
        // empty channel, return Idle, and -- if every other block is
        // also momentarily idle -- Flowgraph::run's stall guard could
        // conclude the whole graph is done and stop before the
        // generator ever got a chance to run. Waiting briefly for the
        // *first* item bridges that gap without making work() block
        // indefinitely; POLL_TIMEOUT bounds how much slower an
        // otherwise-idle round becomes while this source is still
        // connected but has nothing ready yet.
        let mut produced;
        match self.receiver.recv_timeout(POLL_TIMEOUT) {
            Ok(item) => {
                self.output.push(item);
                produced = true;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => return WorkStatus::Idle,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.output.close();
                return WorkStatus::Done;
            }
        }
        // Drain anything else already buffered, without waiting further.
        loop {
            match self.receiver.try_recv() {
                Ok(item) => {
                    self.output.push(item);
                    produced = true;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    return if produced {
                        WorkStatus::Ok
                    } else {
                        WorkStatus::Idle
                    };
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.output.close();
                    return WorkStatus::Done;
                }
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
