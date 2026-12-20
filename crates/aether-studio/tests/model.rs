//! Tests for the editor's model. Several iterate over the whole catalog,
//! so they cover block kinds added later with no changes here.

use aether::catalog;
use aether::spec::{self, ParamValue};
use aether_studio::check::{self, Severity};
use aether_studio::document::{Document, Endpoint, Flow, Wire};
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
        flow: Flow::Direct,
        from: Endpoint::new(from, fp),
        to: Endpoint::new(to, tp),
    }
}

/// A new document with what a new setter points at: a live variable
/// called `gain`, and a `scale` block called `gain`.
fn doc_with_live_gain() -> Document {
    let mut doc = Document::new();
    let block = doc.add_block(&[], "scale", [0.0, 0.0]);
    doc.rename_block(&[], &block, "gain").unwrap();
    doc.spec.scope.variables.push(spec::VariableSpec {
        id: "gain".into(),
        data_type: "f32".into(),
        value: "1.0".into(),
        live: true,
        ..Default::default()
    });
    doc
}

#[test]
fn every_catalog_kind_can_be_added_with_valid_defaults() {
    for d in catalog::blocks() {
        let mut doc = doc_with_live_gain();
        let id = doc.add_block(&[], d.kind(), [0.0, 0.0]);
        let block = doc.block(&[], &id).unwrap().clone();
        assert!(matches!(NodeKind::of(&block), NodeKind::Catalog(_)));

        // Ports come straight from the descriptor.
        let ports = node_ports(&doc, &[], &block);
        assert_eq!(ports.inputs.len(), d.inputs().len(), "{}", d.kind());
        assert_eq!(ports.outputs.len(), d.outputs().len(), "{}", d.kind());
        assert_eq!(
            ports.message_inputs.len(),
            d.listeners().len(),
            "{}",
            d.kind()
        );
        assert_eq!(
            ports.message_outputs.len(),
            d.emitters().len(),
            "{}",
            d.kind()
        );

        // The pre-filled params pass the checker: the only problems are
        // the unconnected-input warnings every fresh transform or sink has.
        let problems: Vec<_> = check::check(&doc)
            .into_iter()
            .filter(|p| p.block.as_deref() == Some(id.as_str()))
            .collect();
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
        let mut doc = doc_with_live_gain();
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
        flow: Flow::Indirect,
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

/// A document with variables `kind` (string) and `on` (bool) and a block
/// whose type is `$kind` and whose `enabled` is `!$on`.
fn load_time_doc() -> (Document, String) {
    let mut doc = Document::new();
    for (id, data_type, value) in [
        ("kind", "string", "vector_source_f32"),
        ("on", "bool", "true"),
    ] {
        doc.add_variable(&[]);
        let var = doc.scope_mut(&[]).variables.last_mut().unwrap();
        var.id = id.into();
        var.data_type = data_type.into();
        var.value = value.into();
    }
    let src = doc.add_block(&[], "vector_source_f32", [0.0, 0.0]);
    let block = doc.block_mut(&[], &src).unwrap();
    block.kind = "$kind".into();
    block.enabled = Some(spec::Condition("!$on".into()));
    (doc, src)
}

#[test]
fn variable_types_and_conditions_resolve_like_the_loader() {
    let (mut doc, src) = load_time_doc();
    let block = doc.block(&[], &src).unwrap().clone();
    assert_eq!(doc.resolved_kind(&[], &block), "vector_source_f32");
    assert!(matches!(
        NodeKind::resolve(&doc, &[], &block),
        NodeKind::Catalog(d) if d.kind() == "vector_source_f32"
    ));
    assert_eq!(node_ports(&doc, &[], &block).outputs.len(), 1);
    assert_eq!(doc.block_enabled(&[], &block), Ok(false));
    assert!(
        check::check(&doc)
            .iter()
            .all(|p| p.severity == Severity::Warning),
        "{:?}",
        check::check(&doc)
    );
    // The real loader agrees: the disabled source isn't built.
    let loaded = spec::build(doc.spec.clone()).unwrap();
    assert!(loaded.reports().is_empty());

    // Renaming follows the type and the condition.
    doc.rename_variable(&[], 0, "source_kind").unwrap();
    doc.rename_variable(&[], 1, "use_file").unwrap();
    let block = doc.block(&[], &src).unwrap();
    assert_eq!(block.kind, "$source_kind");
    assert_eq!(block.enabled.as_ref().unwrap().0, "!$use_file");
}

#[test]
fn checker_reports_load_time_choice_problems() {
    let errors = |doc: &Document| -> Vec<String> {
        check::check(doc)
            .into_iter()
            .filter(|p| p.severity == Severity::Error)
            .map(|p| p.message)
            .collect()
    };
    let (mut doc, src) = load_time_doc();
    doc.scope_mut(&[]).variables[0].value = "no_such_kind".into();
    assert!(errors(&doc).iter().any(|e| e.contains("'no_such_kind'")));

    let (mut doc, src2) = load_time_doc();
    assert_eq!(src, src2);
    doc.block_mut(&[], &src).unwrap().kind = "$on".into();
    assert!(
        errors(&doc)
            .iter()
            .any(|e| e.contains("needs a string variable"))
    );

    let (mut doc, _) = load_time_doc();
    doc.block_mut(&[], &src).unwrap().enabled = Some(spec::Condition("$kind".into()));
    assert!(errors(&doc).iter().any(|e| e.contains("needs a bool")));

    let (mut doc, _) = load_time_doc();
    doc.block_mut(&[], &src).unwrap().enabled = Some(spec::Condition("$nope".into()));
    assert!(
        errors(&doc)
            .iter()
            .any(|e| e.contains("unknown variable '$nope'"))
    );
}

#[test]
fn disabled_blocks_are_not_warned_about_unconnected_inputs() {
    let mut doc = Document::new();
    let g = doc.add_block(&[], "scale", [0.0, 0.0]);
    let warned = |doc: &Document| {
        check::check(doc)
            .iter()
            .any(|p| p.message.contains("not connected"))
    };
    assert!(warned(&doc));
    doc.block_mut(&[], &g).unwrap().enabled = Some(spec::Condition("false".into()));
    assert!(!warned(&doc));
}

#[test]
fn checker_knows_which_params_can_follow_live_variables() {
    let errors = |doc: &Document| -> Vec<String> {
        check::check(doc)
            .into_iter()
            .filter(|p| p.severity == Severity::Error)
            .map(|p| p.message)
            .collect()
    };
    let mut doc = Document::new();
    doc.add_variable(&[]);
    let var = doc.scope_mut(&[]).variables.last_mut().unwrap();
    var.id = "rate".into();
    var.data_type = "f32".into();
    var.value = "100.0".into();
    var.live = true;
    let src = doc.add_block(&[], "signal_source", [0.0, 0.0]);
    let set = |doc: &mut Document, param: &str| {
        doc.block_mut(&[], &src)
            .unwrap()
            .params
            .set(param, ParamValue::Scalar("$rate".into()))
    };
    set(&mut doc, "frequency_hz");
    assert!(errors(&doc).is_empty(), "{:?}", errors(&doc));
    set(&mut doc, "sample_rate_hz");
    assert!(
        errors(&doc)
            .iter()
            .any(|e| e.contains("'sample_rate_hz' can't follow live variable '$rate'"))
    );

    let setter = doc.add_block(&[], "variable_setter", [0.0, 0.0]);
    let point = |doc: &mut Document, name: &str| {
        doc.block_mut(&[], &setter)
            .unwrap()
            .params
            .set("variable", ParamValue::Scalar(name.into()))
    };
    doc.block_mut(&[], &src)
        .unwrap()
        .params
        .set("sample_rate_hz", ParamValue::Scalar("100.0".into()));
    point(&mut doc, "rate");
    assert!(errors(&doc).is_empty(), "{:?}", errors(&doc));
    point(&mut doc, "other");
    assert!(
        errors(&doc)
            .iter()
            .any(|e| e.contains("no live variable 'other'"))
    );
    doc.scope_mut(&[]).variables[0].live = false;
    point(&mut doc, "rate");
    assert!(errors(&doc).iter().any(|e| e.contains("isn't live")));
}

#[test]
fn a_run_can_be_stopped() {
    use aether_studio::runner::{Run, RunOutcome};
    let spec: spec::FlowgraphSpec = serde_json::from_str(&format!(
        r#"{{
            "version": "{}",
            "name": "forever",
            "scope": {{
                "id": "root",
                "blocks": [
                    {{"id": "src", "type": "signal_source", "params": {{
                        "frequency_hz": "5.0", "sample_rate_hz": "100.0",
                        "amplitude": "1.0", "num_samples": "{}"}}}},
                    {{"id": "out", "type": "vector_sink_f32"}}
                ],
                "connections": [
                    {{"from_block": "src", "from_port": 0, "to_block": "out", "to_port": 0}}
                ]
            }}
        }}"#,
        spec::LIBRARY_VERSION,
        usize::MAX
    ))
    .unwrap();
    let run = Run::start(spec, None);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(run.poll().is_none(), "the run ended on its own");
    run.stop();
    assert!(run.stopping());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let outcome = loop {
        if let Some(outcome) = run.poll() {
            break outcome;
        }
        assert!(std::time::Instant::now() < deadline, "the run didn't stop");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    match outcome {
        RunOutcome::Finished {
            stopped, reports, ..
        } => {
            assert!(stopped);
            assert!(!reports.is_empty());
        }
        RunOutcome::Failed(e) => panic!("{e}"),
    }
}

#[test]
fn a_stop_before_the_flowgraph_is_built_still_stops_it() {
    use aether_studio::runner::{Run, RunOutcome};
    let mut doc = Document::new();
    let src = doc.add_block(&[], "signal_source", [0.0, 0.0]);
    doc.block_mut(&[], &src)
        .unwrap()
        .params
        .set("num_samples", ParamValue::Scalar(usize::MAX.to_string()));
    let out = doc.add_block(&[], "vector_sink_f32", [0.0, 0.0]);
    doc.connect(&[], wire(&src, 0, &out, 0)).unwrap();
    let run = Run::start(doc.spec.clone(), None);
    run.stop();
    let outcome = loop {
        if let Some(outcome) = run.poll() {
            break outcome;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(matches!(
        outcome,
        RunOutcome::Finished { stopped: true, .. }
    ));
}

#[test]
fn checker_applies_param_limits_to_literals_and_variables() {
    let errors = |doc: &Document| -> Vec<String> {
        check::check(doc)
            .into_iter()
            .filter(|p| p.severity == Severity::Error)
            .map(|p| p.message)
            .collect()
    };
    let mut doc = Document::new();
    doc.add_variable(&[]);
    let var = doc.scope_mut(&[]).variables.last_mut().unwrap();
    var.id = "w".into();
    var.data_type = "i32".into();
    var.value = "-3".into();
    let avg = doc.add_block(&[], "moving_average", [0.0, 0.0]);
    let set = |doc: &mut Document, v: &str| {
        doc.block_mut(&[], &avg)
            .unwrap()
            .params
            .set("window", ParamValue::Scalar(v.into()))
    };
    set(&mut doc, "0");
    assert!(
        errors(&doc)
            .iter()
            .any(|e| e.contains("less than the minimum, 1"))
    );
    set(&mut doc, "$w");
    assert!(
        errors(&doc)
            .iter()
            .any(|e| e.contains("'window' from '$w'")),
        "{:?}",
        errors(&doc)
    );
    doc.scope_mut(&[]).variables[0].value = "3".into();
    assert!(errors(&doc).is_empty(), "{:?}", errors(&doc));
}

#[test]
fn setter_targets_are_checked_and_follow_renames() {
    let messages = |doc: &Document, severity: Severity| -> Vec<String> {
        check::check(doc)
            .into_iter()
            .filter(|p| p.severity == severity)
            .map(|p| p.message)
            .collect()
    };
    let mut doc = doc_with_live_gain();
    let set = doc.add_block(&[], "setter", [0.0, 0.0]);
    let target = |doc: &mut Document, t: &str| {
        doc.block_mut(&[], &set)
            .unwrap()
            .params
            .set("target", ParamValue::Scalar(t.into()))
    };
    let errors_and_warnings = |doc: &Document| {
        let mut all = messages(doc, Severity::Error);
        all.extend(messages(doc, Severity::Warning));
        all
    };

    target(&mut doc, "gain:gain");
    assert!(
        !errors_and_warnings(&doc)
            .iter()
            .any(|m| m.contains("target") || m.contains("live param") || m.contains("to change")),
        "{:?}",
        errors_and_warnings(&doc)
    );
    target(&mut doc, "gain:volume");
    assert!(
        messages(&doc, Severity::Warning)
            .iter()
            .any(|m| m.contains("has no live param 'volume'"))
    );
    target(&mut doc, "nope:gain");
    assert!(
        messages(&doc, Severity::Warning)
            .iter()
            .any(|m| m.contains("no block 'nope'"))
    );
    target(&mut doc, ":gain");
    assert!(
        messages(&doc, Severity::Error)
            .iter()
            .any(|m| m.contains("target:"))
    );
    target(&mut doc, "missing");
    assert!(
        messages(&doc, Severity::Error)
            .iter()
            .any(|m| m.contains("no live variable 'missing'"))
    );

    // A variable only code may set can't be a setter's target.
    target(&mut doc, "gain");
    doc.spec.scope.variables[0].writers = Some(vec!["external".into()]);
    assert!(
        messages(&doc, Severity::Error)
            .iter()
            .any(|m| m.contains("can't be set by blocks in the flowgraph")),
        "{:?}",
        errors_and_warnings(&doc)
    );
    doc.spec.scope.variables[0].writers = None;

    // Renaming the block or the variable updates the target.
    target(&mut doc, "gain:gain");
    doc.rename_block(&[], "gain", "amp").unwrap();
    assert_eq!(
        doc.block(&[], &set).unwrap().params.scalar("target"),
        Some("amp:gain")
    );
    target(&mut doc, "gain");
    doc.rename_variable(&[], 0, "volume").unwrap();
    assert_eq!(
        doc.block(&[], &set).unwrap().params.scalar("target"),
        Some("volume")
    );
}

#[test]
fn variable_writers_and_limits_are_checked() {
    let errors = |doc: &Document| -> Vec<String> {
        check::check(doc)
            .into_iter()
            .filter(|p| p.severity == Severity::Error)
            .map(|p| p.message)
            .collect()
    };
    let mut doc = doc_with_live_gain();
    assert!(errors(&doc).is_empty(), "{:?}", errors(&doc));

    doc.spec.scope.variables[0].at_most = Some(0.5);
    assert!(
        errors(&doc)
            .iter()
            .any(|m| m.contains("more than the maximum")),
        "{:?}",
        errors(&doc)
    );
    doc.spec.scope.variables[0].at_most = None;

    for (live, writers, message) in [
        (true, "code", "unknown writer 'code'"),
        (true, "owner", "'owner' is for block params"),
        (false, "external", "only a live variable has writers"),
    ] {
        let var = &mut doc.spec.scope.variables[0];
        var.live = live;
        var.writers = Some(vec![writers.into()]);
        assert!(
            errors(&doc).iter().any(|m| m.contains(message)),
            "{writers}: {:?}",
            errors(&doc)
        );
    }
}

#[test]
fn variable_access_is_checked() {
    let problems = |doc: &Document, severity: Severity| -> Vec<String> {
        check::check(doc)
            .into_iter()
            .filter(|p| p.severity == severity)
            .map(|p| p.message)
            .collect()
    };
    let mut doc = doc_with_live_gain();
    doc.spec.scope.variables[0].access = Some("atomic".into());
    assert!(problems(&doc, Severity::Error).is_empty());
    doc.spec.scope.variables[0].data_type = "string".into();
    assert!(
        problems(&doc, Severity::Error)
            .iter()
            .any(|m| m.contains("a string has no atomic form"))
    );
    doc.spec.scope.variables[0].data_type = "f32".into();
    doc.spec.scope.variables[0].live = false;
    assert!(
        problems(&doc, Severity::Warning)
            .iter()
            .any(|m| m.contains("only has an effect on a live variable"))
    );
}

#[test]
fn checker_warns_about_overriding_built_in_channels() {
    use aether::spec::{ChannelSpec, FilterSpec, ListenSpec, PolicySpec};
    let mut doc = Document::new();
    let problems = |doc: &Document| -> Vec<(Severity, String)> {
        check::check(doc)
            .into_iter()
            .map(|p| (p.severity, p.message))
            .collect()
    };
    let mut errors = ChannelSpec::default();
    errors.policies.loss = Some(PolicySpec::Name("lossless".into()));
    errors.policies.unrouted = Some(PolicySpec::Name("drop".into()));
    doc.spec
        .scope
        .channels
        .insert("errors".into(), errors.clone());
    assert_eq!(
        problems(&doc),
        [(
            Severity::Warning,
            "overrides built-in channel 'errors': loss, unrouted".to_string()
        )]
    );

    // A bad plane or an unknown channel is an error.
    doc.spec.scope.channels.clear();
    let bad = ChannelSpec {
        plane: Some("moon".into()),
        ..Default::default()
    };
    doc.spec.scope.channels.insert("messages".into(), bad);
    doc.spec
        .scope
        .channels
        .insert("nope".into(), ChannelSpec::default());
    let found = problems(&doc);
    assert!(
        found.contains(&(
            Severity::Error,
            "channel 'messages': channel 'messages' is on plane 'moon', which isn't defined"
                .to_string()
        )),
        "{found:?}"
    );
    assert!(
        found.contains(&(
            Severity::Error,
            "channel 'nope': no channel named 'nope'".to_string()
        )),
        "{found:?}"
    );

    // Listen entries name a block and valid filters.
    doc.spec.scope.channels.clear();
    let log = doc.add_block(&[], "message_log", [0.0, 0.0]);
    doc.spec.scope.listen.push(ListenSpec {
        block: log.clone(),
        filters: vec![FilterSpec::Name("nowhere".into())],
        ..Default::default()
    });
    assert_eq!(
        problems(&doc),
        [(
            Severity::Error,
            "listen: no filter named 'nowhere'".to_string()
        )]
    );
}
