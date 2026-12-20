//! The built-in block kinds. **To make a new block usable from spec
//! files and the GUI, add one entry here**: nothing else needs to know
//! about it. The tests in `tests/catalog.rs` check that every entry's
//! declared params and ports match the block it builds.

use std::fmt::Debug;

use crate::Block;
use crate::blocks::{
    Add, AetherFileSink, AetherFileSource, BinaryFileSink, BinaryFileSource, CsvFileSink,
    CsvFileSource, Divide, ErrorLog, Max, MessageLog, Min, MovingAverage, Multiply, ParamSetter,
    PrintSink, Route, Scale, Select, SignalSource, Subtract, TcpLineSource, Threshold, VectorSink,
    VectorSource,
};
use crate::control::{BlockRef, Target};
use crate::io::{IoFormatError, WireFormat};
use crate::spec::LoadError;

use super::{BlockDescriptor, BuildContext, Category, ParamDescriptor};
use crate::variable::DataType;

use Category::{Sink, Source, Transform};

pub(super) fn descriptors() -> Vec<BlockDescriptor> {
    let mut all = vec![
        // --- Sources -------------------------------------------------
        BlockDescriptor::new(
            "vector_source_i32",
            Source,
            "Emits a fixed list of i32 items, then finishes.",
        )
        .param(ParamDescriptor::required(
            "items_i32",
            DataType::I32List,
            "1, 2, 3",
            "The items to emit, in order.",
        ))
        .output::<i32>()
        .build_with(|ctx| Ok(Box::new(VectorSource::new(ctx.name(), ctx.i32_list("items_i32")?)))),
        BlockDescriptor::new(
            "vector_source_f32",
            Source,
            "Emits a fixed list of f32 items, then finishes.",
        )
        .param(ParamDescriptor::required(
            "items_f32",
            DataType::F32List,
            "1.0, 2.0, 3.0",
            "The items to emit, in order.",
        ))
        .output::<f32>()
        .build_with(|ctx| Ok(Box::new(VectorSource::new(ctx.name(), ctx.f32_list("items_f32")?)))),
        BlockDescriptor::new(
            "signal_source",
            Source,
            "Generates a sine tone of a fixed number of samples.",
        )
        .param(
            ParamDescriptor::required("frequency_hz", DataType::F32, "5.0", "Tone frequency in Hz.")
                .live(),
        )
        .param(ParamDescriptor::required(
            "sample_rate_hz",
            DataType::F32,
            "100.0",
            "Samples per second.",
        ))
        .param(ParamDescriptor::required("amplitude", DataType::F32, "1.0", "Peak amplitude.").live())
        .param(ParamDescriptor::required(
            "num_samples",
            DataType::Usize,
            "20",
            "How many samples to emit before finishing.",
        ))
        .output::<f32>()
        .build_with(|ctx| {
            Ok(Box::new(SignalSource::new(
                ctx.name(),
                ctx.f32("frequency_hz")?,
                ctx.f32("sample_rate_hz")?,
                ctx.f32("amplitude")?,
                ctx.usize("num_samples")?,
            )))
        }),
        BlockDescriptor::new(
            "tcp_line_source",
            Source,
            "Connects to a TCP server and emits each line it sends as a String.",
        )
        .param(ParamDescriptor::required(
            "address",
            DataType::String,
            "127.0.0.1:9000",
            "host:port to connect to.",
        ))
        .output::<String>()
        .opens_resources()
        .build_with(|ctx| {
            let address = ctx.string("address")?;
            let source = TcpLineSource::connect(ctx.name(), address.as_str()).map_err(|e| {
                LoadError::BlockIo {
                    id: ctx.full_id().to_string(),
                    message: format!("failed to connect to '{address}': {e}"),
                }
            })?;
            Ok(Box::new(source))
        }),
        // --- Transforms ----------------------------------------------
        BlockDescriptor::new("scale", Transform, "Multiplies every sample by a gain.")
            .param(
                ParamDescriptor::required("gain", DataType::F32, "0.5", "The factor to multiply by.")
                    .live(),
            )
            .input::<f32>()
            .output::<f32>()
            .build_with(|ctx| Ok(Box::new(Scale::new(ctx.name(), ctx.f32("gain")?)))),
        BlockDescriptor::new(
            "moving_average",
            Transform,
            "Averages each sample with the ones before it.",
        )
        .param(
            ParamDescriptor::required(
                "window",
                DataType::Usize,
                "4",
                "How many samples to average over.",
            )
            .at_least(1.0)
            .live(),
        )
        .input::<f32>()
        .output::<f32>()
        .build_with(|ctx| Ok(Box::new(MovingAverage::new(ctx.name(), ctx.usize("window")?)))),
        binary_op("add", "Adds the two inputs element-wise.", |ctx| {
            Ok(Box::new(Add::new(ctx.name())))
        }),
        binary_op(
            "subtract",
            "Subtracts input b from input a element-wise.",
            |ctx| Ok(Box::new(Subtract::new(ctx.name()))),
        ),
        binary_op(
            "multiply",
            "Multiplies the two inputs element-wise.",
            |ctx| Ok(Box::new(Multiply::new(ctx.name()))),
        ),
        binary_op(
            "divide",
            "Divides input a by input b element-wise.",
            |ctx| Ok(Box::new(Divide::new(ctx.name()))),
        ),
        binary_op(
            "max",
            "Takes the larger of the two inputs element-wise.",
            |ctx| Ok(Box::new(Max::new(ctx.name()))),
        ),
        binary_op(
            "min",
            "Takes the smaller of the two inputs element-wise.",
            |ctx| Ok(Box::new(Min::new(ctx.name()))),
        ),
        BlockDescriptor::new(
            "threshold",
            Transform,
            "Passes samples through unchanged and sends an alert message for each one above the threshold.",
        )
        .param(
            ParamDescriptor::required(
                "threshold",
                DataType::F32,
                "0.5",
                "Samples above this value trigger an alert.",
            )
            .live(),
        )
        .input::<f32>()
        .output::<f32>()
        .emitter::<String>()
        .build_with(|ctx| Ok(Box::new(Threshold::new(ctx.name(), ctx.f32("threshold")?)))),
        select::<f32>("select_f32"),
        select::<i32>("select_i32"),
        route::<f32>("route_f32"),
        route::<i32>("route_i32"),
        // --- Sinks ---------------------------------------------------
        BlockDescriptor::new(
            "vector_sink_i32",
            Sink,
            "Collects every i32 item it receives in memory.",
        )
        .input::<i32>()
        .build_with(|ctx| Ok(Box::new(VectorSink::<i32>::new(ctx.name())))),
        BlockDescriptor::new(
            "vector_sink_f32",
            Sink,
            "Collects every f32 item it receives in memory.",
        )
        .input::<f32>()
        .build_with(|ctx| Ok(Box::new(VectorSink::<f32>::new(ctx.name())))),
        print_sink::<i32>("print_sink_i32"),
        print_sink::<f32>("print_sink_f32"),
        BlockDescriptor::new("message_log", Sink, "Prints every message it receives.")
            .listener::<String>()
            .build_with(|ctx| {
                let mut log = MessageLog::new(ctx.name());
                if let Some(capacity) = ctx.message_capacity() {
                    log = log.with_message_capacity(capacity);
                }
                Ok(Box::new(log))
            }),
        BlockDescriptor::new(
            "error_log",
            Sink,
            "Keeps every error it hears on the errors channel, and prints each.",
        )
        .listener_on::<crate::ErrorReport>(crate::channel::ERRORS)
        .param(ParamDescriptor::optional(
            "quiet",
            DataType::Bool,
            "false",
            "Keep errors without printing them.",
        ))
        .build_with(|ctx| {
            let mut log = ErrorLog::new(ctx.name());
            if ctx.bool("quiet")? {
                log = log.quiet();
            }
            Ok(Box::new(log))
        }),
        BlockDescriptor::new(
            "setter",
            Sink,
            "Sets a live param or variable whenever a message arrives.",
        )
        .param(ParamDescriptor::required(
            "target",
            DataType::String,
            "gain",
            "What to change: block:param for a param of a block in the same scope, or the name of a live variable visible here.",
        ))
        .param(setter_value_param())
        .listener::<String>()
        .build_with(|ctx| {
            let target = match Target::parse(&ctx.string("target")?) {
                Ok(Target::Param {
                    block: BlockRef::Name(block),
                    param,
                }) => Target::param(ctx.block_path(&block), param),
                Ok(Target::Variable(name)) => Target::variable(live_variable(ctx, "target", &name)?),
                Ok(other) => other,
                Err(e) => {
                    return Err(LoadError::InvalidParamValue {
                        id: ctx.full_id().to_string(),
                        param: "target",
                        message: e.to_string(),
                    });
                }
            };
            build_setter(ctx, target)
        }),
        BlockDescriptor::new(
            "param_setter",
            Sink,
            "Sets a live param of another block whenever a message arrives. Same as setter with target block:param.",
        )
        .param(ParamDescriptor::required(
            "block",
            DataType::String,
            "gain",
            "The id of the block to change, in the same scope.",
        ))
        .param(ParamDescriptor::required(
            "param",
            DataType::String,
            "gain",
            "The live param to change.",
        ))
        .param(setter_value_param())
        .listener::<String>()
        .build_with(|ctx| {
            let target = Target::param(ctx.block_path(&ctx.string("block")?), ctx.string("param")?);
            build_setter(ctx, target)
        }),
        BlockDescriptor::new(
            "variable_setter",
            Sink,
            "Sets a live variable, and every param following it, whenever a message arrives. Same as setter with a variable target.",
        )
        .param(ParamDescriptor::required(
            "variable",
            DataType::String,
            "gain",
            "The live variable to change, as named in this scope.",
        ))
        .param(setter_value_param())
        .listener::<String>()
        .build_with(|ctx| {
            let name = ctx.string("variable")?;
            let variable = live_variable(ctx, "variable", &name)?;
            build_setter(ctx, Target::Variable(variable))
        }),
    ];

    // File sources and sinks, in each format, for each item type.
    all.extend(file_blocks::<i32>(
        [
            "csv_file_source_i32",
            "binary_file_source_i32",
            "dat_file_source_i32",
        ],
        [
            "csv_file_sink_i32",
            "binary_file_sink_i32",
            "dat_file_sink_i32",
        ],
    ));
    all.extend(file_blocks::<f32>(
        [
            "csv_file_source_f32",
            "binary_file_source_f32",
            "dat_file_source_f32",
        ],
        [
            "csv_file_sink_f32",
            "binary_file_sink_f32",
            "dat_file_sink_f32",
        ],
    ));

    all
}

