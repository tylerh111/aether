use std::any::Any;
use std::marker::PhantomData;

use crate::block::{Block, WorkStatus};
use crate::port::{InputPort, OutputPort};

/// Applies a function to every item it receives, one in, one out.
///
/// This is the general escape hatch for one-off transforms — roughly
/// what writing a small custom block in GNU Radio's Python/C++ API buys
/// you, without a dedicated struct.
pub struct Map<
    In: Send + 'static,
    Out: Clone + Send + 'static,
    F: FnMut(In) -> Out + Send + 'static,
> {
    name: String,
    f: F,
    input: InputPort,
    output: OutputPort,
    _marker: PhantomData<fn(In) -> Out>,
}

impl<In: Send + 'static, Out: Clone + Send + 'static, F: FnMut(In) -> Out + Send + 'static>
    Map<In, Out, F>
{
    /// Creates a transform that applies `f` to every item it receives.
    pub fn new(name: impl Into<String>, f: F) -> Self {
        Self {
            name: name.into(),
            f,
            input: InputPort::new::<In>(),
            output: OutputPort::new::<Out>(),
            _marker: PhantomData,
        }
    }
}

impl<In: Send + 'static, Out: Clone + Send + 'static, F: FnMut(In) -> Out + Send + 'static> Block
    for Map<In, Out, F>
{
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        1
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        assert_eq!(idx, 0, "{}: only has input port 0", self.name);
        &self.input
    }

    fn output(&self, idx: usize) -> &OutputPort {
        assert_eq!(idx, 0, "{}: only has output port 0", self.name);
        &self.output
    }

    fn work(&mut self) -> WorkStatus {
        let mut popped = false;
        while let Some(item) = self.input.pop::<In>() {
            self.output.push((self.f)(item));
            popped = true;
        }
        if self.input.is_closed() {
            self.output.close();
            WorkStatus::Done
        } else if popped {
            WorkStatus::Ok
        } else {
            WorkStatus::Idle
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
