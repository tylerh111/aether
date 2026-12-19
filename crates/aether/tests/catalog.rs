//! Checks that the block catalog tells the truth about every block kind,
//! and that specs survive being written back out in every format. Front
//! ends such as `aether-studio` rely on both, so they never need per-block
//! code.

use std::collections::HashSet;

use aether::catalog::{self, BuildContext, STRUCTURAL_KINDS, short_type_name};
use aether::spec::{self, LoadError, ParamValue, Params, SpecFormat};

/// A param set holding every param's suggested value.
fn suggested_params(descriptor: &catalog::BlockDescriptor) -> Params {
    let mut params = Params::new();
    for p in descriptor.params() {
        params.set(p.name(), ParamValue::Scalar(p.default().to_string()));
    }
    params
}

#[test]
fn every_descriptor_matches_the_block_it_builds() {
    let no_vars = |_: &str| None;
    let fg = aether::Flowgraph::new();
    let mut checked = 0;
    for d in catalog::blocks() {
        if d.is_opens_resources() {
            continue;
        }
        let params = suggested_params(d);
        let ctx = BuildContext::new("probe", "probe", d, &params, &no_vars, None)
            .with_handle(fg.handle());
        let block = d.build(&ctx).unwrap_or_else(|e| {
            panic!("{} doesn't build from its suggested params: {e}", d.kind())
        });

        let inputs: Vec<_> = (0..block.num_inputs())
            .map(|i| block.input(i).type_name())
            .collect();
        let outputs: Vec<_> = (0..block.num_outputs())
            .map(|i| block.output(i).type_name())
            .collect();
        let msg_in: Vec<_> = (0..block.num_message_inputs())
            .map(|i| block.message_input(i).type_name())
            .collect();
        let msg_out: Vec<_> = (0..block.num_message_outputs())
            .map(|i| block.message_output(i).type_name())
            .collect();
        let names = |ports: &[catalog::PortDescriptor]| -> Vec<&str> {
            ports.iter().map(|p| p.type_name()).collect()
        };

        assert_eq!(inputs, names(d.inputs()), "{}: data inputs", d.kind());
        assert_eq!(outputs, names(d.outputs()), "{}: data outputs", d.kind());
        assert_eq!(
            msg_in,
            names(d.message_inputs()),
            "{}: message inputs",
            d.kind()
        );
        assert_eq!(
            msg_out,
            names(d.message_outputs()),
            "{}: message outputs",
            d.kind()
        );
        checked += 1;
    }
    assert!(checked >= 15, "only {checked} kinds were checked");
}

#[test]
fn live_params_are_exactly_the_ones_blocks_accept() {
    let no_vars = |_: &str| None;
    let fg = aether::Flowgraph::new();
    let mut live = 0;
    for d in catalog::blocks().iter().filter(|d| !d.is_opens_resources()) {
        let params = suggested_params(d);
        let ctx = BuildContext::new("probe", "probe", d, &params, &no_vars, None)
            .with_handle(fg.handle());
        let mut block = d.build(&ctx).unwrap();
        for p in d.params() {
            let result = match p.kind().coerce(&p.default().into()) {
                Ok(value) => block.set_param(p.name(), &value),
                // List params can't be live.
                Err(_) => {
                    assert!(!p.is_live(), "{}.{} is a live list", d.kind(), p.name());
                    continue;
                }
            };
            if p.is_live() {
                live += 1;
                assert_eq!(
                    result,
                    Ok(()),
                    "{}.{} is live but refused",
                    d.kind(),
                    p.name()
                );
            } else {
                assert_eq!(
                    result,
                    Err(aether::control::ParamError::Unknown),
                    "{}.{} isn't live but was accepted",
                    d.kind(),
                    p.name()
                );
            }
        }
        assert_eq!(
            block.set_param("no_such_param", &"1".into()),
            Err(aether::control::ParamError::Unknown),
            "{}",
            d.kind()
        );
    }
    assert!(live >= 6, "only {live} live params");
}

