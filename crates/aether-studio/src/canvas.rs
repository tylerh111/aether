//! The node editor: draws one scope's blocks and connections and turns
//! mouse input into document edits.

use std::collections::HashMap;

use aether::BlockReport;
use aether::catalog::{self, Category, short_type_name};
use aether::spec::{self, BlockSpec};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Id, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, epaint::CubicBezierShape, pos2, vec2,
};

use crate::check::{Problem, Severity};
use crate::document::{Channel, Document, Endpoint, ScopePath, Wire};
use crate::ports::{NodeKind, NodePorts, Port, node_ports};

/// What is selected on the canvas.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Selection {
    #[default]
    None,
    Block(String),
    Wire(Wire),
}

/// Pan and zoom, plus a connection being dragged out.
#[derive(Debug, Clone)]
pub struct CanvasState {
    pub offset: Vec2,
    pub zoom: f32,
    pending: Option<PendingWire>,
    /// Set by the app to center the view on the next frame.
    pub fit_requested: bool,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            offset: vec2(40.0, 40.0),
            zoom: 1.0,
            pending: None,
            fit_requested: true,
        }
    }
}

#[derive(Debug, Clone)]
struct PendingWire {
    channel: Channel,
    /// Whether the drag started on an output (so it ends on an input).
    from_output: bool,
    endpoint: Endpoint,
    port: Port,
}

/// What the canvas wants the app to do after this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanvasEvent {
    /// Navigate into the scope definition at this path.
    EnterScope(ScopePath),
    /// Show this message in the status bar.
    Status(String, bool),
}

// Geometry, in canvas units (scaled by zoom on screen).
const NODE_WIDTH: f32 = 190.0;
const HEADER: f32 = 24.0;
const ROW: f32 = 20.0;
const LINE: f32 = 15.0;
const PAD: f32 = 6.0;
const PORT_RADIUS: f32 = 5.5;
const PLOT_HEIGHT: f32 = 34.0;
const MAX_PARAM_LINES: usize = 4;

pub fn category_color(kind: NodeKind) -> Color32 {
    match kind {
        NodeKind::Catalog(d) => match d.category() {
            Category::Source => Color32::from_rgb(46, 125, 80),
            Category::Transform => Color32::from_rgb(45, 95, 160),
            Category::Sink => Color32::from_rgb(120, 70, 150),
        },
        NodeKind::Entry | NodeKind::Exit => Color32::from_rgb(95, 95, 95),
        NodeKind::ScopeRef => Color32::from_rgb(150, 105, 35),
        NodeKind::Unknown => Color32::from_rgb(160, 50, 50),
    }
}

/// A stable color per item type, so matching ports look alike. Common
/// primitives get fixed, well-separated hues; any other type gets one
/// derived from its name.
pub fn type_color(port: &Port) -> Color32 {
    let Some(name) = &port.type_name else {
        return Color32::from_gray(170);
    };
    let hue = match short_type_name(name).as_str() {
        "f32" => 0.50,
        "f64" => 0.56,
        "i32" => 0.08,
        "i64" => 0.13,
        "u8" | "u16" | "u32" | "u64" | "usize" => 0.20,
        "bool" => 0.30,
        "String" => 0.90,
        _ => {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::hash::DefaultHasher::new();
            name.hash(&mut hasher);
            (hasher.finish() as f64 / u64::MAX as f64) as f32
        }
    };
    egui::ecolor::Hsva::new(hue, 0.55, 0.9, 1.0).into()
}

const MESSAGE_COLOR: Color32 = Color32::from_rgb(235, 160, 60);

/// Everything needed to lay out one node.
struct NodeView<'a> {
    block: &'a BlockSpec,
    kind: NodeKind,
    ports: NodePorts,
    params: Vec<String>,
    report: Option<&'a BlockReport>,
    worst: Option<Severity>,
    /// False when the block's `enabled` condition is false, so loading
    /// the spec leaves it out.
    enabled: bool,
    /// Top-left, in canvas units.
    pos: Pos2,
}

