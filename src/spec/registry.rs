//! The block registry: turns a [`BlockSpec`]'s `type` string and params
//! into a concrete [`Block`], and resolves the scalar param text format
//! shared by every block kind.

use crate::Block;
use crate::blocks::{
    Add, Divide, Max, MessageLog, Min, MovingAverage, Multiply, PrintSink, Scale, SignalSource,
    Subtract, TcpLineSource, Threshold, VectorSink, VectorSource,
};
use crate::variable::Value;

use super::error::LoadError;
use super::instantiate::Frame;
use super::schema::BlockSpec;

/// A scalar param type that can be produced either by parsing a literal
/// string or by narrowing a [`Value`] pulled from a referenced variable.
pub(super) trait FromParamText: Sized {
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

impl FromParamText for String {
    const TYPE_NAME: &'static str = "string";

    fn from_literal(text: &str) -> Result<Self, String> {
        Ok(text.to_string())
    }

    fn from_value(value: &Value) -> Option<Self> {
        value.as_str().map(str::to_string)
    }
}

/// Resolves a scalar param: `raw` is either a plain literal (parsed with
/// `T::from_literal`) or `$name`, which looks `name` up in `env` (see
/// [`super::instantiate::lookup_variable`]) and narrows it to `T`
/// (failing if the variable's declared type doesn't match).
pub(super) fn resolve<T: FromParamText>(
    block_id: &str,
    param: &'static str,
    raw: &Option<String>,
    env: &[Frame],
) -> Result<T, LoadError> {
    let text = raw.as_deref().ok_or_else(|| LoadError::MissingParam {
        id: block_id.to_string(),
        param,
    })?;

    if let Some(name) = text.strip_prefix('$') {
        let value = super::instantiate::lookup_variable(env, name).ok_or_else(|| {
            LoadError::UnknownVariable {
                id: block_id.to_string(),
                param,
                name: name.to_string(),
            }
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

/// Constructs a single concrete block from its spec (never called for
/// `"entry"` / `"exit"` / `"scope_ref"`, which
/// [`super::instantiate::instantiate_body`] handles itself).
///
/// | `type`               | required params                                              |
/// |-----------------------|--------------------------------------------------------------|
/// | `vector_source_i32`   | `items_i32`                                                   |
/// | `vector_source_f32`   | `items_f32`                                                   |
/// | `signal_source`       | `frequency_hz`, `sample_rate_hz`, `amplitude`, `num_samples`  |
/// | `scale`                | `gain`                                                        |
/// | `moving_average`       | `window`                                                      |
/// | `add`                  | none                                                           |
/// | `subtract`              | none                                                           |
/// | `multiply`              | none                                                           |
/// | `divide`                | none                                                           |
/// | `max`                   | none                                                           |
/// | `min`                   | none                                                           |
/// | `threshold`             | `threshold`                                                    |
/// | `vector_sink_i32`      | none                                                           |
/// | `vector_sink_f32`      | none                                                           |
/// | `print_sink_i32`       | none                                                           |
/// | `print_sink_f32`       | none                                                           |
/// | `message_log`           | none                                                           |
/// | `tcp_line_source`       | `address`                                                      |
///
/// `frequency_hz`, `sample_rate_hz`, `amplitude`, `gain`, `num_samples`,
/// `window`, `threshold`, and `address` may each be a literal or a
/// `$name` reference resolved via `env`. `full_id` (the block's dotted
/// path) is used only for error messages; the block's own runtime name
/// is still its plain `spec.id`. `message_capacity` bounds the inbox of
/// a message-capable block kind (currently just `message_log`); see
/// [`super::schema::Settings::message_buffer`].
pub(super) fn build_block(
    spec: &BlockSpec,
    full_id: &str,
    env: &[Frame],
    message_capacity: Option<usize>,
) -> Result<Box<dyn Block>, LoadError> {
    let p = &spec.params;
    let missing = |param: &'static str| LoadError::MissingParam {
        id: full_id.to_string(),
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
            resolve::<f32>(full_id, "frequency_hz", &p.frequency_hz, env)?,
            resolve::<f32>(full_id, "sample_rate_hz", &p.sample_rate_hz, env)?,
            resolve::<f32>(full_id, "amplitude", &p.amplitude, env)?,
            resolve::<usize>(full_id, "num_samples", &p.num_samples, env)?,
        )),
        "scale" => Box::new(Scale::new(
            spec.id.clone(),
            resolve::<f32>(full_id, "gain", &p.gain, env)?,
        )),
        "moving_average" => Box::new(MovingAverage::new(
            spec.id.clone(),
            resolve::<usize>(full_id, "window", &p.window, env)?,
        )),
        "add" => Box::new(Add::new(spec.id.clone())),
        "subtract" => Box::new(Subtract::new(spec.id.clone())),
        "multiply" => Box::new(Multiply::new(spec.id.clone())),
        "divide" => Box::new(Divide::new(spec.id.clone())),
        "max" => Box::new(Max::new(spec.id.clone())),
        "min" => Box::new(Min::new(spec.id.clone())),
        "threshold" => Box::new(Threshold::new(
            spec.id.clone(),
            resolve::<f32>(full_id, "threshold", &p.threshold, env)?,
        )),
        "vector_sink_i32" => Box::new(VectorSink::<i32>::new(spec.id.clone())),
        "vector_sink_f32" => Box::new(VectorSink::<f32>::new(spec.id.clone())),
        "print_sink_i32" => Box::new(PrintSink::<i32>::new(spec.id.clone())),
        "print_sink_f32" => Box::new(PrintSink::<f32>::new(spec.id.clone())),
        "message_log" => {
            let mut log = MessageLog::new(spec.id.clone());
            if let Some(cap) = message_capacity {
                log = log.with_message_capacity(cap);
            }
            Box::new(log)
        }
        "tcp_line_source" => {
            let address = resolve::<String>(full_id, "address", &p.address, env)?;
            Box::new(
                TcpLineSource::connect(spec.id.clone(), address.as_str()).map_err(|e| {
                    LoadError::BlockIo {
                        id: full_id.to_string(),
                        message: format!("failed to connect to '{address}': {e}"),
                    }
                })?,
            )
        }
        other => {
            return Err(LoadError::UnknownBlockKind {
                id: full_id.to_string(),
                kind: other.to_string(),
            });
        }
    };
    Ok(block)
}
