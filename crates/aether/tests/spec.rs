//! Integration tests for [`aether::spec`]: loading flowgraphs from JSON,
//! TOML, and XML, exercised entirely through the public API.

use aether::blocks::VectorSink;
use aether::spec::{self, LoadError, LoadedFlowgraph};
use aether::variable::Value;

fn signal_pipeline_json() -> String {
    format!(
        r#"{{
          "version": "{v}",
          "name": "signal_pipeline",
          "scope": {{
            "id": "global",
            "variables": [
              {{ "id": "sample_rate", "type": "f32", "value": "100.0" }},
              {{ "id": "gain_var", "type": "f32", "value": "0.5" }}
            ],
            "blocks": [
              {{ "id": "tone", "type": "signal_source",
                "params": {{ "frequency_hz": "5.0", "sample_rate_hz": "$sample_rate", "amplitude": "1.0", "num_samples": "20" }} }},
              {{ "id": "gain", "type": "scale", "params": {{ "gain": "$gain_var" }} }},
              {{ "id": "smooth", "type": "moving_average", "params": {{ "window": "4" }} }},
              {{ "id": "capture", "type": "vector_sink_f32" }}
            ],
            "connections": [
              {{ "from_block": "tone", "to_block": "gain" }},
              {{ "from_block": "gain", "to_block": "smooth" }},
              {{ "from_block": "smooth", "to_block": "capture" }}
            ]
          }}
        }}"#,
        v = spec::LIBRARY_VERSION
    )
}

fn signal_pipeline_toml() -> String {
    format!(
        r#"
        version = "{v}"
        name = "signal_pipeline"

        [scope]
        id = "global"

        [[scope.variables]]
        id = "sample_rate"
        type = "f32"
        value = "100.0"

        [[scope.variables]]
        id = "gain_var"
        type = "f32"
        value = "0.5"

        [[scope.blocks]]
        id = "tone"
        type = "signal_source"
        [scope.blocks.params]
        frequency_hz = "5.0"
        sample_rate_hz = "$sample_rate"
        amplitude = "1.0"
        num_samples = "20"

        [[scope.blocks]]
        id = "gain"
        type = "scale"
        [scope.blocks.params]
        gain = "$gain_var"

        [[scope.blocks]]
        id = "smooth"
        type = "moving_average"
        [scope.blocks.params]
        window = "4"

        [[scope.blocks]]
        id = "capture"
        type = "vector_sink_f32"

        [[scope.connections]]
        from_block = "tone"
        to_block = "gain"

        [[scope.connections]]
        from_block = "gain"
        to_block = "smooth"

        [[scope.connections]]
        from_block = "smooth"
        to_block = "capture"
        "#,
        v = spec::LIBRARY_VERSION
    )
}

fn signal_pipeline_xml() -> String {
    format!(
        r#"
        <flowgraph>
          <version>{v}</version>
          <name>signal_pipeline</name>
          <scope>
            <id>global</id>
            <variables>
              <id>sample_rate</id>
              <type>f32</type>
              <value>100.0</value>
            </variables>
            <variables>
              <id>gain_var</id>
              <type>f32</type>
              <value>0.5</value>
            </variables>
            <blocks>
              <id>tone</id>
              <type>signal_source</type>
              <params>
                <frequency_hz>5.0</frequency_hz>
                <sample_rate_hz>$sample_rate</sample_rate_hz>
                <amplitude>1.0</amplitude>
                <num_samples>20</num_samples>
              </params>
            </blocks>
            <blocks>
              <id>gain</id>
              <type>scale</type>
              <params><gain>$gain_var</gain></params>
            </blocks>
            <blocks>
              <id>smooth</id>
              <type>moving_average</type>
              <params><window>4</window></params>
            </blocks>
            <blocks>
              <id>capture</id>
              <type>vector_sink_f32</type>
            </blocks>
            <connections><from_block>tone</from_block><to_block>gain</to_block></connections>
            <connections><from_block>gain</from_block><to_block>smooth</to_block></connections>
            <connections><from_block>smooth</from_block><to_block>capture</to_block></connections>
          </scope>
        </flowgraph>
        "#,
        v = spec::LIBRARY_VERSION
    )
}

