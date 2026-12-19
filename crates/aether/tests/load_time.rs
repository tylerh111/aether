//! Load-time choices: `enabled` conditions, `$name` block kinds and
//! scope targets, and variable values given in `LoadOptions`.

use aether::blocks::{PrintSink, VectorSink};
use aether::spec::{self, LoadError, LoadOptions, SpecFormat};

fn wrap(scope: &str) -> String {
    format!(r#"{{ "version": "0.0.0", "name": "t", "scope": {scope} }}"#)
}

fn load(scope: &str, options: &LoadOptions) -> Result<spec::LoadedFlowgraph, LoadError> {
    spec::build_with(spec::parse(&wrap(scope), SpecFormat::Json)?, options)
}

/// Two sources feeding one sink; `use_b` picks which one is built.
const PICK_SOURCE: &str = r#"{
    "id": "global",
    "variables": [{ "id": "use_b", "type": "bool", "value": "false" }],
    "blocks": [
        { "id": "a", "type": "vector_source_f32", "params": { "items_f32": [1.0] }, "enabled": "!$use_b" },
        { "id": "b", "type": "vector_source_f32", "params": { "items_f32": [2.0] }, "enabled": "$use_b" },
        { "id": "dst", "type": "vector_sink_f32" }
    ],
    "connections": [
        { "from_block": "a", "to_block": "dst" },
        { "from_block": "b", "to_block": "dst" }
    ]
}"#;

fn collected(loaded: &spec::LoadedFlowgraph) -> Vec<f32> {
    loaded
        .get::<VectorSink<f32>>("dst")
        .unwrap()
        .data()
        .to_vec()
}

#[test]
fn a_disabled_block_and_its_connections_are_left_out() {
    let mut loaded = load(PICK_SOURCE, &LoadOptions::new()).unwrap();
    assert!(loaded.block_id("a").is_some());
    assert!(loaded.block_id("b").is_none());
    loaded.run();
    assert_eq!(collected(&loaded), [1.0]);
}

#[test]
fn load_options_override_variables() {
    let options = LoadOptions::new().variable("use_b", true);
    let mut loaded = load(PICK_SOURCE, &options).unwrap();
    assert!(loaded.block_id("a").is_none());
    loaded.run();
    assert_eq!(collected(&loaded), [2.0]);
    assert_eq!(
        loaded.variable("use_b"),
        Some(&aether::variable::Value::Bool(true))
    );
}

#[test]
fn an_unknown_load_option_is_an_error() {
    let options = LoadOptions::new().variable("use_c", true);
    let err = load(PICK_SOURCE, &options).unwrap_err();
    assert!(
        matches!(err, LoadError::UnknownVariableOverride(ref id) if id == "use_c"),
        "{err}"
    );
}

#[test]
fn a_load_option_must_parse_as_the_declared_type() {
    let options = LoadOptions::new().variable("use_b", "yes");
    let err = load(PICK_SOURCE, &options).unwrap_err();
    assert!(
        matches!(err, LoadError::InvalidVariableValue { .. }),
        "{err}"
    );
}

#[test]
fn connections_can_be_disabled_on_their_own() {
    let scope = r#"{
        "id": "global",
        "variables": [{ "id": "wired", "type": "bool", "value": "false" }],
        "blocks": [
            { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0] } },
            { "id": "dst", "type": "vector_sink_f32" }
        ],
        "connections": [{ "from_block": "src", "to_block": "dst", "enabled": "$wired" }]
    }"#;
    let mut loaded = load(scope, &LoadOptions::new()).unwrap();
    loaded.run();
    assert!(collected(&loaded).is_empty());
    let mut loaded = load(scope, &LoadOptions::new().variable("wired", true)).unwrap();
    loaded.run();
    assert_eq!(collected(&loaded), [1.0]);
}

#[test]
fn literal_conditions_work_quoted_or_not() {
    for enabled in ["false", "\"false\"", "\"!true\""] {
        let scope = format!(
            r#"{{ "id": "global", "blocks": [
                {{ "id": "src", "type": "vector_source_f32", "params": {{ "items_f32": [1.0] }}, "enabled": {enabled} }}
            ] }}"#
        );
        let loaded = load(&scope, &LoadOptions::new()).unwrap();
        assert!(loaded.block_id("src").is_none(), "{enabled}");
    }
}

#[test]
fn bad_conditions_are_errors() {
    let cases = [
        (r#""maybe""#, "is not a condition"),
        (r#""$missing""#, "unknown variable"),
        (r#""$name""#, "needs a bool"),
    ];
    for (enabled, expected) in cases {
        let scope = format!(
            r#"{{ "id": "global",
                "variables": [{{ "id": "name", "type": "string", "value": "x" }}],
                "blocks": [{{ "id": "dst", "type": "vector_sink_f32", "enabled": {enabled} }}] }}"#
        );
        let err = load(&scope, &LoadOptions::new()).unwrap_err();
        assert!(matches!(err, LoadError::Condition { .. }), "{err}");
        assert!(err.to_string().contains(expected), "{err}");
    }
}

#[test]
fn entry_and_exit_blocks_cannot_be_disabled() {
    let scope = r#"{
        "id": "global",
        "scopes": [{
            "id": "inner",
            "blocks": [
                { "id": "in", "type": "entry", "enabled": true },
                { "id": "gain", "type": "scale", "params": { "gain": 2.0 } },
                { "id": "out", "type": "exit" }
            ],
            "connections": [
                { "from_block": "in", "to_block": "gain" },
                { "from_block": "gain", "to_block": "out" }
            ]
        }],
        "blocks": [{ "id": "stage", "type": "scope_ref", "params": { "scope": "inner" } }]
    }"#;
    let err = load(scope, &LoadOptions::new()).unwrap_err();
    assert!(err.to_string().contains("can't be disabled"), "{err}");
}

