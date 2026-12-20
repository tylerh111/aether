//! `AetherBlockDef` and [`CBlock`]: running a block implemented in C.

use std::any::Any;
use std::cell::RefCell;
use std::ffi::{CString, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use aether::control::ParamError;
use aether::dynamic::{self, ItemType};
use aether::indirect::{Emitter, Listener};
use aether::variable::Value;
use aether::{Block, BlockReport, InputPort, OutputPort, WorkStatus};

use crate::report::AetherReport;
use crate::{Error, Result, str_arg};

/// `AetherType` values cross the boundary as plain integers.
pub type CType = c_int;

pub fn item_type(value: CType) -> Result<ItemType> {
    Ok(match value {
        0 => ItemType::F32,
        1 => ItemType::I32,
        2 => ItemType::F64,
        3 => ItemType::Bool,
        4 => ItemType::String,
        5 => ItemType::Bytes,
        other => return Err(Error(format!("{other} is not an AetherType"))),
    })
}

/// Mirrors `AetherBlockDef` in aether.h.
#[repr(C)]
pub struct AetherBlockDef {
    pub name: *const c_char,
    pub inputs: *const CType,
    pub num_inputs: usize,
    pub outputs: *const CType,
    pub num_outputs: usize,
    pub message_inputs: *const CType,
    pub num_message_inputs: usize,
    pub message_outputs: *const CType,
    pub num_message_outputs: usize,
    pub message_buffer: usize,
    pub user_data: *mut c_void,
    pub work: Option<unsafe extern "C" fn(*mut c_void, *mut AetherPorts) -> c_int>,
    pub handle_messages: Option<unsafe extern "C" fn(*mut c_void, *mut AetherPorts) -> c_int>,
    pub report: Option<unsafe extern "C" fn(*mut c_void, *mut AetherReport) -> c_int>,
    pub destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    pub set_param: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int>,
}

/// The ports of one C block. C sees it as the opaque `AetherPorts`.
pub struct AetherPorts {
    pub inputs: Vec<(InputPort, ItemType)>,
    pub outputs: Vec<(OutputPort, ItemType)>,
    pub inboxes: Vec<(Listener, ItemType)>,
    pub outboxes: Vec<(Emitter, ItemType)>,
    /// Set by `aether_ports_set_error`.
    pub error: RefCell<Option<String>>,
}

/// The first failure of a C block, kept for `aether_flowgraph_run`.
pub type ErrorSlot = Arc<Mutex<Option<String>>>;

// SAFETY: `user_data` and the callbacks belong to the C side, which agrees
// (see aether.h) that a block may be called from any thread, one call at
// a time: the flowgraph never calls one block from two threads at once.
unsafe impl Send for CBlock {}

pub struct CBlock {
    name: String,
    ports: Box<AetherPorts>,
    user_data: *mut c_void,
    work: unsafe extern "C" fn(*mut c_void, *mut AetherPorts) -> c_int,
    handle_messages: Option<unsafe extern "C" fn(*mut c_void, *mut AetherPorts) -> c_int>,
    report: Option<unsafe extern "C" fn(*mut c_void, *mut AetherReport) -> c_int>,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    set_param: Option<unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int>,
    error: ErrorSlot,
    failed: bool,
    /// Whether dropping the block calls `destroy`: not until it's in a
    /// flowgraph (see [`CBlock::armed`]).
    armed: Arc<AtomicBool>,
}

unsafe fn types(ptr: *const CType, len: usize, what: &str) -> Result<Vec<ItemType>> {
    if len == 0 {
        return Ok(Vec::new());
    }
    if ptr.is_null() {
        return Err(Error(format!("{what} is NULL but its count is {len}")));
    }
    unsafe { std::slice::from_raw_parts(ptr, len) }
        .iter()
        .map(|&t| item_type(t).map_err(|e| Error(format!("{what}: {}", e.0))))
        .collect()
}

impl CBlock {
    /// Copies everything needed out of `def`.
    pub unsafe fn new(def: &AetherBlockDef, error: ErrorSlot) -> Result<Self> {
        let name = unsafe { str_arg(def.name, "def->name") }?.to_string();
        let work = def
            .work
            .ok_or_else(|| Error(format!("block '{name}' has no work callback")))?;
        let capacity = (def.message_buffer > 0).then_some(def.message_buffer);
        let ports = unsafe {
            AetherPorts {
                inputs: types(def.inputs, def.num_inputs, "def->inputs")?
                    .into_iter()
                    .map(|t| (t.input_port(), t))
                    .collect(),
                outputs: types(def.outputs, def.num_outputs, "def->outputs")?
                    .into_iter()
                    .map(|t| (t.output_port(), t))
                    .collect(),
                inboxes: types(
                    def.message_inputs,
                    def.num_message_inputs,
                    "def->message_inputs",
                )?
                .into_iter()
                .map(|t| (t.listener(capacity), t))
                .collect(),
                outboxes: types(
                    def.message_outputs,
                    def.num_message_outputs,
                    "def->message_outputs",
                )?
                .into_iter()
                .map(|t| (t.emitter(), t))
                .collect(),
                error: RefCell::new(None),
            }
        };
        Ok(Self {
            name,
            ports: Box::new(ports),
            user_data: def.user_data,
            work,
            handle_messages: def.handle_messages,
            report: def.report,
            destroy: def.destroy,
            set_param: def.set_param,
            error,
            failed: false,
            armed: Arc::new(AtomicBool::new(true)),
        })
    }

    /// A switch for whether dropping the block calls `destroy`, for a
    /// block that may be refused after it's handed over: turn it off
    /// first, and on once the block is in.
    pub fn armed(&self) -> Arc<AtomicBool> {
        self.armed.clone()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn ports_ptr(&self) -> *mut AetherPorts {
        // Every port function takes the ports by shared reference; the
        // queues inside use interior mutability.
        std::ptr::from_ref::<AetherPorts>(&self.ports).cast_mut()
    }

    fn fail(&mut self, callback: &str, default: String) {
        let detail = self.ports.error.borrow_mut().take().unwrap_or(default);
        self.error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert(format!(
                "block '{}' failed in {callback}: {detail}",
                self.name
            ));
        self.failed = true;
        self.ports.outputs.iter().for_each(|(o, _)| o.close());
    }

    fn drain_inboxes(&self) {
        for (inbox, _) in &self.ports.inboxes {
            while dynamic::recv(inbox).is_some() {}
        }
    }
}

impl Drop for CBlock {
    fn drop(&mut self) {
        if let Some(destroy) = self.destroy
            && self.armed.load(Ordering::Acquire)
        {
            unsafe { destroy(self.user_data) };
        }
    }
}

impl Block for CBlock {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        self.ports.inputs.len()
    }

    fn num_outputs(&self) -> usize {
        self.ports.outputs.len()
    }

    fn input(&self, idx: usize) -> &InputPort {
        &self.ports.inputs[idx].0
    }

    fn output(&self, idx: usize) -> &OutputPort {
        &self.ports.outputs[idx].0
    }

    fn num_listeners(&self) -> usize {
        self.ports.inboxes.len()
    }

    fn num_emitters(&self) -> usize {
        self.ports.outboxes.len()
    }

    fn listener(&self, idx: usize) -> &Listener {
        &self.ports.inboxes[idx].0
    }

    fn emitter(&self, idx: usize) -> &Emitter {
        &self.ports.outboxes[idx].0
    }

    fn work(&mut self) -> WorkStatus {
        if self.failed {
            return WorkStatus::Done;
        }
        match unsafe { (self.work)(self.user_data, self.ports_ptr()) } {
            0 => WorkStatus::Ok,
            1 => WorkStatus::Idle,
            2 => WorkStatus::Done,
            -1 => {
                self.fail("work", "it returned AETHER_WORK_ERROR".into());
                WorkStatus::Done
            }
            other => {
                self.fail(
                    "work",
                    format!("it returned {other}, which is not an AetherWorkStatus"),
                );
                WorkStatus::Done
            }
        }
    }

    fn handle_messages(&mut self) {
        match self.handle_messages {
            Some(handle) if !self.failed => {
                let result = unsafe { handle(self.user_data, self.ports_ptr()) };
                if result != 0 {
                    self.fail("handle_messages", format!("it returned {result}"));
                    self.drain_inboxes();
                }
            }
            // A block that can't read its messages must still consume
            // them, or the scheduler would see them pending forever.
            _ => self.drain_inboxes(),
        }
    }

    fn report(&self) -> Option<BlockReport> {
        let report = self.report?;
        let mut out = AetherReport::default();
        let filled = unsafe { report(self.user_data, &mut out) };
        (filled == 1).then(|| out.into_report())
    }

    fn set_param(&mut self, name: &str, value: &Value) -> std::result::Result<(), ParamError> {
        let Some(set_param) = self.set_param else {
            return Err(ParamError::Unknown);
        };
        let nul = |_| ParamError::Invalid("the name or value contains a NUL byte".into());
        let name = CString::new(name).map_err(nul)?;
        let value = CString::new(value.to_string()).map_err(nul)?;
        match unsafe { set_param(self.user_data, name.as_ptr(), value.as_ptr()) } {
            0 => Ok(()),
            1 => Err(ParamError::Unknown),
            -1 => Err(ParamError::Invalid(format!(
                "block '{}' refused the value",
                self.name
            ))),
            other => Err(ParamError::Invalid(format!(
                "set_param returned {other}, which is not an AetherParamResult"
            ))),
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