fn assert_signal_pipeline_output(mut loaded: LoadedFlowgraph) {
    assert_eq!(loaded.name, "signal_pipeline");
    loaded.run();
    let data = loaded.get::<VectorSink<f32>>("capture").unwrap().data();
    assert_eq!(data.len(), 20);
    assert!((data[0] - 0.0).abs() < 1e-4);
    assert!((data[6] - 0.4639).abs() < 1e-3);
}

#[test]
fn signal_pipeline_from_json() {
    assert_signal_pipeline_output(spec::from_json(&signal_pipeline_json()).unwrap());
}

#[test]
fn signal_pipeline_from_toml() {
    assert_signal_pipeline_output(spec::from_toml(&signal_pipeline_toml()).unwrap());
}

#[test]
fn signal_pipeline_from_xml() {
    assert_signal_pipeline_output(spec::from_xml(&signal_pipeline_xml()).unwrap());
}

fn vector_pipeline_json() -> String {
    format!(
        r#"{{
          "version": "{v}",
          "name": "vector_pipeline",
          "scope": {{
            "id": "global",
            "blocks": [
              {{ "id": "src", "type": "vector_source_i32", "params": {{ "items_i32": [1, 2, 3, 4, 5] }} }},
              {{ "id": "dst", "type": "vector_sink_i32" }}
            ],
            "connections": [{{ "from_block": "src", "to_block": "dst" }}]
          }}
        }}"#,
        v = spec::LIBRARY_VERSION
    )
}

fn vector_pipeline_toml() -> String {
    format!(
        r#"
        version = "{v}"
        name = "vector_pipeline"

        [scope]
        id = "global"

        [[scope.blocks]]
        id = "src"
        type = "vector_source_i32"
        [scope.blocks.params]
        items_i32 = [1, 2, 3, 4, 5]

        [[scope.blocks]]
        id = "dst"
        type = "vector_sink_i32"

        [[scope.connections]]
        from_block = "src"
        to_block = "dst"
        "#,
        v = spec::LIBRARY_VERSION
    )
}

fn vector_pipeline_xml() -> String {
    format!(
        r#"
        <flowgraph>
          <version>{v}</version>
          <name>vector_pipeline</name>
          <scope>
            <id>global</id>
            <blocks>
              <id>src</id>
              <type>vector_source_i32</type>
              <params>
                <items_i32>1</items_i32>
                <items_i32>2</items_i32>
                <items_i32>3</items_i32>
                <items_i32>4</items_i32>
                <items_i32>5</items_i32>
              </params>
            </blocks>
            <blocks>
              <id>dst</id>
              <type>vector_sink_i32</type>
            </blocks>
            <connections><from_block>src</from_block><to_block>dst</to_block></connections>
          </scope>
        </flowgraph>
        "#,
        v = spec::LIBRARY_VERSION
    )
}

fn assert_vector_pipeline_output(mut loaded: LoadedFlowgraph) {
    loaded.run();
    assert_eq!(
        loaded.get::<VectorSink<i32>>("dst").unwrap().data(),
        &[1, 2, 3, 4, 5]
    );
}

#[test]
fn vector_pipeline_with_array_param_from_json() {
    assert_vector_pipeline_output(spec::from_json(&vector_pipeline_json()).unwrap());
}

#[test]
fn vector_pipeline_with_array_param_from_toml() {
    assert_vector_pipeline_output(spec::from_toml(&vector_pipeline_toml()).unwrap());
}

#[test]
fn vector_pipeline_with_array_param_from_xml() {
    assert_vector_pipeline_output(spec::from_xml(&vector_pipeline_xml()).unwrap());
}

fn wrap(scope_json: &str) -> String {
    format!(
        r#"{{"version":"{v}","name":"t","scope":{scope_json}}}"#,
        v = spec::LIBRARY_VERSION
    )
}

#[test]
fn version_mismatch_is_reported() {
    let spec_str = r#"{"version":"999.999.999","name":"t","scope":{"id":"global"}}"#;
    let err = spec::from_json(spec_str).unwrap_err();
    assert!(matches!(err, LoadError::VersionMismatch { .. }));
}

