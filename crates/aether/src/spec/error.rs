//! [`LoadError`]: everything that can go wrong turning a spec file into
//! a running [`crate::Flowgraph`].

use std::fmt;

use crate::flowgraph::ConnectError;

/// Everything that can go wrong turning a spec file into a running
/// [`crate::Flowgraph`].
#[derive(Debug)]
pub enum LoadError {
    /// The file contents were not valid JSON/TOML/XML, or didn't match
    /// the expected spec shape.
    Parse(String),
    /// The spec file could not be read from disk.
    Io(String),
    /// [`super::from_file`] couldn't tell which format to parse from the
    /// file extension.
    UnsupportedExtension(String),
    /// The spec's `version` didn't match [`super::LIBRARY_VERSION`].
    VersionMismatch { expected: String, found: String },
    /// A block's `type` didn't match any of the kinds
    /// [`crate::catalog`] describes.
    UnknownBlockKind { id: String, kind: String },
    /// A block set a param its kind doesn't accept (see
    /// [`crate::catalog::BlockDescriptor::params`]).
    UnknownParam {
        id: String,
        kind: String,
        param: String,
    },
    /// A block was missing a `params` field its `type` requires.
    MissingParam { id: String, param: &'static str },
    /// A block's param text wasn't a valid literal for the field's type.
    InvalidParamValue {
        id: String,
        param: &'static str,
        message: String,
    },
    /// Two blocks at the same nesting level used the same `id`.
    DuplicateBlockId(String),
    /// A connection referenced a block `id` that no `blocks` entry at
    /// that nesting level defined.
    UnknownBlockId(String),
    /// [`crate::Flowgraph::connect`] rejected a connection (e.g. a type
    /// mismatch between the two ports).
    Connect(ConnectError),
    /// A variable's `type` wasn't one of [`crate::variable::DataType`]'s
    /// primitives.
    InvalidVariableType { id: String, message: String },
    /// A variable's `value` wasn't a valid literal for its declared
    /// `type`.
    InvalidVariableValue { id: String, message: String },
    /// A variable's `access` wasn't one of [`crate::variable::Access`]'s
    /// specifiers.
    InvalidVariableAccess { id: String, message: String },
    /// A variable's `writers` named an unknown writer, or the variable
    /// isn't live.
    InvalidVariableWriters { id: String, message: String },
    /// Two variables at the same nesting level used the same `id`.
    DuplicateVariableId(String),
    /// A block param referenced (`$name`) a variable not visible from
    /// that block (not declared in its scope or any enclosing one).
    UnknownVariable {
        id: String,
        param: &'static str,
        name: String,
    },
    /// A block param referenced a variable whose declared type doesn't
    /// match what the param expects.
    VariableTypeMismatch {
        id: String,
        param: &'static str,
        name: String,
        expected: &'static str,
        found: &'static str,
    },
    /// A scope, `scope_ref`, or `entry`/`exit` block violated the rules
    /// described in the [`crate::spec`] module docs
    /// (unknown/duplicate/cyclic scope, entry/exit outside a scope, an
    /// entry/exit with zero or more than one internal connection, an
    /// entry connected directly to an exit, an out-of-range `scope_ref`
    /// port, or an unknown `variable_overrides` id).
    Scope { context: String, message: String },
    /// A block's or connection's `enabled` condition couldn't be
    /// evaluated (see [`super::Condition`]).
    Condition { id: String, message: String },
    /// A variable given in [`super::LoadOptions`] doesn't match any
    /// variable the spec declares (dotted for one inside a scope
    /// instance, e.g. `"stage.factor"`).
    UnknownVariableOverride(String),
    /// A param references a live variable, but it can't follow one: it
    /// isn't a live param of its block kind, or the variable's value
    /// doesn't fit it.
    LiveParam {
        id: String,
        param: String,
        variable: String,
        message: String,
    },
    /// A block that does its own I/O at construction time (e.g.
    /// `tcp_line_source` connecting) failed to do so.
    BlockIo { id: String, message: String },
    /// A `listen` entry is invalid: an unknown filter, policy or port.
    Listen { id: String, message: String },
    /// A `channels` entry is invalid: an unknown channel, plane or
    /// policy, or one outside the root scope.
    Channel { channel: String, message: String },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Parse(msg) => write!(f, "failed to parse flowgraph spec: {msg}"),
            LoadError::Io(msg) => write!(f, "failed to read flowgraph spec file: {msg}"),
            LoadError::UnsupportedExtension(ext) => {
                write!(
                    f,
                    "can't tell spec format from file extension '{ext}' (expected .json, .toml, or .xml)"
                )
            }
            LoadError::VersionMismatch { expected, found } => write!(
                f,
                "spec version '{found}' does not match this build of aether ('{expected}')"
            ),
            LoadError::UnknownBlockKind { id, kind } => {
                write!(f, "block '{id}' has unknown type '{kind}'")
            }
            LoadError::UnknownParam { id, kind, param } => {
                write!(f, "block '{id}' ({kind}) has unknown param '{param}'")
            }
            LoadError::MissingParam { id, param } => {
                write!(f, "block '{id}' is missing required param '{param}'")
            }
            LoadError::InvalidParamValue { id, param, message } => {
                write!(f, "block '{id}' param '{param}' is invalid: {message}")
            }
            LoadError::DuplicateBlockId(id) => write!(f, "duplicate block id '{id}'"),
            LoadError::UnknownBlockId(id) => {
                write!(f, "connection refers to unknown block id '{id}'")
            }
            LoadError::Connect(e) => write!(f, "{e}"),
            LoadError::InvalidVariableType { id, message } => {
                write!(f, "variable '{id}' has invalid type: {message}")
            }
            LoadError::InvalidVariableValue { id, message } => {
                write!(f, "variable '{id}' has invalid value: {message}")
            }
            LoadError::InvalidVariableAccess { id, message } => {
                write!(f, "variable '{id}' has invalid access specifier: {message}")
            }
            LoadError::InvalidVariableWriters { id, message } => {
                write!(f, "variable '{id}' has invalid writers: {message}")
            }
            LoadError::DuplicateVariableId(id) => write!(f, "duplicate variable id '{id}'"),
            LoadError::UnknownVariable { id, param, name } => {
                write!(
                    f,
                    "block '{id}' param '{param}' references unknown variable '${name}'"
                )
            }
            LoadError::VariableTypeMismatch {
                id,
                param,
                name,
                expected,
                found,
            } => write!(
                f,
                "block '{id}' param '{param}' expects a {expected}, but variable '${name}' is a {found}"
            ),
            LoadError::Scope { context, message } => write!(f, "'{context}': {message}"),
            LoadError::BlockIo { id, message } => write!(f, "block '{id}' failed: {message}"),
            LoadError::Listen { id, message } => {
                write!(f, "'{id}' listen entry: {message}")
            }
            LoadError::Channel { channel, message } => {
                write!(f, "channel '{channel}': {message}")
            }
            LoadError::Condition { id, message } => {
                write!(f, "'{id}' has an invalid enabled condition: {message}")
            }
            LoadError::LiveParam {
                id,
                param,
                variable,
                message,
            } => write!(
                f,
                "block '{id}' param '{param}' can't follow live variable '${variable}': {message}"
            ),
            LoadError::UnknownVariableOverride(id) => write!(
                f,
                "variable '{id}' was given a value at load time, but the spec declares no such variable"
            ),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<ConnectError> for LoadError {
    fn from(e: ConnectError) -> Self {
        LoadError::Connect(e)
    }
}
