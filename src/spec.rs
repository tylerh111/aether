//! Loading a [`Flowgraph`] from a data file (JSON, TOML, or XML) instead
//! of building it in code.
//!
//! A spec file lists the blocks to create and the connections between
//! them:
//!
//! ```json
//! {
//!   "blocks": [
//!     { "id": "src", "type": "vector_source_i32", "params": { "items_i32": [1, 2, 3] } },
//!     { "id": "dst", "type": "vector_sink_i32" }
//!   ],
//!   "connections": [
//!     { "from_block": "src", "to_block": "dst" }
//!   ]
//! }
//! ```
//!
//! Only blocks that can be fully described by data — not the closure-based
//! [`crate::blocks::Map`] — can be loaded this way. The supported `type`
//! values are listed on [`build_block`].
//!
//! `from_port` / `to_port` default to `0`, which covers every sample
//! block (they all have at most one input and one output).
//!
//! A spec can also declare named [`variable::Variable`](crate::variable::Variable)s
//! with an explicit primitive [`DataType`](crate::variable::DataType), and
//! scalar block params can reference one by name with a `$` prefix
//! instead of embedding a literal:
//!
//! ```json
//! {
//!   "variables": [
//!     { "id": "gain_var", "type": "f32", "value": "0.5" }
//!   ],
//!   "blocks": [
//!     { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0, 2.0] } },
//!     { "id": "gain", "type": "scale", "params": { "gain": "$gain_var" } },
//!     { "id": "dst", "type": "vector_sink_f32" }
//!   ],
//!   "connections": [
//!     { "from_block": "src", "to_block": "gain" },
//!     { "from_block": "gain", "to_block": "dst" }
//!   ]
//! }
//! ```
//!
//! [`from_json`], [`from_toml`], [`from_xml`], and [`from_file`] all
//! return a [`LoadedFlowgraph`], which keeps the mapping from each
//! block's spec-file `id` to its runtime [`BlockId`] so you can pull
//! results back out by name after [`LoadedFlowgraph::run`]:
//!
//! ```
//! use aether::blocks::VectorSink;
//!
//! let spec = r#"{
//!     "blocks": [
//!         { "id": "src", "type": "vector_source_i32", "params": { "items_i32": [1, 2, 3] } },
//!         { "id": "dst", "type": "vector_sink_i32" }
//!     ],
//!     "connections": [{ "from_block": "src", "to_block": "dst" }]
//! }"#;
//!
//! let mut loaded = aether::spec::from_json(spec).unwrap();
//! loaded.run();
//! assert_eq!(loaded.get::<VectorSink<i32>>("dst").unwrap().data(), &[1, 2, 3]);
//! ```

use std::collections::HashMap;
use std::fmt;
use std::path::Path;

use serde::Deserialize;

use crate::blocks::{MovingAverage, PrintSink, Scale, SignalSource, VectorSink, VectorSource};
use crate::flowgraph::{BlockId, ConnectError};
use crate::variable::{DataType, Value, Variable};
use crate::{Block, Flowgraph};

/// The top-level shape of a flowgraph spec file, shared by all three
/// supported formats.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FlowgraphSpec {
    #[serde(default)]
    pub variables: Vec<VariableSpec>,
    #[serde(default)]
    pub blocks: Vec<BlockSpec>,
    #[serde(default)]
    pub connections: Vec<ConnectionSpec>,
}

/// One variable to declare, identified within the spec by `id`. `type`
/// must be one of [`DataType`]'s primitives; `value` is parsed according
/// to it.
#[derive(Debug, Deserialize)]
pub struct VariableSpec {
    pub id: String,
    #[serde(rename = "type")]
    pub data_type: String,
    pub value: String,
}

/// One block to construct, identified within the spec by `id`.
#[derive(Debug, Deserialize)]
pub struct BlockSpec {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub params: Params,
}

