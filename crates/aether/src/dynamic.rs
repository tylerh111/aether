//! Runtime-typed access to ports, for blocks whose item types are only
//! known at runtime, such as blocks written in another language through
//! the `aether-python` and `aether-c` bindings.
//!
//! Ordinary blocks know their item types at compile time and call
//! [`InputPort::pop::<T>`](InputPort::pop). A block implemented outside
//! Rust instead declares each port as an [`ItemType`], creates it with
//! [`ItemType::input_port`] (and friends), and moves values through it
//! as [`Item`]s with [`pop`], [`push`], [`recv`], and [`send`]. The ports
//! it creates are real typed ports (an `f32` port carries Rust `f32`s),
//! so they connect to built-in blocks with the usual type checking.
//!
//! ```
//! use aether::dynamic::{self, Item, ItemType};
//! use aether::{Flowgraph, InputPort};
//!
//! // An `f32` port made at runtime is the same as `OutputPort::new::<f32>()`.
//! let out = ItemType::F32.output_port();
//! let input = InputPort::new::<f32>();
//! assert_eq!(out.type_id(), input.type_id());
//!
//! assert!(dynamic::push(&out, Item::F32(1.5)).is_ok());
//! assert!(dynamic::push(&out, Item::I32(1)).is_err()); // wrong type for the port
//! ```

use std::any::TypeId;
use std::fmt;
use std::str::FromStr;

use crate::indirect::{Emitter, Listener};
use crate::port::{InputPort, OutputPort};

/// An item type that can cross a language boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemType {
    /// Rust `f32`.
    F32,
    /// Rust `i32`.
    I32,
    /// Rust `f64`.
    F64,
    /// Rust `bool`.
    Bool,
    /// Rust `String` (UTF-8 text).
    String,
    /// Rust `Vec<u8>` (arbitrary bytes).
    Bytes,
}

/// One value of an [`ItemType`].
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    F32(f32),
    I32(i32),
    F64(f64),
    Bool(bool),
    String(String),
    Bytes(Vec<u8>),
}

/// Returned when an [`Item`] doesn't match the type of the port it is
/// pushed or sent to, or a port's type isn't an [`ItemType`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemTypeError {
    /// The port's item type name.
    pub port: &'static str,
    /// The item's type name.
    pub item: &'static str,
}

impl fmt::Display for ItemTypeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a {} item can't go on a {} port", self.item, self.port)
    }
}

impl std::error::Error for ItemTypeError {}

macro_rules! for_each_type {
    ($m:ident) => {
        $m!(F32, f32);
        $m!(I32, i32);
        $m!(F64, f64);
        $m!(Bool, bool);
        $m!(String, String);
        $m!(Bytes, Vec<u8>);
    };
}

impl ItemType {
    /// Every item type, in display order.
    pub const ALL: [ItemType; 6] = [
        ItemType::F32,
        ItemType::I32,
        ItemType::F64,
        ItemType::Bool,
        ItemType::String,
        ItemType::Bytes,
    ];