impl NodeView<'_> {
    fn data_rows(&self) -> usize {
        self.ports.inputs.len().max(self.ports.outputs.len())
    }

    fn message_rows(&self) -> usize {
        self.ports
            .message_inputs
            .len()
            .max(self.ports.message_outputs.len())
    }

    fn report_height(&self) -> f32 {
        match self.report {
            Some(r) if !r.series.is_empty() => LINE + PLOT_HEIGHT + PAD,
            Some(_) => LINE,
            None => 0.0,
        }
    }

    fn height(&self) -> f32 {
        HEADER
            + PAD
            + (self.data_rows() + self.message_rows()) as f32 * ROW
            + self.params.len() as f32 * LINE
            + self.report_height()
            + PAD
    }

    fn size(&self) -> Vec2 {
        vec2(NODE_WIDTH, self.height())
    }

    /// Port centre in canvas units.
    fn port_pos(&self, channel: Channel, output: bool, index: usize) -> Pos2 {
        let row = match channel {
            Channel::Data => index,
            Channel::Message => self.data_rows() + index,
        };
        let x = if output { NODE_WIDTH } else { 0.0 };
        self.pos + vec2(x, HEADER + PAD + (row as f32 + 0.5) * ROW)
    }
}

/// A short "name = value" preview of a block's params.
fn param_lines(block: &BlockSpec) -> Vec<String> {
    let mut lines: Vec<String> = if block.kind == spec::SCOPE_REF_KIND {
        let mut v: Vec<String> = block
            .params
            .scalar(spec::SCOPE_PARAM)
            .map(|s| vec![format!("scope = {s}")])
            .unwrap_or_default();
        v.extend(
            block
                .params
                .variable_overrides
                .iter()
                .map(|o| format!("{} := {}", o.id, o.value)),
        );
        v
    } else {
        block
            .params
            .iter()
            .map(|(k, v)| format!("{k} = {v}"))
            .collect()
    };
    if lines.len() > MAX_PARAM_LINES {
        let more = lines.len() - (MAX_PARAM_LINES - 1);
        lines.truncate(MAX_PARAM_LINES - 1);
        lines.push(format!("… {more} more"));
    }
    lines
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut t: String = text.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

/// Draws and edits scope `path` of `doc`.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    state: &mut CanvasState,
    doc: &mut Document,
    path: &[usize],
    selection: &mut Selection,
    problems: &[Problem],
    reports: &HashMap<String, BlockReport>,
) -> Vec<CanvasEvent> {
    let mut events = Vec::new();
    let (rect, bg) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let scope_key = doc.scope_key(path);

    // --- Build the views --------------------------------------------
    let blocks: Vec<BlockSpec> = doc.scope(path).blocks.clone();
    let mut views: Vec<NodeView> = blocks
        .iter()
        .map(|block| {
            let worst = problems
                .iter()
                .filter(|p| p.scope == path && p.block.as_deref() == Some(block.id.as_str()))
                .map(|p| p.severity)
                .min();
            NodeView {
                block,
                kind: NodeKind::resolve(doc, path, block),
                ports: node_ports(doc, path, block),
                params: param_lines(block),
                report: if path.is_empty() {
                    reports.get(&block.id)
                } else {
                    None
                },
                worst,
                enabled: doc.block_enabled(path, block) != Ok(false),
                pos: doc
                    .layout
                    .get(&scope_key, &block.id)
                    .map_or(Pos2::ZERO, |[x, y]| pos2(x, y)),
            }
        })
        .collect();

    // --- View transform ----------------------------------------------
    if state.fit_requested {
        state.fit_requested = false;
        fit(state, &views, rect);
    }
    let zoom = state.zoom;
    let origin = rect.min + state.offset;
    let to_screen = |p: Pos2| origin + p.to_vec2() * zoom;
    let to_canvas = |p: Pos2| ((p - origin) / zoom).to_pos2();

    // Pan by dragging the background (any button) or scrolling.
    if bg.dragged() {
        state.offset += bg.drag_delta();
    }
    if bg.hovered() || bg.contains_pointer() {
        let (scroll, zoom_delta, pointer) = ui.input(|i| {
            (
                i.smooth_scroll_delta(),
                i.zoom_delta(),
                i.pointer.hover_pos(),
            )
        });
        if zoom_delta != 1.0 {
            if let Some(p) = pointer {
                let before = to_canvas(p);
                state.zoom = (state.zoom * zoom_delta).clamp(0.25, 3.0);
                state.offset = p - rect.min - before.to_vec2() * state.zoom;
            }
        } else if scroll != Vec2::ZERO {
            state.offset += scroll;
        }
    }

    // --- Grid ---------------------------------------------------------
    painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
    let step = 40.0 * zoom;
    if step > 8.0 {
        let grid = Stroke::new(1.0, ui.visuals().faint_bg_color);
        let mut x = rect.min.x + state.offset.x.rem_euclid(step);
        while x < rect.max.x {
            painter.line_segment([pos2(x, rect.min.y), pos2(x, rect.max.y)], grid);
            x += step;
        }
        let mut y = rect.min.y + state.offset.y.rem_euclid(step);
        while y < rect.max.y {
            painter.line_segment([pos2(rect.min.x, y), pos2(rect.max.x, y)], grid);
            y += step;
        }
    }

    let view_index: HashMap<&str, usize> = views
        .iter()
        .enumerate()
        .map(|(i, v)| (v.block.id.as_str(), i))
        .collect();

    // --- Wires --------------------------------------------------------
    let wires = doc.wires(path);
    let mut wire_to_remove = None;
    for (wi, wire) in wires.iter().enumerate() {
        let (Some(&a), Some(&b)) = (
            view_index.get(wire.from.block.as_str()),
            view_index.get(wire.to.block.as_str()),
        ) else {
            continue;
        };
        let p0 = to_screen(views[a].port_pos(wire.channel, true, wire.from.port));
        let p3 = to_screen(views[b].port_pos(wire.channel, false, wire.to.port));
        let selected = *selection == Selection::Wire(wire.clone());
        let color = match wire.channel {
            Channel::Data => views[a]
                .ports
                .outputs
                .get(wire.from.port)
                .map_or(Color32::GRAY, type_color),
            Channel::Message => MESSAGE_COLOR,
        };
        let width = if selected { 4.0 } else { 2.0 } * zoom.max(0.6);
        let stroke = Stroke::new(width, if selected { Color32::WHITE } else { color });
        let points = bezier_points(p0, p3, zoom);
        if wire.channel == Channel::Message {
            let samples = bezier_samples(points, 24);
            painter.extend(Shape::dashed_line(&samples, stroke, 6.0 * zoom, 4.0 * zoom));
        } else {
            painter.add(CubicBezierShape::from_points_stroke(
                points,
                false,
                Color32::TRANSPARENT,
                stroke,
            ));
        }

        // A handle at the midpoint selects or deletes the wire.
        let mid = bezier_at(points, 0.5);
        let handle = Rect::from_center_size(mid, Vec2::splat(12.0 * zoom.max(0.7)));
        let resp = ui.interact(handle, Id::unique(("wire", path, wi)), Sense::click());
        if resp.hovered() || selected {
            painter.circle_filled(mid, 5.0 * zoom.max(0.7), stroke.color);
        }
        if resp.clicked() {
            *selection = Selection::Wire(wire.clone());
        }
        resp.context_menu(|ui| {
            if ui.button("Delete connection").clicked() {
                wire_to_remove = Some(wire.clone());
                ui.close();
            }
        });
        resp.on_hover_text(format!(
            "{}:{} → {}:{}",
            wire.from.block, wire.from.port, wire.to.block, wire.to.port
        ));
    }
    if let Some(wire) = wire_to_remove {
        doc.disconnect(path, &wire);
        *selection = Selection::None;
    }

    // --- Nodes --------------------------------------------------------
    let mut moved: Option<(String, Vec2)> = None;
    let mut to_delete: Option<String> = None;
    let mut to_duplicate: Option<String> = None;
    for view in &views {
        let id = &view.block.id;
        let node_rect = Rect::from_min_size(to_screen(view.pos), view.size() * zoom);
        if !node_rect.intersects(rect.expand(50.0)) {
            continue;
        }
        let resp = ui.interact(
            node_rect,
            Id::unique(("node", path, id)),
            Sense::click_and_drag(),
        );
        if resp.drag_started() {
            doc.checkpoint();
            *selection = Selection::Block(id.clone());
        }
        if resp.dragged() {
            moved = Some((id.clone(), resp.drag_delta() / zoom));
        }
        if resp.clicked() {
            *selection = Selection::Block(id.clone());
        }
        let target = scope_target(doc, path, view.block);
        if resp.double_clicked()
            && let Some(t) = &target
        {
            events.push(CanvasEvent::EnterScope(t.clone()));
        }
        resp.context_menu(|ui| {
            if let Some(t) = &target
                && ui.button("Open scope definition").clicked()
            {
                events.push(CanvasEvent::EnterScope(t.clone()));
                ui.close();
            }
            if ui.button("Duplicate").clicked() {
                to_duplicate = Some(id.clone());
                ui.close();
            }
            if ui.button("Delete").clicked() {
                to_delete = Some(id.clone());
                ui.close();
            }
        });
        let selected = *selection == Selection::Block(id.clone());
        paint_node(&painter, ui, view, node_rect, zoom, selected);
        if !view.enabled {
            // Fade disabled blocks into the background.
            painter.rect_filled(
                node_rect,
                CornerRadius::same((6.0 * zoom) as u8),
                ui.visuals().extreme_bg_color.gamma_multiply(0.65),
            );
        }
        node_tooltip(resp, view);
    }
    if let Some((id, delta)) = moved {
        if let Some([x, y]) = doc.layout.get(&scope_key, &id) {
            doc.layout.set(&scope_key, &id, [x + delta.x, y + delta.y]);
        }
        if let Some(v) = views.iter_mut().find(|v| v.block.id == id) {
            v.pos += delta;
        }
    }
    if let Some(id) = to_duplicate
        && let Some(new_id) = doc.duplicate_block(path, &id)
    {
        *selection = Selection::Block(new_id);
    }
    if let Some(id) = to_delete {
        doc.remove_block(path, &id);
        *selection = Selection::None;
    }

    // --- Ports (on top, so they win over the node body) --------------
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let released = ui.input(|i| i.pointer.any_released());
    let mut drop_target: Option<(Endpoint, Port)> = None;
    for view in views
        .iter()
        .filter(|v| doc.block(path, &v.block.id).is_some())
    {
        for channel in [Channel::Data, Channel::Message] {
            for output in [false, true] {
                for (i, port) in view.ports.side(channel, output).iter().enumerate() {
                    let center = to_screen(view.port_pos(channel, output, i));
                    let r = PORT_RADIUS * zoom.max(0.7);
                    let hit = Rect::from_center_size(center, Vec2::splat(r * 3.0));
                    let resp = ui.interact(
                        hit,
                        Id::unique((
                            "port",
                            path,
                            &view.block.id,
                            channel == Channel::Data,
                            output,
                            i,
                        )),
                        Sense::drag(),
                    );
                    let endpoint = Endpoint::new(&view.block.id, i);

                    // Highlight what a pending wire could connect to.
                    let mut ring = None;
                    if let Some(p) = &state.pending {
                        if p.channel == channel && p.from_output != output {
                            let ok = if p.from_output {
                                p.port.compatible(port)
                            } else {
                                port.compatible(&p.port)
                            };
                            ring = Some(if ok {
                                Color32::LIGHT_GREEN
                            } else {
                                Color32::from_gray(80)
                            });
                            if ok
                                && pointer.is_some_and(|ptr| hit.contains(ptr))
                                && p.endpoint.block != view.block.id
                            {
                                drop_target = Some((endpoint.clone(), port.clone()));
                            }
                        }
                    } else if resp.hovered() {
                        ring = Some(Color32::WHITE);
                    }
                    paint_port(&painter, center, r, channel, port, ring);

                    if resp.drag_started() {
                        state.pending = Some(PendingWire {
                            channel,
                            from_output: output,
                            endpoint,
                            port: port.clone(),
                        });
                    }
                    let kind = match channel {
                        Channel::Data => "data",
                        Channel::Message => "message",
                    };
                    let dir = if output { "output" } else { "input" };
                    let label = port
                        .label
                        .as_deref()
                        .map(|l| format!(" '{l}'"))
                        .unwrap_or_default();
                    resp.on_hover_text(format!("{kind} {dir} {i}{label}: {}", port.short_type()));
                }
            }
        }
    }

    // --- Pending wire -------------------------------------------------
    if let Some(p) = state.pending.clone() {
        if let (Some(&vi), Some(ptr)) = (view_index.get(p.endpoint.block.as_str()), pointer) {
            let start = to_screen(views[vi].port_pos(p.channel, p.from_output, p.endpoint.port));
            let (a, b) = if p.from_output {
                (start, ptr)
            } else {
                (ptr, start)
            };
            let color = if p.channel == Channel::Message {
                MESSAGE_COLOR
            } else {
                type_color(&p.port)
            };
            painter.add(CubicBezierShape::from_points_stroke(
                bezier_points(a, b, zoom),
                false,
                Color32::TRANSPARENT,
                Stroke::new(2.0, color),
            ));
        }
        if released {
            state.pending = None;
            if let Some((target, _)) = drop_target {
                let (from, to) = if p.from_output {
                    (p.endpoint, target)
                } else {
                    (target, p.endpoint)
                };
                let wire = Wire {
                    channel: p.channel,
                    from,
                    to,
                };
                match doc.connect(path, wire.clone()) {
                    Ok(()) => *selection = Selection::Wire(wire),
                    Err(e) => events.push(CanvasEvent::Status(e, true)),
                }
            }
        }
    }

    // --- Background ---------------------------------------------------
    if bg.clicked() {
        *selection = Selection::None;
    }
    let menu_pos = bg
        .interact_pointer_pos()
        .or_else(|| ui.input(|i| i.pointer.hover_pos()))
        .map(to_canvas);
    bg.context_menu(|ui| {
        let at = ui
            .ctx()
            .memory(|m| m.data.get_temp::<Pos2>(Id::unique("canvas_menu_pos")))
            .or(menu_pos)
            .unwrap_or(Pos2::ZERO);
        ui.ctx()
            .memory_mut(|m| m.data.insert_temp(Id::unique("canvas_menu_pos"), at));
        if let Some(kind) = add_block_menu(ui, doc, path) {
            let id = doc.add_block(path, &kind, [at.x, at.y]);
            *selection = Selection::Block(id);
            ui.ctx()
                .memory_mut(|m| m.data.remove::<Pos2>(Id::unique("canvas_menu_pos")));
        }
    });
    if !bg.context_menu_opened() {
        ui.ctx()
            .memory_mut(|m| m.data.remove::<Pos2>(Id::unique("canvas_menu_pos")));
    }

    // Zoom indicator.
    painter.text(
        rect.right_bottom() - vec2(8.0, 6.0),
        Align2::RIGHT_BOTTOM,
        format!("{:.0}%", zoom * 100.0),
        FontId::proportional(11.0),
        ui.visuals().weak_text_color(),
    );
    if views.is_empty() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Right-click to add a block, or pick one from the palette",
            FontId::proportional(15.0),
            ui.visuals().weak_text_color(),
        );
    }
    events
}