/// Constructor parameters for every supported block kind, flattened into
/// one struct so the same shape deserializes uniformly from JSON, TOML,
/// and XML. Each block kind only reads the fields it needs; see
/// [`build_block`] for which fields are required by which kind.
///
/// `items_i32` / `items_f32` are literal arrays only. The remaining,
/// scalar fields are text: either a literal (`"0.5"`) parsed according
/// to the field, or `"$name"` referencing a declared [`VariableSpec`].
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Params {
    pub items_i32: Option<Vec<i32>>,
    pub items_f32: Option<Vec<f32>>,
    pub frequency_hz: Option<String>,
    pub sample_rate_hz: Option<String>,
    pub amplitude: Option<String>,
    pub num_samples: Option<String>,
    pub gain: Option<String>,
    pub window: Option<String>,
}

/// One edge, from output port `from_port` of block `from_block` to input
/// port `to_port` of block `to_block`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ConnectionSpec {
    pub from_block: String,
    #[serde(default)]
    pub from_port: usize,
    pub to_block: String,
    #[serde(default)]
    pub to_port: usize,
}

/// A [`Flowgraph`] built from a spec file, plus the mapping from each
/// block's spec-file `id` to its runtime [`BlockId`] so results can be
/// retrieved by the same name used in the file.
#[derive(Debug)]
pub struct LoadedFlowgraph {
    pub flowgraph: Flowgraph,
    block_ids: HashMap<String, BlockId>,
    variables: HashMap<String, Value>,
}

impl LoadedFlowgraph {
    /// Runs the underlying flowgraph to completion. Shorthand for
    /// `self.flowgraph.run()`.
    pub fn run(&mut self) {
        self.flowgraph.run();
    }

    /// The runtime [`BlockId`] of the block that was declared with the
    /// given spec-file `id`, if any.
    pub fn block_id(&self, id: &str) -> Option<BlockId> {
        self.block_ids.get(id).copied()
    }

    /// The resolved value of the variable declared with the given
    /// spec-file `id`, if any.
    pub fn variable(&self, id: &str) -> Option<&Value> {
        self.variables.get(id)
    }

    /// Recovers a shared reference to the concrete block declared with
    /// the given spec-file `id`, if `T` matches the type it was
    /// constructed as.
    pub fn get<T: Block>(&self, id: &str) -> Option<&T> {
        self.flowgraph.get::<T>(self.block_id(id)?)
    }

    /// Recovers a mutable reference to the concrete block declared with
    /// the given spec-file `id`, if `T` matches the type it was
    /// constructed as.
    pub fn get_mut<T: Block>(&mut self, id: &str) -> Option<&mut T> {
        let block_id = self.block_id(id)?;
        self.flowgraph.get_mut::<T>(block_id)
    }
}

