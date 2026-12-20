//! `AetherFlowgraph` and the `aether_flowgraph_*` functions.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CString, c_char, c_int};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use aether::flowgraph::{BlockId, ConnectionKind};
use aether::spec::{self, LoadOptions, Params, SpecFormat};
use aether::variable::Value;

use crate::block::{AetherBlockDef, CBlock, ErrorSlot};
use crate::report::AetherReport;
use crate::{Error, Result, guard, obj, obj_mut, owned_string, str_arg};

pub struct AetherFlowgraph {
    pub(crate) inner: aether::Flowgraph,
    /// Block names for `aether_flowgraph_block_name`, rebuilt only when
    /// the blocks change, so the pointers it hands out stay valid until
    /// then.
    names: RefCell<Vec<CString>>,
    pub(crate) errors: Vec<ErrorSlot>,
    /// A spec's variables, as they were when it loaded.
    pub(crate) variables: HashMap<String, Value>,
}

impl AetherFlowgraph {
    fn new() -> Self {
        Self {
            inner: aether::Flowgraph::new(),
            names: RefCell::new(Vec::new()),
            errors: Vec::new(),
            variables: HashMap::new(),
        }
    }

    fn from_loaded(loaded: spec::LoadedFlowgraph) -> Result<Self> {
        Ok(Self {
            names: RefCell::new(Vec::new()),
            variables: loaded.variables().into_iter().collect(),
            inner: loaded.flowgraph,
            errors: Vec::new(),
        })
    }

    /// The block names, in id order, refreshed if the blocks changed.
    fn names(&self) -> std::cell::Ref<'_, Vec<CString>> {
        let current: Vec<String> = self
            .inner
            .named_blocks()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let stale = {
            let names = self.names.borrow();
            names.len() != current.len()
                || names
                    .iter()
                    .zip(&current)
                    .any(|(a, b)| a.as_bytes() != b.as_bytes())
        };
        if stale {
            *self.names.borrow_mut() = current
                .into_iter()
                .map(|n| CString::new(n).unwrap_or_default())
                .collect();
        }
        self.names.borrow()
    }

    fn insert_kind(
        &mut self,
        kind: &str,
        name: &str,
        params: &Params,
        capacity: Option<usize>,
    ) -> Result<()> {
        CString::new(name)?;
        self.inner.add_kind(kind, name, params, capacity)?;
        Ok(())
    }

    /// Block `name`'s id, for the live-change functions.
    pub(crate) fn block_id(&self, name: &str) -> Result<BlockId> {
        self.id(name)
    }

    pub(crate) fn check_new_name(&self, name: &str) -> Result<()> {
        if self.find(name).is_some() {
            Err(Error(format!("a block named '{name}' already exists")))
        } else {
            Ok(())
        }
    }

    fn find(&self, name: &str) -> Option<BlockId> {
        self.inner.find(name).filter(|&id| self.inner.contains(id))
    }

    fn id(&self, name: &str) -> Result<BlockId> {
        self.find(name)
            .ok_or_else(|| Error(format!("no block named '{name}'")))
    }

    fn connect(
        &mut self,
        src: &str,
        src_port: usize,
        dst: &str,
        dst_port: usize,
        message: bool,
    ) -> Result<()> {
        let (s, d) = (self.id(src)?, self.id(dst)?);
        if message {
            self.inner.connect_message(s, src_port, d, dst_port)?;
        } else {
            self.inner.connect(s, src_port, d, dst_port)?;
        }
        Ok(())
    }

    /// Takes the errors C blocks reported, as one error.
    fn block_failures(&mut self) -> Result<c_int> {
        let failures: Vec<String> = self
            .errors
            .iter()
            .filter_map(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()).take())
            .collect();
        if failures.is_empty() {
            Ok(0)
        } else {
            Err(Error(failures.join("; ")))
        }
    }
}

