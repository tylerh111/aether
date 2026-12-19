//! The type-erased queue shared, via `Rc<RefCell<_>>`, between an
//! [`super::InputPort`] and every [`super::OutputPort`] connected to it.

use std::any::Any;
use std::collections::VecDeque;

pub(super) trait AnyQueue: Any {
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn len(&self) -> usize;
    fn is_closed(&self) -> bool;
    fn close(&mut self);
    fn add_upstream(&mut self);
    fn upstreams(&self) -> usize;
}

pub(super) struct Queue<T> {
    pub(super) items: VecDeque<T>,
    closed: bool,
    upstreams: usize,
}

impl<T> Queue<T> {
    pub(super) fn new() -> Self {
        Queue {
            items: VecDeque::new(),
            closed: false,
            upstreams: 0,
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
        self.closed
    }

    fn close(&mut self) {
        self.closed = true;
    }

    fn add_upstream(&mut self) {
        self.upstreams += 1;
    }

    fn upstreams(&self) -> usize {
        self.upstreams
    }
}