/// Everything that can go wrong turning a spec file into a running
/// [`Flowgraph`].
#[derive(Debug)]
pub enum LoadError {
    /// The file contents were not valid JSON/TOML/XML, or didn't match
    /// the expected spec shape.
    Parse(String),
    /// The spec file could not be read from disk.
    Io(String),
    /// [`from_file`] couldn't tell which format to parse from the file
    /// extension.
    UnsupportedExtension(String),
    /// A block's `type` didn't match any of the kinds [`build_block`]
    /// knows how to construct.
    UnknownBlockKind { id: String, kind: String },
    /// A block was missing a `params` field its `type` requires.
    MissingParam { id: String, param: &'static str },
    /// A block's param text wasn't a valid literal for the field's type.
    InvalidParamValue {
        id: String,
        param: &'static str,
        message: String,
    },
    /// Two blocks in the spec used the same `id`.
    DuplicateBlockId(String),
    /// A connection referenced a block `id` that no `blocks` entry
    /// defined.
    UnknownBlockId(String),
    /// [`Flowgraph::connect`] rejected a connection (e.g. a type
    /// mismatch between the two ports).
    Connect(ConnectError),
    /// A variable's `type` wasn't one of [`DataType`]'s primitives.
    InvalidVariableType { id: String, message: String },
    /// A variable's `value` wasn't a valid literal for its declared
    /// `type`.
    InvalidVariableValue { id: String, message: String },
    /// Two variables in the spec used the same `id`.
    DuplicateVariableId(String),
    /// A block param referenced (`$name`) a variable no `variables`
    /// entry defined.
    UnknownVariable {
        id: String,
        param: &'static str,
        name: String,
    },
    /// A block param referenced a variable whose declared type doesn't
    /// match what the param expects.
    VariableTypeMismatch {
        id: String,
        param: &'static str,
        name: String,
        expected: &'static str,
        found: &'static str,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Parse(msg) => write!(f, "failed to parse flowgraph spec: {msg}"),
            LoadError::Io(msg) => write!(f, "failed to read flowgraph spec file: {msg}"),
            LoadError::UnsupportedExtension(ext) => {
                write!(
                    f,
                    "can't tell spec format from file extension '{ext}' (expected .json, .toml, or .xml)"
                )
            }
            LoadError::UnknownBlockKind { id, kind } => {
                write!(f, "block '{id}' has unknown type '{kind}'")
            }
            LoadError::MissingParam { id, param } => {
                write!(f, "block '{id}' is missing required param '{param}'")
            }
            LoadError::InvalidParamValue { id, param, message } => {
                write!(f, "block '{id}' param '{param}' is invalid: {message}")
            }
            LoadError::DuplicateBlockId(id) => write!(f, "duplicate block id '{id}'"),
            LoadError::UnknownBlockId(id) => {
                write!(f, "connection refers to unknown block id '{id}'")
            }
            LoadError::Connect(e) => write!(f, "{e}"),
            LoadError::InvalidVariableType { id, message } => {
                write!(f, "variable '{id}' has invalid type: {message}")
            }
            LoadError::InvalidVariableValue { id, message } => {
                write!(f, "variable '{id}' has invalid value: {message}")
            }
            LoadError::DuplicateVariableId(id) => write!(f, "duplicate variable id '{id}'"),
            LoadError::UnknownVariable { id, param, name } => {
                write!(
                    f,
                    "block '{id}' param '{param}' references unknown variable '${name}'"
                )
            }
            LoadError::VariableTypeMismatch {
                id,
                param,
                name,
                expected,
                found,
            } => write!(
                f,
                "block '{id}' param '{param}' expects a {expected}, but variable '${name}' is a {found}"
            ),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<ConnectError> for LoadError {
    fn from(e: ConnectError) -> Self {
        LoadError::Connect(e)
    }
}

/// Parses a JSON flowgraph spec and builds it into a [`LoadedFlowgraph`].
pub fn from_json(input: &str) -> Result<LoadedFlowgraph, LoadError> {
    let spec: FlowgraphSpec =
        serde_json::from_str(input).map_err(|e| LoadError::Parse(e.to_string()))?;
    build(spec)
}

/// Parses a TOML flowgraph spec and builds it into a [`LoadedFlowgraph`].
pub fn from_toml(input: &str) -> Result<LoadedFlowgraph, LoadError> {
    let spec: FlowgraphSpec = toml::from_str(input).map_err(|e| LoadError::Parse(e.to_string()))?;
    build(spec)
}

/// Parses an XML flowgraph spec and builds it into a [`LoadedFlowgraph`].
pub fn from_xml(input: &str) -> Result<LoadedFlowgraph, LoadError> {
    let spec: FlowgraphSpec =
        quick_xml::de::from_str(input).map_err(|e| LoadError::Parse(e.to_string()))?;
    build(spec)
}

/// Reads a spec file and builds it into a [`LoadedFlowgraph`], picking
/// the format from the file's extension (`.json`, `.toml`, or `.xml`).
pub fn from_file(path: impl AsRef<Path>) -> Result<LoadedFlowgraph, LoadError> {
    let path = path.as_ref();
    let content = std::fs::read_to_string(path).map_err(|e| LoadError::Io(e.to_string()))?;
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("json") => from_json(&content),
        Some("toml") => from_toml(&content),
        Some("xml") => from_xml(&content),
        other => Err(LoadError::UnsupportedExtension(
            other.unwrap_or("<none>").to_string(),
        )),
    }
}

fn build(spec: FlowgraphSpec) -> Result<LoadedFlowgraph, LoadError> {
    let mut variables: HashMap<String, Value> = HashMap::new();
    for var_spec in &spec.variables {
        let variable = build_variable(var_spec)?;
        if variables
            .insert(variable.id.clone(), variable.value)
            .is_some()
        {
            return Err(LoadError::DuplicateVariableId(var_spec.id.clone()));
        }
    }

    let mut fg = Flowgraph::new();
    let mut ids: HashMap<String, BlockId> = HashMap::new();

    for block_spec in &spec.blocks {
        let block = build_block(block_spec, &variables)?;
        let handle = fg.add_boxed(block);
        if ids.insert(block_spec.id.clone(), handle).is_some() {
            return Err(LoadError::DuplicateBlockId(block_spec.id.clone()));
        }
    }

    for conn in &spec.connections {
        let from = *ids
            .get(&conn.from_block)
            .ok_or_else(|| LoadError::UnknownBlockId(conn.from_block.clone()))?;
        let to = *ids
            .get(&conn.to_block)
            .ok_or_else(|| LoadError::UnknownBlockId(conn.to_block.clone()))?;
        fg.connect(from, conn.from_port, to, conn.to_port)?;
    }

    Ok(LoadedFlowgraph {
        flowgraph: fg,
        block_ids: ids,
        variables,
    })
}

/// Constructs a single [`Variable`] from its spec, validating that
/// `type` is one of [`DataType`]'s primitives and that `value` parses as
/// that type.
fn build_variable(spec: &VariableSpec) -> Result<Variable, LoadError> {
    let data_type: DataType =
        spec.data_type
            .parse()
            .map_err(|message| LoadError::InvalidVariableType {
                id: spec.id.clone(),
                message,
            })?;
    let value = Value::parse(data_type, &spec.value).map_err(|message| {
        LoadError::InvalidVariableValue {
            id: spec.id.clone(),
            message,
        }
    })?;
    Ok(Variable {
        id: spec.id.clone(),
        value,
    })
}

/// A scalar param type that can be produced either by parsing a literal
/// string or by narrowing a [`Value`] pulled from a referenced variable.
trait FromParamText: Sized {
    const TYPE_NAME: &'static str;
    fn from_literal(text: &str) -> Result<Self, String>;
    fn from_value(value: &Value) -> Option<Self>;
}

impl FromParamText for f32 {
    const TYPE_NAME: &'static str = "f32";

    fn from_literal(text: &str) -> Result<Self, String> {
        text.parse()
            .map_err(|e: std::num::ParseFloatError| e.to_string())
    }

    fn from_value(value: &Value) -> Option<Self> {
        value.as_f32()
    }
}

impl FromParamText for usize {
    const TYPE_NAME: &'static str = "usize";

    fn from_literal(text: &str) -> Result<Self, String> {
        text.parse()
            .map_err(|e: std::num::ParseIntError| e.to_string())
    }

    fn from_value(value: &Value) -> Option<Self> {
        match value.as_i32() {
            Some(v) if v >= 0 => Some(v as usize),
            _ => None,
        }
    }
}

/// Resolves a scalar param: `raw` is either a plain literal (parsed with
/// `T::from_literal`) or `$name`, which looks `name` up in `variables`
/// and narrows it to `T` (failing if the variable's declared type
/// doesn't match).
fn resolve<T: FromParamText>(
    block_id: &str,
    param: &'static str,
    raw: &Option<String>,
    variables: &HashMap<String, Value>,
) -> Result<T, LoadError> {
    let text = raw.as_deref().ok_or_else(|| LoadError::MissingParam {
        id: block_id.to_string(),
        param,
    })?;

    if let Some(name) = text.strip_prefix('$') {
        let value = variables
            .get(name)
            .ok_or_else(|| LoadError::UnknownVariable {
                id: block_id.to_string(),
                param,
                name: name.to_string(),
            })?;
        T::from_value(value).ok_or_else(|| LoadError::VariableTypeMismatch {
            id: block_id.to_string(),
            param,
            name: name.to_string(),
            expected: T::TYPE_NAME,
            found: value.data_type().name(),
        })
    } else {
        T::from_literal(text).map_err(|message| LoadError::InvalidParamValue {
            id: block_id.to_string(),
            param,
            message,
        })
    }
}

/// Constructs a single block from its spec.
///
/// | `type`               | required params                                              |
/// |-----------------------|--------------------------------------------------------------|
/// | `vector_source_i32`   | `items_i32`                                                   |
/// | `vector_source_f32`   | `items_f32`                                                   |
/// | `signal_source`       | `frequency_hz`, `sample_rate_hz`, `amplitude`, `num_samples`  |
/// | `scale`                | `gain`                                                        |
/// | `moving_average`       | `window`                                                      |
/// | `vector_sink_i32`      | none                                                           |
/// | `vector_sink_f32`      | none                                                           |
/// | `print_sink_i32`       | none                                                           |
/// | `print_sink_f32`       | none                                                           |
///
/// `frequency_hz`, `sample_rate_hz`, `amplitude`, `gain`, `num_samples`,
/// and `window` may each be a literal or a `$name` reference into
/// `variables`.
fn build_block(
    spec: &BlockSpec,
    variables: &HashMap<String, Value>,
) -> Result<Box<dyn Block>, LoadError> {
    let p = &spec.params;
    let id = spec.id.as_str();
    let missing = |param: &'static str| LoadError::MissingParam {
        id: spec.id.clone(),
        param,
    };

    let block: Box<dyn Block> = match spec.kind.as_str() {
        "vector_source_i32" => Box::new(VectorSource::new(
            spec.id.clone(),
            p.items_i32.clone().ok_or_else(|| missing("items_i32"))?,
        )),
        "vector_source_f32" => Box::new(VectorSource::new(
            spec.id.clone(),
            p.items_f32.clone().ok_or_else(|| missing("items_f32"))?,
        )),
        "signal_source" => Box::new(SignalSource::new(
            spec.id.clone(),
            resolve::<f32>(id, "frequency_hz", &p.frequency_hz, variables)?,
            resolve::<f32>(id, "sample_rate_hz", &p.sample_rate_hz, variables)?,
            resolve::<f32>(id, "amplitude", &p.amplitude, variables)?,
            resolve::<usize>(id, "num_samples", &p.num_samples, variables)?,
        )),
        "scale" => Box::new(Scale::new(
            spec.id.clone(),
            resolve::<f32>(id, "gain", &p.gain, variables)?,
        )),
        "moving_average" => Box::new(MovingAverage::new(
            spec.id.clone(),
            resolve::<usize>(id, "window", &p.window, variables)?,
        )),
        "vector_sink_i32" => Box::new(VectorSink::<i32>::new(spec.id.clone())),
        "vector_sink_f32" => Box::new(VectorSink::<f32>::new(spec.id.clone())),
        "print_sink_i32" => Box::new(PrintSink::<i32>::new(spec.id.clone())),
        "print_sink_f32" => Box::new(PrintSink::<f32>::new(spec.id.clone())),
        other => {
            return Err(LoadError::UnknownBlockKind {
                id: spec.id.clone(),
                kind: other.to_string(),
            });
        }
    };
    Ok(block)
}

#[cfg(test)]
mod tests {
    use crate::blocks::VectorSink;