fn binary_op(kind: &'static str, summary: &'static str, build: super::BuildFn) -> BlockDescriptor {
    BlockDescriptor::new(kind, Transform, summary)
        .input_labeled::<f32>("a")
        .input_labeled::<f32>("b")
        .output::<f32>()
        .build_with(build)
}

fn active_param(doc: &'static str) -> ParamDescriptor {
    ParamDescriptor::optional("active", DataType::Usize, "0", doc)
        .at_most(1.0)
        .live()
}

fn select<T: Clone + Send + 'static>(kind: &'static str) -> BlockDescriptor {
    BlockDescriptor::new(
        kind,
        Transform,
        "Passes one input through and drops the other. Finishes when every connected input has.",
    )
    .param(active_param("The input to pass through: 0 for a, 1 for b."))
    .input_labeled::<T>("a")
    .input_labeled::<T>("b")
    .output::<T>()
    .build_with(|ctx| {
        Ok(Box::new(Select::<T>::new(
            ctx.name(),
            2,
            ctx.usize("active")?,
        )))
    })
}

fn route<T: Clone + Send + 'static>(kind: &'static str) -> BlockDescriptor {
    BlockDescriptor::new(kind, Transform, "Sends its input to one of two outputs.")
        .param(active_param("The output to send to: 0 for a, 1 for b."))
        .input::<T>()
        .output_labeled::<T>("a")
        .output_labeled::<T>("b")
        .build_with(|ctx| {
            Ok(Box::new(Route::<T>::new(
                ctx.name(),
                2,
                ctx.usize("active")?,
            )))
        })
}

