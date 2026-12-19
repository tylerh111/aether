//! A visual editor for Aether flowgraph spec files.
//!
//! The editor has no code for any particular block kind. Everything it
//! shows comes from [`aether::catalog`]: the palette, each node's ports
//! and their types, the param editors in the inspector, and the checks
//! in the problems panel. A block kind added to the catalog shows up
//! here the next time the GUI is built.

pub mod app;
pub mod canvas;
pub mod check;
pub mod document;
pub mod inspector;
pub mod layout;
pub mod ports;
pub mod runner;

pub use app::AetherApp;
pub use document::Document;
