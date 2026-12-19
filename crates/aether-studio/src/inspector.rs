//! The side panel for editing whatever is selected: a block's id,
//! params, and settings (generated from its catalog entry), a
//! connection, or (with nothing selected) the scope and spec header.

use std::collections::HashMap;
use std::str::FromStr;

use aether::BlockReport;
use aether::catalog::ParamDescriptor;
use aether::spec::{self, Condition, ParamValue, VariableOverrideSpec, VariableSpec};
use aether::variable::{Access, DataType, Value};
use eframe::egui::{self, Color32, Id, RichText, TextEdit, Ui, vec2};

use crate::canvas::{Selection, paint_sparkline};
use crate::check::{Problem, Severity, problems_for};
use crate::document::{Channel, Document, ScopePath};
use crate::ports::{NodeKind, node_ports};

const ERROR: Color32 = Color32::from_rgb(230, 90, 90);
const WARNING: Color32 = Color32::from_rgb(220, 180, 60);

/// A single-line text field that edits a copy and only reports a new
/// value when the user presses Enter or leaves the field. Used for ids,
/// where every keystroke can't be applied (renames must stay unique).
fn committed_text(ui: &mut Ui, id: Id, current: &str, width: f32) -> Option<String> {
    let mut buf = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| current.to_string());
    let height = ui.spacing().interact_size.y;
    let resp = ui.add_sized(
        vec2(width, height),
        TextEdit::singleline(&mut buf).id(id.with("edit")),
    );
    if resp.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, buf.clone()));
        return None;
    }
    ui.data_mut(|d| d.remove::<String>(id));
    (resp.lost_focus() && buf != current).then_some(buf)
}

/// A text field that edits `text` live, recording an undo checkpoint
/// when editing starts. Returns whether it changed.
fn live_text(ui: &mut Ui, doc: &mut Document, text: &mut String, width: f32, hint: &str) -> bool {
    let height = ui.spacing().interact_size.y;
    let resp = ui.add_sized(
        vec2(width, height),
        TextEdit::singleline(text).hint_text(hint),
    );
    if resp.gained_focus() {
        doc.checkpoint();
    }
    resp.changed()
}

fn problem_list(ui: &mut Ui, problems: &[&Problem]) {
    for p in problems {
        let (icon, color) = match p.severity {
            Severity::Error => ("Error:", ERROR),
            Severity::Warning => ("Warning:", WARNING),
        };
        ui.label(RichText::new(format!("{icon} {}", p.message)).color(color));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    doc: &mut Document,
    path: &ScopePath,
    selection: &mut Selection,
    problems: &[Problem],
    reports: &HashMap<String, BlockReport>,
    status: &mut Option<(String, bool)>,
) {
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| match selection.clone() {
            Selection::Block(id) if doc.block(path, &id).is_some() => {
                block_inspector(ui, doc, path, &id, selection, problems, reports, status);
            }
            Selection::Wire(wire) => {
                ui.heading(match wire.channel {
                    Channel::Data => "Connection",
                    Channel::Message => "Message connection",
                });
                ui.label(format!(
                    "from {} output {}",
                    wire.from.block, wire.from.port
                ));
                ui.label(format!("to {} input {}", wire.to.block, wire.to.port));
                ui.add_space(8.0);
                if ui.button("Delete connection").clicked() {
                    doc.disconnect(path, &wire);
                    *selection = Selection::None;
                }
            }
            _ => scope_inspector(ui, doc, path, problems, status),
        });
}

