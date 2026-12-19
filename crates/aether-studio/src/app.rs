//! The application window: menus, the block palette, the canvas, the
//! inspector, and the problems/run panel.

use std::collections::HashMap;
use std::path::PathBuf;

use aether::BlockReport;
use aether::catalog::{self, Category};
use aether::spec;
use eframe::egui::{
    self, Color32, Key, KeyboardShortcut, Modifiers, RichText, TextEdit, Ui, ViewportCommand,
};

use crate::canvas::{self, CanvasEvent, CanvasState, Selection};
use crate::check::{self, Problem, Severity};
use crate::document::{Document, ScopePath};
use crate::inspector;
use crate::runner::{Run, RunOutcome};

/// Something that would throw away unsaved changes, waiting on the user.
#[derive(Debug, Clone)]
enum Pending {
    New,
    Open(Option<PathBuf>),
    Quit,
}

pub struct AetherApp {
    pub doc: Document,
    pub scope: ScopePath,
    pub selection: Selection,
    canvas: HashMap<ScopePath, CanvasState>,
    problems: Vec<Problem>,
    run: Option<Run>,
    last_run: Option<RunOutcome>,
    reports: HashMap<String, BlockReport>,
    status: Option<(String, bool)>,
    palette_filter: String,
    pending: Option<Pending>,
    path_prompt: Option<(bool, String)>,
    show_bottom: bool,
    allow_close: bool,
}

impl AetherApp {
    pub fn new(doc: Document) -> Self {
        let mut app = Self {
            doc,
            scope: Vec::new(),
            selection: Selection::None,
            canvas: HashMap::new(),
            problems: Vec::new(),
            run: None,
            last_run: None,
            reports: HashMap::new(),
            status: None,
            palette_filter: String::new(),
            pending: None,
            path_prompt: None,
            show_bottom: true,
            allow_close: false,
        };
        app.problems = check::check(&app.doc);
        app
    }

    /// Opens `path`, or reports why it couldn't.
    pub fn open_path(&mut self, path: PathBuf) {
        match Document::open(&path) {
            Ok(doc) => {
                self.replace_doc(doc);
                self.status = Some((format!("Opened {}", path.display()), false));
            }
            Err(e) => self.status = Some((format!("Couldn't open {}: {e}", path.display()), true)),
        }
    }

    fn replace_doc(&mut self, doc: Document) {
        self.doc = doc;
        self.scope.clear();
        self.selection = Selection::None;
        self.canvas.clear();
        self.reports.clear();
        self.last_run = None;
    }

    /// Whether a run is in progress.
    pub fn is_running(&self) -> bool {
        self.run.is_some()
    }

    /// Shows the scope at `path` on the canvas.
    pub fn enter_scope(&mut self, path: ScopePath) {
        if self.doc.scope_exists(&path) {
            self.scope = path;
            self.selection = Selection::None;
        }
    }

    fn save(&mut self, ask: bool) {
        let target = match (&self.doc.path, ask) {
            (Some(p), false) => Some(p.clone()),
            _ => rfd::FileDialog::new()
                .add_filter("Flowgraph spec", &["json", "toml", "xml"])
                .set_file_name(format!("{}.json", self.doc.spec.name))
                .save_file(),
        };
        match target {
            Some(path) => self.save_to(path),
            None if ask || self.doc.path.is_none() => {
                self.path_prompt = Some((true, String::new()))
            }
            None => {}
        }
    }

    fn save_to(&mut self, path: PathBuf) {
        match self.doc.save_as(&path) {
            Ok(()) => self.status = Some((format!("Saved {}", path.display()), false)),
            Err(e) => self.status = Some((format!("Couldn't save: {e}"), true)),
        }
    }

    fn request(&mut self, action: Pending) {
        if self.doc.is_dirty() {
            self.pending = Some(action);
        } else {
            self.perform(action);
        }
    }