/// The block-kind menu, built from the catalog. Returns the kind picked.
pub fn add_block_menu(ui: &mut Ui, doc: &Document, path: &[usize]) -> Option<String> {
    let mut picked = None;
    for category in Category::ALL {
        ui.menu_button(category.label(), |ui| {
            for d in catalog::blocks()
                .iter()
                .filter(|d| d.category() == category)
            {
                if ui.button(d.kind()).on_hover_text(d.summary()).clicked() {
                    picked = Some(d.kind().to_string());
                    ui.close();
                }
            }
        });
    }
    ui.menu_button("Scope", |ui| {
        let inside = !path.is_empty();
        for s in catalog::STRUCTURAL_KINDS {
            let enabled = match s.kind {
                k if k == spec::SCOPE_REF_KIND => !doc.visible_scopes(path).is_empty(),
                _ => inside,
            };
            if ui
                .add_enabled(enabled, egui::Button::new(s.kind))
                .on_hover_text(s.summary)
                .on_disabled_hover_text(if s.kind == spec::SCOPE_REF_KIND {
                    "Define a scope first (Scopes panel)"
                } else {
                    "Only valid inside a scope definition"
                })
                .clicked()
            {
                picked = Some(s.kind.to_string());
                ui.close();
            }
        }
    });
    picked
}

