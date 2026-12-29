//! The compiler for **Claw** (Component Language for Actors and Worlds), the
//! engine's scripting language: `.claw` source in, Rust source out.
//!
//! Every mistake a script can contain is reported here, against its own line.
//! Rust that comes out of [`compile`] always builds; if `rustc` refuses it,
//! that is a bug in this crate and not in the script.

mod blocks;
mod check;
pub mod rt_core;
pub mod rt_host;
mod syntax;

pub use check::Ty;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// 1-based line in the `.claw` file.
    pub line: u32,
    pub message: String,
}

impl Error {
    fn new(line: u32, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// A function marked `[Node]`.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeFn {
    pub name: String,
    pub params: Vec<(String, Ty)>,
}

impl NodeFn {
    /// `Lock(bool)`: what a compiled script lists and a caller asks for.
    pub fn signature(&self) -> String {
        let types: Vec<&str> = self.params.iter().map(|(_, ty)| ty.name()).collect();
        format!("{}({})", self.name, types.join(","))
    }
}

/// A checked script and the Rust it became.
#[derive(Debug, Clone)]
pub struct Script {
    /// The component's name, if the file has one.
    pub component: Option<String>,
    pub nodes: Vec<NodeFn>,
    /// Fields marked `[Edit]`.
    pub edits: Vec<(String, Ty)>,
    /// A complete library for the game, exporting `claw_module`.
    pub client: String,
    /// `[Shared]` and `[Server]` functions, to `include!` in a module.
    /// Empty if there are none.
    pub server: String,
}

/// Check a script and translate it, or say everything that is wrong with it.
pub fn compile(source: &str) -> Result<Script, Vec<Error>> {
    let file = syntax::parse(source).map_err(|e| vec![e])?;
    check::generate(&file)
}