#[test]
fn scope_id_alias_name_is_accepted() {
    let spec_str = wrap(r#"{"name":"global","blocks":[],"connections":[]}"#);
    spec::from_json(&spec_str).unwrap();
}

#[test]
fn unknown_block_kind_is_reported() {
    let spec_str =
        wrap(r#"{"id":"global","blocks":[{"id":"a","type":"not_a_real_block"}],"connections":[]}"#);
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::UnknownBlockKind { .. }));
}

#[test]
fn missing_param_is_reported() {
    let spec_str = wrap(
        r#"{"id":"global","blocks":[{"id":"a","type":"scale","params":{}}],"connections":[]}"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::MissingParam { .. }));
}

#[test]
fn duplicate_block_id_is_reported() {
    let spec_str = wrap(
        r#"{"id":"global","blocks":[
            {"id":"a","type":"vector_sink_i32"},
            {"id":"a","type":"vector_sink_f32"}
        ],"connections":[]}"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::DuplicateBlockId(_)));
}

#[test]
fn unknown_connection_endpoint_is_reported() {
    let spec_str = wrap(
        r#"{"id":"global","blocks":[{"id":"a","type":"vector_sink_i32"}],
            "connections":[{"from_block":"ghost","to_block":"a"}]}"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::UnknownBlockId(_)));
}

#[test]
fn connect_type_mismatch_is_reported() {
    let spec_str = wrap(
        r#"{"id":"global","blocks":[
            {"id":"a","type":"vector_source_i32","params":{"items_i32":[1]}},
            {"id":"b","type":"vector_sink_f32"}
        ],"connections":[{"from_block":"a","to_block":"b"}]}"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::Connect(_)));
}

#[test]
fn unsupported_extension_is_reported() {
    let dir = std::env::temp_dir();
    let path = dir.join("aether_spec_test_file.yaml");
    std::fs::write(&path, "name: t").unwrap();
    let err = spec::from_file(&path).unwrap_err();
    std::fs::remove_file(&path).ok();
    assert!(matches!(err, LoadError::UnsupportedExtension(_)));
}

#[test]
fn variable_is_resolved_into_referencing_param() {
    let mut loaded = spec::from_json(&signal_pipeline_json()).unwrap();
    assert_eq!(loaded.variable("sample_rate"), Some(&Value::F32(100.0)));
    loaded.run();
    let data = loaded.get::<VectorSink<f32>>("capture").unwrap().data();
    assert!(data.iter().all(|v| v.abs() <= 0.5 + 1e-6));
}

#[test]
fn unknown_variable_reference_is_reported() {
    let spec_str = wrap(
        r#"{"id":"global","blocks":[
            {"id":"a","type":"scale","params":{"gain":"$ghost"}}
        ],"connections":[]}"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::UnknownVariable { .. }));
}

#[test]
fn variable_type_mismatch_is_reported() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "variables": [{ "id": "name", "type": "string", "value": "hello" }],
            "blocks": [{"id":"a","type":"scale","params":{"gain":"$name"}}],
            "connections": []
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::VariableTypeMismatch { .. }));
}

#[test]
fn duplicate_variable_id_is_reported() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "variables": [
                { "id": "v", "type": "f32", "value": "1.0" },
                { "id": "v", "type": "i32", "value": "2" }
            ],
            "blocks": [],
            "connections": []
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::DuplicateVariableId(_)));
}

#[test]
fn invalid_variable_type_is_reported() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "variables": [{ "id": "v", "type": "not_a_type", "value": "1" }],
            "blocks": [],
            "connections": []
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::InvalidVariableType { .. }));
}

#[test]
fn invalid_variable_value_is_reported() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "variables": [{ "id": "v", "type": "i32", "value": "not_a_number" }],
            "blocks": [],
            "connections": []
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::InvalidVariableValue { .. }));
}

#[test]
fn invalid_param_literal_is_reported() {
    let spec_str = wrap(
        r#"{"id":"global","blocks":[
            {"id":"a","type":"scale","params":{"gain":"not_a_number"}}
        ],"connections":[]}"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::InvalidParamValue { .. }));
}

