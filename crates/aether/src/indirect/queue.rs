//! The type-erased queue shared, via `Rc<RefCell<_>>`, between a
//! [`super::Emitter`] and every [`super::Listener`] connected
//! to it.
//!
//! Deliberately not shared with [`crate::port::queue`], even though the
//! shape is nearly identical today: messages are a separate,
//! independently-evolving system from data (e.g. a future pass might
//! move message queues to a thread-safe backing before data ones do, or
//! vice versa).

use std::any::Any;
use std::collections::VecDeque;
use std::sync::Arc;

use crate::channel::{Admit, DropOldest, Loss, Lossless};

pub(super) trait AnyQueue: Any {
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn len(&self) -> usize;
    /// Moves every waiting message to `other`, which must carry the
    /// same message type.
    fn move_into(&mut self, other: &mut dyn AnyQueue);
    /// Counts every message added, so a scheduler can tell whether any
    /// arrived since it last looked.
    fn arrivals(&self) -> u64;
    /// Takes the loss policy of the listener's channel, used unless the
    /// listener has a capacity of its own.
    fn set_channel_loss(&mut self, loss: Arc<dyn Loss>);
}

pub(super) struct Queue<T> {
    pub(super) items: VecDeque<T>,
    /// The listener's own loss policy, from its capacity; wins over
    /// `channel`.
    own: Option<Arc<dyn Loss>>,
    /// The loss policy of the listener's channel.
    channel: Arc<dyn Loss>,
    arrivals: u64,
}

impl<T> Queue<T> {
    /// A queue holding at most `capacity` messages, dropping the oldest
    /// once full, if given; otherwise following its channel.
    pub(super) fn new(capacity: Option<usize>) -> Self {
        Queue {
            items: VecDeque::new(),
            own: capacity.map(|capacity| Arc::new(DropOldest { capacity }) as Arc<dyn Loss>),
            channel: Arc::new(Lossless),
            arrivals: 0,
        }
    }

    pub(super) fn push(&mut self, item: T) {
        let loss = self.own.as_ref().unwrap_or(&self.channel);
        match loss.admit(self.items.len()) {
            Admit::Keep => {}
            Admit::DropOldest => {
                self.items.pop_front();
            }
            Admit::DropNew => return,
        }
        self.arrivals = self.arrivals.wrapping_add(1);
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

    fn arrivals(&self) -> u64 {
        self.arrivals
    }

    fn set_channel_loss(&mut self, loss: Arc<dyn Loss>) {
        self.channel = loss;
    }
}