/// For a `scope_ref`, the definition it opens.
fn scope_target(doc: &Document, path: &[usize], block: &BlockSpec) -> Option<ScopePath> {
    if block.kind != spec::SCOPE_REF_KIND {
        return None;
    }
    let name = block.params.scalar(spec::SCOPE_PARAM)?;
    doc.resolve_scope(path, name)
}

fn fit(state: &mut CanvasState, views: &[NodeView], rect: Rect) {
    let Some(bounds) = views
        .iter()
        .map(|v| Rect::from_min_size(v.pos, v.size()))
        .reduce(|a, b| a.union(b))
    else {
        state.zoom = 1.0;
        state.offset = vec2(40.0, 40.0);
        return;
    };
    let margin = 40.0;
    let avail = (rect.size() - Vec2::splat(margin * 2.0)).max(Vec2::splat(50.0));
    state.zoom = (avail.x / bounds.width())
        .min(avail.y / bounds.height())
        .clamp(0.4, 1.2);
    let content = bounds.size() * state.zoom;
    state.offset = (rect.size() - content) / 2.0 - bounds.min.to_vec2() * state.zoom;
}

fn bezier_points(a: Pos2, b: Pos2, zoom: f32) -> [Pos2; 4] {
    let dx = ((b.x - a.x).abs() * 0.5).max(40.0 * zoom);
    [a, a + vec2(dx, 0.0), b - vec2(dx, 0.0), b]
}

