//! The flowgraph's registry is the source of truth for live params: it
//! records each value a block accepts, refuses direct changes to params
//! that follow a variable or that the block owns, and lets blocks that
//! declare their params (`BlockParams`) be checked like catalog blocks.

use std::any::Any;

use aether::catalog::{BlockParams, BuildContext, ParamDescriptor};
use aether::control::{ControlError, ParamError, Writer, Writers};
use aether::spec::{self, LoadError, Params};
use aether::variable::{DataType, Value};
use aether::{Block, Flowgraph, InputPort, OutputPort, WorkStatus};

fn scale(fg: &mut Flowgraph, gain: &str) -> aether::BlockId {
    fg.add_kind("scale", "amp", &Params::new().with("gain", gain), None)
        .unwrap()
}

#[test]
fn the_registry_knows_live_params_from_the_start() {
    let mut fg = Flowgraph::new();
    let amp = scale(&mut fg, "0.5");
    assert_eq!(fg.param(amp, "gain"), Ok(Some(Value::F32(0.5))));
    assert_eq!(fg.param("amp", "gain"), Ok(Some(Value::F32(0.5))));
    assert!(matches!(
        fg.param("nope", "gain"),
        Err(ControlError::UnknownBlock(_))
    ));
    // Params that can't change aren't tracked.
    assert_eq!(fg.param("amp", "volume"), Ok(None));
}

#[test]
fn the_registry_records_values_once_the_block_accepts_them() {
    let mut fg = Flowgraph::new();
    scale(&mut fg, "0.5");
    let handle = fg.handle();
    handle.set_param("amp", "gain", 2).unwrap();
    // Queued, not applied yet.
    assert_eq!(handle.param("amp", "gain"), Ok(Some(Value::F32(0.5))));
    fg.run();
    assert_eq!(handle.param("amp", "gain"), Ok(Some(Value::F32(2.0))));
    fg.set_param("amp", "gain", "3").unwrap();
    assert_eq!(fg.param("amp", "gain"), Ok(Some(Value::F32(3.0))));
}

#[test]
fn a_param_that_follows_a_variable_is_set_through_it() {
    let mut fg = Flowgraph::new();
    scale(&mut fg, "0.5");
    fg.add_variable("volume", 2.0_f32).unwrap();
    fg.bind_variable("volume", "amp", "gain").unwrap();
    assert_eq!(fg.param("amp", "gain"), Ok(Some(Value::F32(2.0))));

    let err = fg.set_param("amp", "gain", 1.0_f32).unwrap_err();
    assert_eq!(
        err,
        ControlError::NotPermitted {
            target: "amp:gain".into(),
            writer: Writer::External,
            allowed: Writers::LIVE,
            follows: Some("volume".into()),
        }
    );
    assert!(
        err.to_string().contains("set the variable instead"),
        "{err}"
    );
    let err = fg.handle().set_param("amp", "gain", 1.0_f32).unwrap_err();
    assert!(
        matches!(
            err,
            ControlError::NotPermitted {
                follows: Some(_),
                ..
            }
        ),
        "{err}"
    );

    fg.set_variable("volume", 4.0_f32).unwrap();
    assert_eq!(fg.param("amp", "gain"), Ok(Some(Value::F32(4.0))));

    // One variable per param.
    fg.add_variable("other", 1.0_f32).unwrap();
    let err = fg.bind_variable("other", "amp", "gain").unwrap_err();
    assert!(
        matches!(
            err,
            ControlError::NotPermitted {
                follows: Some(_),
                ..
            }
        ),
        "{err}"
    );
    // Binding again to the same variable is fine.
    fg.bind_variable("volume", "amp", "gain").unwrap();
}

#[test]
fn spec_params_bound_to_live_variables_follow_them() {
    let text = format!(
        r#"{{ "version": "{}", "name": "t", "scope": {{ "id": "global",
            "variables": [{{ "id": "volume", "type": "f32", "value": "2.0", "live": true }}],
            "blocks": [{{ "id": "amp", "type": "scale", "params": {{ "gain": "$volume" }} }}]
        }} }}"#,
        spec::LIBRARY_VERSION
    );
    let mut loaded = spec::from_json(&text).unwrap();
    assert_eq!(loaded.param("amp", "gain"), Ok(Some(Value::F32(2.0))));
    let err = loaded.set_param("amp", "gain", 1.0_f32).unwrap_err();
    assert!(
        matches!(
            err,
            ControlError::NotPermitted {
                follows: Some(_),
                ..
            }
        ),
        "{err}"
    );
    loaded.set_variable("volume", 5).unwrap();
    assert_eq!(loaded.param("amp", "gain"), Ok(Some(Value::F32(5.0))));
}

/// Passes samples through, scaled to approach `target`, and tracks its
/// own `level`, which nothing else may set.
struct Leveler {
    name: String,
    target: f32,
    level: f32,
    input: InputPort,
    output: OutputPort,
}

