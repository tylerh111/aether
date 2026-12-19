//! `AetherEdit`, and the handle's changes to the graph.

use std::ffi::{CString, c_char, c_int, c_void};

use aether::control::{ControlError, Finished, Handle};
use aether::flowgraph::Edit;

use crate::control::{AetherHandle, UserData};
use crate::flowgraph::{AetherFlowgraph, parse_params};
use crate::{Result, guard, obj, obj_mut, str_arg};

/// A list of changes to a flowgraph's shape, applied together or not at
/// all.
pub struct AetherEdit {
    inner: Edit,
}

fn boxed(edit: Edit) -> *mut AetherEdit {
    Box::into_raw(Box::new(AetherEdit { inner: edit }))
}

/// Takes ownership of `edit`, which the caller may no longer use.
unsafe fn take(edit: *mut AetherEdit) -> Result<Edit> {
    unsafe { obj_mut(edit, "edit") }?;
    Ok(unsafe { Box::from_raw(edit) }.inner)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_edit(fg: *const AetherFlowgraph) -> *mut AetherEdit {
    guard(std::ptr::null_mut(), || {
        Ok(boxed(unsafe { obj(fg, "fg") }?.inner.edit()))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_edit(handle: *const AetherHandle) -> *mut AetherEdit {
    guard(std::ptr::null_mut(), || {
        Ok(boxed(unsafe { obj(handle, "handle") }?.inner.edit()))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_edit_free(edit: *mut AetherEdit) {
    if !edit.is_null() {
        guard((), || {
            drop(unsafe { Box::from_raw(edit) });
            Ok(())
        });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_apply(
    fg: *mut AetherFlowgraph,
    edit: *mut AetherEdit,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let edit = unsafe { take(edit) }?;
        fg.inner.apply(edit)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_apply(
    handle: *const AetherHandle,
    edit: *mut AetherEdit,
) -> c_int {
    guard(-1, || {
        let handle = unsafe { obj(handle, "handle") }?;
        handle.inner.apply(unsafe { take(edit) }?);
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_edit_add(
    edit: *mut AetherEdit,
    kind: *const c_char,
    name: *const c_char,
    params_json: *const c_char,
) -> c_int {
    guard(-1, || {
        let edit = unsafe { obj_mut(edit, "edit") }?;
        let kind = unsafe { str_arg(kind, "kind") }?;
        let name = unsafe { str_arg(name, "name") }?;
        let params = unsafe { parse_params(params_json, name) }?;
        edit.inner.add_kind(kind, name, &params)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_edit_replace(
    edit: *mut AetherEdit,
    name: *const c_char,
    kind: *const c_char,
    params_json: *const c_char,
) -> c_int {
    guard(-1, || {
        let edit = unsafe { obj_mut(edit, "edit") }?;
        let name = unsafe { str_arg(name, "name") }?;
        let kind = unsafe { str_arg(kind, "kind") }?;
        let params = unsafe { parse_params(params_json, name) }?;
        edit.inner.replace_kind(name, kind, &params)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_edit_remove(edit: *mut AetherEdit, name: *const c_char) -> c_int {
    guard(-1, || {
        let edit = unsafe { obj_mut(edit, "edit") }?;
        edit.inner.remove(unsafe { str_arg(name, "name") }?);
        Ok(0)
    })
}

macro_rules! edit_link {
    ($name:ident, $method:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            edit: *mut AetherEdit,
            src: *const c_char,
            src_port: usize,
            dst: *const c_char,
            dst_port: usize,
        ) -> c_int {
            guard(-1, || {
                let edit = unsafe { obj_mut(edit, "edit") }?;
                let (src, dst) = unsafe { (str_arg(src, "src")?, str_arg(dst, "dst")?) };
                edit.inner.$method(src, src_port, dst, dst_port);
                Ok(0)
            })
        }
    };
}

edit_link!(aether_edit_connect, connect);
edit_link!(aether_edit_disconnect, disconnect);
edit_link!(aether_edit_connect_message, connect_message);
edit_link!(aether_edit_disconnect_message, disconnect_message);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_add(
    handle: *const AetherHandle,
    kind: *const c_char,
    name: *const c_char,
    params_json: *const c_char,
) -> c_int {
    guard(-1, || {
        let handle = unsafe { obj(handle, "handle") }?;
        let kind = unsafe { str_arg(kind, "kind") }?;
        let name = unsafe { str_arg(name, "name") }?;
        let params = unsafe { parse_params(params_json, name) }?;
        handle.inner.add_kind(kind, name, &params)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_replace(
    handle: *const AetherHandle,
    name: *const c_char,
    kind: *const c_char,
    params_json: *const c_char,
) -> c_int {
    guard(-1, || {
        let handle = unsafe { obj(handle, "handle") }?;
        let name = unsafe { str_arg(name, "name") }?;
        let kind = unsafe { str_arg(kind, "kind") }?;
        let params = unsafe { parse_params(params_json, name) }?;
        handle.inner.replace_kind(name, kind, &params)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_remove(
    handle: *const AetherHandle,
    name: *const c_char,
) -> c_int {
    guard(-1, || {
        let handle = unsafe { obj(handle, "handle") }?;
        handle.inner.remove(unsafe { str_arg(name, "name") }?);
        Ok(0)
    })
}

macro_rules! handle_link {
    ($name:ident, $method:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            handle: *const AetherHandle,
            src: *const c_char,
            src_port: usize,
            dst: *const c_char,
            dst_port: usize,
        ) -> c_int {
            guard(-1, || {
                let handle = unsafe { obj(handle, "handle") }?;
                let (src, dst) = unsafe { (str_arg(src, "src")?, str_arg(dst, "dst")?) };
                handle.inner.$method(src, src_port, dst, dst_port);
                Ok(0)
            })
        }
    };
}

handle_link!(aether_handle_connect, connect);
handle_link!(aether_handle_disconnect, disconnect);
handle_link!(aether_handle_connect_message, connect_message);
handle_link!(aether_handle_disconnect_message, disconnect_message);

/// Called each time a block finishes, with the `user` pointer given to
/// `aether_handle_on_finished` and the block's name. Returns 0, or
/// anything else to report a failure.
pub type AetherFinishedHook =
    Option<unsafe extern "C" fn(user: *mut c_void, block: *const c_char) -> c_int>;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_on_finished(
    handle: *const AetherHandle,
    block: *const c_char,
    hook: AetherFinishedHook,
    user: *mut c_void,
) -> i64 {
    guard(-1, || {
        let handle = unsafe { obj(handle, "handle") }?;
        let block = unsafe { str_arg(block, "block") }?;
        let hook = hook.ok_or_else(|| crate::Error::from("hook is NULL"))?;
        let user = UserData(user);
        let id = handle
            .inner
            .on_finished(block, move |finished: &Finished, _: &Handle| {
                let name = CString::new(finished.block.clone()).unwrap_or_default();
                // SAFETY: the caller gave a valid hook, and the name lives
                // until it returns.
                let code = unsafe { hook(user.get(), name.as_ptr()) };
                if code == 0 {
                    Ok(())
                } else {
                    Err(ControlError::HookFailed {
                        target: finished.block.clone(),
                        message: format!("the hook returned {code}"),
                    })
                }
            })?;
        Ok(id.as_u64() as i64)
    })
}
