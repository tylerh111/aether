//! The document being edited: a [`FlowgraphSpec`] plus node positions,
//! undo history, and the edit operations the UI performs on it.
//!
//! Nothing here knows about specific block kinds. Everything
//! block-specific comes from [`aether::catalog`].

use std::path::{Path, PathBuf};
use std::str::FromStr;

use aether::catalog;
use aether::control::{BlockRef, Target};
use aether::spec::{
    self, BlockSpec, Condition, ConnectionSpec, FlowgraphSpec, MessageConnectionSpec, ParamValue,
    Params, ScopeSpec, Settings, VariableSpec,
};
use aether::variable::{DataType, Value};

use crate::layout::Layout;

/// Indices into nested `scopes` lists, from the root scope down. The
/// empty path is the root scope.
pub type ScopePath = Vec<usize>;

/// One end of a connection: a block id and a port index.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Endpoint {
    pub block: String,
    pub port: usize,
}

impl Endpoint {
    pub fn new(block: impl Into<String>, port: usize) -> Self {
        Self {
            block: block.into(),
            port,
        }
    }
}

/// Direct flow (data ports) or indirect flow (message ports): two
/// separate connection spaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flow {
    Direct,
    Indirect,
}

/// A connection in either flow.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Wire {
    pub flow: Flow,
    pub from: Endpoint,
    pub to: Endpoint,
}

#[derive(Clone)]
struct Snapshot {
    spec: FlowgraphSpec,
    layout: Layout,
}

/// See the [module docs](self).
pub struct Document {
    pub spec: FlowgraphSpec,
    pub layout: Layout,
    /// Where the document was loaded from or last saved to.
    pub path: Option<PathBuf>,
    saved: Snapshot,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}

