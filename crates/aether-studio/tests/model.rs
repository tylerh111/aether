//! Tests for the editor's model. Several iterate over the whole catalog,
//! so they cover block kinds added later with no changes here.

use aether::catalog;
use aether::spec::{self, ParamValue};
use aether_studio::check::{self, Severity};
use aether_studio::document::{Channel, Document, Endpoint, Wire};
use aether_studio::layout::Layout;
use aether_studio::ports::{NodeKind, node_ports};

fn example(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../aether/examples/specs")
        .join(name)
}

fn examples() -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(example(""))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    v.sort();
    v
}

fn wire(from: &str, fp: usize, to: &str, tp: usize) -> Wire {
    Wire {
        channel: Channel::Data,
        from: Endpoint::new(from, fp),
        to: Endpoint::new(to, tp),
    }
}

#[test]
fn every_catalog_kind_can_be_added_with_valid_defaults() {
    for d in catalog::blocks() {
        let mut doc = Document::new();
        let id = doc.add_block(&[], d.kind(), [0.0, 0.0]);
        let block = doc.block(&[], &id).unwrap().clone();
        assert!(matches!(NodeKind::of(&block), NodeKind::Catalog(_)));

        // Ports come straight from the descriptor.
        let ports = node_ports(&doc, &[], &block);
        assert_eq!(ports.inputs.len(), d.inputs().len(), "{}", d.kind());
        assert_eq!(ports.outputs.len(), d.outputs().len(), "{}", d.kind());
        assert_eq!(
            ports.message_inputs.len(),
            d.message_inputs().len(),
            "{}",
            d.kind()
        );
        assert_eq!(
            ports.message_outputs.len(),
            d.message_outputs().len(),
            "{}",
            d.kind()
        );

        // The pre-filled params pass the checker: the only problems are
        // the unconnected-input warnings every fresh transform or sink has.
        let problems = check::check(&doc);
        assert!(
            problems.iter().all(|p| p.severity == Severity::Warning),
            "{}: {problems:?}",
            d.kind()
        );
        assert_eq!(
            problems.len(),
            d.inputs().len(),
            "{}: {problems:?}",
            d.kind()
        );
    }
}

#[test]
fn every_kind_built_from_gui_defaults_loads_with_the_real_loader() {
    // What the GUI writes must be what aether accepts.
    for d in catalog::blocks().iter().filter(|d| !d.is_opens_resources()) {
        let mut doc = Document::new();
        // The live variable a new variable_setter points at.
        doc.spec.scope.variables.push(spec::VariableSpec {
            id: "gain".into(),
            data_type: "f32".into(),
            value: "1.0".into(),
            access: None,
            live: true,
        });
        doc.add_block(&[], d.kind(), [0.0, 0.0]);
        for format in spec::SpecFormat::ALL {
            let text = spec::serialize(&doc.spec, format).unwrap();
            let parsed = spec::parse(&text, format).unwrap();
            assert_eq!(parsed, doc.spec, "{} via {format:?}", d.kind());
            spec::build(parsed).unwrap_or_else(|e| panic!("{} via {format:?}: {e}", d.kind()));
        }
    }
}

