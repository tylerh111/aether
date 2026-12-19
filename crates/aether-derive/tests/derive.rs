//! `#[derive(BlockParams)]` on a real block: its declarations, building
//! it from a catalog entry, and changing it while it runs.

use std::any::Any;
use std::marker::PhantomData;
use std::path::PathBuf;

use aether::blocks::{VectorSink, VectorSource};
use aether::catalog::{BlockDescriptor, BlockParams, Category};
use aether::control::{ControlError, ParamError, Writers};
use aether::spec::Params;
use aether::variable::{DataType, Value};
use aether::{Block, Flowgraph, InputPort, OutputPort, WorkStatus};
use aether_derive::BlockParams;

/// Limits every sample to [-limit, limit], counting how many it clips.
#[derive(BlockParams)]
struct Clip {
    name: String,
    /// The largest magnitude
    /// passed through.
    #[param(live, value = 1.0, at_least = 0, on_change = limit_changed)]
    limit: f32,
    /// How the output is labeled.
    #[param(id = "label", one_of = ["clip", "limit"], suggested = "clip")]
    tag: String,
    #[param(doc = "Where to log, if anywhere.", value = "")]
    log: PathBuf,
    /// Weights, for nothing in particular.
    #[param(live, value = [1, 2], at_most = 10)]
    weights: Vec<f32>,
    /// How many samples it has clipped.
    #[param(owned, value = 0)]
    clipped: usize,
    /// Added to every sample; only code may change it.
    #[param(writers = ["external"], value = -0.0)]
    offset: f32,
    /// Where results would go.
    #[param(type = "path", value = "out")]
    out_dir: String,
    changes: usize,
    input: InputPort,
    output: OutputPort,
}

impl Clip {
    fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            limit: 1.0,
            tag: "clip".into(),
            log: PathBuf::new(),
            weights: Vec::new(),
            clipped: 0,
            offset: 0.0,
            out_dir: String::new(),
            changes: 0,
            input: InputPort::new::<f32>(),
            output: OutputPort::new::<f32>(),
        }
    }

    fn limit_changed(&mut self) {
        self.changes += 1;
    }
}