#[allow(clippy::too_many_arguments)]
fn block_inspector(
    ui: &mut Ui,
    doc: &mut Document,
    path: &ScopePath,
    id: &str,
    selection: &mut Selection,
    problems: &[Problem],
    reports: &HashMap<String, BlockReport>,
    status: &mut Option<(String, bool)>,
) {
    let block = doc.block(path, id).unwrap().clone();
    let kind = NodeKind::resolve(doc, path, &block);

    ui.horizontal(|ui| {
        ui.heading(&block.kind);
        if block.kind.starts_with('$') {
            ui.heading(format!("→ {}", doc.resolved_kind(path, &block)));
        }
    });
    match kind {
        NodeKind::Catalog(d) => {
            ui.label(RichText::new(d.summary()).italics());
        }
        NodeKind::Unknown => {
            ui.colored_label(ERROR, "This block type isn't in the catalog.");
        }
        _ => {
            if let Some(s) = aether::catalog::STRUCTURAL_KINDS
                .iter()
                .find(|s| s.kind == block.kind)
            {
                ui.label(RichText::new(s.summary).italics());
            }
        }
    }
    ui.add_space(6.0);

    egui::Grid::new("block_header")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("id");
            if let Some(new) = committed_text(ui, Id::unique(("rename", path, id)), id, 160.0) {
                match doc.rename_block(path, id, &new) {
                    Ok(()) => *selection = Selection::Block(new.trim().to_string()),
                    Err(e) => *status = Some((e, true)),
                }
            }
            ui.end_row();
            if !matches!(kind, NodeKind::Entry | NodeKind::Exit) {
                ui.label("enabled").on_hover_text(
                    "true, false, $name or !$name (a bool variable); empty means always",
                );
                let mut text = block
                    .enabled
                    .as_ref()
                    .map(|c| c.0.clone())
                    .unwrap_or_default();
                if live_text(ui, doc, &mut text, 160.0, "always")
                    && let Some(b) = doc.block_mut(path, id)
                {
                    b.enabled = (!text.trim().is_empty()).then_some(Condition(text));
                }
                ui.end_row();
            }
        });
    // The block may have just been renamed.
    let Selection::Block(id) = selection.clone() else {
        return;
    };
    let id = id.as_str();

    let own = problems_for(problems, path, id);
    if !own.is_empty() {
        ui.add_space(4.0);
        problem_list(ui, &own);
    }

    match kind {
        NodeKind::Catalog(d) => {
            if !d.params().is_empty() {
                ui.add_space(8.0);
                ui.strong("Parameters");
                let vars = doc.visible_variables(path);
                for param in d.params() {
                    param_editor(ui, doc, path, id, param, &vars);
                }
            }
            // Params the kind doesn't declare (e.g. from a hand-edited
            // file): show them so they can be removed.
            let stray: Vec<String> = doc
                .block(path, id)
                .unwrap()
                .params
                .iter()
                .filter(|(n, _)| d.param_named(n).is_none())
                .map(|(n, _)| n.to_string())
                .collect();
            for name in stray {
                ui.horizontal(|ui| {
                    ui.colored_label(ERROR, format!("unknown param '{name}'"));
                    if ui.small_button("remove").clicked() {
                        doc.checkpoint();
                        doc.block_mut(path, id).unwrap().params.remove(&name);
                    }
                });
            }
            if !d.message_inputs().is_empty() {
                ui.add_space(8.0);
                ui.strong("Settings");
                message_buffer_editor(ui, doc, path, Some(id));
            }
        }
        NodeKind::ScopeRef => scope_ref_editor(ui, doc, path, id),
        _ => {}
    }

    // Ports.
    let block = doc.block(path, id).unwrap().clone();
    let ports = node_ports(doc, path, &block);
    ui.add_space(8.0);
    egui::CollapsingHeader::new("Ports")
        .default_open(false)
        .show(ui, |ui| {
            for (title, list) in [
                ("in", &ports.inputs),
                ("out", &ports.outputs),
                ("msg in", &ports.message_inputs),
                ("msg out", &ports.message_outputs),
            ] {
                for (i, p) in list.iter().enumerate() {
                    let label = p
                        .label
                        .as_deref()
                        .map(|l| format!(" ({l})"))
                        .unwrap_or_default();
                    ui.label(format!("{title} {i}{label}: {}", p.short_type()));
                }
            }
        });

    if path.is_empty()
        && let Some(report) = reports.get(id)
    {
        ui.add_space(8.0);
        ui.strong("Last run");
        ui.label(&report.summary);
        if !report.series.is_empty() {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 90.0), egui::Sense::hover());
            paint_sparkline(
                ui.painter(),
                rect,
                &report.series,
                ui.visuals().faint_bg_color,
            );
            let (lo, hi) = report
                .series
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| {
                    (a.min(v), b.max(v))
                });
            ui.label(RichText::new(format!("min {lo:.4}   max {hi:.4}")).small());
        }
    }

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        if ui.button("Duplicate").clicked()
            && let Some(new_id) = doc.duplicate_block(path, id)
        {
            *selection = Selection::Block(new_id);
        }
        if ui.button("Delete").clicked() {
            doc.remove_block(path, id);
            *selection = Selection::None;
        }
    });
}

