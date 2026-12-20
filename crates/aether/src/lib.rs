//! Aether is a small, single-threaded dataflow library structured after
//! GNU Radio's block/flowgraph model: independent [`Block`]s connected
//! through typed [`port::InputPort`]/[`port::OutputPort`] pairs and
//! driven by a [`Flowgraph`] scheduler.
//!
//! - **Source** blocks have no inputs and produce data.
//! - **Sink** blocks have no outputs and consume data.
//! - **Transform** blocks have both and reshape data as it flows through
//!   — and, like [`blocks::Add`], may have more than one input.
//!
//! An output may be connected to any number of inputs (see
//! [`Flowgraph::connect`]): pushing to it delivers a clone of each item
//! to every connected input.
//!
//! Those wired connections are the **direct flow**. Blocks can also
//! exchange messages through **indirect flow** ([`indirect`]): an
//! [`Emitter`] sends to every [`Listener`] connected to it, and messages
//! are delivered in their own pass of [`Flowgraph::run`] (see
//! [`Block::handle_messages`] and [`Flowgraph::connect_message`]).
//!
//! A handful of sample blocks of each kind live in [`blocks`]. Build your
//! own by implementing [`Block`] directly.
//!
//! [`blocks`] also has sources/sinks for standard I/O
//! ([`blocks::StdinSource`]/[`blocks::StdoutSink`]) and files in three
//! formats — raw binary, standard CSV, and aether's own self-describing
//! format — built on [`io`], which also has functions to convert a file
//! from one of those formats to another.
//!
//! Some block params can change while a flowgraph runs, directly or
//! through a thread-safe [`control::Handle`], which can also stop a run;
//! see [`control`].
//!
//! Flowgraphs can also be described in a JSON, TOML, or XML file and
//! loaded with [`spec::from_file`] instead of being wired up in code —
//! see the [`spec`] module. Spec files can declare named, typed
//! [`variable::Variable`]s that block params reference with `$name`
//! instead of a literal; see [`variable`].
//!
//! # Example
//!
//! ```
//! use aether::blocks::{Map, VectorSink, VectorSource};
//! use aether::Flowgraph;
//!
//! let mut fg = Flowgraph::new();
//!
//! let source = fg.add(VectorSource::new("numbers", vec![1, 2, 3, 4, 5]));
//! let doubled = fg.add(Map::new("double", |x: i32| x * 2));
//! let sink = fg.add(VectorSink::<i32>::new("collector"));
//!
//! fg.connect(source, 0, doubled, 0).unwrap();
//! fg.connect(doubled, 0, sink, 0).unwrap();
//!
//! fg.run();
//!
//! assert_eq!(fg.get::<VectorSink<i32>>(sink).unwrap().data(), &[2, 4, 6, 8, 10]);
//! ```

pub mod block;
pub mod blocks;
pub mod catalog;
pub mod channel;
pub mod control;
pub mod dynamic;
pub mod filter;
pub mod flowgraph;
pub mod indirect;
pub mod io;
pub mod port;
pub mod spec;
pub mod variable;

pub use block::{Block, BlockReport, ChannelCx, Handler, WorkStatus};
pub use flowgraph::{BlockId, ConnectError, Edit, Flowgraph};
pub use indirect::{Emitter, ErrorReport, Listener};
pub use port::{InputPort, OutputPort};

/// The Rust examples in the guides under `docs/aether/`, compiled and
/// run as doctests so the guides can't drift from the code.
#[cfg(doctest)]
mod guide_doctests {
    #[doc = include_str!("../../../docs/aether/concepts.md")]
    struct Concepts;
    #[doc = include_str!("../../../docs/aether/spec-format.md")]
    struct SpecFormat;
    #[doc = include_str!("../../../docs/aether/custom-blocks.md")]
    struct CustomBlocks;
    #[doc = include_str!("../../../docs/aether/live-control.md")]
    struct LiveControl;
    #[doc = include_str!("../../../docs/aether/file-formats.md")]
    struct FileFormats;
    #[doc = include_str!("../../../docs/aether/flows.md")]
    struct Flows;
}