fn bezier_at(p: [Pos2; 4], t: f32) -> Pos2 {
    let u = 1.0 - t;
    let v = p[0].to_vec2() * (u * u * u)
        + p[1].to_vec2() * (3.0 * u * u * t)
        + p[2].to_vec2() * (3.0 * u * t * t)
        + p[3].to_vec2() * (t * t * t);
    v.to_pos2()
}

fn bezier_samples(p: [Pos2; 4], n: usize) -> Vec<Pos2> {
    (0..=n).map(|i| bezier_at(p, i as f32 / n as f32)).collect()
}

fn paint_port(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    channel: Channel,
    port: &Port,
    ring: Option<Color32>,
) {
    let fill = match channel {
        Channel::Data => type_color(port),
        Channel::Message => MESSAGE_COLOR,
    };
    let stroke = Stroke::new(1.5, ring.unwrap_or(Color32::from_gray(30)));
    match channel {
        Channel::Data => {
            painter.circle_filled(center, r, fill);
            painter.circle_stroke(center, r, stroke);
        }
        Channel::Message => {
            let pts = vec![
                center + vec2(0.0, -r * 1.2),
                center + vec2(r * 1.2, 0.0),
                center + vec2(0.0, r * 1.2),
                center + vec2(-r * 1.2, 0.0),
            ];
            painter.add(Shape::convex_polygon(pts, fill, stroke));
        }
    }
}