// --- Multiple inputs / fan-out -----------------------------------------

#[test]
fn add_block_sums_two_inputs() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "blocks": [
                {"id":"x","type":"vector_source_f32","params":{"items_f32":[1.0,2.0,3.0]}},
                {"id":"y","type":"vector_source_f32","params":{"items_f32":[10.0,20.0,30.0]}},
                {"id":"sum","type":"add"},
                {"id":"dst","type":"vector_sink_f32"}
            ],
            "connections": [
                {"from_block":"x","to_block":"sum","to_port":0},
                {"from_block":"y","to_block":"sum","to_port":1},
                {"from_block":"sum","to_block":"dst"}
            ]
        }"#,
    );
    let mut loaded = spec::from_json(&spec_str).unwrap();
    loaded.run();
    assert_eq!(
        loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
        &[11.0, 22.0, 33.0]
    );
}

#[test]
fn other_operator_blocks_are_registered() {
    // x = [10, 8, 9], y = [2, 4, 3]
    for (kind, expected) in [
        ("subtract", [8.0f32, 4.0, 6.0]),
        ("multiply", [20.0, 32.0, 27.0]),
        ("divide", [5.0, 2.0, 3.0]),
        ("max", [10.0, 8.0, 9.0]),
        ("min", [2.0, 4.0, 3.0]),
    ] {
        let spec_str = wrap(&format!(
            r#"{{
                "id": "global",
                "blocks": [
                    {{"id":"x","type":"vector_source_f32","params":{{"items_f32":[10.0,8.0,9.0]}}}},
                    {{"id":"y","type":"vector_source_f32","params":{{"items_f32":[2.0,4.0,3.0]}}}},
                    {{"id":"op","type":"{kind}"}},
                    {{"id":"dst","type":"vector_sink_f32"}}
                ],
                "connections": [
                    {{"from_block":"x","to_block":"op","to_port":0}},
                    {{"from_block":"y","to_block":"op","to_port":1}},
                    {{"from_block":"op","to_block":"dst"}}
                ]
            }}"#
        ));
        let mut loaded = spec::from_json(&spec_str).unwrap();
        loaded.run();
        assert_eq!(
            loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
            &expected,
            "kind = {kind}"
        );
    }
}

#[test]
fn one_output_fans_out_to_two_connections() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "blocks": [
                {"id":"src","type":"vector_source_i32","params":{"items_i32":[1,2,3]}},
                {"id":"a","type":"vector_sink_i32"},
                {"id":"b","type":"vector_sink_i32"}
            ],
            "connections": [
                {"from_block":"src","to_block":"a"},
                {"from_block":"src","to_block":"b"}
            ]
        }"#,
    );
    let mut loaded = spec::from_json(&spec_str).unwrap();
    loaded.run();
    assert_eq!(
        loaded.get::<VectorSink<i32>>("a").unwrap().data(),
        &[1, 2, 3]
    );
    assert_eq!(
        loaded.get::<VectorSink<i32>>("b").unwrap().data(),
        &[1, 2, 3]
    );
}

// --- Scopes: nesting, visibility, and reuse -----------------------------

#[test]
fn scope_is_instantiated_twice_with_independent_overrides() {
    let spec_str = wrap(
        r#"{
          "id": "global",
          "scopes": [{
            "id": "double_it",
            "variables": [{ "id": "factor", "type": "f32", "value": "2.0" }],
            "blocks": [
              { "id": "in", "type": "entry" },
              { "id": "mul", "type": "scale", "params": { "gain": "$factor" } },
              { "id": "out", "type": "exit" }
            ],
            "connections": [
              { "from_block": "in", "to_block": "mul" },
              { "from_block": "mul", "to_block": "out" }
            ]
          }],
          "blocks": [
            { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0, 2.0, 3.0] } },
            { "id": "stage1", "type": "scope_ref", "params": { "scope": "double_it" } },
            { "id": "stage2", "type": "scope_ref", "params": {
                "scope": "double_it",
                "variable_overrides": [{ "id": "factor", "value": "10.0" }]
            } },
            { "id": "dst", "type": "vector_sink_f32" }
          ],
          "connections": [
            { "from_block": "src", "to_block": "stage1" },
            { "from_block": "stage1", "to_block": "stage2" },
            { "from_block": "stage2", "to_block": "dst" }
          ]
        }"#,
    );
    let mut loaded = spec::from_json(&spec_str).unwrap();

    assert!(loaded.block_id("stage1.in").is_none());
    assert!(loaded.block_id("stage1.out").is_none());
    assert_eq!(loaded.variable("stage1.factor"), Some(&Value::F32(2.0)));
    assert_eq!(loaded.variable("stage2.factor"), Some(&Value::F32(10.0)));

    loaded.run();
    // [1,2,3] -> x2 (stage1) -> [2,4,6] -> x10 (stage2, overridden) -> [20,40,60]
    assert_eq!(
        loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
        &[20.0, 40.0, 60.0]
    );
}