const UNDO_LIMIT: usize = 200;

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// An empty, unsaved document.
    pub fn new() -> Self {
        let spec = FlowgraphSpec {
            version: spec::LIBRARY_VERSION.to_string(),
            name: "untitled".to_string(),
            description: None,
            author: None,
            license: None,
            scope: empty_scope("global"),
        };
        Self::from_spec(spec, None)
    }

    /// Wraps an already-parsed spec. Blocks with no saved position are
    /// laid out automatically.
    pub fn from_spec(spec: FlowgraphSpec, path: Option<PathBuf>) -> Self {
        let mut doc = Self {
            saved: Snapshot {
                spec: spec.clone(),
                layout: Layout::default(),
            },
            spec,
            layout: Layout::default(),
            path,
            undo: Vec::new(),
            redo: Vec::new(),
        };
        if let Some(path) = &doc.path
            && let Some(layout) = Layout::load_sidecar(path)
        {
            doc.layout = layout;
        }
        doc.layout_missing_everywhere();
        doc.mark_saved();
        doc
    }

    /// Opens a spec file (JSON, TOML, or XML) and its layout sidecar.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let spec = spec::parse_file(path).map_err(|e| e.to_string())?;
        Ok(Self::from_spec(spec, Some(path.to_path_buf())))
    }

    /// Writes the spec (format chosen by extension) and its layout
    /// sidecar to `path`, and remembers `path` for later saves.
    pub fn save_as(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        let path = path.as_ref();
        spec::write_file(&self.spec, path).map_err(|e| e.to_string())?;
        self.layout.save_sidecar(path)?;
        self.path = Some(path.to_path_buf());
        self.mark_saved();
        Ok(())
    }

    /// Whether there are changes since the last load or save.
    pub fn is_dirty(&self) -> bool {
        self.spec != self.saved.spec || self.layout != self.saved.layout
    }

    fn mark_saved(&mut self) {
        self.saved = self.snapshot();
    }

    // --- Undo ---------------------------------------------------------

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            spec: self.spec.clone(),
            layout: self.layout.clone(),
        }
    }

    /// Records the current state so the next change can be undone. Call
    /// before each discrete edit, and once when a continuous edit (a
    /// drag, typing into a field) starts.
    pub fn checkpoint(&mut self) {
        let snap = self.snapshot();
        if let Some(last) = self.undo.last()
            && last.spec == snap.spec
            && last.layout == snap.layout
        {
            return;
        }
        self.undo.push(snap);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        self.undo
            .iter()
            .any(|s| s.spec != self.spec || s.layout != self.layout)
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        while let Some(snap) = self.undo.pop() {
            if snap.spec == self.spec && snap.layout == self.layout {
                continue;
            }
            self.redo.push(self.snapshot());
            self.spec = snap.spec;
            self.layout = snap.layout;
            return;
        }
    }

    pub fn redo(&mut self) {
        if let Some(snap) = self.redo.pop() {
            self.undo.push(self.snapshot());
            self.spec = snap.spec;
            self.layout = snap.layout;
        }
    }

    // --- Scopes -------------------------------------------------------

    pub fn scope(&self, path: &[usize]) -> &ScopeSpec {
        let mut scope = &self.spec.scope;
        for &i in path {
            scope = &scope.scopes[i];
        }
        scope
    }

    pub fn scope_mut(&mut self, path: &[usize]) -> &mut ScopeSpec {
        let mut scope = &mut self.spec.scope;
        for &i in path {
            scope = &mut scope.scopes[i];
        }
        scope
    }

    /// Whether `path` still names a scope (it may not after an undo).
    pub fn scope_exists(&self, path: &[usize]) -> bool {
        let mut scope = &self.spec.scope;
        for &i in path {
            match scope.scopes.get(i) {
                Some(s) => scope = s,
                None => return false,
            }
        }
        true
    }

    /// The key under which this scope's node positions are stored: the
    /// scope ids from the root down, joined with `/`.
    pub fn scope_key(&self, path: &[usize]) -> String {
        self.breadcrumb(path)
            .into_iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
            .join("/")
    }

    /// Each scope from the root down to `path`, with its own path.
    pub fn breadcrumb(&self, path: &[usize]) -> Vec<(String, ScopePath)> {
        let mut out = vec![(self.spec.scope.id.clone(), Vec::new())];
        let mut scope = &self.spec.scope;
        for (depth, &i) in path.iter().enumerate() {
            scope = &scope.scopes[i];
            out.push((scope.id.clone(), path[..=depth].to_vec()));
        }
        out
    }

    /// Scope definitions a `scope_ref` in scope `path` can name, closest
    /// first. A nearer definition shadows a farther one with the same id.
    pub fn visible_scopes(&self, path: &[usize]) -> Vec<(String, ScopePath)> {
        let mut out: Vec<(String, ScopePath)> = Vec::new();
        for depth in (0..=path.len()).rev() {
            let ancestor = &path[..depth];
            for (i, child) in self.scope(ancestor).scopes.iter().enumerate() {
                if !out.iter().any(|(id, _)| *id == child.id) {
                    let mut child_path = ancestor.to_vec();
                    child_path.push(i);
                    out.push((child.id.clone(), child_path));
                }
            }
        }
        out
    }

    /// The definition a `scope_ref` in scope `path` naming `name` refers
    /// to. A `$name` is resolved through a visible string variable first.
    pub fn resolve_scope(&self, path: &[usize], name: &str) -> Option<ScopePath> {
        let resolved;
        let name = match name.strip_prefix('$') {
            Some(var) => match self.variable_value(path, var)? {
                Value::String(s) => {
                    resolved = s;
                    resolved.as_str()
                }
                _ => return None,
            },
            None => name,
        };
        self.visible_scopes(path)
            .into_iter()
            .find(|(id, _)| id == name)
            .map(|(_, p)| p)
    }

    /// Variables visible from scope `path`, closest first, with shadowed
    /// ones left out.
    pub fn visible_variables(&self, path: &[usize]) -> Vec<VariableSpec> {
        let mut out: Vec<VariableSpec> = Vec::new();
        for depth in (0..=path.len()).rev() {
            for var in &self.scope(&path[..depth]).variables {
                if !out.iter().any(|v| v.id == var.id) {
                    out.push(var.clone());
                }
            }
        }
        out
    }

    /// The value of variable `name` as seen from scope `path`, or `None`
    /// if no variable by that name is visible or its value doesn't parse.
    pub fn variable_value(&self, path: &[usize], name: &str) -> Option<Value> {
        let var = self
            .visible_variables(path)
            .into_iter()
            .find(|v| v.id == name)?;
        let data_type = DataType::from_str(&var.data_type).ok()?;
        Value::parse(data_type, &var.value).ok()
    }

    /// The kind block `block` in scope `path` builds: its `type`, with a
    /// `$name` reference resolved through a visible string variable.
    /// Falls back to the text as written if it can't be resolved.
    pub fn resolved_kind(&self, path: &[usize], block: &BlockSpec) -> String {
        match block.kind.strip_prefix('$') {
            Some(name) => match self.variable_value(path, name) {
                Some(Value::String(kind)) => kind,
                _ => block.kind.clone(),
            },
            None => block.kind.clone(),
        }
    }

    /// Whether block `block` in scope `path` is built, from its
    /// `enabled` condition and the variables visible there.
    pub fn block_enabled(&self, path: &[usize], block: &BlockSpec) -> Result<bool, String> {
        self.condition(path, block.enabled.as_ref())
    }

    /// Evaluates an optional `enabled` condition; none means enabled.
    pub fn condition(&self, path: &[usize], cond: Option<&Condition>) -> Result<bool, String> {
        match cond {
            Some(cond) => cond.evaluate(|name| self.variable_value(path, name)),
            None => Ok(true),
        }
    }

    /// Adds a new scope definition inside scope `path`, with one entry
    /// and one exit, and returns its path.
    pub fn add_scope(&mut self, path: &[usize]) -> ScopePath {
        self.checkpoint();
        let taken: Vec<String> = self
            .visible_scopes(path)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let id = unique_id("scope", |c| taken.iter().any(|t| t == c));
        let mut scope = empty_scope(&id);
        for (block_id, kind) in [("in", spec::ENTRY_KIND), ("out", spec::EXIT_KIND)] {
            scope.blocks.push(BlockSpec {
                id: block_id.to_string(),
                kind: kind.to_string(),
                params: Params::new(),
                settings: Settings::default(),
                enabled: None,
            });
        }
        let parent = self.scope_mut(path);
        parent.scopes.push(scope);
        let mut child = path.to_vec();
        child.push(parent.scopes.len() - 1);
        self.layout_missing(&child);
        child
    }

    /// Removes the scope definition at `path` (never the root).
    /// `scope_ref`s to it are left in place and show up as problems.
    pub fn remove_scope(&mut self, path: &[usize]) {
        let Some((&last, parent)) = path.split_last() else {
            return;
        };
        self.checkpoint();
        let prefix = self.scope_key(path);
        self.layout.remove_prefix(&prefix);
        self.scope_mut(parent).scopes.remove(last);
    }

    /// Renames the scope definition at `path`, updating every
    /// `scope_ref` that resolves to it.
    pub fn rename_scope(&mut self, path: &[usize], new_id: &str) -> Result<(), String> {
        let new_id = new_id.trim();
        validate_id(new_id)?;
        let Some((_, parent)) = path.split_last() else {
            self.checkpoint();
            let old_key = self.scope_key(path);
            self.spec.scope.id = new_id.to_string();
            self.layout.rename_prefix(&old_key, new_id);
            return Ok(());
        };
        let old_id = self.scope(path).id.clone();
        if old_id == new_id {
            return Ok(());
        }
        if self.scope(parent).scopes.iter().any(|s| s.id == new_id) {
            return Err(format!("a scope named '{new_id}' already exists here"));
        }
        self.checkpoint();
        let referrers = self.scope_refs_to(path);
        let old_key = self.scope_key(path);
        self.scope_mut(path).id = new_id.to_string();
        let new_key = self.scope_key(path);
        self.layout.rename_prefix(&old_key, &new_key);
        for (scope_path, block_id) in referrers {
            if let Some(block) = self.block_mut(&scope_path, &block_id) {
                block
                    .params
                    .set(spec::SCOPE_PARAM, ParamValue::Scalar(new_id.to_string()));
            }
        }
        Ok(())
    }

    /// Every `scope_ref` block in the document that resolves to the
    /// definition at `target`, as `(scope path, block id)`.
    pub fn scope_refs_to(&self, target: &[usize]) -> Vec<(ScopePath, String)> {
        let mut out = Vec::new();
        for path in self.all_scope_paths() {
            for block in &self.scope(&path).blocks {
                if block.kind == spec::SCOPE_REF_KIND
                    && let Some(name) = block.params.scalar(spec::SCOPE_PARAM)
                    && self.resolve_scope(&path, name).as_deref() == Some(target)
                {
                    out.push((path.clone(), block.id.clone()));
                }
            }
        }
        out
    }

    /// Every scope's path, root first, depth-first.
    pub fn all_scope_paths(&self) -> Vec<ScopePath> {
        fn walk(scope: &ScopeSpec, path: &mut ScopePath, out: &mut Vec<ScopePath>) {
            out.push(path.clone());
            for (i, child) in scope.scopes.iter().enumerate() {
                path.push(i);
                walk(child, path, out);
                path.pop();
            }
        }
        let mut out = Vec::new();
        walk(&self.spec.scope, &mut Vec::new(), &mut out);
        out
    }

    // --- Blocks -------------------------------------------------------

    pub fn block(&self, path: &[usize], id: &str) -> Option<&BlockSpec> {
        self.scope(path).blocks.iter().find(|b| b.id == id)
    }

    pub fn block_mut(&mut self, path: &[usize], id: &str) -> Option<&mut BlockSpec> {
        self.scope_mut(path).blocks.iter_mut().find(|b| b.id == id)
    }

    /// Adds a block of `kind` (a catalog kind or a structural kind) to
    /// scope `path` at canvas position `pos`, and returns its id.
    /// Required params start at the catalog's suggested values.
    pub fn add_block(&mut self, path: &[usize], kind: &str, pos: [f32; 2]) -> String {
        self.checkpoint();
        let mut params = Params::new();
        if let Some(descriptor) = catalog::find(kind) {
            for p in descriptor.params().iter().filter(|p| p.is_required()) {
                let value = if p.data_type().is_list() {
                    ParamValue::List(ParamValue::Scalar(p.default().to_string()).to_list())
                } else {
                    ParamValue::Scalar(p.default().to_string())
                };
                params.set(p.name(), value);
            }
        } else if kind == spec::SCOPE_REF_KIND
            && let Some((first, _)) = self
                .visible_scopes(path)
                .into_iter()
                // Not this scope or one enclosing it: that would be a cycle.
                .find(|(_, p)| !path.starts_with(p))
        {
            params.set(spec::SCOPE_PARAM, ParamValue::Scalar(first));
        }

        let base = match kind {
            k if k == spec::ENTRY_KIND => "in",
            k if k == spec::EXIT_KIND => "out",
            k => k,
        };
        let scope = self.scope(path);
        let id = unique_id(base, |c| scope.blocks.iter().any(|b| b.id == c));
        self.scope_mut(path).blocks.push(BlockSpec {
            id: id.clone(),
            kind: kind.to_string(),
            params,
            settings: Settings::default(),
            enabled: None,
        });
        let key = self.scope_key(path);
        self.layout.set(&key, &id, pos);
        id
    }

    /// Removes a block and every connection to or from it.
    pub fn remove_block(&mut self, path: &[usize], id: &str) {
        self.checkpoint();
        let scope = self.scope_mut(path);
        scope.blocks.retain(|b| b.id != id);
        scope
            .connections
            .retain(|c| c.from_block != id && c.to_block != id);
        scope
            .message_connections
            .retain(|c| c.from_block != id && c.to_block != id);
        scope.listen.retain(|l| l.block != id);
        let key = self.scope_key(path);
        self.layout.remove(&key, id);
    }

    /// Copies a block (params and settings) under a new id, offset from
    /// the original, and returns the new id.
    pub fn duplicate_block(&mut self, path: &[usize], id: &str) -> Option<String> {
        let original = self.block(path, id)?.clone();
        self.checkpoint();
        let scope = self.scope(path);
        let new_id = unique_id(&original.id, |c| scope.blocks.iter().any(|b| b.id == c));
        let key = self.scope_key(path);
        let pos = self.layout.get(&key, id).unwrap_or([0.0, 0.0]);
        self.scope_mut(path).blocks.push(BlockSpec {
            id: new_id.clone(),
            ..original
        });
        self.layout
            .set(&key, &new_id, [pos[0] + 30.0, pos[1] + 30.0]);
        Some(new_id)
    }

    /// Renames a block, updating its connections and position.
    pub fn rename_block(&mut self, path: &[usize], old: &str, new: &str) -> Result<(), String> {
        let new = new.trim();
        if old == new {
            return Ok(());
        }
        validate_id(new)?;
        if self.block(path, new).is_some() {
            return Err(format!(
                "a block named '{new}' already exists in this scope"
            ));
        }
        self.checkpoint();
        let scope = self.scope_mut(path);
        for block in scope.blocks.iter_mut().filter(|b| b.id == old) {
            block.id = new.to_string();
        }
        for c in &mut scope.connections {
            rename_in(&mut c.from_block, old, new);
            rename_in(&mut c.to_block, old, new);
        }
        for c in &mut scope.message_connections {
            rename_in(&mut c.from_block, old, new);
            rename_in(&mut c.to_block, old, new);
        }
        for l in &mut scope.listen {
            rename_in(&mut l.block, old, new);
        }
        // Setters that change the block.
        for b in &mut scope.blocks {
            match crate::check::setter_target(&b.kind, b) {
                Some(Ok(Target::Param {
                    block: BlockRef::Name(block),
                    param,
                })) if block == old => {
                    let (name, text) = if b.kind == "param_setter" {
                        ("block", new.to_string())
                    } else {
                        ("target", Target::param(new, param).to_string())
                    };
                    b.params.set(name, ParamValue::Scalar(text));
                }
                _ => {}
            }
        }
        let key = self.scope_key(path);
        self.layout.rename(&key, old, new);
        Ok(())
    }

    // --- Connections --------------------------------------------------

    /// Every connection in scope `path`, data first.
    pub fn wires(&self, path: &[usize]) -> Vec<Wire> {
        let scope = self.scope(path);
        let data = scope.connections.iter().map(|c| Wire {
            flow: Flow::Direct,
            from: Endpoint::new(&c.from_block, c.from_port),
            to: Endpoint::new(&c.to_block, c.to_port),
        });
        let msgs = scope.message_connections.iter().map(|c| Wire {
            flow: Flow::Indirect,
            from: Endpoint::new(&c.from_block, c.from_port),
            to: Endpoint::new(&c.to_block, c.to_port),
        });
        data.chain(msgs).collect()
    }

    /// Adds a connection after checking it with
    /// [`crate::ports::check_wire`].
    pub fn connect(&mut self, path: &[usize], wire: Wire) -> Result<(), String> {
        crate::ports::check_wire(self, path, &wire)?;
        self.checkpoint();
        let scope = self.scope_mut(path);
        match wire.flow {
            Flow::Direct => scope.connections.push(ConnectionSpec {
                from_block: wire.from.block,
                from_port: wire.from.port,
                to_block: wire.to.block,
                to_port: wire.to.port,
                enabled: None,
            }),
            Flow::Indirect => scope.message_connections.push(MessageConnectionSpec {
                from_block: wire.from.block,
                from_port: wire.from.port,
                to_block: wire.to.block,
                to_port: wire.to.port,
                enabled: None,
            }),
        }
        Ok(())
    }

    pub fn disconnect(&mut self, path: &[usize], wire: &Wire) {
        self.checkpoint();
        let scope = self.scope_mut(path);
        let matches = |fb: &str, fp: usize, tb: &str, tp: usize| {
            fb == wire.from.block
                && fp == wire.from.port
                && tb == wire.to.block
                && tp == wire.to.port
        };
        match wire.flow {
            Flow::Direct => scope
                .connections
                .retain(|c| !matches(&c.from_block, c.from_port, &c.to_block, c.to_port)),
            Flow::Indirect => scope
                .message_connections
                .retain(|c| !matches(&c.from_block, c.from_port, &c.to_block, c.to_port)),
        }
    }

    // --- Variables ----------------------------------------------------

    /// Adds an `f32` variable to scope `path` and returns its id.
    pub fn add_variable(&mut self, path: &[usize]) -> String {
        self.checkpoint();
        let scope = self.scope(path);
        let id = unique_id("var", |c| scope.variables.iter().any(|v| v.id == c));
        self.scope_mut(path).variables.push(VariableSpec {
            id: id.clone(),
            data_type: "f32".to_string(),
            value: "0.0".to_string(),
            ..VariableSpec::default()
        });
        id
    }

    pub fn remove_variable(&mut self, path: &[usize], index: usize) {
        self.checkpoint();
        self.scope_mut(path).variables.remove(index);
    }

    /// Renames a variable, rewriting `$old` param references in its scope
    /// and every scope nested in it.
    pub fn rename_variable(
        &mut self,
        path: &[usize],
        index: usize,
        new: &str,
    ) -> Result<(), String> {
        let new = new.trim();
        validate_id(new)?;
        let old = self.scope(path).variables[index].id.clone();
        if old == new {
            return Ok(());
        }
        if self.scope(path).variables.iter().any(|v| v.id == new) {
            return Err(format!(
                "a variable named '{new}' already exists in this scope"
            ));
        }
        self.checkpoint();
        self.scope_mut(path).variables[index].id = new.to_string();
        let (old_ref, new_ref) = (format!("${old}"), format!("${new}"));
        for scope_path in self.all_scope_paths() {
            if !scope_path.starts_with(path) {
                continue;
            }
            for block in &mut self.scope_mut(&scope_path).blocks {
                let names: Vec<String> = block
                    .params
                    .iter()
                    .filter(|(_, v)| v.as_scalar() == Some(old_ref.as_str()))
                    .map(|(k, _)| k.to_string())
                    .collect();
                for name in names {
                    block.params.set(name, ParamValue::Scalar(new_ref.clone()));
                }
                if block.kind == old_ref {
                    block.kind = new_ref.clone();
                }
                if let Some(Ok(Target::Variable(name))) =
                    crate::check::setter_target(&block.kind, block)
                    && name == old
                {
                    let param = if block.kind == "setter" {
                        "target"
                    } else {
                        "variable"
                    };
                    block.params.set(param, ParamValue::Scalar(new.to_string()));
                }
                rename_in_condition(&mut block.enabled, &old_ref, &new_ref);
            }
            let scope = self.scope_mut(&scope_path);
            for c in &mut scope.connections {
                rename_in_condition(&mut c.enabled, &old_ref, &new_ref);
            }
            for c in &mut scope.message_connections {
                rename_in_condition(&mut c.enabled, &old_ref, &new_ref);
            }
            for l in &mut scope.listen {
                rename_in_condition(&mut l.enabled, &old_ref, &new_ref);
            }
        }
        Ok(())
    }

    // --- Layout -------------------------------------------------------

    /// Re-lays out every block in scope `path`.
    pub fn auto_layout(&mut self, path: &[usize]) {
        self.checkpoint();
        let key = self.scope_key(path);
        self.layout.clear_scope(&key);
        self.layout_missing(path);
    }

    /// Gives every block in scope `path` that has no position one.
    pub fn layout_missing(&mut self, path: &[usize]) {
        let key = self.scope_key(path);
        let positions = crate::layout::auto_positions(self.scope(path));
        for (id, pos) in positions {
            if self.layout.get(&key, &id).is_none() {
                self.layout.set(&key, &id, pos);
            }
        }
    }

    fn layout_missing_everywhere(&mut self) {
        for path in self.all_scope_paths() {
            self.layout_missing(&path);
        }
    }
}