    const SIGNAL_PIPELINE_JSON: &str = r#"
    {
      "variables": [
        { "id": "sample_rate", "type": "f32", "value": "100.0" },
        { "id": "gain_var", "type": "f32", "value": "0.5" }
      ],
      "blocks": [
        { "id": "tone", "type": "signal_source",
          "params": { "frequency_hz": "5.0", "sample_rate_hz": "$sample_rate", "amplitude": "1.0", "num_samples": "20" } },
        { "id": "gain", "type": "scale", "params": { "gain": "$gain_var" } },
        { "id": "smooth", "type": "moving_average", "params": { "window": "4" } },
        { "id": "capture", "type": "vector_sink_f32" }
      ],
      "connections": [
        { "from_block": "tone", "to_block": "gain" },
        { "from_block": "gain", "to_block": "smooth" },
        { "from_block": "smooth", "to_block": "capture" }
      ]
    }
    "#;

    const SIGNAL_PIPELINE_TOML: &str = r#"
    [[variables]]
    id = "sample_rate"
    type = "f32"
    value = "100.0"

    [[variables]]
    id = "gain_var"
    type = "f32"
    value = "0.5"

    [[blocks]]
    id = "tone"
    type = "signal_source"
    [blocks.params]
    frequency_hz = "5.0"
    sample_rate_hz = "$sample_rate"
    amplitude = "1.0"
    num_samples = "20"

