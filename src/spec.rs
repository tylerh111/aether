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
use crate::{Block, Flowgraph};

/// The top-level shape of a flowgraph spec file, shared by all three
/// supported formats.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FlowgraphSpec {
    #[serde(default)]
    pub blocks: Vec<BlockSpec>,
    #[serde(default)]
    pub connections: Vec<ConnectionSpec>,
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
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Params {
    pub items_i32: Option<Vec<i32>>,
    pub items_f32: Option<Vec<f32>>,
    pub frequency_hz: Option<f32>,
    pub sample_rate_hz: Option<f32>,
    pub amplitude: Option<f32>,
    pub num_samples: Option<usize>,
    pub gain: Option<f32>,
    pub window: Option<usize>,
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
    /// Two blocks in the spec used the same `id`.
    DuplicateBlockId(String),
    /// A connection referenced a block `id` that no `blocks` entry
    /// defined.
    UnknownBlockId(String),
    /// [`Flowgraph::connect`] rejected a connection (e.g. a type
    /// mismatch between the two ports).
    Connect(ConnectError),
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
            LoadError::DuplicateBlockId(id) => write!(f, "duplicate block id '{id}'"),
            LoadError::UnknownBlockId(id) => {
                write!(f, "connection refers to unknown block id '{id}'")
            }
            LoadError::Connect(e) => write!(f, "{e}"),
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
    let mut fg = Flowgraph::new();
    let mut ids: HashMap<String, BlockId> = HashMap::new();

    for block_spec in &spec.blocks {
        let block = build_block(block_spec)?;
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
    })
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
fn build_block(spec: &BlockSpec) -> Result<Box<dyn Block>, LoadError> {
    let p = &spec.params;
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
            p.frequency_hz.ok_or_else(|| missing("frequency_hz"))?,
            p.sample_rate_hz.ok_or_else(|| missing("sample_rate_hz"))?,
            p.amplitude.ok_or_else(|| missing("amplitude"))?,
            p.num_samples.ok_or_else(|| missing("num_samples"))?,
        )),
        "scale" => Box::new(Scale::new(
            spec.id.clone(),
            p.gain.ok_or_else(|| missing("gain"))?,
        )),
        "moving_average" => Box::new(MovingAverage::new(
            spec.id.clone(),
            p.window.ok_or_else(|| missing("window"))?,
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
      "blocks": [
        { "id": "tone", "type": "signal_source",
          "params": { "frequency_hz": 5.0, "sample_rate_hz": 100.0, "amplitude": 1.0, "num_samples": 20 } },
        { "id": "gain", "type": "scale", "params": { "gain": 0.5 } },
        { "id": "smooth", "type": "moving_average", "params": { "window": 4 } },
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
    [[blocks]]
    id = "tone"
    type = "signal_source"
    [blocks.params]
    frequency_hz = 5.0
    sample_rate_hz = 100.0
    amplitude = 1.0
    num_samples = 20

    [[blocks]]
    id = "gain"
    type = "scale"
    [blocks.params]
    gain = 0.5

    [[blocks]]
    id = "smooth"
    type = "moving_average"
    [blocks.params]
    window = 4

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
      <blocks>
        <id>tone</id>
        <type>signal_source</type>
        <params>
          <frequency_hz>5.0</frequency_hz>
          <sample_rate_hz>100.0</sample_rate_hz>
          <amplitude>1.0</amplitude>
          <num_samples>20</num_samples>
        </params>
      </blocks>
      <blocks>
        <id>gain</id>
        <type>scale</type>
        <params><gain>0.5</gain></params>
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
}
