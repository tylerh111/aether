//! The type-erased queue shared, via `Arc<Mutex<_>>`, between an
//! [`super::InputPort`] and every [`super::OutputPort`] connected to it.

use std::any::Any;
use std::collections::VecDeque;
use std::sync::Arc;

use crate::channel::{Admit, AllClosed, Lifecycle, Loss};

pub(super) trait AnyQueue: Any + Send {
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn len(&self) -> usize;
    fn is_closed(&self) -> bool;
    /// One upstream output closed (`true`) or reopened (`false`).
    fn upstream_closed(&mut self, closed: bool);
    /// An upstream output was connected (`true`) or disconnected
    /// (`false`); `closed` says whether that output is closed.
    fn upstream_connected(&mut self, connected: bool, closed: bool);
    fn upstreams(&self) -> usize;
    /// Moves every buffered item to the back of `other`, which must carry
    /// the same item type. Returns how many moved.
    fn move_into(&mut self, other: &mut dyn AnyQueue) -> usize;
    /// Counts every item added and every change of an upstream, so a
    /// scheduler can tell whether anything happened since it last looked.
    fn arrivals(&self) -> u64;
    /// Takes the policies of the port's channel.
    fn set_policies(&mut self, lifecycle: Arc<dyn Lifecycle>, loss: Arc<dyn Loss>);
}

pub(super) struct Queue<T> {
    pub(super) items: VecDeque<T>,
    /// How many outputs feed this queue.
    upstreams: usize,
    /// How many of those have closed.
    closed: usize,
    lifecycle: Arc<dyn Lifecycle>,
    /// `None` when the channel never drops, so pushing needn't ask.
    loss: Option<Arc<dyn Loss>>,
    arrivals: u64,
}

impl<T> Queue<T> {
    pub(super) fn new() -> Self {
        Queue {
            items: VecDeque::new(),
            upstreams: 0,
            closed: 0,
            lifecycle: Arc::new(AllClosed),
            loss: None,
            arrivals: 0,
        }
    }

    /// Adds `item`, as the loss policy allows.
    pub(super) fn push(&mut self, item: T) {
        if let Some(loss) = &self.loss {
            match loss.admit(self.items.len()) {
                Admit::Keep => {}
                Admit::DropOldest => {
                    self.items.pop_front();
                }
                Admit::DropNew => return,
            }
        }
        self.arrivals = self.arrivals.wrapping_add(1);
        self.items.push_back(item);
    }
}

impl<T: Send + 'static> AnyQueue for Queue<T> {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn len(&self) -> usize {
        self.items.len()
    }

    fn is_closed(&self) -> bool {
        self.lifecycle.is_closed(self.upstreams, self.closed)
    }

    fn upstream_closed(&mut self, closed: bool) {
        self.arrivals = self.arrivals.wrapping_add(1);
        if closed {
            self.closed += 1;
        } else {
            self.closed -= 1;
        }
    }

    fn upstream_connected(&mut self, connected: bool, closed: bool) {
        self.arrivals = self.arrivals.wrapping_add(1);
        match (connected, closed) {
            (true, false) => self.upstreams += 1,
            (true, true) => {
                self.upstreams += 1;
                self.closed += 1;
            }
            (false, false) => self.upstreams -= 1,
            (false, true) => {
                self.upstreams -= 1;
                self.closed -= 1;
            }
        }
    }

    fn upstreams(&self) -> usize {
        self.upstreams
    }

    fn move_into(&mut self, other: &mut dyn AnyQueue) -> usize {
        let other = other
            .as_any_mut()
            .downcast_mut::<Queue<T>>()
            .expect("aether: port item type mismatch (should have been checked)");
        let moved = self.items.len();
        for item in self.items.drain(..) {
            other.push(item);
        }
        moved
    }

    fn arrivals(&self) -> u64 {
        self.arrivals
    }

    fn set_policies(&mut self, lifecycle: Arc<dyn Lifecycle>, loss: Arc<dyn Loss>) {
        self.lifecycle = lifecycle;
        self.loss = (!loss.is_lossless()).then_some(loss);
    }
}