    [[blocks]]
    id = "gain"
    type = "scale"
    [blocks.params]
    gain = "$gain_var"

    [[blocks]]
    id = "smooth"
    type = "moving_average"
    [blocks.params]
    window = "4"

    [[blocks]]
    id = "capture"
    type = "vector_sink_f32"

    [[connections]]
    from_block = "tone"
    to_block = "gain"

    [[connections]]
    from_block = "gain"
    to_block = "smooth"

    [[connections]]
    from_block = "smooth"
    to_block = "capture"
    "#;

    const SIGNAL_PIPELINE_XML: &str = r#"
    <flowgraph>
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
    </flowgraph>
    "#;

    fn assert_signal_pipeline_output(mut loaded: super::LoadedFlowgraph) {
        loaded.run();
        let data = loaded.get::<VectorSink<f32>>("capture").unwrap().data();
        assert_eq!(data.len(), 20);
        assert!((data[0] - 0.0).abs() < 1e-4);
        assert!((data[6] - 0.4639).abs() < 1e-3);
    }

    #[test]
    fn signal_pipeline_from_json() {
        assert_signal_pipeline_output(super::from_json(SIGNAL_PIPELINE_JSON).unwrap());
    }

    #[test]
    fn signal_pipeline_from_toml() {
        assert_signal_pipeline_output(super::from_toml(SIGNAL_PIPELINE_TOML).unwrap());
    }