    /// The name used by the bindings: `f32`, `i32`, `f64`, `bool`,
    /// `string`, or `bytes`.
    pub fn name(&self) -> &'static str {
        match self {
            ItemType::F32 => "f32",
            ItemType::I32 => "i32",
            ItemType::F64 => "f64",
            ItemType::Bool => "bool",
            ItemType::String => "string",
            ItemType::Bytes => "bytes",
        }
    }

    /// The Rust type, as a [`crate::filter::TypeKey`].
    pub fn type_key(self) -> crate::filter::TypeKey {
        macro_rules! key {
            ($variant:ident, $ty:ty) => {
                if self == ItemType::$variant {
                    return crate::filter::TypeKey::of::<$ty>();
                }
            };
        }
        for_each_type!(key);
        unreachable!("every item type is listed")
    }

    /// The item type whose Rust type has this [`TypeId`], if any.
    pub fn from_type_id(id: TypeId) -> Option<ItemType> {
        macro_rules! check {
            ($variant:ident, $ty:ty) => {
                if id == TypeId::of::<$ty>() {
                    return Some(ItemType::$variant);
                }
            };
        }
        for_each_type!(check);
        None
    }

    /// A new input port carrying this type.
    pub fn input_port(self) -> InputPort {
        match self {
            ItemType::F32 => InputPort::new::<f32>(),
            ItemType::I32 => InputPort::new::<i32>(),
            ItemType::F64 => InputPort::new::<f64>(),
            ItemType::Bool => InputPort::new::<bool>(),
            ItemType::String => InputPort::new::<String>(),
            ItemType::Bytes => InputPort::new::<Vec<u8>>(),
        }
    }

    /// A new output port carrying this type.
    pub fn output_port(self) -> OutputPort {
        match self {
            ItemType::F32 => OutputPort::new::<f32>(),
            ItemType::I32 => OutputPort::new::<i32>(),
            ItemType::F64 => OutputPort::new::<f64>(),
            ItemType::Bool => OutputPort::new::<bool>(),
            ItemType::String => OutputPort::new::<String>(),
            ItemType::Bytes => OutputPort::new::<Vec<u8>>(),
        }
    }

    /// A new listener for this type, holding at most `capacity`
    /// messages if given.
    pub fn listener(self, capacity: Option<usize>) -> Listener {
        match self {
            ItemType::F32 => Listener::with_capacity::<f32>(capacity),
            ItemType::I32 => Listener::with_capacity::<i32>(capacity),
            ItemType::F64 => Listener::with_capacity::<f64>(capacity),
            ItemType::Bool => Listener::with_capacity::<bool>(capacity),
            ItemType::String => Listener::with_capacity::<String>(capacity),
            ItemType::Bytes => Listener::with_capacity::<Vec<u8>>(capacity),
        }
    }

    /// A new emitter for this type.
    pub fn emitter(self) -> Emitter {
        match self {
            ItemType::F32 => Emitter::new::<f32>(),
            ItemType::I32 => Emitter::new::<i32>(),
            ItemType::F64 => Emitter::new::<f64>(),
            ItemType::Bool => Emitter::new::<bool>(),
            ItemType::String => Emitter::new::<String>(),
            ItemType::Bytes => Emitter::new::<Vec<u8>>(),
        }
    }
}

impl fmt::Display for ItemType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for ItemType {
    type Err = String;

    /// Parses a name from [`ItemType::name`]. `str` is accepted for
    /// `string`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "str" => Ok(ItemType::String),
            _ => ItemType::ALL
                .into_iter()
                .find(|t| t.name() == s)
                .ok_or_else(|| {
                    format!(
                        "unknown item type '{s}' (expected one of: f32, i32, f64, bool, string, bytes)"
                    )
                }),
        }
    }
}

impl Item {
    /// The item's type.
    pub fn item_type(&self) -> ItemType {
        match self {
            Item::F32(_) => ItemType::F32,
            Item::I32(_) => ItemType::I32,
            Item::F64(_) => ItemType::F64,
            Item::Bool(_) => ItemType::Bool,
            Item::String(_) => ItemType::String,
            Item::Bytes(_) => ItemType::Bytes,
        }
    }
}

