//! Node positions. They're kept out of the spec itself, in a sidecar
//! file next to it (`pipeline.json` → `pipeline.layout.json`), so specs
//! stay clean and any tool can still read them.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use aether::spec::ScopeSpec;
use serde::{Deserialize, Serialize};

/// Canvas positions by scope key (see
/// [`crate::document::Document::scope_key`]) and then block id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    scopes: BTreeMap<String, BTreeMap<String, [f32; 2]>>,
}

impl Layout {
    pub fn get(&self, scope: &str, block: &str) -> Option<[f32; 2]> {
        self.scopes.get(scope)?.get(block).copied()
    }

    pub fn set(&mut self, scope: &str, block: &str, pos: [f32; 2]) {
        self.scopes
            .entry(scope.to_string())
            .or_default()
            .insert(block.to_string(), pos);
    }

    pub fn remove(&mut self, scope: &str, block: &str) {
        if let Some(s) = self.scopes.get_mut(scope) {
            s.remove(block);
        }
    }

    pub fn rename(&mut self, scope: &str, old: &str, new: &str) {
        if let Some(s) = self.scopes.get_mut(scope)
            && let Some(pos) = s.remove(old)
        {
            s.insert(new.to_string(), pos);
        }
    }

    pub fn clear_scope(&mut self, scope: &str) {
        self.scopes.remove(scope);
    }

    /// Removes `prefix` and every scope nested under it.
    pub fn remove_prefix(&mut self, prefix: &str) {
        self.scopes.retain(|k, _| !is_under(k, prefix));
    }

    /// Moves `old` and every scope nested under it to `new`.
    pub fn rename_prefix(&mut self, old: &str, new: &str) {
        let moved: Vec<_> = self
            .scopes
            .keys()
            .filter(|k| is_under(k, old))
            .cloned()
            .collect();
        for key in moved {
            let value = self.scopes.remove(&key).unwrap();
            self.scopes
                .insert(format!("{new}{}", &key[old.len()..]), value);
        }
    }

    /// The sidecar path for spec file `spec_path`.
    pub fn sidecar_path(spec_path: &Path) -> PathBuf {
        let stem = spec_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        spec_path.with_file_name(format!("{stem}.layout.json"))
    }

    /// Loads the sidecar for `spec_path`, if there is a readable one.
    pub fn load_sidecar(spec_path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(Self::sidecar_path(spec_path)).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save_sidecar(&self, spec_path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let path = Self::sidecar_path(spec_path);
        std::fs::write(&path, text).map_err(|e| format!("writing {}: {e}", path.display()))
    }
}

fn is_under(key: &str, prefix: &str) -> bool {
    key == prefix || key.starts_with(&format!("{prefix}/"))
}

/// Horizontal and vertical distance between laid-out nodes.
pub const COLUMN_WIDTH: f32 = 260.0;
pub const ROW_HEIGHT: f32 = 130.0;

/// Left-to-right positions for every block in `scope`. Each block goes
/// one column to the right of the furthest block feeding it, so data
/// flows left to right. Within a column, blocks keep their spec order.
pub fn auto_positions(scope: &ScopeSpec) -> Vec<(String, [f32; 2])> {
    let ids: Vec<&str> = scope.blocks.iter().map(|b| b.id.as_str()).collect();
    let index: HashMap<&str, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let edges: Vec<(usize, usize)> = scope
        .connections
        .iter()
        .map(|c| (c.from_block.as_str(), c.to_block.as_str()))
        .chain(
            scope
                .message_connections
                .iter()
                .map(|c| (c.from_block.as_str(), c.to_block.as_str())),
        )
        .filter_map(|(a, b)| Some((*index.get(a)?, *index.get(b)?)))
        .filter(|(a, b)| a != b)
        .collect();

    // Longest-path layering, capped at the node count so a cycle can't
    // loop forever.
    let mut column = vec![0usize; ids.len()];
    for _ in 0..ids.len() {
        let mut changed = false;
        for &(a, b) in &edges {
            if column[b] < column[a] + 1 && column[a] + 1 < ids.len() {
                column[b] = column[a] + 1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut rows: HashMap<usize, usize> = HashMap::new();
    ids.iter()
        .enumerate()
        .map(|(i, id)| {
            let row = rows.entry(column[i]).or_default();
            let pos = [column[i] as f32 * COLUMN_WIDTH, *row as f32 * ROW_HEIGHT];
            *row += 1;
            (id.to_string(), pos)
        })
        .collect()
}