fn paint_node(
    painter: &egui::Painter,
    ui: &Ui,
    view: &NodeView,
    rect: Rect,
    zoom: f32,
    selected: bool,
) {
    let visuals = ui.visuals();
    let radius = CornerRadius::same((6.0 * zoom) as u8);
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER * zoom));
    let color = category_color(view.kind);

    painter.rect_filled(rect, radius, visuals.window_fill);
    painter.rect_filled(
        header,
        CornerRadius {
            nw: radius.nw,
            ne: radius.ne,
            sw: 0,
            se: 0,
        },
        color,
    );
    let border = match (selected, view.worst) {
        (true, _) => Stroke::new(2.5, Color32::WHITE),
        (false, Some(Severity::Error)) => Stroke::new(2.0, Color32::from_rgb(230, 70, 70)),
        (false, Some(Severity::Warning)) => Stroke::new(1.5, Color32::from_rgb(220, 180, 60)),
        (false, None) => Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color),
    };
    painter.rect_stroke(rect, radius, border, StrokeKind::Inside);

    if zoom < 0.45 {
        return;
    }
    let font = |size: f32| FontId::proportional(size * zoom);
    let text_color = visuals.text_color();
    let weak = visuals.weak_text_color();
    let width_chars = (NODE_WIDTH / 6.8) as usize;

    // Block id on the left; its kind on the right if there's room and
    // it adds anything.
    let id_galley = painter.layout_no_wrap(
        truncate(&view.block.id, width_chars - 2),
        FontId::proportional(13.0 * zoom),
        Color32::WHITE,
    );
    let id_width = id_galley.size().x;
    painter.galley(
        pos2(
            header.min.x + PAD * zoom,
            header.center().y - id_galley.size().y / 2.0,
        ),
        id_galley,
        Color32::WHITE,
    );
    if view.block.kind != view.block.id {
        let kind_galley = painter.layout_no_wrap(
            view.block.kind.clone(),
            font(10.0),
            Color32::from_white_alpha(190),
        );
        let room = header.width() - id_width - 3.0 * PAD * zoom;
        if kind_galley.size().x <= room {
            painter.galley(
                pos2(
                    header.max.x - PAD * zoom - kind_galley.size().x,
                    header.center().y - kind_galley.size().y / 2.0,
                ),
                kind_galley,
                Color32::WHITE,
            );
        }
    }

    let at = |y: f32| rect.min.y + y * zoom;
    // Port labels.
    for (channel, ports_in, ports_out) in [
        (Channel::Data, &view.ports.inputs, &view.ports.outputs),
        (
            Channel::Message,
            &view.ports.message_inputs,
            &view.ports.message_outputs,
        ),
    ] {
        for (output, list) in [(false, ports_in), (true, ports_out)] {
            for (i, port) in list.iter().enumerate() {
                let c = view.port_pos(channel, output, i);
                let y = rect.min.y + (c.y - view.pos.y) * zoom;
                let label = match &port.label {
                    Some(l) => format!("{l}: {}", port.short_type()),
                    None => port.short_type(),
                };
                let label = if channel == Channel::Message {
                    format!("msg {label}")
                } else {
                    label
                };
                let (x, align) = if output {
                    (rect.max.x - 10.0 * zoom, Align2::RIGHT_CENTER)
                } else {
                    (rect.min.x + 10.0 * zoom, Align2::LEFT_CENTER)
                };
                painter.text(
                    pos2(x, y),
                    align,
                    truncate(&label, width_chars / 2),
                    font(11.0),
                    weak,
                );
            }
        }
    }

    // Params.
    let mut y = HEADER + PAD + (view.data_rows() + view.message_rows()) as f32 * ROW;
    for line in &view.params {
        painter.text(
            pos2(rect.min.x + PAD * zoom, at(y + LINE / 2.0)),
            Align2::LEFT_CENTER,
            truncate(line, width_chars),
            font(11.0),
            text_color,
        );
        y += LINE;
    }

    // Run report.
    if let Some(report) = view.report {
        painter.text(
            pos2(rect.min.x + PAD * zoom, at(y + LINE / 2.0)),
            Align2::LEFT_CENTER,
            truncate(&format!("run: {}", report.summary), width_chars),
            font(11.0),
            Color32::from_rgb(120, 200, 140),
        );
        y += LINE;
        if !report.series.is_empty() {
            let plot = Rect::from_min_size(
                pos2(rect.min.x + PAD * zoom, at(y)),
                vec2((NODE_WIDTH - 2.0 * PAD) * zoom, PLOT_HEIGHT * zoom),
            );
            paint_sparkline(painter, plot, &report.series, visuals.faint_bg_color);
        }
    }
}