fn type_name_of(id: TypeId, fallback: &'static str) -> &'static str {
    ItemType::from_type_id(id).map_or(fallback, |t| t.name())
}

/// Pops the oldest item from `port`. `None` if the port is empty or its
/// type isn't an [`ItemType`].
pub fn pop(port: &InputPort) -> Option<Item> {
    Some(match ItemType::from_type_id(port.type_id())? {
        ItemType::F32 => Item::F32(port.pop()?),
        ItemType::I32 => Item::I32(port.pop()?),
        ItemType::F64 => Item::F64(port.pop()?),
        ItemType::Bool => Item::Bool(port.pop()?),
        ItemType::String => Item::String(port.pop()?),
        ItemType::Bytes => Item::Bytes(port.pop()?),
    })
}

/// Pushes `item` to every input connected to `port`.
pub fn push(port: &OutputPort, item: Item) -> Result<(), ItemTypeError> {
    let mismatch = || ItemTypeError {
        port: type_name_of(port.type_id(), port.type_name()),
        item: item.item_type().name(),
    };
    if ItemType::from_type_id(port.type_id()) != Some(item.item_type()) {
        return Err(mismatch());
    }
    match item {
        Item::F32(v) => port.push(v),
        Item::I32(v) => port.push(v),
        Item::F64(v) => port.push(v),
        Item::Bool(v) => port.push(v),
        Item::String(v) => port.push(v),
        Item::Bytes(v) => port.push(v),
    }
    Ok(())
}

/// Takes the oldest waiting message from `listener`. `None` if it is empty
/// or its type isn't an [`ItemType`].
pub fn recv(listener: &Listener) -> Option<Item> {
    Some(match ItemType::from_type_id(listener.type_id())? {
        ItemType::F32 => Item::F32(listener.try_recv()?),
        ItemType::I32 => Item::I32(listener.try_recv()?),
        ItemType::F64 => Item::F64(listener.try_recv()?),
        ItemType::Bool => Item::Bool(listener.try_recv()?),
        ItemType::String => Item::String(listener.try_recv()?),
        ItemType::Bytes => Item::Bytes(listener.try_recv()?),
    })
}

/// Sends `item` to every listener connected to `emitter`.
pub fn send(emitter: &Emitter, item: Item) -> Result<(), ItemTypeError> {
    if ItemType::from_type_id(emitter.type_id()) != Some(item.item_type()) {
        return Err(ItemTypeError {
            port: type_name_of(emitter.type_id(), emitter.type_name()),
            item: item.item_type().name(),
        });
    }
    match item {
        Item::F32(v) => emitter.send(v),
        Item::I32(v) => emitter.send(v),
        Item::F64(v) => emitter.send(v),
        Item::Bool(v) => emitter.send(v),
        Item::String(v) => emitter.send(v),
        Item::Bytes(v) => emitter.send(v),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Flowgraph;
    use crate::blocks::{VectorSink, VectorSource};

    #[test]
    fn names_round_trip() {
        for t in ItemType::ALL {
            assert_eq!(t.name().parse::<ItemType>(), Ok(t));
            assert_eq!(ItemType::from_type_id(t.input_port().type_id()), Some(t));
            assert_eq!(ItemType::from_type_id(t.output_port().type_id()), Some(t));
        }
        assert_eq!("str".parse::<ItemType>(), Ok(ItemType::String));
        assert!("f16".parse::<ItemType>().is_err());
    }

    #[test]
    fn dynamic_ports_connect_to_typed_blocks() {
        // A typed source feeds a runtime-typed input...
        let mut fg = Flowgraph::new();
        let src = fg.add(VectorSource::new("src", vec![1.5_f32, 2.5]));
        let sink = fg.add(VectorSink::<f32>::new("sink"));
        fg.connect(src, 0, sink, 0).unwrap();
        let input = ItemType::F32.input_port();
        assert_eq!(input.type_id(), fg.block(sink).input(0).type_id());

        // ...and a runtime-typed output feeds a typed input.
        let out = ItemType::String.output_port();
        let typed = InputPort::new::<String>();
        out.connect(&typed);
        push(&out, Item::String("hi".into())).unwrap();
        assert_eq!(pop(&typed), Some(Item::String("hi".into())));
        assert_eq!(pop(&typed), None);
        let err = push(&out, Item::Bool(true)).unwrap_err();
        assert_eq!(err.to_string(), "a bool item can't go on a string port");
    }

    #[test]
    fn messages_move_through_dynamic_boxes() {
        let emitter = ItemType::Bytes.emitter();
        let listener = ItemType::Bytes.listener(Some(1));
        emitter.connect(&listener, None, None);
        send(&emitter, Item::Bytes(vec![1])).unwrap();
        send(&emitter, Item::Bytes(vec![2])).unwrap(); // capacity 1 drops the oldest
        assert_eq!(recv(&listener), Some(Item::Bytes(vec![2])));
        assert_eq!(recv(&listener), None);
        assert!(send(&emitter, Item::F32(1.0)).is_err());
    }
}
