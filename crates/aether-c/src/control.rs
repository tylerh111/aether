//! Live changes: `aether_flowgraph_set_param` and friends, and
//! `AetherHandle`.

use std::ffi::{CString, c_char, c_int, c_void};

use aether::control::{Change, ControlError, Handle, SubscriptionId, Target};
use aether::variable::{DataType, Value};

use crate::flowgraph::AetherFlowgraph;
use crate::{Error, Result, guard, obj, obj_mut, owned_string, str_arg};

/// A thread-safe [`Handle`] for C.
pub struct AetherHandle {
    pub(crate) inner: Handle,
}

/// A text value from C. It is converted to the param's or variable's
/// type by the core.
unsafe fn text_value(value: *const c_char) -> Result<Value> {
    Ok(Value::String(
        unsafe { str_arg(value, "value") }?.to_string(),
    ))
}

/// A known value as owned text, or an error saying why there's none.
fn value_text(
    value: std::result::Result<Option<Value>, ControlError>,
    target: &str,
) -> Result<*mut c_char> {
    match value? {
        Some(value) => owned_string(value.to_string()),
        None => Err(Error(format!(
            "the value of '{target}' isn't known yet (it hasn't been set)"
        ))),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_set(
    fg: *mut AetherFlowgraph,
    target: *const c_char,
    value: *const c_char,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let target = unsafe { str_arg(target, "target") }?;
        fg.inner.set(target, unsafe { text_value(value) }?)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_value(
    fg: *const AetherFlowgraph,
    target: *const c_char,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let fg = unsafe { obj(fg, "fg") }?;
        let text = unsafe { str_arg(target, "target") }?;
        let value = match Target::parse(text)? {
            // Any variable, including one a spec resolved at load time.
            Target::Variable(name) => fg
                .inner
                .variable(&name)
                .or_else(|| fg.variables.get(&name).cloned())
                .map(Some)
                .ok_or(ControlError::UnknownVariable(name)),
            target => fg.inner.value(target),
        };
        value_text(value, text)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_param(
    fg: *const AetherFlowgraph,
    block: *const c_char,
    param: *const c_char,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let fg = unsafe { obj(fg, "fg") }?;
        let block = unsafe { str_arg(block, "block") }?;
        let id = fg.block_id(block)?;
        let param = unsafe { str_arg(param, "param") }?;
        value_text(fg.inner.param(id, param), &format!("{block}:{param}"))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_set_param(
    fg: *mut AetherFlowgraph,
    block: *const c_char,
    param: *const c_char,
    value: *const c_char,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let id = fg.block_id(unsafe { str_arg(block, "block") }?)?;
        let param = unsafe { str_arg(param, "param") }?;
        fg.inner
            .set_param(id, param, unsafe { text_value(value) }?)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_add_variable(
    fg: *mut AetherFlowgraph,
    name: *const c_char,
    type_name: *const c_char,
    value: *const c_char,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let name = unsafe { str_arg(name, "name") }?;
        let data_type: DataType = unsafe { str_arg(type_name, "type") }?
            .parse()
            .map_err(Error)?;
        let value = Value::parse(data_type, unsafe { str_arg(value, "value") }?).map_err(Error)?;
        fg.inner.add_variable(name, value)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_bind_variable(
    fg: *mut AetherFlowgraph,
    variable: *const c_char,
    block: *const c_char,
    param: *const c_char,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let variable = unsafe { str_arg(variable, "variable") }?;
        let id = fg.block_id(unsafe { str_arg(block, "block") }?)?;
        let param = unsafe { str_arg(param, "param") }?;
        fg.inner.bind_variable(variable, id, param)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_set_variable(
    fg: *mut AetherFlowgraph,
    name: *const c_char,
    value: *const c_char,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let name = unsafe { str_arg(name, "name") }?;
        fg.inner.set_variable(name, unsafe { text_value(value) }?)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_variable(
    fg: *const AetherFlowgraph,
    name: *const c_char,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let fg = unsafe { obj(fg, "fg") }?;
        let name = unsafe { str_arg(name, "name") }?;
        let value = fg
            .inner
            .variable(name)
            .or_else(|| fg.variables.get(name).cloned())
            .ok_or_else(|| Error(format!("no variable named '{name}'")))?;
        owned_string(value.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_take_control_errors(
    fg: *mut AetherFlowgraph,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let errors: Vec<String> = fg
            .inner
            .take_control_errors()
            .iter()
            .map(ToString::to_string)
            .collect();
        owned_string(errors.join("\n"))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_handle(fg: *const AetherFlowgraph) -> *mut AetherHandle {
    guard(std::ptr::null_mut(), || {
        let fg = unsafe { obj(fg, "fg") }?;
        Ok(Box::into_raw(Box::new(AetherHandle {
            inner: fg.inner.handle(),
        })))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_free(handle: *mut AetherHandle) {
    if !handle.is_null() {
        guard((), || {
            drop(unsafe { Box::from_raw(handle) });
            Ok(())
        });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_set_param(
    handle: *const AetherHandle,
    block: *const c_char,
    param: *const c_char,
    value: *const c_char,
) -> c_int {
    guard(-1, || {
        let handle = unsafe { obj(handle, "handle") }?;
        let block = unsafe { str_arg(block, "block") }?;
        let param = unsafe { str_arg(param, "param") }?;
        handle
            .inner
            .set_param(block, param, unsafe { text_value(value) }?)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_set(
    handle: *const AetherHandle,
    target: *const c_char,
    value: *const c_char,
) -> c_int {
    guard(-1, || {
        let handle = unsafe { obj(handle, "handle") }?;
        let target = unsafe { str_arg(target, "target") }?;
        handle.inner.set(target, unsafe { text_value(value) }?)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_value(
    handle: *const AetherHandle,
    target: *const c_char,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let handle = unsafe { obj(handle, "handle") }?;
        let target = unsafe { str_arg(target, "target") }?;
        value_text(handle.inner.value(target), target)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_set_variable(
    handle: *const AetherHandle,
    name: *const c_char,
    value: *const c_char,
) -> c_int {
    guard(-1, || {
        let handle = unsafe { obj(handle, "handle") }?;
        let name = unsafe { str_arg(name, "name") }?;
        handle
            .inner
            .set_variable(name, unsafe { text_value(value) }?)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_variable(
    handle: *const AetherHandle,
    name: *const c_char,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let handle = unsafe { obj(handle, "handle") }?;
        let name = unsafe { str_arg(name, "name") }?;
        let value = handle
            .inner
            .variable(name)
            .ok_or_else(|| Error(format!("no live variable named '{name}'")))?;
        owned_string(value.to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_stop(handle: *const AetherHandle) -> c_int {
    guard(-1, || {
        unsafe { obj(handle, "handle") }?.inner.stop();
        Ok(0)
    })
}

/// Called after a subscribed target changes, with the `user` pointer
/// given to `aether_handle_subscribe`, the target, and its new value as
/// text. Returns 0, or anything else to report a failure.
pub type AetherHook = Option<
    unsafe extern "C" fn(user: *mut c_void, target: *const c_char, value: *const c_char) -> c_int,
>;

/// The `user` pointer of a subscription. The caller promises it may be
/// used from the thread that runs the flowgraph.
pub(crate) struct UserData(pub(crate) *mut c_void);

// SAFETY: `aether_handle_subscribe` documents that the hook and its user
// data are used from the thread that runs the flowgraph.
unsafe impl Send for UserData {}

impl UserData {
    pub(crate) fn get(&self) -> *mut c_void {
        self.0
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_subscribe(
    handle: *const AetherHandle,
    target: *const c_char,
    hook: AetherHook,
    user: *mut c_void,
) -> i64 {
    guard(-1, || {
        let handle = unsafe { obj(handle, "handle") }?;
        let target = unsafe { str_arg(target, "target") }?;
        let hook = hook.ok_or_else(|| Error::from("hook is NULL"))?;
        let user = UserData(user);
        let id = handle
            .inner
            .subscribe(target, move |change: &Change, _: &Handle| {
                let name = change.target.to_string();
                let text = |s: String| CString::new(s).unwrap_or_default();
                let (t, v) = (text(name.clone()), text(change.value.to_string()));
                // SAFETY: the caller gave a valid hook, and both strings
                // live until it returns.
                let code = unsafe { hook(user.get(), t.as_ptr(), v.as_ptr()) };
                if code == 0 {
                    Ok(())
                } else {
                    Err(ControlError::HookFailed {
                        target: name,
                        message: format!("the hook returned {code}"),
                    })
                }
            })?;
        Ok(id.as_u64() as i64)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_handle_unsubscribe(handle: *const AetherHandle, id: i64) -> c_int {
    guard(-1, || {
        let handle = unsafe { obj(handle, "handle") }?;
        Ok(c_int::from(
            handle
                .inner
                .unsubscribe(SubscriptionId::from_u64(id as u64)),
        ))
    })
}