/// A small line plot of `series` filling `rect`.
pub fn paint_sparkline(painter: &egui::Painter, rect: Rect, series: &[f64], bg: Color32) {
    painter.rect_filled(rect, 2.0, bg);
    let (lo, hi) = series
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| {
            (lo.min(v), hi.max(v))
        });
    if !lo.is_finite() || !hi.is_finite() {
        return;
    }
    let span = if hi > lo { hi - lo } else { 1.0 };
    let n = series.len().max(2) - 1;
    let points: Vec<Pos2> = series
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = rect.min.x + rect.width() * i as f32 / n as f32;
            let y = rect.max.y - rect.height() * ((v - lo) / span) as f32;
            pos2(x, y)
        })
        .collect();
    if points.len() == 1 {
        painter.circle_filled(points[0], 2.0, Color32::from_rgb(120, 200, 140));
    } else {
        painter.line(points, Stroke::new(1.5, Color32::from_rgb(120, 200, 140)));
    }
}

fn node_tooltip(resp: Response, view: &NodeView) {
    let summary = match view.kind {
        NodeKind::Catalog(d) => d.summary().to_string(),
        NodeKind::Unknown => format!("Unknown block type '{}'", view.block.kind),
        _ => catalog::STRUCTURAL_KINDS
            .iter()
            .find(|s| s.kind == view.block.kind)
            .map(|s| s.summary.to_string())
            .unwrap_or_default(),
    };
    let summary = match &view.block.enabled {
        Some(cond) if !view.enabled => format!("{summary}\nDisabled: enabled is {}", cond.0),
        _ => summary,
    };
    resp.on_hover_text_at_pointer(summary);
}
