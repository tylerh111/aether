//! `AetherFlowgraph` and the `aether_flowgraph_*` functions.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CString, c_char, c_int};
use std::rc::Rc;

use aether::flowgraph::BlockId;
use aether::spec::{self, LoadOptions, Params, SpecFormat};
use aether::variable::Value;

use crate::block::{AetherBlockDef, CBlock, ErrorSlot};
use crate::report::AetherReport;
use crate::{Error, Result, guard, obj, obj_mut, str_arg};

pub struct AetherFlowgraph {
    pub(crate) inner: aether::Flowgraph,
    ids: HashMap<String, BlockId>,
    names: Vec<CString>,
    errors: Vec<ErrorSlot>,
    /// A spec's variables, as they were when it loaded.
    pub(crate) variables: HashMap<String, Value>,
}

impl AetherFlowgraph {
    fn new() -> Self {
        Self {
            inner: aether::Flowgraph::new(),
            ids: HashMap::new(),
            names: Vec::new(),
            errors: Vec::new(),
            variables: HashMap::new(),
        }
    }

    fn from_loaded(loaded: spec::LoadedFlowgraph) -> Result<Self> {
        let mut blocks: Vec<_> = loaded.blocks().map(|(n, id)| (n.to_string(), id)).collect();
        blocks.sort_by_key(|(_, id)| *id);
        let names = blocks
            .iter()
            .map(|(n, _)| CString::new(n.as_str()))
            .collect::<std::result::Result<_, _>>()?;
        Ok(Self {
            ids: blocks.into_iter().collect(),
            names,
            variables: loaded.variables().into_iter().collect(),
            inner: loaded.flowgraph,
            errors: Vec::new(),
        })
    }

    fn insert(&mut self, name: &str, block: Box<dyn aether::Block>) -> Result<()> {
        let c_name = CString::new(name)?;
        let id = self.inner.add_boxed(block);
        self.ids.insert(name.to_string(), id);
        self.names.push(c_name);
        Ok(())
    }

    fn insert_kind(
        &mut self,
        kind: &str,
        name: &str,
        params: &Params,
        capacity: Option<usize>,
    ) -> Result<()> {
        let c_name = CString::new(name)?;
        let id = self.inner.add_kind(kind, name, params, capacity)?;
        self.ids.insert(name.to_string(), id);
        self.names.push(c_name);
        Ok(())
    }

    /// Block `name`'s id, for the live-change functions.
    pub(crate) fn block_id(&self, name: &str) -> Result<BlockId> {
        self.id(name)
    }

    fn check_new_name(&self, name: &str) -> Result<()> {
        if self.ids.contains_key(name) {
            Err(Error(format!("a block named '{name}' already exists")))
        } else {
            Ok(())
        }
    }

    fn id(&self, name: &str) -> Result<BlockId> {
        self.ids
            .get(name)
            .copied()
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
        let (sb, db) = (self.inner.block(s), self.inner.block(d));
        let (outs, ins, kind) = if message {
            (
                sb.num_message_outputs(),
                db.num_message_inputs(),
                "message ",
            )
        } else {
            (sb.num_outputs(), db.num_inputs(), "")
        };
        // The core panics on an out-of-range port, so check first.
        if src_port >= outs {
            return Err(Error(format!(
                "'{src}' has no {kind}output {src_port} (it has {outs})"
            )));
        }
        if dst_port >= ins {
            return Err(Error(format!(
                "'{dst}' has no {kind}input {dst_port} (it has {ins})"
            )));
        }
        if message {
            self.inner.connect_message(s, src_port, d, dst_port)?;
        } else {
            self.inner.connect(s, src_port, d, dst_port)?;
        }
        Ok(())
    }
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
        let params: Params = if params_json.is_null() {
            Params::new()
        } else {
            let text = unsafe { str_arg(params_json, "params_json") }?;
            serde_json::from_str(text).map_err(|e| {
                Error(format!(
                    "params_json for '{name}' is not a JSON object of params: {e}"
                ))
            })?
        };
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
        let slot: ErrorSlot = Rc::new(RefCell::new(None));
        let block = unsafe { CBlock::new(def, slot.clone()) }?;
        let name = block.name().to_string();
        if let Err(e) = fg.check_new_name(&name) {
            // Don't call destroy on a block that was never added.
            std::mem::forget(block);
            return Err(e);
        }
        fg.errors.push(slot);
        fg.insert(&name, Box::new(block))?;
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

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_run(fg: *mut AetherFlowgraph) -> c_int {
    guard(-1, || {
        let fg = unsafe { obj_mut(fg, "fg") }?;
        fg.inner.run();
        let failures: Vec<String> = fg
            .errors
            .iter()
            .filter_map(|slot| slot.borrow_mut().take())
            .collect();
        if failures.is_empty() {
            Ok(0)
        } else {
            Err(Error(failures.join("; ")))
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_num_blocks(fg: *const AetherFlowgraph) -> usize {
    guard(0, || Ok(unsafe { obj(fg, "fg") }?.names.len()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_flowgraph_block_name(
    fg: *const AetherFlowgraph,
    index: usize,
) -> *const c_char {
    guard(std::ptr::null(), || {
        let fg = unsafe { obj(fg, "fg") }?;
        fg.names
            .get(index)
            .map(|n| n.as_ptr())
            .ok_or_else(|| Error(format!("no block {index} (there are {})", fg.names.len())))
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
            fg.ids.contains_key(unsafe { str_arg(name, "name") }?),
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
