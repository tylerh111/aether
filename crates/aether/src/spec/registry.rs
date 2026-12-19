//! Turns a [`BlockSpec`] into a concrete [`Block`] by looking its `type`
//! up in the [`crate::catalog`].

use crate::Block;
use crate::catalog::{self, BuildContext};

use super::error::LoadError;
use super::instantiate::{Frame, lookup_variable};
use super::schema::BlockSpec;

/// Constructs a single concrete block from its spec (never called for
/// `"entry"` / `"exit"` / `"scope_ref"`, which
/// [`super::instantiate::instantiate_body`] handles itself).
///
/// The supported `type` values, and the params each takes, are whatever
/// [`catalog::blocks`] lists. A param the kind doesn't declare is
/// rejected with [`LoadError::UnknownParam`], so a typo can't silently
/// fall back to a default. `full_id` (the block's dotted path) is used
/// only for error messages; the block's own runtime name is still its
/// plain `spec.id`. `message_capacity` comes from
/// [`super::schema::Settings::message_buffer`].
pub(super) fn build_block(
    spec: &BlockSpec,
    full_id: &str,
    env: &[Frame],
    message_capacity: Option<usize>,
) -> Result<Box<dyn Block>, LoadError> {
    let descriptor = catalog::find(&spec.kind).ok_or_else(|| LoadError::UnknownBlockKind {
        id: full_id.to_string(),
        kind: spec.kind.clone(),
    })?;

    if let Some((name, _)) = spec
        .params
        .iter()
        .find(|(name, _)| descriptor.param_named(name).is_none())
    {
        return Err(LoadError::UnknownParam {
            id: full_id.to_string(),
            kind: spec.kind.clone(),
            param: name.to_string(),
        });
    }

    let lookup = |name: &str| lookup_variable(env, name).cloned();
    let ctx = BuildContext::new(
        &spec.id,
        full_id,
        descriptor,
        &spec.params,
        &lookup,
        message_capacity,
    );
    descriptor.build(&ctx)
}
