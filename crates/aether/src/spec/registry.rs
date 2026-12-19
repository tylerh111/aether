//! Turns a [`BlockSpec`] into a concrete [`Block`] by looking its `type`
//! up in the [`crate::catalog`].

use crate::Block;
use crate::catalog::{self, BlockDescriptor, Control};
use crate::control::Handle;

use super::error::LoadError;
use super::instantiate::{Frame, lookup_live, lookup_variable};
use super::schema::BlockSpec;

/// Constructs a single concrete block from its spec (never called for
/// `"entry"` / `"exit"` / `"scope_ref"`, which
/// [`super::instantiate::instantiate_body`] handles itself).
///
/// The supported `type` values, and the params each takes, are whatever
/// [`catalog::blocks`] lists. A param the kind doesn't declare is
/// rejected with [`LoadError::UnknownParam`], so a typo can't silently
/// fall back to a default. `kind` is the block's `type` with any
/// `$name` reference already resolved. `full_id` (the block's dotted path) is used
/// only for error messages; the block's own runtime name is still its
/// plain `spec.id`. `message_capacity` comes from
/// [`super::schema::Settings::message_buffer`]. `namespace` is the
/// dotted path of the scope instance the block is in, and `handle` the
/// flowgraph's, for kinds that change other blocks.
pub(super) fn build_block(
    spec: &BlockSpec,
    kind: &str,
    full_id: &str,
    namespace: &str,
    env: &[Frame],
    handle: Handle,
    message_capacity: Option<usize>,
) -> Result<(Box<dyn Block>, &'static BlockDescriptor), LoadError> {
    let descriptor = catalog::find(kind).ok_or_else(|| LoadError::UnknownBlockKind {
        id: full_id.to_string(),
        kind: kind.to_string(),
    })?;
    let lookup = |name: &str| lookup_variable(env, name).cloned();
    let live = |name: &str| lookup_live(env, name);
    let control = Control {
        handle,
        namespace,
        live_variable: Some(&live),
    };
    let block = descriptor.instantiate_with(
        &spec.id,
        full_id,
        &spec.params,
        &lookup,
        message_capacity,
        Some(control),
    )?;
    Ok((block, descriptor))
}