#[test]
fn nested_scope_sees_ancestor_variable_two_levels_up() {
    // "amp" is declared on the global scope; the deeply-nested "leaf"
    // scope's block references it via `$amp` despite never declaring it
    // itself, and despite the intermediate "middle" scope in between
    // declaring nothing at all. "leaf" is itself only declared inside
    // "middle" (not globally), so resolving it also proves
    // scope-definition lookup walks outward the same way variable
    // lookup does.
    let spec_str = wrap(
        r#"{
          "id": "global",
          "variables": [{ "id": "amp", "type": "f32", "value": "3.0" }],
          "scopes": [{
            "id": "middle",
            "scopes": [{
              "id": "leaf",
              "blocks": [
                { "id": "in", "type": "entry" },
                { "id": "mul", "type": "scale", "params": { "gain": "$amp" } },
                { "id": "out", "type": "exit" }
              ],
              "connections": [
                { "from_block": "in", "to_block": "mul" },
                { "from_block": "mul", "to_block": "out" }
              ]
            }],
            "blocks": [
              { "id": "inner", "type": "scope_ref", "params": { "scope": "leaf" } }
            ],
            "connections": []
          }],
          "blocks": [
            { "id": "outer_src", "type": "vector_source_f32", "params": { "items_f32": [1.0] } },
            { "id": "stage", "type": "scope_ref", "params": { "scope": "middle" } }
          ],
          "connections": []
        }"#,
    );
    // "middle" never wires "inner"'s entry/exit into anything of its
    // own, which is fine -- a scope_ref need not be connected. The spec
    // loading successfully at all proves both lookups worked.
    let loaded = spec::from_json(&spec_str).unwrap();
    assert_eq!(loaded.variable("amp"), Some(&Value::F32(3.0)));
    // "leaf" is nested two levels deep: global -> stage(middle) ->
    // inner(leaf) -> mul.
    assert!(loaded.block_id("stage.inner.mul").is_some());
}

#[test]
fn scope_cannot_reference_ancestor_block_directly() {
    let spec_str = wrap(
        r#"{
          "id": "global",
          "scopes": [{
            "id": "s",
            "blocks": [
              { "id": "in", "type": "entry" },
              { "id": "out", "type": "exit" }
            ],
            "connections": [
              { "from_block": "in", "to_block": "outer_src" },
              { "from_block": "outer_src", "to_block": "out" }
            ]
          }],
          "blocks": [
            { "id": "outer_src", "type": "vector_source_f32", "params": { "items_f32": [1.0] } },
            { "id": "stage", "type": "scope_ref", "params": { "scope": "s" } }
          ],
          "connections": []
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::UnknownBlockId(_)));
}