#[test]
fn kinds_that_change_other_blocks_need_a_flowgraph() {
    let params = Params::new().with("block", "gain").with("param", "gain");
    let Err(err) = catalog::instantiate("param_setter", "set", &params, None) else {
        panic!("param_setter built without a flowgraph");
    };
    assert!(
        err.to_string().contains("must be added to a flowgraph"),
        "{err}"
    );
    let mut fg = aether::Flowgraph::new();
    fg.add_kind("param_setter", "set", &params, None).unwrap();
}

#[test]
fn resource_kinds_declare_their_params_correctly() {
    // These can't be built without a file or a server, but a build that
    // reads an undeclared or mistyped param fails before touching
    // anything, so a bad descriptor still shows up here as
    // InvalidParamValue rather than as BlockIo.
    let no_vars = |_: &str| None;
    for d in catalog::blocks().iter().filter(|d| d.is_opens_resources()) {
        let mut params = suggested_params(d);
        for p in d.params() {
            if matches!(
                p.kind(),
                catalog::ParamKind::Path | catalog::ParamKind::String
            ) {
                // Somewhere that can't be opened or connected to.
                params.set(p.name(), ParamValue::Scalar("/nonexistent/dir/x".into()));
            }
        }
        let ctx = BuildContext::new("probe", "probe", d, &params, &no_vars, None);
        match d.build(&ctx) {
            Err(LoadError::BlockIo { .. }) => {}
            Err(e) => panic!("{}: unexpected error {e}", d.kind()),
            Ok(_) => panic!("{}: unexpectedly built", d.kind()),
        }
    }
}

#[test]
fn kinds_and_param_names_are_unique_and_defaults_are_valid() {
    let mut kinds = HashSet::new();
    for s in STRUCTURAL_KINDS {
        assert!(kinds.insert(s.kind));
    }
    for d in catalog::blocks() {
        assert!(kinds.insert(d.kind()), "duplicate kind {}", d.kind());
        assert!(!d.summary().is_empty(), "{} has no summary", d.kind());
        let mut names = HashSet::new();
        for p in d.params() {
            assert!(
                names.insert(p.name()),
                "{}: duplicate param {}",
                d.kind(),
                p.name()
            );
            assert_ne!(p.name(), spec::VARIABLE_OVERRIDES);
            p.kind()
                .validate_literal(p.default())
                .unwrap_or_else(|e| panic!("{}.{}: bad default: {e}", d.kind(), p.name()));
        }
    }
}

#[test]
fn catalog_json_lists_every_kind() {
    let json: serde_json::Value = serde_json::from_str(&catalog::to_json()).unwrap();
    let listed: Vec<&str> = json["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["kind"].as_str().unwrap())
        .collect();
    let expected: Vec<&str> = catalog::blocks().iter().map(|d| d.kind()).collect();
    assert_eq!(listed, expected);
    assert_eq!(json["blocks"][0]["params"][0]["name"], "items_i32");
}

#[test]
fn short_type_names_drop_module_paths() {
    assert_eq!(short_type_name("f32"), "f32");
    assert_eq!(short_type_name("alloc::string::String"), "String");
    assert_eq!(short_type_name("alloc::vec::Vec<f32>"), "Vec<f32>");
}

// --- Loading through the catalog -------------------------------------

fn wrap(scope: &str) -> String {
    format!(
        r#"{{ "version": "{}", "name": "t", "scope": {scope} }}"#,
        spec::LIBRARY_VERSION
    )
}

#[test]
fn unknown_params_are_rejected() {
    let s = wrap(
        r#"{ "id": "global", "blocks": [
            {"id":"g","type":"scale","params":{"gain":"1.0","gian":"2.0"}}
        ]}"#,
    );
    match spec::from_json(&s).unwrap_err() {
        LoadError::UnknownParam { param, .. } => assert_eq!(param, "gian"),
        e => panic!("unexpected {e}"),
    }
}