#[test]
fn example_specs_load_without_errors_and_unchanged() {
    for path in examples() {
        let doc = Document::open(&path).unwrap();
        assert!(!doc.is_dirty(), "{}", path.display());
        let original = spec::parse_file(&path).unwrap();
        assert_eq!(doc.spec, original);
        let errors: Vec<_> = check::check(&doc)
            .into_iter()
            .filter(|p| p.severity == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{}: {errors:?}", path.display());
        // Every block got a position.
        for scope in doc.all_scope_paths() {
            let key = doc.scope_key(&scope);
            for b in &doc.scope(&scope).blocks {
                assert!(doc.layout.get(&key, &b.id).is_some());
            }
        }
    }
}

#[test]
fn connections_are_type_checked() {
    let mut doc = Document::new();
    let a = doc.add_block(&[], "vector_source_i32", [0.0, 0.0]);
    let f = doc.add_block(&[], "scale", [0.0, 0.0]);
    let s = doc.add_block(&[], "vector_sink_i32", [0.0, 0.0]);
    let err = doc.connect(&[], wire(&a, 0, &f, 0)).unwrap_err();
    assert!(err.contains("type mismatch"), "{err}");
    doc.connect(&[], wire(&a, 0, &s, 0)).unwrap();
    assert!(
        doc.connect(&[], wire(&a, 0, &s, 0))
            .unwrap_err()
            .contains("already")
    );
    assert!(doc.connect(&[], wire(&a, 1, &s, 0)).is_err());
    assert!(doc.connect(&[], wire(&a, 0, &a, 0)).is_err());

    // Message ports are a separate space.
    let t = doc.add_block(&[], "threshold", [0.0, 0.0]);
    let log = doc.add_block(&[], "message_log", [0.0, 0.0]);
    let msg = Wire {
        channel: Channel::Message,
        from: Endpoint::new(&t, 0),
        to: Endpoint::new(&log, 0),
    };
    doc.connect(&[], msg).unwrap();
    assert_eq!(doc.spec.scope.message_connections.len(), 1);
}

#[test]
fn rename_and_remove_keep_connections_consistent() {
    let mut doc = Document::new();
    let a = doc.add_block(&[], "vector_source_f32", [0.0, 0.0]);
    let b = doc.add_block(&[], "vector_sink_f32", [0.0, 0.0]);
    doc.connect(&[], wire(&a, 0, &b, 0)).unwrap();
    doc.rename_block(&[], &a, "src").unwrap();
    assert_eq!(doc.spec.scope.connections[0].from_block, "src");
    assert!(doc.layout.get("global", "src").is_some());
    assert!(doc.rename_block(&[], "src", &b).is_err());
    assert!(doc.rename_block(&[], "src", "has.dot").is_err());
    doc.remove_block(&[], &b);
    assert!(doc.spec.scope.connections.is_empty());
}

#[test]
fn undo_and_redo_restore_state() {
    let mut doc = Document::new();
    let before = doc.spec.clone();
    let id = doc.add_block(&[], "scale", [0.0, 0.0]);
    assert!(doc.is_dirty());
    doc.undo();
    assert_eq!(doc.spec, before);
    doc.redo();
    assert!(doc.block(&[], &id).is_some());
}

#[test]
fn scope_refs_get_ports_from_the_scope_definition() {
    let doc = Document::open(example("scoped_pipeline.json")).unwrap();
    // Find a scope_ref in the root scope and check its ports match the
    // definition's entry/exit blocks, typed from what they connect to.
    let (block, target) = doc
        .spec
        .scope
        .blocks
        .iter()
        .find_map(|b| {
            let name = b.params.scalar(spec::SCOPE_PARAM)?;
            Some((b.clone(), doc.resolve_scope(&[], name)?))
        })
        .expect("scoped_pipeline has a scope_ref");
    let def = doc.scope(&target);
    let entries = def
        .blocks
        .iter()
        .filter(|b| b.kind == spec::ENTRY_KIND)
        .count();
    let exits = def
        .blocks
        .iter()
        .filter(|b| b.kind == spec::EXIT_KIND)
        .count();
    let ports = node_ports(&doc, &[], &block);
    assert_eq!((ports.inputs.len(), ports.outputs.len()), (entries, exits));
    assert!(
        ports
            .inputs
            .iter()
            .all(|p| p.type_name.as_deref() == Some("f32"))
    );
}

#[test]
fn new_scopes_can_be_wired_and_instantiated() {
    let mut doc = Document::new();
    let scope = doc.add_scope(&[]);
    let g = doc.add_block(&scope, "scale", [0.0, 0.0]);
    doc.connect(&scope, wire("in", 0, &g, 0)).unwrap();
    doc.connect(&scope, wire(&g, 0, "out", 0)).unwrap();

    let src = doc.add_block(&[], "vector_source_f32", [0.0, 0.0]);
    let r = doc.add_block(&[], spec::SCOPE_REF_KIND, [0.0, 0.0]);
    let dst = doc.add_block(&[], "vector_sink_f32", [0.0, 0.0]);
    assert_eq!(
        doc.block(&[], &r).unwrap().params.scalar(spec::SCOPE_PARAM),
        Some("scope")
    );
    doc.connect(&[], wire(&src, 0, &r, 0)).unwrap();
    doc.connect(&[], wire(&r, 0, &dst, 0)).unwrap();
    assert!(check::check(&doc).is_empty(), "{:?}", check::check(&doc));

    // The boundary picked up the inner block's type.
    let ports = node_ports(&doc, &[], doc.block(&[], &r).unwrap());
    assert_eq!(ports.inputs[0].short_type(), "f32");

    let mut loaded = spec::build(doc.spec.clone()).unwrap();
    loaded.run();
    let out = loaded
        .get::<aether::blocks::VectorSink<f32>>(&dst)
        .unwrap()
        .data();
    assert_eq!(out, &[0.5, 1.0, 1.5]);

    // Renaming the scope updates the reference.
    doc.rename_scope(&scope, "halve").unwrap();
    assert_eq!(
        doc.block(&[], &r).unwrap().params.scalar(spec::SCOPE_PARAM),
        Some("halve")
    );
}

#[test]
fn renaming_a_variable_rewrites_references() {
    let mut doc = Document::new();
    let v = doc.add_variable(&[]);
    let g = doc.add_block(&[], "scale", [0.0, 0.0]);
    doc.block_mut(&[], &g)
        .unwrap()
        .params
        .set("gain", ParamValue::Scalar(format!("${v}")));
    assert!(
        check::check(&doc)
            .iter()
            .all(|p| p.severity == Severity::Warning)
    );
    doc.rename_variable(&[], 0, "gain_var").unwrap();
    assert_eq!(
        doc.block(&[], &g).unwrap().params.scalar("gain"),
        Some("$gain_var")
    );
}

#[test]
fn checker_reports_param_problems_from_the_catalog() {
    let mut doc = Document::new();
    let g = doc.add_block(&[], "scale", [0.0, 0.0]);
    let set = |doc: &mut Document, v: &str| {
        doc.block_mut(&[], &g)
            .unwrap()
            .params
            .set("gain", ParamValue::Scalar(v.into()))
    };
    let errors = |doc: &Document| -> Vec<String> {
        check::check(doc)
            .into_iter()
            .filter(|p| p.severity == Severity::Error)
            .map(|p| p.message)
            .collect()
    };
    set(&mut doc, "not a number");
    assert!(errors(&doc)[0].contains("gain"));
    set(&mut doc, "$missing");
    assert!(errors(&doc)[0].contains("unknown variable"));
    doc.block_mut(&[], &g).unwrap().params.remove("gain");
    assert!(errors(&doc)[0].contains("missing required"));
    doc.block_mut(&[], &g)
        .unwrap()
        .params
        .set("gian", ParamValue::Scalar("1".into()));
    assert!(
        errors(&doc)
            .iter()
            .any(|e| e.contains("unknown param 'gian'"))
    );
}

#[test]
fn save_writes_spec_and_layout_sidecar() {
    let dir = std::env::temp_dir().join(format!("aether-studio-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut doc = Document::open(example("signal_pipeline.json")).unwrap();
    doc.layout.set("global", "tone", [123.0, 45.0]);
    for ext in ["json", "toml", "xml"] {
        let path = dir.join(format!("p.{ext}"));
        doc.save_as(&path).unwrap();
        assert!(!doc.is_dirty());
        let reopened = Document::open(&path).unwrap();
        assert_eq!(reopened.spec, doc.spec);
        assert_eq!(reopened.layout.get("global", "tone"), Some([123.0, 45.0]));
        assert!(Layout::sidecar_path(&path).exists());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
