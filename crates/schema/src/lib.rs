//! One description for each type of data: components, rows of tables, the fields
//! of scripts. From it follow how a file has a value, what the editor shows, and
//! which parts of a file this build does not know (ADR 0008, decisions 1 to 5).
//!
//! It knows neither the engine nor its ECS, and builds for wasm32.
//!
//! ```
//! use schema::{Kept, Node, Schema, Writer};
//!
//! /// A lamp.
//! #[derive(Schema)]
//! struct Lamp {
//!     /// How bright it is.
//!     #[schema(unit = "lm", range(0.0..))]
//!     power: f32,
//! }
//!
//! impl Default for Lamp {
//!     fn default() -> Self {
//!         Self { power: 800.0 }
//!     }
//! }
//!
//! let text = "(power: 2.5, tint: Warm)";
//! let value = Lamp::describe().read(&Node::parse(text)?, "");
//! let mut kept = Kept::default();
//! let lamp = <Lamp as schema::Data>::from_value(&value, &mut kept).expect("a struct");
//! assert_eq!(lamp.power, 2.5);
//! assert!(!kept.is_empty(), "the tint");
//! # Ok::<(), schema::TextError>(())
//! ```

// So that the derive macro works in here too.
extern crate self as schema;

mod data;
mod describe;
mod kept;
mod node;
#[cfg(feature = "sample")]
pub mod sample;
mod value;
mod write;

pub use data::{Components, Data, Schema};
pub use describe::{Angle, Case, Choice, Field, Kind, Range, Shape, Type};
pub use kept::{Kept, Step};
pub use node::{Is, Node, TextError};
pub use schema_macros::Schema;
pub use value::{Changes, Fields, Int, IntType, Name, Value};
pub use write::Writer;

/// For the code that the derive macro writes. Not for anybody else.
#[doc(hidden)]
pub mod __private {
    pub use crate::data::{keep_unknown, take, take_needed};
}