#[test]
fn numeric_params_need_not_be_quoted() {
    let s = wrap(
        r#"{ "id": "global",
            "blocks": [
                {"id":"src","type":"vector_source_f32","params":{"items_f32":[1, 2.5]}},
                {"id":"g","type":"scale","params":{"gain":2}},
                {"id":"dst","type":"vector_sink_f32"}
            ],
            "connections": [
                {"from_block":"src","to_block":"g"},
                {"from_block":"g","to_block":"dst"}
            ]}"#,
    );
    let mut loaded = spec::from_json(&s).unwrap();
    loaded.run();
    let out = loaded
        .get::<aether::blocks::VectorSink<f32>>("dst")
        .unwrap()
        .data();
    assert_eq!(out, &[2.0, 5.0]);
}

#[test]
fn file_blocks_are_loadable_from_specs() {
    let dir = std::env::temp_dir().join(format!("aether-catalog-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let csv = dir.join("out.csv");
    let s = wrap(&format!(
        r#"{{ "id": "global",
            "blocks": [
                {{"id":"src","type":"vector_source_i32","params":{{"items_i32":[4, 5, 6]}}}},
                {{"id":"dst","type":"csv_file_sink_i32","params":{{"path":{:?}}}}}
            ],
            "connections": [{{"from_block":"src","to_block":"dst"}}]}}"#,
        csv.to_str().unwrap()
    ));
    spec::from_json(&s).unwrap().run();
    assert_eq!(aether::io::csv::read::<i32>(&csv).unwrap(), vec![4, 5, 6]);
    std::fs::remove_dir_all(&dir).unwrap();
}

// --- Round trips -----------------------------------------------------

fn example_specs() -> Vec<std::path::PathBuf> {
    let mut paths: Vec<_> =
        std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/specs"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
    paths.sort();
    assert!(paths.len() >= 5);
    paths
}

#[test]
fn every_example_spec_round_trips_through_every_format() {
    for path in example_specs() {
        let original = spec::parse_file(&path).unwrap();
        for format in SpecFormat::ALL {
            let text = spec::serialize(&original, format)
                .unwrap_or_else(|e| panic!("{}: writing {format:?}: {e}", path.display()));
            let reparsed = spec::parse(&text, format).unwrap_or_else(|e| {
                panic!("{}: re-reading {format:?}: {e}\n{text}", path.display())
            });
            assert_eq!(
                reparsed,
                original,
                "{} via {format:?}:\n{text}",
                path.display()
            );
            spec::build(reparsed).unwrap();
        }
    }
}

#[test]
fn scope_ref_overrides_round_trip_through_xml() {
    let s = wrap(
        r#"{ "id": "global",
            "scopes": [{ "id": "inner",
                "variables": [{"id":"k","type":"f32","value":"1.0"}],
                "blocks": [
                    {"id":"in","type":"entry"},
                    {"id":"g","type":"scale","params":{"gain":"$k"}},
                    {"id":"out","type":"exit"}
                ],
                "connections": [
                    {"from_block":"in","to_block":"g"},
                    {"from_block":"g","to_block":"out"}
                ]}],
            "blocks": [
                {"id":"src","type":"vector_source_f32","params":{"items_f32":[1.0]}},
                {"id":"s","type":"scope_ref","params":{"scope":"inner",
                    "variable_overrides":[{"id":"k","value":"3.0"},{"id":"k","value":"4.0"}]}},
                {"id":"dst","type":"vector_sink_f32"}
            ],
            "connections": [
                {"from_block":"src","to_block":"s"},
                {"from_block":"s","to_block":"dst"}
            ]}"#,
    );
    let original = spec::parse(&s, SpecFormat::Json).unwrap();
    for format in SpecFormat::ALL {
        let text = spec::serialize(&original, format).unwrap();
        assert_eq!(
            spec::parse(&text, format).unwrap(),
            original,
            "{format:?}:\n{text}"
        );
    }
}

#[test]
fn loaded_flowgraphs_report_block_state() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/specs/message_pipeline.json"
    );
    let mut loaded = spec::from_file(path).unwrap();
    loaded.run();
    let reports = loaded.reports();
    let ids: Vec<&str> = reports.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["capture", "log"]);
    let capture = &reports[0].1;
    assert_eq!(capture.summary, "20 items");
    assert_eq!(capture.series.len(), 20);
    assert!(reports[1].1.summary.ends_with("messages") || reports[1].1.summary.contains("last:"));
}