#[test]
fn shadowed_variable_uses_closest_declaration() {
    let spec_str = wrap(
        r#"{
          "id": "global",
          "variables": [{ "id": "gain_var", "type": "f32", "value": "1.0" }],
          "scopes": [{
            "id": "s",
            "variables": [{ "id": "gain_var", "type": "f32", "value": "9.0" }],
            "blocks": [
              { "id": "in", "type": "entry" },
              { "id": "mul", "type": "scale", "params": { "gain": "$gain_var" } },
              { "id": "out", "type": "exit" }
            ],
            "connections": [
              { "from_block": "in", "to_block": "mul" },
              { "from_block": "mul", "to_block": "out" }
            ]
          }],
          "blocks": [
            { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [2.0] } },
            { "id": "stage", "type": "scope_ref", "params": { "scope": "s" } },
            { "id": "dst", "type": "vector_sink_f32" }
          ],
          "connections": [
            { "from_block": "src", "to_block": "stage" },
            { "from_block": "stage", "to_block": "dst" }
          ]
        }"#,
    );
    let mut loaded = spec::from_json(&spec_str).unwrap();
    loaded.run();
    // Uses the scope's own gain_var (9.0), not the global one (1.0).
    assert_eq!(
        loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
        &[18.0]
    );
}

#[test]
fn duplicate_scope_id_is_reported() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "scopes": [
                {"id":"s","blocks":[],"connections":[]},
                {"id":"s","blocks":[],"connections":[]}
            ],
            "blocks": [],
            "connections": []
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::Scope { .. }));
}

#[test]
fn unknown_scope_reference_is_reported() {
    let spec_str = wrap(
        r#"{"id":"global","blocks":[
            {"id":"a","type":"scope_ref","params":{"scope":"ghost"}}
        ],"connections":[]}"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::Scope { .. }));
}

#[test]
fn scope_ref_missing_scope_param_is_reported() {
    let spec_str =
        wrap(r#"{"id":"global","blocks":[{"id":"a","type":"scope_ref"}],"connections":[]}"#);
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::MissingParam { .. }));
}

#[test]
fn scope_cycle_is_reported() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "scopes": [
                { "id": "a", "blocks": [{"id":"ref_b","type":"scope_ref","params":{"scope":"b"}}], "connections": [] },
                { "id": "b", "blocks": [{"id":"ref_a","type":"scope_ref","params":{"scope":"a"}}], "connections": [] }
            ],
            "blocks": [{"id":"top","type":"scope_ref","params":{"scope":"a"}}],
            "connections": []
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::Scope { .. }));
}

#[test]
fn entry_outside_scope_is_reported() {
    let spec_str =
        wrap(r#"{"id":"global","blocks":[{"id":"in","type":"entry"}],"connections":[]}"#);
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::Scope { .. }));
}

#[test]
fn unconnected_entry_is_reported() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "scopes": [{
                "id": "s",
                "blocks": [
                    {"id":"in","type":"entry"},
                    {"id":"out","type":"exit"},
                    {"id":"mid","type":"vector_sink_f32"}
                ],
                "connections": []
            }],
            "blocks": [{"id":"ref","type":"scope_ref","params":{"scope":"s"}}],
            "connections": []
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::Scope { .. }));
}

#[test]
fn ambiguous_entry_is_reported() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "scopes": [{
                "id": "s",
                "blocks": [
                    {"id":"in","type":"entry"},
                    {"id":"a","type":"vector_sink_f32"},
                    {"id":"b","type":"vector_sink_f32"},
                    {"id":"out","type":"exit"}
                ],
                "connections": [
                    {"from_block":"in","to_block":"a"},
                    {"from_block":"in","to_block":"b"}
                ]
            }],
            "blocks": [{"id":"ref","type":"scope_ref","params":{"scope":"s"}}],
            "connections": []
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::Scope { .. }));
}

#[test]
fn entry_directly_to_exit_is_reported() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "scopes": [{
                "id": "s",
                "blocks": [{"id":"in","type":"entry"}, {"id":"out","type":"exit"}],
                "connections": [{"from_block":"in","to_block":"out"}]
            }],
            "blocks": [{"id":"ref","type":"scope_ref","params":{"scope":"s"}}],
            "connections": []
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::Scope { .. }));
}

#[test]
fn unknown_variable_override_is_reported() {
    let spec_str = wrap(
        r#"{
          "id": "global",
          "scopes": [{
            "id": "s",
            "variables": [{ "id": "factor", "type": "f32", "value": "2.0" }],
            "blocks": [],
            "connections": []
          }],
          "blocks": [{"id":"ref","type":"scope_ref","params":{
            "scope":"s",
            "variable_overrides":[{"id":"ghost","value":"1.0"}]
          }}],
          "connections": []
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::Scope { .. }));
}