#[test]
fn a_block_kind_can_come_from_a_variable() {
    let scope = r#"{
        "id": "global",
        "variables": [{ "id": "sink", "type": "string", "value": "vector_sink_f32" }],
        "blocks": [
            { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0] } },
            { "id": "dst", "type": "$sink" }
        ],
        "connections": [{ "from_block": "src", "to_block": "dst" }]
    }"#;
    let loaded = load(scope, &LoadOptions::new()).unwrap();
    assert!(loaded.get::<VectorSink<f32>>("dst").is_some());

    let options = LoadOptions::new().variable("sink", "print_sink_f32");
    let loaded = load(scope, &options).unwrap();
    assert!(loaded.get::<PrintSink<f32>>("dst").is_some());

    let options = LoadOptions::new().variable("sink", "nonsense");
    let err = load(scope, &options).unwrap_err();
    assert!(
        matches!(err, LoadError::UnknownBlockKind { ref kind, .. } if kind == "nonsense"),
        "{err}"
    );
}

#[test]
fn a_block_kind_variable_must_be_a_string() {
    let scope = r#"{
        "id": "global",
        "variables": [{ "id": "sink", "type": "i32", "value": "3" }],
        "blocks": [{ "id": "dst", "type": "$sink" }]
    }"#;
    let err = load(scope, &LoadOptions::new()).unwrap_err();
    assert!(
        matches!(err, LoadError::VariableTypeMismatch { param: "type", .. }),
        "{err}"
    );
}

#[test]
fn a_scope_ref_target_can_come_from_a_variable() {
    let scope = r#"{
        "id": "global",
        "variables": [{ "id": "stage_kind", "type": "string", "value": "double" }],
        "scopes": [
            {
                "id": "double",
                "blocks": [
                    { "id": "in", "type": "entry" },
                    { "id": "gain", "type": "scale", "params": { "gain": 2.0 } },
                    { "id": "out", "type": "exit" }
                ],
                "connections": [
                    { "from_block": "in", "to_block": "gain" },
                    { "from_block": "gain", "to_block": "out" }
                ]
            },
            {
                "id": "triple",
                "blocks": [
                    { "id": "in", "type": "entry" },
                    { "id": "gain", "type": "scale", "params": { "gain": 3.0 } },
                    { "id": "out", "type": "exit" }
                ],
                "connections": [
                    { "from_block": "in", "to_block": "gain" },
                    { "from_block": "gain", "to_block": "out" }
                ]
            }
        ],
        "blocks": [
            { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0] } },
            { "id": "stage", "type": "scope_ref", "params": { "scope": "$stage_kind" } },
            { "id": "dst", "type": "vector_sink_f32" }
        ],
        "connections": [
            { "from_block": "src", "to_block": "stage" },
            { "from_block": "stage", "to_block": "dst" }
        ]
    }"#;
    let mut loaded = load(scope, &LoadOptions::new()).unwrap();
    loaded.run();
    assert_eq!(collected(&loaded), [2.0]);

    let options = LoadOptions::new().variable("stage_kind", "triple");
    let mut loaded = load(scope, &options).unwrap();
    loaded.run();
    assert_eq!(collected(&loaded), [3.0]);
}

#[test]
fn load_options_reach_variables_inside_scope_instances() {
    let scope = r#"{
        "id": "global",
        "scopes": [{
            "id": "amp",
            "variables": [{ "id": "factor", "type": "f32", "value": "2.0" }],
            "blocks": [
                { "id": "in", "type": "entry" },
                { "id": "gain", "type": "scale", "params": { "gain": "$factor" } },
                { "id": "out", "type": "exit" }
            ],
            "connections": [
                { "from_block": "in", "to_block": "gain" },
                { "from_block": "gain", "to_block": "out" }
            ]
        }],
        "blocks": [
            { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0] } },
            { "id": "stage", "type": "scope_ref", "params": {
                "scope": "amp",
                "variable_overrides": [{ "id": "factor", "value": "4.0" }]
            } },
            { "id": "dst", "type": "vector_sink_f32" }
        ],
        "connections": [
            { "from_block": "src", "to_block": "stage" },
            { "from_block": "stage", "to_block": "dst" }
        ]
    }"#;
    // The scope_ref's override beats the declared value...
    let mut loaded = load(scope, &LoadOptions::new()).unwrap();
    loaded.run();
    assert_eq!(collected(&loaded), [4.0]);
    // ...and a load-time value beats both.
    let mut loaded = load(scope, &LoadOptions::new().variable("stage.factor", 10.0)).unwrap();
    loaded.run();
    assert_eq!(collected(&loaded), [10.0]);
}

#[test]
fn conditions_round_trip_through_every_format() {
    let parsed = spec::parse(&wrap(PICK_SOURCE), SpecFormat::Json).unwrap();
    for format in SpecFormat::ALL {
        let text = spec::serialize(&parsed, format).unwrap();
        let back = spec::parse(&text, format).unwrap();
        assert_eq!(back, parsed, "{format:?}:\n{text}");
    }
    let literal = wrap(
        r#"{ "id": "global", "blocks": [{ "id": "dst", "type": "vector_sink_f32", "enabled": false }] }"#,
    );
    let parsed = spec::parse(&literal, SpecFormat::Json).unwrap();
    let json = spec::serialize(&parsed, SpecFormat::Json).unwrap();
    assert!(json.contains(r#""enabled": false"#), "{json}");
}
