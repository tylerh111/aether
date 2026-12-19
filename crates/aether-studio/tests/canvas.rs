//! Drives the real canvas with simulated mouse input (no GPU needed):
//! dragging between ports connects them (type-checked), dragging a node
//! moves it, and Delete-style edits go through the document.

use std::collections::HashMap;

use aether_studio::canvas::{self, CanvasEvent, CanvasState, Selection};
use aether_studio::document::{Channel, Document};
use eframe::egui::{Pos2, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

struct State {
    doc: Document,
    canvas: CanvasState,
    selection: Selection,
    events: Vec<CanvasEvent>,
}

/// kittest puts an 8px margin around the UI, so canvas point (x, y) is
/// at screen (8 + x, 8 + y) with no pan and 100% zoom.
const MARGIN: f32 = 8.0;
// Node geometry from canvas.rs: width 190, first port row centred 40px
// below the node's top.
const OUT_X: f32 = 190.0;
const PORT_Y: f32 = 40.0;

fn screen(x: f32, y: f32) -> Pos2 {
    pos2(MARGIN + x, MARGIN + y)
}

fn harness(doc: Document) -> Harness<'static, State> {
    let mut canvas = CanvasState::default();
    canvas.offset = eframe::egui::Vec2::ZERO;
    canvas.zoom = 1.0;
    canvas.fit_requested = false;
    let state = State {
        doc,
        canvas,
        selection: Selection::None,
        events: Vec::new(),
    };
    Harness::builder().with_size([900.0, 500.0]).build_ui_state(
        |ui, s: &mut State| {
            let events = canvas::show(
                ui,
                &mut s.canvas,
                &mut s.doc,
                &[],
                &mut s.selection,
                &[],
                &HashMap::new(),
            );
            s.events.extend(events);
        },
        state,
    )
}

/// Presses at `from`, moves to `to` in steps, and releases.
fn drag(h: &mut Harness<State>, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.run_steps(2);
    h.drag_at(from);
    h.run_steps(2);
    for i in 1..=10 {
        let t = i as f32 / 10.0;
        h.hover_at(from + (to - from) * t);
        h.step();
    }
    h.drop_at(to);
    h.run_steps(3);
}

fn two_blocks(src: &str, dst: &str) -> Document {
    let mut doc = Document::new();
    doc.add_block(&[], src, [0.0, 0.0]);
    doc.add_block(&[], dst, [300.0, 0.0]);
    doc
}

#[test]
fn dragging_from_an_output_to_an_input_connects_them() {
    let mut h = harness(two_blocks("vector_source_f32", "vector_sink_f32"));
    drag(&mut h, screen(OUT_X, PORT_Y), screen(300.0, PORT_Y));
    let wires = h.state().doc.wires(&[]);
    assert_eq!(wires.len(), 1, "events: {:?}", h.state().events);
    assert_eq!(wires[0].channel, Channel::Data);
    assert_eq!(wires[0].from.block, "vector_source_f32");
    assert_eq!(wires[0].to.block, "vector_sink_f32");
    assert!(matches!(h.state().selection, Selection::Wire(_)));
}

#[test]
fn dragging_from_an_input_back_to_an_output_also_connects() {
    let mut h = harness(two_blocks("vector_source_f32", "vector_sink_f32"));
    drag(&mut h, screen(300.0, PORT_Y), screen(OUT_X, PORT_Y));
    assert_eq!(h.state().doc.wires(&[]).len(), 1);
}

#[test]
fn incompatible_ports_do_not_connect() {
    // i32 output into an f32 input.
    let mut h = harness(two_blocks("vector_source_i32", "vector_sink_f32"));
    drag(&mut h, screen(OUT_X, PORT_Y), screen(300.0, PORT_Y));
    assert!(h.state().doc.wires(&[]).is_empty());
}

#[test]
fn dragging_a_node_moves_it_and_can_be_undone() {
    let mut h = harness(two_blocks("vector_source_f32", "vector_sink_f32"));
    // Grab the sink by its body, away from any port.
    drag(&mut h, screen(400.0, 15.0), screen(450.0, 115.0));
    let pos = h
        .state()
        .doc
        .layout
        .get("global", "vector_sink_f32")
        .unwrap();
    assert!(
        (pos[0] - 350.0).abs() < 2.0 && (pos[1] - 100.0).abs() < 2.0,
        "{pos:?}"
    );
    assert_eq!(
        h.state().selection,
        Selection::Block("vector_sink_f32".into())
    );

    h.state_mut().doc.undo();
    assert_eq!(
        h.state().doc.layout.get("global", "vector_sink_f32"),
        Some([300.0, 0.0])
    );
}

#[test]
fn clicking_the_background_clears_the_selection() {
    let mut h = harness(two_blocks("vector_source_f32", "vector_sink_f32"));
    h.state_mut().selection = Selection::Block("vector_source_f32".into());
    let at = screen(600.0, 400.0);
    h.hover_at(at);
    h.run_steps(2);
    h.drag_at(at);
    h.step();
    h.drop_at(at);
    h.run_steps(2);
    assert_eq!(h.state().selection, Selection::None);
}

#[test]
fn right_click_menu_adds_any_catalog_kind_at_the_pointer() {
    use eframe::egui::{Event, Modifiers, PointerButton};
    let mut h = harness(Document::new());
    let at = screen(500.0, 300.0);
    h.hover_at(at);
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.step();
    }
    h.run_steps(2);
    // Menus are built from the catalog, so the last kind it lists is as
    // reachable as the first.
    let last = aether::catalog::blocks().last().unwrap();
    let category = last.category().label();
    h.get_by_label(category).hover();
    h.run_steps(3);
    h.get_by_label(last.kind()).click();
    h.run_steps(3);
    let doc = &h.state().doc;
    let block = doc.block(&[], last.kind()).expect("block was added");
    assert_eq!(block.kind, last.kind());
    let pos = doc.layout.get("global", last.kind()).unwrap();
    assert!(
        (pos[0] - 500.0).abs() < 2.0 && (pos[1] - 300.0).abs() < 2.0,
        "{pos:?}"
    );
}