fn param_editor(
    ui: &mut Ui,
    doc: &mut Document,
    path: &ScopePath,
    id: &str,
    param: &ParamDescriptor,
    vars: &[aether::spec::VariableSpec],
) {
    let name = param.name();
    let kind = param.data_type();
    let current = doc.block(path, id).unwrap().params.get(name).cloned();
    let mut text = current
        .as_ref()
        .map(ParamValue::to_string)
        .unwrap_or_default();

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let mut title = RichText::new(name).strong();
        if param.is_required() {
            title = title.color(ui.visuals().strong_text_color());
        }
        ui.label(title).on_hover_text(param.doc());
        ui.label(RichText::new(kind.name()).small().weak());
        let limits = param.constraint_text();
        if !limits.is_empty() {
            ui.label(RichText::new(limits).small().weak());
        }
        if param.is_required() {
            ui.label(RichText::new("required").small().weak());
        }
    });

    let hint = if param.is_required() {
        format!("e.g. {}", param.default())
    } else {
        format!("default: {}", param.default())
    };
    let mut changed = false;
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 34.0).max(60.0);
        if kind == DataType::Bool && !text.starts_with('$') {
            let mut on = text.trim() == "true";
            if ui.checkbox(&mut on, "").changed() {
                doc.checkpoint();
                text = on.to_string();
                changed = true;
            }
        } else {
            changed |= live_text(ui, doc, &mut text, width, &hint);
        }
        // Variables of the right type.
        {
            let usable: Vec<&aether::spec::VariableSpec> = vars
                .iter()
                .filter(|v| DataType::from_str(&v.data_type).is_ok_and(|t| kind.accepts(t)))
                .collect();
            ui.add_enabled_ui(!usable.is_empty(), |ui| {
                ui.menu_button("$", |ui| {
                    for v in usable {
                        if ui.button(format!("${} = {}", v.id, v.value)).clicked() {
                            doc.checkpoint();
                            text = format!("${}", v.id);
                            changed = true;
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text(format!("Use a {} variable", kind.name()));
            });
        }
        if kind == DataType::Path
            && ui.button("…").on_hover_text("Browse").clicked()
            && let Some(file) = rfd::FileDialog::new().pick_file()
        {
            doc.checkpoint();
            text = file.to_string_lossy().into_owned();
            changed = true;
        }
    });

    if changed {
        let params = &mut doc.block_mut(path, id).unwrap().params;
        if text.trim().is_empty() && !param.is_required() {
            params.remove(name);
        } else if kind.is_list() && !text.starts_with('$') {
            params.set(
                name,
                ParamValue::List(ParamValue::Scalar(text.clone()).to_list()),
            );
        } else {
            params.set(name, ParamValue::Scalar(text.clone()));
        }
    }

    // Inline feedback.
    let feedback = if text.is_empty() {
        param.is_required().then(|| "required".to_string())
    } else if let Some(v) = text.strip_prefix('$') {
        match vars.iter().find(|var| var.id == v) {
            Some(var) => {
                ui.label(
                    RichText::new(format!("= {} ({})", var.value, var.data_type))
                        .small()
                        .weak(),
                );
                None
            }
            None => Some(format!("no visible variable '{v}'")),
        }
    } else {
        param.validate_literal(&text).err()
    };
    if let Some(msg) = feedback {
        ui.label(RichText::new(msg).small().color(ERROR));
    }
}

fn message_buffer_editor(ui: &mut Ui, doc: &mut Document, path: &ScopePath, block: Option<&str>) {
    let current = match block {
        Some(id) => doc.block(path, id).unwrap().settings.message_buffer,
        None => doc.scope(path).settings.message_buffer,
    };
    ui.horizontal(|ui| {
        let mut bounded = current.is_some();
        let label = if block.is_some() {
            "cap inbox"
        } else {
            "cap message inboxes"
        };
        let mut value = current.unwrap_or(16);
        let toggled = ui
            .checkbox(&mut bounded, label)
            .on_hover_text(
                "message_buffer: keep at most this many waiting messages, dropping the oldest",
            )
            .changed();
        let dragged = bounded
            && ui
                .add(egui::DragValue::new(&mut value).range(1..=1_000_000))
                .changed();
        if toggled || dragged {
            if toggled {
                doc.checkpoint();
            }
            let new = bounded.then_some(value);
            match block {
                Some(id) => doc.block_mut(path, id).unwrap().settings.message_buffer = new,
                None => doc.scope_mut(path).settings.message_buffer = new,
            }
        }
    });
}

fn scope_ref_editor(ui: &mut Ui, doc: &mut Document, path: &ScopePath, id: &str) {
    ui.add_space(8.0);
    ui.strong("Scope");
    let current = doc
        .block(path, id)
        .unwrap()
        .params
        .scalar(spec::SCOPE_PARAM)
        .unwrap_or("")
        .to_string();
    let choices: Vec<(String, ScopePath)> = doc
        .visible_scopes(path)
        .into_iter()
        .filter(|(_, p)| !path.starts_with(p))
        .collect();
    egui::ComboBox::from_id_salt(("scope_ref", path, id))
        .selected_text(if current.is_empty() {
            "(choose)"
        } else {
            &current
        })
        .show_ui(ui, |ui| {
            // A string variable picks the definition when the spec loads.
            let vars = doc
                .visible_variables(path)
                .into_iter()
                .filter(|v| v.data_type == DataType::String.name())
                .map(|v| format!("${}", v.id));
            let names: Vec<String> = choices.iter().map(|(n, _)| n.clone()).chain(vars).collect();
            for name in &names {
                if ui.selectable_label(*name == current, name).clicked() && *name != current {
                    doc.checkpoint();
                    doc.block_mut(path, id)
                        .unwrap()
                        .params
                        .set(spec::SCOPE_PARAM, ParamValue::Scalar(name.clone()));
                }
            }
        });

    let Some(target) = doc.resolve_scope(path, &current) else {
        return;
    };
    let target_vars = doc.scope(&target).variables.clone();
    if target_vars.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.strong("Variable overrides");
    for var in target_vars {
        let existing = doc
            .block(path, id)
            .unwrap()
            .params
            .variable_overrides
            .iter()
            .position(|o| o.id == var.id);
        ui.horizontal(|ui| {
            let mut on = existing.is_some();
            if ui
                .checkbox(&mut on, &var.id)
                .on_hover_text(format!("{} — default {}", var.data_type, var.value))
                .changed()
            {
                doc.checkpoint();
                let overrides = &mut doc.block_mut(path, id).unwrap().params.variable_overrides;
                if on {
                    overrides.push(VariableOverrideSpec {
                        id: var.id.clone(),
                        value: var.value.clone(),
                    });
                } else {
                    overrides.retain(|o| o.id != var.id);
                }
            }
            if let Some(i) = existing {
                let mut value = doc.block(path, id).unwrap().params.variable_overrides[i]
                    .value
                    .clone();
                if live_text(ui, doc, &mut value, 100.0, &var.value) {
                    doc.block_mut(path, id).unwrap().params.variable_overrides[i].value =
                        value.clone();
                }
                if let Ok(t) = DataType::from_str(&var.data_type)
                    && Value::parse(t, &value).is_err()
                {
                    ui.colored_label(ERROR, "invalid")
                        .on_hover_text(format!("not a valid {}", t.name()));
                }
            }
        });
    }
}

fn scope_inspector(
    ui: &mut Ui,
    doc: &mut Document,
    path: &ScopePath,
    problems: &[Problem],
    status: &mut Option<(String, bool)>,
) {
    if path.is_empty() {
        ui.heading("Flowgraph");
        header_fields(ui, doc);
    }

    ui.add_space(8.0);
    ui.heading(if path.is_empty() {
        "Root scope"
    } else {
        "Scope definition"
    });
    egui::Grid::new("scope_header")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("id");
            let current = doc.scope(path).id.clone();
            if let Some(new) =
                committed_text(ui, Id::unique(("rename_scope", path)), &current, 160.0)
                && let Err(e) = doc.rename_scope(path, &new)
            {
                *status = Some((e, true));
            }
            ui.end_row();
        });
    if !path.is_empty() {
        let refs = doc.scope_refs_to(path).len();
        ui.label(
            RichText::new(format!("used by {refs} scope_ref block(s)"))
                .small()
                .weak(),
        );
    }
    message_buffer_editor(ui, doc, path, None);

    let scope_problems: Vec<&Problem> = problems
        .iter()
        .filter(|p| p.scope == *path && p.block.is_none())
        .collect();
    if !scope_problems.is_empty() {
        ui.add_space(4.0);
        problem_list(ui, &scope_problems);
    }

    // Variables.
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.strong("Variables");
        if ui.small_button("+ add").clicked() {
            doc.add_variable(path);
        }
    });
    let count = doc.scope(path).variables.len();
    let mut remove = None;
    egui::Grid::new(("vars", path.clone()))
        .num_columns(7)
        .striped(true)
        .show(ui, |ui| {
            if count > 0 {
                for h in ["id", "type", "value", "access", "live", "writers", ""] {
                    ui.label(RichText::new(h).small().weak());
                }
                ui.end_row();
            }
            for i in 0..count {
                let var = doc.scope(path).variables[i].clone();
                if let Some(new) =
                    committed_text(ui, Id::unique(("var_id", path, i)), &var.id, 100.0)
                    && let Err(e) = doc.rename_variable(path, i, &new)
                {
                    *status = Some((e, true));
                }
                egui::ComboBox::from_id_salt(("var_type", path, i))
                    .selected_text(&var.data_type)
                    .width(56.0)
                    .show_ui(ui, |ui| {
                        for t in DataType::ALL {
                            if ui
                                .selectable_label(var.data_type == t.name(), t.name())
                                .clicked()
                                && var.data_type != t.name()
                            {
                                doc.checkpoint();
                                doc.scope_mut(path).variables[i].data_type = t.name().to_string();
                            }
                        }
                    });
                let mut value = var.value.clone();
                ui.horizontal(|ui| {
                    if live_text(ui, doc, &mut value, 80.0, "value") {
                        doc.scope_mut(path).variables[i].value = value.clone();
                    }
                    if let Ok(t) = DataType::from_str(&var.data_type)
                        && let Err(e) = Value::parse(t, &value)
                    {
                        ui.colored_label(ERROR, "invalid").on_hover_text(e);
                    }
                });
                let access_label = var.access.clone().unwrap_or_else(|| "default".to_string());
                egui::ComboBox::from_id_salt(("var_access", path, i))
                    .selected_text(access_label)
                    .width(60.0)
                    .show_ui(ui, |ui| {
                        let options = std::iter::once(None)
                            .chain(Access::ALL.iter().map(|a| Some(a.to_string())));
                        for option in options {
                            let label = option.clone().unwrap_or_else(|| "default".to_string());
                            if ui.selectable_label(var.access == option, label).clicked()
                                && var.access != option
                            {
                                doc.checkpoint();
                                doc.scope_mut(path).variables[i].access = option;
                            }
                        }
                    });
                let mut live = var.live;
                if ui
                    .checkbox(&mut live, "")
                    .on_hover_text(
                        "Changeable while the flowgraph runs: every param that uses it must be a live param",
                    )
                    .changed()
                {
                    doc.checkpoint();
                    doc.scope_mut(path).variables[i].live = live;
                }
                if var.live {
                    writers_combo(ui, doc, path, i, &var);
                } else {
                    ui.label(RichText::new("-").weak())
                        .on_hover_text("Only a live variable has writers");
                }
                if ui
                    .small_button("x")
                    .on_hover_text("Remove variable")
                    .clicked()
                {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
    if let Some(i) = remove {
        doc.remove_variable(path, i);
    }
}

/// Who may set live variable `i` while it runs: code and setter blocks
/// (the default), or only one of them.
fn writers_combo(ui: &mut Ui, doc: &mut Document, path: &[usize], i: usize, var: &VariableSpec) {
    let label = |w: &Option<Vec<String>>| match w {
        None => "default".to_string(),
        Some(names) => names.join(", "),
    };
    egui::ComboBox::from_id_salt(("var_writers", path, i))
        .selected_text(label(&var.writers))
        .width(70.0)
        .show_ui(ui, |ui| {
            let options = [
                (None, "Code and setter blocks (external, graph)"),
                (Some(vec!["external".to_string()]), "Only code (external)"),
                (
                    Some(vec!["graph".to_string()]),
                    "Only setter blocks (graph)",
                ),
            ];
            for (option, hover) in options {
                if ui
                    .selectable_label(var.writers == option, label(&option))
                    .on_hover_text(hover)
                    .clicked()
                    && var.writers != option
                {
                    doc.checkpoint();
                    doc.scope_mut(path).variables[i].writers = option;
                }
            }
        })
        .response
        .on_hover_text("Who may set it while the flowgraph runs");
}

fn header_fields(ui: &mut Ui, doc: &mut Document) {
    egui::Grid::new("header_fields")
        .num_columns(2)
        .show(ui, |ui| {
            let mut name = doc.spec.name.clone();
            ui.label("name");
            if live_text(ui, doc, &mut name, 180.0, "required") {
                doc.spec.name = name;
            }
            ui.end_row();
            for (label, which) in [("description", 0), ("author", 1), ("license", 2)] {
                fn field(doc: &mut Document, which: u8) -> &mut Option<String> {
                    match which {
                        0 => &mut doc.spec.description,
                        1 => &mut doc.spec.author,
                        _ => &mut doc.spec.license,
                    }
                }
                let mut text = field(doc, which).clone().unwrap_or_default();
                ui.label(label);
                if live_text(ui, doc, &mut text, 180.0, "optional") {
                    *field(doc, which) = (!text.trim().is_empty()).then_some(text);
                }
                ui.end_row();
            }
            ui.label("version");
            ui.horizontal(|ui| {
                ui.label(&doc.spec.version);
                if doc.spec.version != spec::LIBRARY_VERSION
                    && ui
                        .small_button(format!("set to {}", spec::LIBRARY_VERSION))
                        .clicked()
                {
                    doc.checkpoint();
                    doc.spec.version = spec::LIBRARY_VERSION.to_string();
                }
            });
            ui.end_row();
        });
}
