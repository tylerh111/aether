//! Variables and params share one set of types, so any param can be fed
//! by a variable, and every value is checked against the param's limits.

use aether::blocks::VectorSink;
use aether::spec::{self, LoadError};
use aether::variable::{DataType, Value};

fn wrap(scope: &str) -> String {
    format!(
        r#"{{ "version": "{}", "name": "t", "scope": {scope} }}"#,
        spec::LIBRARY_VERSION
    )
}

/// `vector_source_f32` (items from `items`) → `vector_sink_f32`, with
/// one variable declared.
fn source_with(var_type: &str, var_value: &str) -> String {
    wrap(&format!(
        r#"{{ "id": "global",
            "variables": [{{ "id": "items", "type": "{var_type}", "value": "{var_value}" }}],
            "blocks": [
                {{ "id": "src", "type": "vector_source_f32", "params": {{ "items_f32": "$items" }} }},
                {{ "id": "dst", "type": "vector_sink_f32" }}
            ],
            "connections": [{{ "from_block": "src", "to_block": "dst" }}]
        }}"#
    ))
}

#[test]
fn list_variables_feed_list_params() {
    let mut loaded = spec::from_json(&source_with("f32_list", "1.5, 2.5")).unwrap();
    loaded.run();
    assert_eq!(
        loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
        &[1.5, 2.5]
    );
    // An i32 list widens to an f32 list.
    let mut loaded = spec::from_json(&source_with("i32_list", "[1, 2]")).unwrap();
    loaded.run();
    assert_eq!(
        loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
        &[1.0, 2.0]
    );
    // Anything else is still a type mismatch.
    match spec::from_json(&source_with("f32", "1.0")).unwrap_err() {
        LoadError::VariableTypeMismatch {
            expected, found, ..
        } => {
            assert_eq!(expected, "f32_list");
            assert_eq!(found, "f32");
        }
        e => panic!("unexpected {e}"),
    }
}

#[test]
fn list_variables_can_be_overridden_at_load_time() {
    let options = spec::LoadOptions::new().variable("items", "4, 5");
    let mut loaded = spec::build_with(
        spec::parse(&source_with("f32_list", "1.0"), spec::SpecFormat::Json).unwrap(),
        &options,
    )
    .unwrap();
    loaded.run();
    assert_eq!(
        loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
        &[4.0, 5.0]
    );
}

fn average_with(window: &str, variables: &str) -> String {
    wrap(&format!(
        r#"{{ "id": "global",
            "variables": [{variables}],
            "blocks": [
                {{ "id": "src", "type": "vector_source_f32", "params": {{ "items_f32": [2, 4, 6] }} }},
                {{ "id": "avg", "type": "moving_average", "params": {{ "window": {window} }} }},
                {{ "id": "dst", "type": "vector_sink_f32" }}
            ],
            "connections": [
                {{ "from_block": "src", "to_block": "avg" }},
                {{ "from_block": "avg", "to_block": "dst" }}
            ]
        }}"#
    ))
}

#[test]
fn usize_variables_feed_usize_params() {
    let mut loaded = spec::from_json(&average_with(
        r#""$w""#,
        r#"{ "id": "w", "type": "usize", "value": "2" }"#,
    ))
    .unwrap();
    loaded.run();
    assert_eq!(
        loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
        &[2.0, 3.0, 5.0]
    );
    assert_eq!(loaded.variable("w"), Some(Value::Usize(2)));
}

#[test]
fn limits_are_checked_at_load_time() {
    let err = spec::from_json(&average_with("0", "")).unwrap_err();
    assert!(
        matches!(
            &err,
            LoadError::InvalidParamValue {
                param: "window",
                ..
            }
        ),
        "{err}"
    );
    assert!(
        err.to_string().contains("less than the minimum, 1"),
        "{err}"
    );

    // A variable's value is checked against the param it feeds.
    let err = spec::from_json(&average_with(
        r#""$w""#,
        r#"{ "id": "w", "type": "i32", "value": "-3" }"#,
    ))
    .unwrap_err();
    assert!(err.to_string().contains("not -3"), "{err}");
}

#[test]
fn values_convert_where_nothing_is_lost() {
    assert_eq!(Value::I32(3).coerce(DataType::F32), Ok(Value::F32(3.0)));
    assert_eq!(Value::I32(3).coerce(DataType::Usize), Ok(Value::Usize(3)));
    assert!(Value::I32(-3).coerce(DataType::Usize).is_err());
    assert_eq!(Value::Usize(3).coerce(DataType::I32), Ok(Value::I32(3)));
    assert!(Value::F32(1.5).coerce(DataType::I32).is_err());
    assert_eq!(
        Value::I32List(vec![1, 2]).coerce(DataType::F32List),
        Ok(Value::F32List(vec![1.0, 2.0]))
    );
    assert_eq!(
        Value::from("a.csv").coerce(DataType::Path),
        Ok(Value::String("a.csv".into()))
    );
    assert_eq!(
        Value::from("[1, 2]").coerce(DataType::I32List),
        Ok(Value::I32List(vec![1, 2]))
    );
}

#[test]
fn every_value_reads_back_from_its_text() {
    let values = [
        Value::I32(-4),
        Value::F32(1.0),
        Value::Usize(7),
        Value::Bool(true),
        Value::String("hi".into()),
        Value::F32List(vec![1.0, 2.5]),
        Value::I32List(vec![]),
        Value::I32List(vec![3, -1]),
    ];
    for value in values {
        let text = value.to_string();
        assert_eq!(
            Value::parse(value.data_type(), &text),
            Ok(value.clone()),
            "{text}"
        );
    }
    for t in DataType::ALL {
        assert_eq!(t.name().parse::<DataType>(), Ok(t));
    }
}