fn rename_in(field: &mut String, old: &str, new: &str) {
    if field == old {
        *field = new.to_string();
    }
}

/// Block, scope, and variable ids end up in dotted paths and `$name`
/// references, so they can't be empty or contain `.`, `$`, or spaces.
/// Rewrites a `$old` or `!$old` condition to use `new_ref` instead.
fn rename_in_condition(cond: &mut Option<Condition>, old_ref: &str, new_ref: &str) {
    let Some(c) = cond else { return };
    let text = c.0.trim();
    let (negate, rest) = match text.strip_prefix('!') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, text),
    };
    if rest == old_ref {
        c.0 = format!("{}{new_ref}", if negate { "!" } else { "" });
    }
}

pub fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("id can't be empty".to_string());
    }
    if let Some(c) = id
        .chars()
        .find(|c| matches!(c, '.' | '$' | '/') || c.is_whitespace())
    {
        return Err(format!("id can't contain {c:?}"));
    }
    Ok(())
}

/// `base`, or `base_2`, `base_3`, … — the first that isn't `taken`.
pub fn unique_id(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}_{n}"))
        .find(|c| !taken(c))
        .expect("some suffix is free")
}

fn empty_scope(id: &str) -> ScopeSpec {
    ScopeSpec {
        id: id.to_string(),
        settings: Settings::default(),
        channels: Default::default(),
        variables: Vec::new(),
        blocks: Vec::new(),
        connections: Vec::new(),
        message_connections: Vec::new(),
        listen: Vec::new(),
        flows: Vec::new(),
        scopes: Vec::new(),
    }
}