impl Leveler {
    fn new(name: &str, target: f32) -> Self {
        Self {
            name: name.into(),
            target,
            level: 1.0,
            input: InputPort::new::<f32>(),
            output: OutputPort::new::<f32>(),
        }
    }
}

impl BlockParams for Leveler {
    fn param_descriptors() -> Vec<ParamDescriptor> {
        vec![
            ParamDescriptor::required("target", DataType::F32, "1.0", "Level to aim for.")
                .at_least(0.0)
                .live(),
            ParamDescriptor::optional("level", DataType::F32, "1.0", "The current level.").owned(),
        ]
    }

    fn param_value(&self, name: &str) -> Option<Value> {
        match name {
            "target" => Some(self.target.into()),
            "level" => Some(self.level.into()),
            _ => None,
        }
    }

    fn apply_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError> {
        match name {
            "target" => {
                self.target = value.to_f32()?;
                Ok(())
            }
            _ => Err(ParamError::Unknown),
        }
    }

    fn read_params(&mut self, ctx: &BuildContext) -> Result<(), LoadError> {
        self.target = ctx.f32("target")?;
        Ok(())
    }
}

impl Block for Leveler {
    fn name(&self) -> &str {
        &self.name
    }
    fn num_inputs(&self) -> usize {
        1
    }
    fn num_outputs(&self) -> usize {
        1
    }
    fn input(&self, _: usize) -> &InputPort {
        &self.input
    }
    fn output(&self, _: usize) -> &OutputPort {
        &self.output
    }
    fn work(&mut self) -> WorkStatus {
        WorkStatus::Done
    }
    fn set_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError> {
        self.apply_param(name, value)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[test]
fn blocks_that_declare_their_params_are_checked_like_catalog_blocks() {
    let mut fg = Flowgraph::new();
    let id = fg.add_tunable(Leveler::new("lev", 0.5));
    assert_eq!(fg.param(id, "target"), Ok(Some(Value::F32(0.5))));
    assert_eq!(fg.param(id, "level"), Ok(Some(Value::F32(1.0))));

    let handle = fg.handle();
    // Checked before queuing: limits, type, and liveness.
    let err = handle.set_param("lev", "target", -1).unwrap_err();
    assert!(
        err.to_string().contains("less than the minimum, 0"),
        "{err}"
    );
    let err = handle.set_param("lev", "target", "loud").unwrap_err();
    assert!(matches!(err, ControlError::InvalidValue { .. }), "{err}");
    let err = handle.set_param("lev", "nope", 1).unwrap_err();
    assert!(matches!(err, ControlError::NotTunable { .. }), "{err}");
    handle.set_param("lev", "target", 2).unwrap();
    fg.run();
    assert_eq!(fg.param(id, "target"), Ok(Some(Value::F32(2.0))));
}

#[test]
fn owned_params_can_be_read_and_published_but_not_set() {
    let mut fg = Flowgraph::new();
    fg.add_tunable(Leveler::new("lev", 0.5));
    let handle = fg.handle();

    let err = handle.set_param("lev", "level", 2.0_f32).unwrap_err();
    assert_eq!(
        err,
        ControlError::NotPermitted {
            target: "lev:level".into(),
            writer: Writer::External,
            allowed: Writers::OWNER,
            follows: None,
        }
    );
    assert!(
        err.to_string().contains("can be read, but not set"),
        "{err}"
    );
    fg.add_variable("level", 1.0_f32).unwrap();
    let err = fg.bind_variable("level", "lev", "level").unwrap_err();
    assert!(
        matches!(
            err,
            ControlError::NotPermitted {
                writer: Writer::Follow,
                ..
            }
        ),
        "{err}"
    );

    // The block publishes its own changes.
    handle.publish_param("lev", "level", 0.25_f32).unwrap();
    assert_eq!(handle.param("lev", "level"), Ok(Some(Value::F32(0.25))));
    // Only owned params can be published.
    let err = handle.publish_param("lev", "target", 1.0_f32).unwrap_err();
    assert!(
        matches!(
            err,
            ControlError::NotPermitted {
                writer: Writer::Owner,
                ..
            }
        ),
        "{err}"
    );
    let err = handle.publish_param("lev", "nothing", 1.0_f32).unwrap_err();
    assert!(
        err.to_string().contains("only a param the block owns"),
        "{err}"
    );
}

#[test]
fn blocks_that_declare_nothing_report_values_once_set() {
    let mut fg = Flowgraph::new();
    let amp = fg.add(aether::blocks::Scale::new("amp", 1.0));
    assert_eq!(fg.param(amp, "gain"), Ok(None));
    fg.set_param(amp, "gain", 3.0_f32).unwrap();
    assert_eq!(fg.param(amp, "gain"), Ok(Some(Value::F32(3.0))));
}
