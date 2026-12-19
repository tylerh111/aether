//! Live changes: `aether_flowgraph_set_param` and friends, and
//! `AetherHandle`.

use std::ffi::{c_char, c_int};

use aether::control::Handle;
use aether::variable::{DataType, Value};

use crate::flowgraph::AetherFlowgraph;
use crate::{Error, Result, guard, obj, obj_mut, owned_string, str_arg};

/// A thread-safe [`Handle`] for C.
pub struct AetherHandle {
    inner: Handle,
}

/// A text value from C. It is converted to the param's or variable's
/// type by the core.
unsafe fn text_value(value: *const c_char) -> Result<Value> {
    Ok(Value::String(
        unsafe { str_arg(value, "value") }?.to_string(),
    ))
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