impl Block for Clip {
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
        let mut any = false;
        while let Some(x) = self.input.pop::<f32>() {
            any = true;
            let y = x.clamp(-self.limit, self.limit) + self.offset;
            if y != x {
                self.clipped += 1;
            }
            self.output.push(y);
        }
        if any {
            WorkStatus::Ok
        } else if self.input.is_closed() {
            self.output.close();
            WorkStatus::Done
        } else {
            WorkStatus::Idle
        }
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
fn fields_become_param_descriptors() {
    let params = Clip::param_descriptors();
    let names: Vec<_> = params.iter().map(|p| p.name()).collect();
    assert_eq!(
        names,
        [
            "limit", "label", "log", "weights", "clipped", "offset", "out_dir"
        ]
    );

    let limit = &params[0];
    assert_eq!(limit.data_type(), DataType::F32);
    assert!(!limit.is_required());
    assert_eq!(limit.default(), "1.0");
    assert_eq!(limit.doc(), "The largest magnitude passed through.");
    assert!(limit.is_live());
    assert_eq!(limit.min(), Some(0.0));
    assert_eq!(limit.writable_by(), Writers::LIVE);

    let label = &params[1];
    assert_eq!(label.data_type(), DataType::String);
    assert!(label.is_required());
    assert_eq!(label.default(), "clip");
    assert_eq!(label.choices(), ["clip", "limit"]);
    assert!(!label.is_live());

    assert_eq!(params[2].data_type(), DataType::Path);
    assert_eq!(params[2].doc(), "Where to log, if anywhere.");
    assert_eq!(params[3].data_type(), DataType::F32List);
    assert_eq!(params[3].max(), Some(10.0));
    assert_eq!(params[3].default(), "1, 2");
    assert!(params[4].is_owned());
    assert_eq!(params[4].writable_by(), Writers::OWNER);
    assert_eq!(params[4].data_type(), DataType::Usize);
    assert_eq!(params[4].default(), "0");
    assert_eq!(params[5].writable_by(), Writers::EXTERNAL);
    assert_eq!(params[5].default(), "-0.0");
    assert_eq!(params[6].data_type(), DataType::Path);

    for p in &params {
        p.validate_literal(p.default())
            .unwrap_or_else(|e| panic!("{}: {e}", p.name()));
    }
}

#[test]
fn live_changes_are_converted_checked_and_reported() {
    let mut clip = Clip::new("clip");
    clip.apply_param("limit", &Value::from("0.5")).unwrap();
    assert_eq!(clip.limit, 0.5);
    assert_eq!(clip.changes, 1);
    clip.apply_param("limit", &Value::I32(2)).unwrap();
    assert_eq!(clip.limit, 2.0);

    let err = clip.apply_param("limit", &Value::F32(-1.0)).unwrap_err();
    assert!(
        matches!(&err, ParamError::Invalid(m) if m.contains("less than the minimum, 0")),
        "{err:?}"
    );
    let err = clip
        .apply_param("weights", &Value::F32List(vec![1.0, 11.0]))
        .unwrap_err();
    assert!(matches!(err, ParamError::Invalid(_)), "{err:?}");
    clip.apply_param("weights", &Value::I32List(vec![3, 4]))
        .unwrap();
    assert_eq!(clip.weights, [3.0, 4.0]);
    // Not live, owned, or not a param at all.
    for name in ["label", "clipped", "changes", "nope"] {
        assert_eq!(
            clip.apply_param(name, &Value::from("1")),
            Err(ParamError::Unknown),
            "{name}"
        );
    }
    assert_eq!(clip.changes, 2);

    assert_eq!(clip.param_value("limit"), Some(Value::F32(2.0)));
    assert_eq!(clip.param_value("label"), Some(Value::from("clip")));
    assert_eq!(clip.param_value("clipped"), Some(Value::Usize(0)));
    assert_eq!(clip.param_value("changes"), None);
}

fn clip_kind() -> BlockDescriptor {
    BlockDescriptor::new("clip", Category::Transform, "Limits every sample.")
        .with_params(Clip::param_descriptors())
        .input::<f32>()
        .output::<f32>()
        .build_with(|ctx| {
            let mut clip = Clip::new(&ctx.name());
            clip.read_params(ctx)?;
            Ok(Box::new(clip))
        })
}

#[test]
fn a_catalog_entry_can_read_every_param() {
    let kind = clip_kind();
    let params = Params::new()
        .with("limit", "0.25")
        .with("label", "limit")
        .with("log", "out.txt");
    let block = kind.instantiate("c", &params, None).unwrap();
    let clip = block.as_any().downcast_ref::<Clip>().unwrap();
    assert_eq!(clip.limit, 0.25);
    assert_eq!(clip.tag, "limit");
    assert_eq!(clip.log, PathBuf::from("out.txt"));
    assert_eq!(clip.weights, [1.0, 2.0]);
    assert_eq!(clip.out_dir, "out");

    // Limits apply when it's built, too.
    for (param, value) in [("limit", "-1"), ("label", "other")] {
        let params = Params::new().with("label", "clip").with(param, value);
        let Err(err) = kind.instantiate("c", &params, None) else {
            panic!("{param} = {value} was accepted");
        };
        assert!(err.to_string().contains(param), "{err}");
    }
}

#[test]
fn a_tunable_block_is_checked_by_the_flowgraph() {
    let mut fg = Flowgraph::new();
    let src = fg.add(VectorSource::new("src", vec![0.5_f32, 2.0, -3.0]));
    let clip = fg.add_tunable(Clip::new("clip"));
    let dst = fg.add(VectorSink::<f32>::new("dst"));
    fg.connect(src, 0, clip, 0).unwrap();
    fg.connect(clip, 0, dst, 0).unwrap();

    assert_eq!(fg.value("clip:limit"), Ok(Some(Value::F32(1.0))));
    assert_eq!(fg.value("clip:clipped"), Ok(Some(Value::Usize(0))));
    let handle = fg.handle();
    let err = handle.set("clip:limit", -2).unwrap_err();
    assert!(matches!(err, ControlError::InvalidValue { .. }), "{err}");
    let err = handle.set("clip:clipped", 3).unwrap_err();
    assert!(matches!(err, ControlError::NotPermitted { .. }), "{err}");
    let err = handle.set("clip:label", "limit").unwrap_err();
    assert!(matches!(err, ControlError::NotTunable { .. }), "{err}");

    handle.set("clip:limit", 1.5_f32).unwrap();
    handle.set("clip:offset", 1).unwrap();
    fg.run();
    assert_eq!(
        fg.get::<VectorSink<f32>>(dst).unwrap().data(),
        &[1.5, 2.5, -0.5]
    );
    assert_eq!(fg.value("clip:limit"), Ok(Some(Value::F32(1.5))));
}

/// Generics and a struct with no params work too.
#[derive(BlockParams)]
#[allow(dead_code)]
struct Typed<T: Clone + 'static> {
    #[param]
    count: usize,
    marker: PhantomData<T>,
}

#[derive(BlockParams)]
#[allow(dead_code)]
struct Nothing {
    state: u8,
}

#[test]
fn generics_and_empty_structs_derive() {
    let params = Typed::<f32>::param_descriptors();
    assert_eq!(params.len(), 1);
    assert_eq!(params[0].default(), "0");
    assert!(params[0].is_required());
    assert!(Nothing::param_descriptors().is_empty());
    let mut nothing = Nothing { state: 0 };
    assert_eq!(nothing.param_value("state"), None);
    assert_eq!(
        nothing.apply_param("state", &Value::I32(1)),
        Err(ParamError::Unknown)
    );
}