    fn perform(&mut self, action: Pending) {
        match action {
            Pending::New => self.replace_doc(Document::new()),
            Pending::Open(Some(path)) => self.open_path(path),
            Pending::Open(None) => {
                match rfd::FileDialog::new()
                    .add_filter("Flowgraph spec", &["json", "toml", "xml"])
                    .pick_file()
                {
                    Some(path) => self.open_path(path),
                    None => self.path_prompt = Some((false, String::new())),
                }
            }
            Pending::Quit => self.allow_close = true,
        }
    }

    /// Starts running the document in the background (no-op if a run is
    /// already going).
    pub fn start_run(&mut self) {
        if self.run.is_some() {
            return;
        }
        let dir = self
            .doc
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf());
        self.run = Some(Run::start(self.doc.spec.clone(), dir));
        self.show_bottom = true;
    }

    /// Asks a run in progress to stop (no-op if nothing is running).
    pub fn stop_run(&mut self) {
        if let Some(run) = &self.run {
            run.stop();
        }
    }

    fn delete_selection(&mut self) {
        match std::mem::take(&mut self.selection) {
            Selection::Block(id) => self.doc.remove_block(&self.scope, &id),
            Selection::Wire(w) => self.doc.disconnect(&self.scope, &w),
            Selection::None => {}
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let cmd = |key| KeyboardShortcut::new(Modifiers::COMMAND, key);
        let cmd_shift = |key| KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, key);
        let typing = ctx.egui_wants_keyboard_input();
        let (save_as, save, open, new, redo, undo, stop, run, dup) = ctx.input_mut(|i| {
            (
                i.consume_shortcut(&cmd_shift(Key::S)),
                i.consume_shortcut(&cmd(Key::S)),
                i.consume_shortcut(&cmd(Key::O)),
                i.consume_shortcut(&cmd(Key::N)),
                !typing
                    && (i.consume_shortcut(&cmd_shift(Key::Z)) || i.consume_shortcut(&cmd(Key::Y))),
                !typing && i.consume_shortcut(&cmd(Key::Z)),
                // Before F5, which would also match Shift+F5.
                i.consume_shortcut(&KeyboardShortcut::new(Modifiers::SHIFT, Key::F5)),
                i.consume_shortcut(&cmd(Key::R))
                    || i.consume_shortcut(&KeyboardShortcut::new(Modifiers::NONE, Key::F5)),
                !typing && i.consume_shortcut(&cmd(Key::D)),
            )
        });
        if save_as {
            self.save(true);
        } else if save {
            self.save(false);
        }
        if open {
            self.request(Pending::Open(None));
        }
        if new {
            self.request(Pending::New);
        }
        if undo {
            self.doc.undo();
        }
        if redo {
            self.doc.redo();
        }
        if stop {
            self.stop_run();
        } else if run {
            self.start_run();
        }
        if dup
            && let Selection::Block(id) = self.selection.clone()
            && let Some(new_id) = self.doc.duplicate_block(&self.scope, &id)
        {
            self.selection = Selection::Block(new_id);
        }
        if !typing && ctx.input(|i| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace)) {
            self.delete_selection();
        }
        if !typing && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.selection = Selection::None;
        }
    }

    fn menu_bar(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("New").clicked() {
                    self.request(Pending::New);
                    ui.close();
                }
                if ui.button("Open…").clicked() {
                    self.request(Pending::Open(None));
                    ui.close();
                }
                if ui.button("Open examples/specs…").clicked() {
                    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../aether/examples/specs");
                    if let Some(p) = rfd::FileDialog::new().set_directory(dir).pick_file() {
                        self.request(Pending::Open(Some(p)));
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button("Save").clicked() {
                    self.save(false);
                    ui.close();
                }
                if ui.button("Save as…  (.json / .toml / .xml)").clicked() {
                    self.save(true);
                    ui.close();
                }
                ui.separator();
                if ui.button("Quit").clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                    ui.close();
                }
            });
            ui.menu_button("Edit", |ui| {
                if ui
                    .add_enabled(self.doc.can_undo(), egui::Button::new("Undo"))
                    .clicked()
                {
                    self.doc.undo();
                    ui.close();
                }
                if ui
                    .add_enabled(self.doc.can_redo(), egui::Button::new("Redo"))
                    .clicked()
                {
                    self.doc.redo();
                    ui.close();
                }
                ui.separator();
                let has = self.selection != Selection::None;
                if ui
                    .add_enabled(has, egui::Button::new("Delete selection"))
                    .clicked()
                {
                    self.delete_selection();
                    ui.close();
                }
                ui.menu_button("Add block", |ui| {
                    if let Some(kind) = canvas::add_block_menu(ui, &self.doc, &self.scope) {
                        self.add_at_view_center(&kind);
                    }
                });
            });
            ui.menu_button("View", |ui| {
                if ui.button("Fit to window").clicked() {
                    self.canvas
                        .entry(self.scope.clone())
                        .or_default()
                        .fit_requested = true;
                    ui.close();
                }
                if ui.button("Auto-arrange this scope").clicked() {
                    self.doc.auto_layout(&self.scope);
                    self.canvas
                        .entry(self.scope.clone())
                        .or_default()
                        .fit_requested = true;
                    ui.close();
                }
                ui.checkbox(&mut self.show_bottom, "Problems and run panel");
            });
            ui.menu_button("Run", |ui| {
                if ui
                    .add_enabled(self.run.is_none(), egui::Button::new("Run  (F5)"))
                    .clicked()
                {
                    self.start_run();
                    ui.close();
                }
                if ui
                    .add_enabled(self.run.is_some(), egui::Button::new("Stop  (Shift+F5)"))
                    .clicked()
                {
                    self.stop_run();
                    ui.close();
                }
                if ui
                    .button("Copy catalog JSON")
                    .on_hover_text("Every block kind this build of aether knows, as JSON")
                    .clicked()
                {
                    ui.ctx().copy_text(catalog::to_json());
                    self.status = Some(("Copied the block catalog to the clipboard".into(), false));
                    ui.close();
                }
            });
        });
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (i, (id, path)) in self.doc.breadcrumb(&self.scope).into_iter().enumerate() {
                if i > 0 {
                    ui.label("›");
                }
                let current = path == self.scope;
                if ui
                    .selectable_label(current, RichText::new(id).strong())
                    .clicked()
                    && !current
                {
                    self.enter_scope(path);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                match &self.run {
                    Some(run) => {
                        let stopping = run.stopping();
                        let label = if stopping { "Stopping…" } else { "Stop" };
                        if ui
                            .add_enabled(!stopping, egui::Button::new(label))
                            .on_hover_text("Stop the run after the current round (Shift+F5)")
                            .clicked()
                        {
                            self.stop_run();
                        }
                    }
                    None => {
                        if ui
                            .button("Run")
                            .on_hover_text(
                                "Build with the aether loader and run to completion (F5)",
                            )
                            .clicked()
                        {
                            self.start_run();
                        }
                    }
                }
                let errors = self
                    .problems
                    .iter()
                    .filter(|p| p.severity == Severity::Error)
                    .count();
                let warnings = self.problems.len() - errors;
                let text = if self.problems.is_empty() {
                    RichText::new("No problems").color(Color32::from_rgb(120, 200, 140))
                } else {
                    RichText::new(format!(
                        "{errors} error{}, {warnings} warning{}",
                        plural(errors),
                        plural(warnings)
                    ))
                    .color(if errors > 0 {
                        Color32::from_rgb(230, 90, 90)
                    } else {
                        Color32::from_rgb(220, 180, 60)
                    })
                };
                if ui.selectable_label(self.show_bottom, text).clicked() {
                    self.show_bottom = !self.show_bottom;
                }
                if ui
                    .add_enabled(self.doc.can_redo(), egui::Button::new("Redo"))
                    .on_hover_text("Redo (Ctrl+Shift+Z)")
                    .clicked()
                {
                    self.doc.redo();
                }
                if ui
                    .add_enabled(self.doc.can_undo(), egui::Button::new("Undo"))
                    .on_hover_text("Undo (Ctrl+Z)")
                    .clicked()
                {
                    self.doc.undo();
                }
            });
        });
    }

    fn add_at_view_center(&mut self, kind: &str) {
        let state = self.canvas.entry(self.scope.clone()).or_default();
        let center = (egui::vec2(300.0, 200.0) - state.offset) / state.zoom;
        let id = self.doc.add_block(&self.scope, kind, [center.x, center.y]);
        self.selection = Selection::Block(id);
    }

    fn palette(&mut self, ui: &mut Ui) {
        ui.add(
            TextEdit::singleline(&mut self.palette_filter)
                .hint_text("Filter blocks")
                .desired_width(f32::INFINITY),
        );
        let filter = self.palette_filter.to_lowercase();
        let mut add = None;
        egui::ScrollArea::vertical()
            .id_salt("palette")
            .show(ui, |ui| {
                for category in Category::ALL {
                    let kinds: Vec<_> = catalog::blocks()
                        .iter()
                        .filter(|d| d.category() == category)
                        .filter(|d| {
                            filter.is_empty()
                                || d.kind().contains(&filter)
                                || d.summary().to_lowercase().contains(&filter)
                        })
                        .collect();
                    if kinds.is_empty() {
                        continue;
                    }
                    egui::CollapsingHeader::new(format!("{} ({})", category.label(), kinds.len()))
                        .default_open(true)
                        .show(ui, |ui| {
                            for d in kinds {
                                let color =
                                    canvas::category_color(crate::ports::NodeKind::Catalog(d));
                                let resp = ui.add(
                                    egui::Button::new(
                                        RichText::new(d.kind()).color(Color32::WHITE),
                                    )
                                    .fill(color)
                                    .min_size(egui::vec2(ui.available_width(), 0.0)),
                                );
                                let resp = resp.on_hover_ui(|ui| descriptor_tooltip(ui, d));
                                if resp.clicked() {
                                    add = Some(d.kind().to_string());
                                }
                            }
                        });
                }
                egui::CollapsingHeader::new("Scope structure")
                    .default_open(true)
                    .show(ui, |ui| {
                        let inside = !self.scope.is_empty();
                        let refs = !self.doc.visible_scopes(&self.scope).is_empty();
                        for s in catalog::STRUCTURAL_KINDS {
                            let enabled = if s.kind == spec::SCOPE_REF_KIND {
                                refs
                            } else {
                                inside
                            };
                            if ui
                                .add_enabled(
                                    enabled,
                                    egui::Button::new(s.kind)
                                        .min_size(egui::vec2(ui.available_width(), 0.0)),
                                )
                                .on_hover_text(s.summary)
                                .clicked()
                            {
                                add = Some(s.kind.to_string());
                            }
                        }
                    });
                ui.add_space(8.0);
                ui.separator();
                self.scope_tree(ui);
            });
        if let Some(kind) = add {
            self.add_at_view_center(&kind);
        }
    }

    fn scope_tree(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.strong("Scopes");
            if ui
                .small_button("+ new")
                .on_hover_text("Define a scope inside the current one")
                .clicked()
            {
                let path = self.doc.add_scope(&self.scope);
                self.enter_scope(path);
            }
        });
        let mut go = None;
        for path in self.doc.all_scope_paths() {
            let scope = self.doc.scope(&path);
            let label = format!("{}{}", "   ".repeat(path.len()), scope.id);
            if ui.selectable_label(path == self.scope, label).clicked() {
                go = Some(path);
            }
        }
        if let Some(p) = go {
            self.enter_scope(p);
        }
        if !self.scope.is_empty() && ui.small_button("Delete this scope").clicked() {
            let path = std::mem::take(&mut self.scope);
            self.scope = path[..path.len() - 1].to_vec();
            self.doc.remove_scope(&path);
            self.selection = Selection::None;
        }
    }

    fn bottom_panel(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.strong("Run");
            match (&self.run, &self.last_run) {
                (Some(run), _) => {
                    ui.spinner();
                    ui.label(format!("running for {:.1}s…", run.elapsed().as_secs_f32()));
                }
                (
                    None,
                    Some(RunOutcome::Finished {
                        elapsed,
                        reports,
                        stopped,
                    }),
                ) => {
                    let (color, verb) = if *stopped {
                        (Color32::from_rgb(220, 180, 60), "stopped after")
                    } else {
                        (Color32::from_rgb(120, 200, 140), "finished in")
                    };
                    ui.colored_label(
                        color,
                        format!(
                            "{verb} {:.1} ms, {} block report(s)",
                            elapsed.as_secs_f64() * 1000.0,
                            reports.len()
                        ),
                    );
                }
                (None, Some(RunOutcome::Failed(e))) => {
                    ui.colored_label(Color32::from_rgb(230, 90, 90), format!("failed: {e}"));
                }
                (None, None) => {
                    ui.label(
                        RichText::new("not run yet. Printed output goes to the terminal").weak(),
                    );
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("problems")
            .show(ui, |ui| {
                if self.problems.is_empty() {
                    ui.label(RichText::new("No problems found.").weak());
                }
                let mut go = None;
                for p in &self.problems {
                    let (icon, color) = match p.severity {
                        Severity::Error => ("Error", Color32::from_rgb(230, 90, 90)),
                        Severity::Warning => ("Warning", Color32::from_rgb(220, 180, 60)),
                    };
                    let where_ = {
                        let scope = self.doc.scope_key(&p.scope);
                        match &p.block {
                            Some(b) => format!("{scope}/{b}"),
                            None => scope,
                        }
                    };
                    let text =
                        RichText::new(format!("{icon} in {where_}: {}", p.message)).color(color);
                    if ui.selectable_label(false, text).clicked() {
                        go = Some(p.clone());
                    }
                }
                if let Some(p) = go {
                    self.enter_scope(p.scope.clone());
                    if let Some(b) = p.block {
                        self.selection = Selection::Block(b);
                    }
                }
            });
    }

    fn modals(&mut self, ctx: &egui::Context) {
        if let Some(action) = self.pending.clone() {
            let mut choice = None;
            egui::Modal::new(egui::Id::unique("unsaved")).show(ctx, |ui| {
                ui.heading("Unsaved changes");
                ui.label(format!("Save changes to '{}' first?", self.doc.spec.name));
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        choice = Some(1);
                    }
                    if ui.button("Discard").clicked() {
                        choice = Some(2);
                    }
                    if ui.button("Cancel").clicked() {
                        choice = Some(0);
                    }
                });
            });
            match choice {
                Some(1) => {
                    self.save(false);
                    self.pending = None;
                    if !self.doc.is_dirty() {
                        self.perform(action);
                    }
                }
                Some(2) => {
                    self.pending = None;
                    self.perform(action);
                }
                Some(_) => self.pending = None,
                None => {}
            }
        }
        if let Some((saving, mut text)) = self.path_prompt.clone() {
            let mut done = None;
            egui::Modal::new(egui::Id::unique("path_prompt")).show(ctx, |ui| {
                ui.heading(if saving { "Save as" } else { "Open" });
                ui.label("No file dialog is available. Type a path (.json, .toml, or .xml):");
                let resp = ui.add(TextEdit::singleline(&mut text).desired_width(380.0));
                resp.request_focus();
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() || enter {
                        done = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        done = Some(false);
                    }
                });
            });
            match done {
                Some(true) => {
                    self.path_prompt = None;
                    let path = PathBuf::from(text.trim());
                    if saving {
                        self.save_to(path);
                    } else {
                        self.open_path(path);
                    }
                }
                Some(false) => self.path_prompt = None,
                None => self.path_prompt = Some((saving, text)),
            }
        }
    }

    fn update_title(&self, ctx: &egui::Context) {
        let file = self
            .doc
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| "unsaved".into());
        let dirty = if self.doc.is_dirty() { " •" } else { "" };
        let title = format!("{} — {file}{dirty} — Aether", self.doc.spec.name);
        ctx.send_viewport_cmd(ViewportCommand::Title(title));
    }

    /// One frame of the UI. Separate from [`eframe::App::ui`] so tests can
    /// drive it without a window.
    pub fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();

        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.doc.is_dirty()
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.pending = Some(Pending::Quit);
        }
        if self.allow_close {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }

        if let Some(run) = &self.run {
            if let Some(outcome) = run.poll() {
                self.reports = match &outcome {
                    RunOutcome::Finished { reports, .. } => reports.iter().cloned().collect(),
                    RunOutcome::Failed(_) => HashMap::new(),
                };
                if let RunOutcome::Failed(e) = &outcome {
                    self.status = Some((format!("Run failed: {e}"), true));
                }
                self.last_run = Some(outcome);
                self.run = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }

        if !self.doc.scope_exists(&self.scope) {
            self.scope.clear();
        }
        self.problems = check::check(&self.doc);
        self.shortcuts(&ctx);

        egui::Panel::top("menu").show(ui, |ui| {
            self.menu_bar(ui);
            self.toolbar(ui);
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| match &self.status {
                Some((msg, true)) => {
                    ui.colored_label(Color32::from_rgb(230, 90, 90), msg);
                }
                Some((msg, false)) => {
                    ui.label(msg);
                }
                None => {
                    ui.label(
                        RichText::new(
                            "Drag between ports to connect · right-click for menus · double-click a scope_ref to open it · Del removes",
                        )
                        .weak(),
                    );
                }
            });
        });
        if self.show_bottom {
            egui::Panel::bottom("problems")
                .resizable(true)
                .default_size(150.0)
                .show(ui, |ui| self.bottom_panel(ui));
        }
        egui::Panel::left("palette")
            .resizable(true)
            .default_size(210.0)
            .show(ui, |ui| self.palette(ui));
        egui::Panel::right("inspector")
            .resizable(true)
            .default_size(340.0)
            .show(ui, |ui| {
                let scope = self.scope.clone();
                inspector::show(
                    ui,
                    &mut self.doc,
                    &scope,
                    &mut self.selection,
                    &self.problems,
                    &self.reports,
                    &mut self.status,
                );
            });
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let state = self.canvas.entry(self.scope.clone()).or_default();
            let events = canvas::show(
                ui,
                state,
                &mut self.doc,
                &self.scope,
                &mut self.selection,
                &self.problems,
                &self.reports,
            );
            for event in events {
                match event {
                    CanvasEvent::EnterScope(path) => self.enter_scope(path),
                    CanvasEvent::Status(msg, err) => self.status = Some((msg, err)),
                }
            }
        });

        self.modals(&ctx);
        self.update_title(&ctx);
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn descriptor_tooltip(ui: &mut Ui, d: &catalog::BlockDescriptor) {
    ui.strong(d.kind());
    ui.label(d.summary());
    for p in d.params() {
        let req = if p.is_required() { "" } else { " (optional)" };
        ui.label(format!(
            "• {}: {}{req} — {}",
            p.name(),
            p.data_type().name(),
            p.doc()
        ));
    }
    let ports = |list: &[catalog::PortDescriptor]| {
        list.iter()
            .map(|p| p.short_type_name())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !d.inputs().is_empty() {
        ui.label(format!("in: {}", ports(d.inputs())));
    }
    if !d.outputs().is_empty() {
        ui.label(format!("out: {}", ports(d.outputs())));
    }
    if !d.message_inputs().is_empty() {
        ui.label(format!("messages in: {}", ports(d.message_inputs())));
    }
    if !d.message_outputs().is_empty() {
        ui.label(format!("messages out: {}", ports(d.message_outputs())));
    }
}

impl eframe::App for AetherApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }
}