fn setter_value_param() -> ParamDescriptor {
    ParamDescriptor::optional(
        "value",
        DataType::String,
        "",
        "The value to set on every message. Leave empty to use each message's text.",
    )
}

/// The dotted path of live variable `name` as seen from the block being
/// built, or an error on param `param` if none is visible.
/// A setter may only target a variable whose writers include `graph`.
fn live_variable(ctx: &BuildContext, param: &'static str, name: &str) -> Result<String, LoadError> {
    let invalid = |message: String| LoadError::InvalidParamValue {
        id: ctx.full_id().to_string(),
        param,
        message,
    };
    let path = ctx
        .live_variable(name)
        .ok_or_else(|| invalid(format!("no live variable '{name}' is visible here")))?;
    if let Ok(handle) = ctx.handle()
        && let Ok(writers) = handle.variable_writers(&path)
        && !writers.contains(handle.writer())
    {
        return Err(invalid(format!(
            "live variable '{name}' can't be set by blocks in the flowgraph (graph); its writers are: {writers}"
        )));
    }
    Ok(path)
}

fn build_setter(ctx: &BuildContext, target: Target) -> Result<Box<dyn Block>, LoadError> {
    let value = ctx.string("value")?;
    let value = (!value.is_empty()).then_some(value);
    let mut setter = ParamSetter::new(ctx.name(), ctx.handle()?, target, value);
    if let Some(capacity) = ctx.message_capacity() {
        setter = setter.with_message_capacity(capacity);
    }
    Ok(Box::new(setter))
}