    #[test]
    fn signal_pipeline_from_xml() {
        assert_signal_pipeline_output(super::from_xml(SIGNAL_PIPELINE_XML).unwrap());
    }

    const VECTOR_PIPELINE_JSON: &str = r#"
    {
      "blocks": [
        { "id": "src", "type": "vector_source_i32", "params": { "items_i32": [1, 2, 3, 4, 5] } },
        { "id": "dst", "type": "vector_sink_i32" }
      ],
      "connections": [{ "from_block": "src", "to_block": "dst" }]
    }
    "#;

    const VECTOR_PIPELINE_TOML: &str = r#"
    [[blocks]]
    id = "src"
    type = "vector_source_i32"
    [blocks.params]
    items_i32 = [1, 2, 3, 4, 5]

    [[blocks]]
    id = "dst"
    type = "vector_sink_i32"

    [[connections]]
    from_block = "src"
    to_block = "dst"
    "#;

    const VECTOR_PIPELINE_XML: &str = r#"
    <flowgraph>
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
    </flowgraph>
    "#;

    fn assert_vector_pipeline_output(mut loaded: super::LoadedFlowgraph) {
        loaded.run();
        assert_eq!(
            loaded.get::<VectorSink<i32>>("dst").unwrap().data(),
            &[1, 2, 3, 4, 5]
        );
    }

    #[test]
    fn vector_pipeline_with_array_param_from_json() {
        assert_vector_pipeline_output(super::from_json(VECTOR_PIPELINE_JSON).unwrap());
    }

    #[test]
    fn vector_pipeline_with_array_param_from_toml() {
        assert_vector_pipeline_output(super::from_toml(VECTOR_PIPELINE_TOML).unwrap());
    }

    #[test]
    fn vector_pipeline_with_array_param_from_xml() {
        assert_vector_pipeline_output(super::from_xml(VECTOR_PIPELINE_XML).unwrap());
    }

    #[test]
    fn unknown_block_kind_is_reported() {
        let spec = r#"{"blocks":[{"id":"a","type":"not_a_real_block"}],"connections":[]}"#;
        let err = super::from_json(spec).unwrap_err();
        assert!(matches!(err, super::LoadError::UnknownBlockKind { .. }));
    }

    #[test]
    fn missing_param_is_reported() {
        let spec = r#"{"blocks":[{"id":"a","type":"scale","params":{}}],"connections":[]}"#;
        let err = super::from_json(spec).unwrap_err();
        assert!(matches!(err, super::LoadError::MissingParam { .. }));
    }

