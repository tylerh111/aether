//! The `aether_ports_*` functions C blocks call from their callbacks.

use std::ffi::{CStr, c_char, c_int};

use aether::dynamic::{self, Item, ItemType};

use crate::block::AetherPorts;
use crate::{Error, Result, guard, obj, owned_string, str_arg};

fn entry<'a, T>(list: &'a [(T, ItemType)], port: usize, what: &str) -> Result<&'a (T, ItemType)> {
    list.get(port).ok_or_else(|| {
        Error(format!(
            "no {what} {port} (the block has {} {what}s)",
            list.len()
        ))
    })
}

fn expect_type(found: ItemType, wanted: ItemType, what: &str, port: usize) -> Result<()> {
    if found == wanted {
        Ok(())
    } else {
        Err(Error(format!(
            "{what} {port} carries {found}, not {wanted}"
        )))
    }
}

/// Pops (or receives) one item of type `wanted`. `None` if empty.
unsafe fn take(
    ports: *const AetherPorts,
    port: usize,
    wanted: ItemType,
    message: bool,
) -> Result<Option<Item>> {
    let ports = unsafe { obj(ports, "ports") }?;
    if message {
        let (inbox, ty) = entry(&ports.inboxes, port, "message input")?;
        expect_type(*ty, wanted, "message input", port)?;
        Ok(dynamic::recv(inbox))
    } else {
        let (input, ty) = entry(&ports.inputs, port, "input")?;
        expect_type(*ty, wanted, "input", port)?;
        Ok(dynamic::pop(input))
    }
}

/// Pushes (or sends) one item.
unsafe fn give(ports: *const AetherPorts, port: usize, item: Item, message: bool) -> Result<c_int> {
    let ports = unsafe { obj(ports, "ports") }?;
    if message {
        let (outbox, ty) = entry(&ports.outboxes, port, "message output")?;
        expect_type(*ty, item.item_type(), "message output", port)?;
        dynamic::send(outbox, item)?;
    } else {
        let (output, ty) = entry(&ports.outputs, port, "output")?;
        expect_type(*ty, item.item_type(), "output", port)?;
        dynamic::push(output, item)?;
    }
    Ok(0)
}

/// Stores a taken scalar in `*out`: 1 if there was one, 0 if not.
unsafe fn store<T>(
    taken: Option<Item>,
    out: *mut T,
    unwrap: fn(Item) -> Option<T>,
) -> Result<c_int> {
    match taken {
        None => Ok(0),
        Some(item) => {
            let value = unwrap(item).expect("type was checked");
            if out.is_null() {
                return Err(Error("out is NULL".into()));
            }
            unsafe { out.write(value) };
            Ok(1)
        }
    }
}

