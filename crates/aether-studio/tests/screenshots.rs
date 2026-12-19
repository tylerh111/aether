//! Renders the editor headlessly and writes PNGs to
//! `target/aether-studio-screenshots/`, for checking the UI by eye. Needs a
//! GPU (or a software Vulkan/GL driver), so it is ignored by default:
//!
//! ```text
//! cargo test -p aether-studio --test screenshots -- --ignored
//! ```

use aether_studio::canvas::Selection;
use aether_studio::{AetherApp, Document};
use egui_kittest::Harness;

fn example(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../aether/examples/specs")
        .join(name)
}

fn out_dir() -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/aether-studio-screenshots");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn harness(app: AetherApp) -> Harness<'static, AetherApp> {
    Harness::builder()
        .with_size([1400.0, 860.0])
        .wgpu()
        .build_ui_state(|ui, app: &mut AetherApp| app.frame(ui), app)
}

fn save(h: &mut Harness<AetherApp>, name: &str) {
    h.run_steps(4);
    let image = h.render().expect("render");
    let path = out_dir().join(format!("{name}.png"));
    image.save(&path).unwrap();
    println!("wrote {}", path.display());
}

#[test]
#[ignore = "needs a GPU"]
fn screenshots() {
    // 1. A loaded spec, nothing selected (scope inspector).
    let app = AetherApp::new(Document::open(example("signal_pipeline.json")).unwrap());
    let mut h = harness(app);
    save(&mut h, "1_signal_pipeline");

    // 2. After a run, with a block selected: reports and sparklines.
    let app = AetherApp::new(Document::open(example("message_pipeline.json")).unwrap());
    let mut h = harness(app);
    h.state_mut().start_run();
    for _ in 0..200 {
        h.step();
        if !h.state().is_running() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.state_mut().selection = Selection::Block("tone".into());
    save(&mut h, "2_message_pipeline_after_run");

    // 3. Inside a scope definition.
    let app = AetherApp::new(Document::open(example("scoped_pipeline.json")).unwrap());
    let mut h = harness(app);
    save(&mut h, "3_scoped_root");
    let first_scope = vec![0];
    h.state_mut().enter_scope(first_scope);
    save(&mut h, "4_scoped_inside");

    // 4. A new document with every catalog kind on it, to see each
    // node's generated ports and param previews.
    let mut doc = Document::new();
    for (i, d) in aether::catalog::blocks().iter().enumerate() {
        let x = (i % 6) as f32 * 220.0;
        let y = (i / 6) as f32 * 150.0;
        doc.add_block(&[], d.kind(), [x, y]);
    }
    let mut app = AetherApp::new(doc);
    app.selection = Selection::Block("signal_source".into());
    let mut h = harness(app);
    save(&mut h, "5_every_kind");
}
