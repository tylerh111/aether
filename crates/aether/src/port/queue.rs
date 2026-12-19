//! The type-erased queue shared, via `Rc<RefCell<_>>`, between an
//! [`super::InputPort`] and every [`super::OutputPort`] connected to it.

use std::any::Any;
use std::collections::VecDeque;

pub(super) trait AnyQueue: Any {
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
}

pub(super) struct Queue<T> {
    pub(super) items: VecDeque<T>,
    /// How many outputs feed this queue.
    upstreams: usize,
    /// How many of those have closed.
    closed: usize,
}

impl<T> Queue<T> {
    pub(super) fn new() -> Self {
        Queue {
            items: VecDeque::new(),
            upstreams: 0,
            closed: 0,
        }
    }
}

impl<T: 'static> AnyQueue for Queue<T> {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn len(&self) -> usize {
        self.items.len()
    }

    fn is_closed(&self) -> bool {
        self.upstreams > 0 && self.closed == self.upstreams
    }

    fn upstream_closed(&mut self, closed: bool) {
        if closed {
            self.closed += 1;
        } else {
            self.closed -= 1;
        }
    }

    fn upstream_connected(&mut self, connected: bool, closed: bool) {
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
        other.items.append(&mut self.items);
        moved
    }
}