macro_rules! scalar_fns {
    ($ty:ty, $variant:ident, $pop:ident, $push:ident, $recv:ident, $send:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $pop(
            ports: *mut AetherPorts,
            port: usize,
            out: *mut $ty,
        ) -> c_int {
            guard(-1, || unsafe {
                if out.is_null() {
                    return Err(Error("out is NULL".into()));
                }
                let taken = take(ports, port, ItemType::$variant, false)?;
                store(taken, out, |i| match i {
                    Item::$variant(v) => Some(v),
                    _ => None,
                })
            })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $recv(
            ports: *mut AetherPorts,
            port: usize,
            out: *mut $ty,
        ) -> c_int {
            guard(-1, || unsafe {
                if out.is_null() {
                    return Err(Error("out is NULL".into()));
                }
                let taken = take(ports, port, ItemType::$variant, true)?;
                store(taken, out, |i| match i {
                    Item::$variant(v) => Some(v),
                    _ => None,
                })
            })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $push(ports: *mut AetherPorts, port: usize, value: $ty) -> c_int {
            guard(-1, || unsafe {
                give(ports, port, Item::$variant(value), false)
            })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $send(ports: *mut AetherPorts, port: usize, value: $ty) -> c_int {
            guard(-1, || unsafe {
                give(ports, port, Item::$variant(value), true)
            })
        }
    };
}

scalar_fns!(
    f32,
    F32,
    aether_ports_pop_f32,
    aether_ports_push_f32,
    aether_ports_recv_f32,
    aether_ports_send_f32
);
scalar_fns!(
    i32,
    I32,
    aether_ports_pop_i32,
    aether_ports_push_i32,
    aether_ports_recv_i32,
    aether_ports_send_i32
);
scalar_fns!(
    f64,
    F64,
    aether_ports_pop_f64,
    aether_ports_push_f64,
    aether_ports_recv_f64,
    aether_ports_send_f64
);
scalar_fns!(
    bool,
    Bool,
    aether_ports_pop_bool,
    aether_ports_push_bool,
    aether_ports_recv_bool,
    aether_ports_send_bool
);

unsafe fn take_string(
    ports: *mut AetherPorts,
    port: usize,
    out: *mut *mut c_char,
    message: bool,
) -> Result<c_int> {
    if out.is_null() {
        return Err(Error("out is NULL".into()));
    }
    match unsafe { take(ports, port, ItemType::String, message) }? {
        None => Ok(0),
        Some(Item::String(s)) => {
            unsafe { out.write(owned_string(s)?) };
            Ok(1)
        }
        Some(_) => unreachable!("type was checked"),
    }
}

unsafe fn take_bytes(
    ports: *mut AetherPorts,
    port: usize,
    data: *mut *mut u8,
    len: *mut usize,
    message: bool,
) -> Result<c_int> {
    if data.is_null() || len.is_null() {
        return Err(Error("data or len is NULL".into()));
    }
    match unsafe { take(ports, port, ItemType::Bytes, message) }? {
        None => Ok(0),
        Some(Item::Bytes(bytes)) => {
            let bytes = bytes.into_boxed_slice();
            unsafe {
                len.write(bytes.len());
                data.write(Box::into_raw(bytes).cast::<u8>());
            }
            Ok(1)
        }
        Some(_) => unreachable!("type was checked"),
    }
}

unsafe fn string_item(value: *const c_char) -> Result<Item> {
    Ok(Item::String(
        unsafe { str_arg(value, "value") }?.to_string(),
    ))
}

unsafe fn bytes_item(data: *const u8, len: usize) -> Result<Item> {
    if len == 0 {
        return Ok(Item::Bytes(Vec::new()));
    }
    if data.is_null() {
        return Err(Error("data is NULL".into()));
    }
    Ok(Item::Bytes(
        unsafe { std::slice::from_raw_parts(data, len) }.to_vec(),
    ))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_pop_string(
    ports: *mut AetherPorts,
    port: usize,
    out: *mut *mut c_char,
) -> c_int {
    guard(-1, || unsafe { take_string(ports, port, out, false) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_recv_string(
    ports: *mut AetherPorts,
    port: usize,
    out: *mut *mut c_char,
) -> c_int {
    guard(-1, || unsafe { take_string(ports, port, out, true) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_pop_bytes(
    ports: *mut AetherPorts,
    port: usize,
    data: *mut *mut u8,
    len: *mut usize,
) -> c_int {
    guard(-1, || unsafe { take_bytes(ports, port, data, len, false) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_recv_bytes(
    ports: *mut AetherPorts,
    port: usize,
    data: *mut *mut u8,
    len: *mut usize,
) -> c_int {
    guard(-1, || unsafe { take_bytes(ports, port, data, len, true) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_push_string(
    ports: *mut AetherPorts,
    port: usize,
    value: *const c_char,
) -> c_int {
    guard(-1, || unsafe {
        give(ports, port, string_item(value)?, false)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_send_string(
    ports: *mut AetherPorts,
    port: usize,
    value: *const c_char,
) -> c_int {
    guard(-1, || unsafe {
        give(ports, port, string_item(value)?, true)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_push_bytes(
    ports: *mut AetherPorts,
    port: usize,
    data: *const u8,
    len: usize,
) -> c_int {
    guard(-1, || unsafe {
        give(ports, port, bytes_item(data, len)?, false)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_send_bytes(
    ports: *mut AetherPorts,
    port: usize,
    data: *const u8,
    len: usize,
) -> c_int {
    guard(-1, || unsafe {
        give(ports, port, bytes_item(data, len)?, true)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_num_inputs(ports: *const AetherPorts) -> usize {
    guard(0, || Ok(unsafe { obj(ports, "ports") }?.inputs.len()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_num_outputs(ports: *const AetherPorts) -> usize {
    guard(0, || Ok(unsafe { obj(ports, "ports") }?.outputs.len()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_num_message_inputs(ports: *const AetherPorts) -> usize {
    guard(0, || Ok(unsafe { obj(ports, "ports") }?.inboxes.len()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_num_message_outputs(ports: *const AetherPorts) -> usize {
    guard(0, || Ok(unsafe { obj(ports, "ports") }?.outboxes.len()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_input_len(ports: *const AetherPorts, port: usize) -> usize {
    guard(0, || {
        let ports = unsafe { obj(ports, "ports") }?;
        Ok(entry(&ports.inputs, port, "input")?.0.len())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_is_closed(ports: *const AetherPorts, port: usize) -> c_int {
    guard(-1, || {
        let ports = unsafe { obj(ports, "ports") }?;
        Ok(c_int::from(
            entry(&ports.inputs, port, "input")?.0.is_closed(),
        ))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_inputs_done(ports: *const AetherPorts) -> c_int {
    guard(0, || {
        let ports = unsafe { obj(ports, "ports") }?;
        Ok(c_int::from(
            ports
                .inputs
                .iter()
                .all(|(p, _)| p.is_closed() && p.is_empty()),
        ))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_close(ports: *mut AetherPorts, port: usize) -> c_int {
    guard(-1, || {
        let ports = unsafe { obj(ports, "ports") }?;
        entry(&ports.outputs, port, "output")?.0.close();
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_close_all(ports: *mut AetherPorts) -> c_int {
    guard(-1, || {
        unsafe { obj(ports, "ports") }?
            .outputs
            .iter()
            .for_each(|(o, _)| o.close());
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_ports_set_error(
    ports: *mut AetherPorts,
    message: *const c_char,
) -> c_int {
    guard(-1, || {
        let ports = unsafe { obj(ports, "ports") }?;
        let text = if message.is_null() {
            "unspecified error".to_string()
        } else {
            unsafe { CStr::from_ptr(message) }
                .to_string_lossy()
                .into_owned()
        };
        *ports.error.borrow_mut() = Some(text);
        Ok(0)
    })
}