    #[test]
    fn duplicate_block_id_is_reported() {
        let spec = r#"{"blocks":[
            {"id":"a","type":"vector_sink_i32"},
            {"id":"a","type":"vector_sink_f32"}
        ],"connections":[]}"#;
        let err = super::from_json(spec).unwrap_err();
        assert!(matches!(err, super::LoadError::DuplicateBlockId(_)));
    }

    #[test]
    fn unknown_connection_endpoint_is_reported() {
        let spec = r#"{"blocks":[{"id":"a","type":"vector_sink_i32"}],
            "connections":[{"from_block":"ghost","to_block":"a"}]}"#;
        let err = super::from_json(spec).unwrap_err();
        assert!(matches!(err, super::LoadError::UnknownBlockId(_)));
    }

    #[test]
    fn connect_type_mismatch_is_reported() {
        let spec = r#"{"blocks":[
            {"id":"a","type":"vector_source_i32","params":{"items_i32":[1]}},
            {"id":"b","type":"vector_sink_f32"}
        ],"connections":[{"from_block":"a","to_block":"b"}]}"#;
        let err = super::from_json(spec).unwrap_err();
        assert!(matches!(err, super::LoadError::Connect(_)));
    }

    #[test]
    fn unsupported_extension_is_reported() {
        let dir = std::env::temp_dir();
        let path = dir.join("aether_spec_test_file.yaml");
        std::fs::write(&path, "blocks: []").unwrap();
        let err = super::from_file(&path).unwrap_err();
        std::fs::remove_file(&path).ok();
        assert!(matches!(err, super::LoadError::UnsupportedExtension(_)));
    }

    #[test]
    fn variable_is_resolved_into_referencing_param() {
        // Exercises both a literal ("gain" on a hypothetical unreferenced
        // scale would be a literal) and a variable reference in one spec;
        // the signal pipeline constants above use "$sample_rate" and
        // "$gain_var" for sample_rate_hz / gain respectively.
        let mut loaded = super::from_json(SIGNAL_PIPELINE_JSON).unwrap();
        assert_eq!(
            loaded.variable("sample_rate"),
            Some(&crate::variable::Value::F32(100.0))
        );
        loaded.run();
        let data = loaded.get::<VectorSink<f32>>("capture").unwrap().data();
        // gain (0.5, via $gain_var) applied on top of amplitude 1.0 caps
        // the smoothed peak at well under 1.0.
        assert!(data.iter().all(|v| v.abs() <= 0.5 + 1e-6));
    }

    #[test]
    fn unknown_variable_reference_is_reported() {
        let spec = r#"{"blocks":[
            {"id":"a","type":"scale","params":{"gain":"$ghost"}}
        ],"connections":[]}"#;
        let err = super::from_json(spec).unwrap_err();
        assert!(matches!(err, super::LoadError::UnknownVariable { .. }));
    }

    #[test]
    fn variable_type_mismatch_is_reported() {
        let spec = r#"{
            "variables": [{ "id": "name", "type": "string", "value": "hello" }],
            "blocks": [{"id":"a","type":"scale","params":{"gain":"$name"}}],
            "connections": []
        }"#;
        let err = super::from_json(spec).unwrap_err();
        assert!(matches!(err, super::LoadError::VariableTypeMismatch { .. }));
    }

    #[test]
    fn duplicate_variable_id_is_reported() {
        let spec = r#"{
            "variables": [
                { "id": "v", "type": "f32", "value": "1.0" },
                { "id": "v", "type": "i32", "value": "2" }
            ],
            "blocks": [],
            "connections": []
        }"#;
        let err = super::from_json(spec).unwrap_err();
        assert!(matches!(err, super::LoadError::DuplicateVariableId(_)));
    }

    #[test]
    fn invalid_variable_type_is_reported() {
        let spec = r#"{
            "variables": [{ "id": "v", "type": "not_a_type", "value": "1" }],
            "blocks": [],
            "connections": []
        }"#;
        let err = super::from_json(spec).unwrap_err();
        assert!(matches!(err, super::LoadError::InvalidVariableType { .. }));
    }

    #[test]
    fn invalid_variable_value_is_reported() {
        let spec = r#"{
            "variables": [{ "id": "v", "type": "i32", "value": "not_a_number" }],
            "blocks": [],
            "connections": []
        }"#;
        let err = super::from_json(spec).unwrap_err();
        assert!(matches!(err, super::LoadError::InvalidVariableValue { .. }));
    }

    #[test]
    fn invalid_param_literal_is_reported() {
        let spec = r#"{"blocks":[
            {"id":"a","type":"scale","params":{"gain":"not_a_number"}}
        ],"connections":[]}"#;
        let err = super::from_json(spec).unwrap_err();
        assert!(matches!(err, super::LoadError::InvalidParamValue { .. }));
    }
}