/// `params_json` (a JSON object of params, or NULL) as params.
pub(crate) unsafe fn parse_params(params_json: *const c_char, name: &str) -> Result<Params> {
    if params_json.is_null() {
        return Ok(Params::new());
    }
    let text = unsafe { str_arg(params_json, "params_json") }?;
    serde_json::from_str(text).map_err(|e| {
        Error(format!(
            "params_json for '{name}' is not a JSON object of params: {e}"
        ))
    })
}

fn boxed(fg: AetherFlowgraph) -> *mut AetherFlowgraph {
    Box::into_raw(Box::new(fg))
}

#[unsafe(no_mangle)]
pub extern "C" fn aether_flowgraph_new() -> *mut AetherFlowgraph {
    guard(std::ptr::null_mut(), || Ok(boxed(AetherFlowgraph::new())))
}

fn parse_format(format: &str) -> Result<SpecFormat> {
    match format {
        "json" => Ok(SpecFormat::Json),
        "toml" => Ok(SpecFormat::Toml),
        "xml" => Ok(SpecFormat::Xml),
        other => Err(Error(format!(
            "unknown spec format '{other}' (expected json, toml, or xml)"
        ))),
    }
}

/// `variables_json` (a JSON object of scalars, or NULL) as load options.
unsafe fn load_options(variables_json: *const c_char) -> Result<LoadOptions> {
    let mut options = LoadOptions::new();
    if variables_json.is_null() {
        return Ok(options);
    }
    let text = unsafe { str_arg(variables_json, "variables_json") }?;
    let map: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text)
        .map_err(|e| Error(format!("variables_json is not a JSON object: {e}")))?;
    for (id, value) in map {
        let text = match value {
            serde_json::Value::String(s) => s,
            serde_json::Value::Bool(_) | serde_json::Value::Number(_) => value.to_string(),
            other => {
                return Err(Error(format!(
                    "variables_json: '{id}' must be a string, number, or boolean, not {other}"
                )));
            }
        };
        options.set_variable(id, text);
    }
    Ok(options)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_from_spec(
    text: *const c_char,
    format: *const c_char,
) -> *mut AetherFlowgraph {
    unsafe { aether_flowgraph_from_spec_with(text, format, std::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_from_spec_with(
    text: *const c_char,
    format: *const c_char,
    variables_json: *const c_char,
) -> *mut AetherFlowgraph {
    guard(std::ptr::null_mut(), || {
        let text = unsafe { str_arg(text, "text") }?;
        let format = parse_format(unsafe { str_arg(format, "format") }?)?;
        let options = unsafe { load_options(variables_json) }?;
        let loaded = spec::build_with(spec::parse(text, format)?, &options)?;
        Ok(boxed(AetherFlowgraph::from_loaded(loaded)?))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_from_spec_file(
    path: *const c_char,
) -> *mut AetherFlowgraph {
    unsafe { aether_flowgraph_from_spec_file_with(path, std::ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_from_spec_file_with(
    path: *const c_char,
    variables_json: *const c_char,
) -> *mut AetherFlowgraph {
    guard(std::ptr::null_mut(), || {
        let path = unsafe { str_arg(path, "path") }?;
        let options = unsafe { load_options(variables_json) }?;
        let loaded = spec::from_file_with(path, &options)?;
        Ok(boxed(AetherFlowgraph::from_loaded(loaded)?))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_free(fg: *mut AetherFlowgraph) {
    if !fg.is_null() {
        guard((), || {
            drop(unsafe { Box::from_raw(fg) });
            Ok(())
        });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_add(
    fg: *mut AetherFlowgraph,
    kind: *const c_char,
    name: *const c_char,
    params_json: *const c_char,
    message_buffer: usize,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let kind = unsafe { str_arg(kind, "kind") }?;
        let name = unsafe { str_arg(name, "name") }?;
        fg.check_new_name(name)?;
        let params = unsafe { parse_params(params_json, name) }?;
        let capacity = (message_buffer > 0).then_some(message_buffer);
        fg.insert_kind(kind, name, &params, capacity)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_add_block(
    fg: *mut AetherFlowgraph,
    def: *const AetherBlockDef,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let def = unsafe { obj(def, "def") }?;
        let slot: ErrorSlot = Arc::new(Mutex::new(None));
        let block = unsafe { CBlock::new(def, slot.clone()) }?;
        let name = block.name().to_string();
        if let Err(e) = fg.check_new_name(&name) {
            // Don't call destroy on a block that was never added.
            std::mem::forget(block);
            return Err(e);
        }
        fg.errors.push(slot);
        fg.inner.add_boxed(Box::new(block));
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_connect(
    fg: *mut AetherFlowgraph,
    src: *const c_char,
    src_port: usize,
    dst: *const c_char,
    dst_port: usize,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let (src, dst) = unsafe { (str_arg(src, "src")?, str_arg(dst, "dst")?) };
        fg.connect(src, src_port, dst, dst_port, false)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_connect_message(
    fg: *mut AetherFlowgraph,
    src: *const c_char,
    src_port: usize,
    dst: *const c_char,
    dst_port: usize,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let (src, dst) = unsafe { (str_arg(src, "src")?, str_arg(dst, "dst")?) };
        fg.connect(src, src_port, dst, dst_port, true)?;
        Ok(0)
    })
}

/// Parses a JSON argument.
unsafe fn json_arg<T: serde::de::DeserializeOwned>(ptr: *const c_char, what: &str) -> Result<T> {
    let text = unsafe { str_arg(ptr, what) }?;
    serde_json::from_str(text).map_err(|e| Error(format!("{what}: {e}")))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_listen(
    fg: *mut AetherFlowgraph,
    block: *const c_char,
    port: usize,
    filters_json: *const c_char,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let id = fg.id(unsafe { str_arg(block, "block") }?)?;
        let value: serde_json::Value = unsafe { json_arg(filters_json, "filters_json") }?;
        let value = match value {
            serde_json::Value::Array(items) => items,
            one => vec![one],
        };
        let filters = value
            .into_iter()
            .map(|v| {
                let spec: aether::spec::FilterSpec =
                    serde_json::from_value(v).map_err(|e| Error(format!("filters_json: {e}")))?;
                spec.to_filter().map_err(Error)
            })
            .collect::<Result<Vec<_>>>()?;
        fg.inner.listen(id, port, filters)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_unlisten(
    fg: *mut AetherFlowgraph,
    block: *const c_char,
    port: usize,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let id = fg.id(unsafe { str_arg(block, "block") }?)?;
        fg.inner.unlisten(id, port)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_route_warnings(
    fg: *const AetherFlowgraph,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let fg = unsafe { obj(fg, "fg") }?;
        owned_string(fg.inner.route_warnings().join("\n"))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_override_channel(
    fg: *mut AetherFlowgraph,
    channel: *const c_char,
    override_json: *const c_char,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let channel = unsafe { str_arg(channel, "channel") }?;
        let spec: aether::spec::ChannelSpec = unsafe { json_arg(override_json, "override_json") }?;
        let o = spec.to_override().map_err(Error)?;
        fg.inner.override_channel(channel, o)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_run(fg: *mut AetherFlowgraph) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        fg.inner.run();
        fg.block_failures()
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_run_until_stopped(fg: *mut AetherFlowgraph) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        fg.inner.run_until_stopped();
        fg.block_failures()
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_remove(
    fg: *mut AetherFlowgraph,
    name: *const c_char,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let id = fg.id(unsafe { str_arg(name, "name") }?)?;
        fg.inner.remove(id)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_replace(
    fg: *mut AetherFlowgraph,
    name: *const c_char,
    kind: *const c_char,
    params_json: *const c_char,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let name = unsafe { str_arg(name, "name") }?;
        let kind = unsafe { str_arg(kind, "kind") }?;
        let id = fg.id(name)?;
        let params = unsafe { parse_params(params_json, name) }?;
        fg.inner.replace_kind(id, kind, &params)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_replace_block(
    fg: *mut AetherFlowgraph,
    name: *const c_char,
    def: *const AetherBlockDef,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let id = fg.id(unsafe { str_arg(name, "name") }?)?;
        let def = unsafe { obj(def, "def") }?;
        let slot: ErrorSlot = Arc::new(Mutex::new(None));
        let block = unsafe { CBlock::new(def, slot.clone()) }?;
        // A refused replacement is dropped without calling destroy, as
        // for aether_flowgraph_add_block; the old block is destroyed.
        let armed = block.armed();
        armed.store(false, Ordering::Release);
        fg.inner.replace(id, block)?;
        armed.store(true, Ordering::Release);
        fg.errors.push(slot);
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_disconnect(
    fg: *mut AetherFlowgraph,
    src: *const c_char,
    src_port: usize,
    dst: *const c_char,
    dst_port: usize,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let (src, dst) = unsafe { (str_arg(src, "src")?, str_arg(dst, "dst")?) };
        let (s, d) = (fg.id(src)?, fg.id(dst)?);
        fg.inner.disconnect(s, src_port, d, dst_port)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_disconnect_message(
    fg: *mut AetherFlowgraph,
    src: *const c_char,
    src_port: usize,
    dst: *const c_char,
    dst_port: usize,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        let (src, dst) = unsafe { (str_arg(src, "src")?, str_arg(dst, "dst")?) };
        let (s, d) = (fg.id(src)?, fg.id(dst)?);
        fg.inner.disconnect_message(s, src_port, d, dst_port)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_is_done(
    fg: *const AetherFlowgraph,
    name: *const c_char,
) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj(fg, "fg") }?;
        let id = fg.id(unsafe { str_arg(name, "name") }?)?;
        Ok(c_int::from(fg.inner.is_done(id)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_connections_json(
    fg: *const AetherFlowgraph,
) -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let fg = unsafe { obj(fg, "fg") }?;
        let name = |id| fg.inner.name(id).unwrap_or_default();
        let list: Vec<serde_json::Value> = fg
            .inner
            .connections()
            .iter()
            .map(|c| {
                serde_json::json!({
                    "kind": match c.kind {
                        ConnectionKind::Direct => "data",
                        ConnectionKind::Indirect => "message",
                    },
                    "src": name(c.src),
                    "src_port": c.src_port,
                    "dst": name(c.dst),
                    "dst_port": c.dst_port,
                })
            })
            .collect();
        owned_string(serde_json::Value::Array(list).to_string())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_num_blocks(fg: *const AetherFlowgraph) -> usize {
    guard(0, || Ok(unsafe { obj(fg, "fg") }?.names().len()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_block_name(
    fg: *const AetherFlowgraph,
    index: usize,
) -> *const c_char {
    guard(std::ptr::null(), || {
        let fg = unsafe { obj(fg, "fg") }?;
        let names = fg.names();
        names
            .get(index)
            .map(|n| n.as_ptr())
            .ok_or_else(|| Error(format!("no block {index} (there are {})", names.len())))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_has_block(
    fg: *const AetherFlowgraph,
    name: *const c_char,
) -> c_int {
    guard(0, || {
        let fg = unsafe { obj(fg, "fg") }?;
        Ok(c_int::from(
            fg.find(unsafe { str_arg(name, "name") }?).is_some(),
        ))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_report(
    fg: *mut AetherFlowgraph,
    name: *const c_char,
) -> *mut AetherReport {
    guard(std::ptr::null_mut(), || {
        let fg = unsafe { obj(fg, "fg") }?;
        let id = fg.id(unsafe { str_arg(name, "name") }?)?;
        Ok(match fg.inner.block(id).report() {
            Some(r) => Box::into_raw(Box::new(AetherReport::from_report(r))),
            None => std::ptr::null_mut(),
        })
    })
}
