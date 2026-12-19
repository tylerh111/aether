//! The C API of Aether, declared in `include/aether.h`.
//!
//! Built-in blocks are created by catalog kind name with params given as
//! JSON, so this crate has no code for any particular block: a block
//! added to the catalog is usable from C as soon as the library is
//! rebuilt. Blocks implemented in C are described by an `AetherBlockDef`
//! and get real typed ports from [`aether::dynamic`].
//!
//! Every exported function catches panics and reports them as errors,
//! so a Rust panic never unwinds into C. Enum values coming from C are
//! taken as plain integers and validated, never transmuted.

#![allow(clippy::missing_safety_doc)] // the safety contract is in aether.h

mod block;
mod control;
mod edit;
mod flowgraph;
mod ports;
mod report;

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;

thread_local! {
    static LAST_ERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

/// An error to hand back to C.
pub(crate) struct Error(String);

impl<T: std::fmt::Display> From<T> for Error {
    fn from(e: T) -> Self {
        Error(e.to_string())
    }
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

pub(crate) fn set_error(message: &str) {
    let text = CString::new(message.replace('\0', "\\0")).expect("NULs were replaced");
    LAST_ERROR.with(|e| *e.borrow_mut() = Some(text));
}

/// Runs `f`, turning an `Err` or a panic into `on_error` and a
/// `aether_last_error` message.
pub(crate) fn guard<T>(on_error: T, f: impl FnOnce() -> Result<T>) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(value)) => value,
        Ok(Err(Error(message))) => {
            set_error(&message);
            on_error
        }
        Err(panic) => {
            let message = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("unknown panic");
            set_error(&format!("internal error: {message}"));
            on_error
        }
    }
}

/// Borrows a C string argument.
pub(crate) unsafe fn str_arg<'a>(ptr: *const c_char, what: &str) -> Result<&'a str> {
    if ptr.is_null() {
        return Err(Error(format!("{what} is NULL")));
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map_err(|_| Error(format!("{what} is not valid UTF-8")))
}

/// Hands an owned string to C. Free it with `aether_string_free`.
pub(crate) fn owned_string(s: String) -> Result<*mut c_char> {
    CString::new(s)
        .map(CString::into_raw)
        .map_err(|_| Error("string contains a NUL byte".into()))
}

/// Gives a pointer argument back as a reference.
pub(crate) unsafe fn obj<'a, T>(ptr: *const T, what: &str) -> Result<&'a T> {
    unsafe { ptr.as_ref() }.ok_or_else(|| Error(format!("{what} is NULL")))
}

pub(crate) unsafe fn obj_mut<'a, T>(ptr: *mut T, what: &str) -> Result<&'a mut T> {
    unsafe { ptr.as_mut() }.ok_or_else(|| Error(format!("{what} is NULL")))
}

#[unsafe(no_mangle)]
pub extern "C" fn aether_version() -> *const c_char {
    static VERSION: OnceLock<CString> = OnceLock::new();
    VERSION
        .get_or_init(|| CString::new(aether::spec::LIBRARY_VERSION).expect("no NULs"))
        .as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn aether_last_error() -> *const c_char {
    LAST_ERROR.with(|e| e.borrow().as_ref().map_or(std::ptr::null(), |s| s.as_ptr()))
}

#[unsafe(no_mangle)]
pub extern "C" fn aether_catalog_json() -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        owned_string(aether::catalog::to_json())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_string_free(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_bytes_free(data: *mut u8, len: usize) {
    if !data.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(data, len)) });
    }
}
