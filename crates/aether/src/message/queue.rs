//! The type-erased queue shared, via `Rc<RefCell<_>>`, between a
//! [`super::MessageOutbox`] and every [`super::MessageInbox`] connected
//! to it.
//!
//! Deliberately not shared with [`crate::port::queue`], even though the
//! shape is nearly identical today: messages are a separate,
//! independently-evolving system from data (e.g. a future pass might
//! move message queues to a thread-safe backing before data ones do, or
//! vice versa).

use std::any::Any;
use std::collections::VecDeque;

pub(super) trait AnyQueue: Any {
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn len(&self) -> usize;
    /// Moves every waiting message to `other`, which must carry the
    /// same message type.
    fn move_into(&mut self, other: &mut dyn AnyQueue);
}

pub(super) struct Queue<T> {
    pub(super) items: VecDeque<T>,
    /// `None` = unbounded. `Some(n)` = pushing past `n` items drops the
    /// oldest one first (bounded backpressure for a control-plane
    /// channel, unlike the lossless data ports).
    capacity: Option<usize>,
}

impl<T> Queue<T> {
    pub(super) fn new(capacity: Option<usize>) -> Self {
        Queue {
            items: VecDeque::new(),
            capacity,
        }
    }

    pub(super) fn push(&mut self, item: T) {
        if let Some(cap) = self.capacity {
            while self.items.len() >= cap {
                self.items.pop_front();
            }
        }
        self.items.push_back(item);
    }
}

impl<T: 'static> AnyQueue for Queue<T> {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn len(&self) -> usize {
        self.items.len()
    }

    fn move_into(&mut self, other: &mut dyn AnyQueue) {
        let other = other
            .as_any_mut()
            .downcast_mut::<Queue<T>>()
            .expect("aether: message type mismatch (should have been checked)");
        for item in self.items.drain(..) {
            other.push(item);
        }
    }
}