#[test]
fn out_of_range_scope_ref_port_is_reported() {
    let spec_str = wrap(
        r#"{
          "id": "global",
          "scopes": [{
            "id": "s",
            "blocks": [
              { "id": "in", "type": "entry" },
              { "id": "mul", "type": "scale", "params": { "gain": "1.0" } },
              { "id": "out", "type": "exit" }
            ],
            "connections": [
              { "from_block": "in", "to_block": "mul" },
              { "from_block": "mul", "to_block": "out" }
            ]
          }],
          "blocks": [
            { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0] } },
            { "id": "stage", "type": "scope_ref", "params": { "scope": "s" } }
          ],
          "connections": [
            { "from_block": "src", "from_port": 0, "to_block": "stage", "to_port": 1 }
          ]
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::Scope { .. }));
}

// --- Messages, variable access, and settings -------------------------

#[test]
fn message_connections_wire_a_threshold_alert_to_a_message_log() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "blocks": [
                {"id":"src","type":"vector_source_f32","params":{"items_f32":[1.0,10.0,2.0]}},
                {"id":"t","type":"threshold","params":{"threshold":"5.0"}},
                {"id":"data","type":"vector_sink_f32"},
                {"id":"log","type":"message_log"}
            ],
            "connections": [
                {"from_block":"src","to_block":"t"},
                {"from_block":"t","to_block":"data"}
            ],
            "message_connections": [
                {"from_block":"t","to_block":"log"}
            ]
        }"#,
    );
    // Loading and running successfully (rather than failing to connect,
    // or hanging) is the assertion: message_connections is a separate
    // connection space from connections, and a message-only block
    // (message_log) reporting WorkStatus::Done immediately still has to
    // keep receiving messages every round without the scheduler
    // stopping early.
    let mut loaded = spec::from_json(&spec_str).unwrap();
    loaded.run();
    assert_eq!(
        loaded.get::<VectorSink<f32>>("data").unwrap().data(),
        &[1.0, 10.0, 2.0]
    );
}

#[test]
fn variable_access_specifier_is_validated() {
    let spec_str = wrap(
        r#"{
            "id": "global",
            "variables": [{ "id": "v", "type": "i32", "value": "1", "access": "not_a_specifier" }],
            "blocks": [],
            "connections": []
        }"#,
    );
    let err = spec::from_json(&spec_str).unwrap_err();
    assert!(matches!(err, LoadError::InvalidVariableAccess { .. }));
}

#[test]
fn variable_access_specifier_defaults_to_safe_and_accepts_unsafe() {
    // No `access` field at all, and an explicit "safe"/"unsafe" -- all
    // three should load without error (access is validated but doesn't
    // change how an ordinary $name param reference resolves).
    for access_json in ["", r#", "access": "safe""#, r#", "access": "unsafe""#] {
        let spec_str = wrap(&format!(
            r#"{{
                "id": "global",
                "variables": [{{ "id": "v", "type": "f32", "value": "2.0"{access_json} }}],
                "blocks": [{{"id":"s","type":"scale","params":{{"gain":"$v"}}}}],
                "connections": []
            }}"#
        ));
        spec::from_json(&spec_str).unwrap();
    }
}

#[test]
fn block_level_settings_overrides_scope_message_buffer() {
    // Two message_log blocks in the same scope, one with its own
    // settings.message_buffer overriding the scope-level default of 10.
    // Both just need to load successfully -- the actual drop-oldest
    // behavior itself is covered at the block level in
    // tests/messages.rs; this only proves the spec plumbs `settings`
    // from both BlockSpec and ScopeSpec through to construction.
    let spec_str = wrap(
        r#"{
            "id": "global",
            "settings": { "message_buffer": 10 },
            "blocks": [
                {"id":"log_default","type":"message_log"},
                {"id":"log_override","type":"message_log","settings":{"message_buffer":1}}
            ],
            "connections": []
        }"#,
    );
    spec::from_json(&spec_str).unwrap();
}