fn print_sink<T: Debug + Send + 'static>(kind: &'static str) -> BlockDescriptor {
    BlockDescriptor::new(kind, Sink, "Prints every item it receives.")
        .input::<T>()
        .build_with(|ctx| Ok(Box::new(PrintSink::<T>::new(ctx.name()))))
}

fn io_error(ctx: &BuildContext, path: &str, e: IoFormatError) -> LoadError {
    LoadError::BlockIo {
        id: ctx.full_id().to_string(),
        message: format!("'{path}': {e}"),
    }
}

fn path_param(doc: &'static str, suggested: &'static str) -> ParamDescriptor {
    ParamDescriptor::required("path", DataType::Path, suggested, doc)
}

/// Opens the file named by the `path` param with `open`.
fn build_file_block<B: Block>(
    ctx: &BuildContext,
    open: fn(String, &str) -> Result<B, IoFormatError>,
) -> Result<Box<dyn Block>, LoadError> {
    let path = ctx.path("path")?;
    let block = open(ctx.name(), &path).map_err(|e| io_error(ctx, &path, e))?;
    Ok(Box::new(block))
}

/// CSV, raw binary, and `.dat` sources (`sources`) and sinks (`sinks`)
/// for item type `T`, in that order.
fn file_blocks<T: WireFormat>(
    sources: [&'static str; 3],
    sinks: [&'static str; 3],
) -> Vec<BlockDescriptor> {
    let [csv_src, bin_src, dat_src] = sources;
    let [csv_sink, bin_sink, dat_sink] = sinks;
    vec![
        BlockDescriptor::new(
            csv_src,
            Source,
            "Reads items from a single-column CSV file.",
        )
        .param(path_param("The CSV file to read.", "data.csv"))
        .output::<T>()
        .opens_resources()
        .build_with(|ctx| build_file_block(ctx, |n, p| CsvFileSource::<T>::new(n, p))),
        BlockDescriptor::new(
            bin_src,
            Source,
            "Reads items from a raw little-endian binary file.",
        )
        .param(path_param("The binary file to read.", "data.bin"))
        .output::<T>()
        .opens_resources()
        .build_with(|ctx| build_file_block(ctx, |n, p| BinaryFileSource::<T>::new(n, p))),
        BlockDescriptor::new(
            dat_src,
            Source,
            "Reads items from an Aether .dat file, checking its type header.",
        )
        .param(path_param("The .dat file to read.", "data.dat"))
        .output::<T>()
        .opens_resources()
        .build_with(|ctx| build_file_block(ctx, |n, p| AetherFileSource::<T>::new(n, p))),
        BlockDescriptor::new(
            csv_sink,
            Sink,
            "Writes every item it receives to a single-column CSV file.",
        )
        .param(path_param("The CSV file to write.", "out.csv"))
        .input::<T>()
        .opens_resources()
        .build_with(|ctx| build_file_block(ctx, |n, p| CsvFileSink::<T>::new(n, p))),
        BlockDescriptor::new(
            bin_sink,
            Sink,
            "Writes every item it receives to a raw little-endian binary file.",
        )
        .param(path_param("The binary file to write.", "out.bin"))
        .input::<T>()
        .opens_resources()
        .build_with(|ctx| build_file_block(ctx, |n, p| BinaryFileSink::<T>::new(n, p))),
        BlockDescriptor::new(
            dat_sink,
            Sink,
            "Writes every item it receives to an Aether .dat file with a type header.",
        )
        .param(path_param("The .dat file to write.", "out.dat"))
        .input::<T>()
        .opens_resources()
        .build_with(|ctx| build_file_block(ctx, |n, p| AetherFileSink::<T>::new(n, p))),
    ]
}
