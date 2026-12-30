//! Graph scripting runtime binding (Task 45-A P5).
//!
//! **The component is unconditional; the runner is not.** This mirrors the
//! Rapier split exactly, and for the same reason: a scene that names a graph
//! must load, save and display losslessly whether or not the plugin that
//! *runs* graphs is compiled in or enabled. Scene serialization, the prefab
//! path and the inspector therefore all see [`GraphRunner`] with no `cfg` in
//! sight; only [`runner`] — which pulls in the interpreter crate — is gated
//! behind the `graph-scripting` feature.
//!
//! With the plugin off, a `GraphRunner` is inert: it round-trips through the
//! scene, the inspector says so, and nothing ticks.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};

use node_graph_types::{PinType, PropValue};
use schema::{Node, Schema};

#[cfg(feature = "graph-scripting")]
pub mod runner;

#[cfg(feature = "claw")]
pub mod claw;

/// Where `Print` output waits for a console to collect it. Compiled with the
/// runner (it holds interpreter types); only the editor *inserts* one.
#[cfg(feature = "graph-scripting")]
pub mod log_sink;

/// 45-A P7's execution recorder. Editor builds only — see the module docs for
/// why a shipped game contains none of it.
#[cfg(all(feature = "graph-scripting", feature = "editor"))]
pub mod trace;

/// P5 acceptance evidence: the real plugin, the real schedule, a real world.
#[cfg(all(test, feature = "graph-scripting"))]
mod acceptance;

#[cfg(feature = "graph-scripting")]
pub use log_sink::{GraphLogEntry, GraphLogSink};
#[cfg(feature = "graph-scripting")]
pub use runner::{CurveCache, GraphPlanCache, GraphRuntime, GraphScriptRunnerSystem};

#[cfg(all(feature = "graph-scripting", feature = "editor"))]
pub use trace::GraphTrace;

/// Runs a visual script on the object.
// Config only: the running state is in a component of its own that no file has, which the
// runner makes in the first tick of the game. The path has forward slashes, which is how the
// tabs of the graph editor, the resolver and hot reload know it, too.
#[derive(Debug, Clone, PartialEq, Schema)]
#[schema(upgrade = clean_graph, group = "Scripting")]
pub struct GraphRunner {
    /// The visual script that runs.
    #[schema(asset = "graph")]
    pub graph: String,
    /// Off, it does not run. What is set here stays, but the graph starts anew when
    /// it is on again.
    pub enabled: bool,
    /// What this object has in the variables that the graph leaves to each object.
    /// One that is not set is as in the graph.
    #[schema(omit)]
    pub values: ObjectValues,
}

pub type ObjectValues = BTreeMap<String, ObjectValue>;

/// What one object sets a graph variable to.
#[derive(Debug, Clone, PartialEq, Schema)]
#[schema(fits = is_number)]
pub enum ObjectValue {
    /// Another object of the scene.
    Object {
        /// Which one.
        #[schema(entity, needed)]
        id: String,
    },
    /// A number.
    Float {
        /// The number.
        #[schema(needed)]
        value: f32,
    },
    /// A whole number.
    Int {
        /// The number.
        #[schema(needed)]
        value: i32,
    },
    /// On or off.
    Bool {
        /// Whether it is on.
        #[schema(needed)]
        value: bool,
    },
    /// Some text.
    Text {
        /// The text.
        #[schema(needed)]
        value: String,
    },
    /// Three numbers, such as a place.
    Vec3 {
        /// The numbers.
        #[schema(needed)]
        value: [f32; 3],
    },
}

fn is_finite(constant: &PropValue) -> bool {
    match constant {
        PropValue::Float(x) => x.is_finite(),
        PropValue::Vec3(v) => v.iter().all(|x| x.is_finite()),
        _ => true,
    }
}

/// One that is none would never be equal to itself.
fn is_number(value: &ObjectValue) -> bool {
    value.constant().is_none_or(|constant| is_finite(&constant))
}

impl ObjectValue {
    /// Whether an object can set a variable of this type for itself.
    pub fn can_hold(ty: &PinType) -> bool {
        matches!(
            ty,
            PinType::Entity
                | PinType::Float
                | PinType::Int
                | PinType::Bool
                | PinType::String
                | PinType::Vec3
        )
    }

    /// `None` for a kind of value that an object cannot set, and for what is no
    /// number.
    pub fn of(constant: PropValue) -> Option<Self> {
        Some(match constant {
            _ if !is_finite(&constant) => return None,
            PropValue::Float(value) => Self::Float { value },
            PropValue::Int(value) => Self::Int { value },
            PropValue::Bool(value) => Self::Bool { value },
            PropValue::Str(value) => Self::Text { value },
            PropValue::Vec3(value) => Self::Vec3 { value },
            _ => return None,
        })
    }

    /// `None` for an object, which has no constant form.
    pub fn constant(&self) -> Option<PropValue> {
        Some(match self {
            Self::Object { .. } => return None,
            Self::Float { value } => PropValue::Float(*value),
            Self::Int { value } => PropValue::Int(*value),
            Self::Bool { value } => PropValue::Bool(*value),
            Self::Text { value } => PropValue::Str(value.clone()),
            Self::Vec3 { value } => PropValue::Vec3(*value),
        })
    }
}

impl Default for GraphRunner {
    fn default() -> Self {
        Self {
            graph: String::new(),
            enabled: true,
            values: ObjectValues::new(),
        }
    }
}

impl GraphRunner {
    pub fn new(graph: &str) -> Self {
        Self {
            graph: normalize_graph_path(graph),
            enabled: true,
            values: ObjectValues::new(),
        }
    }

    /// Is this runner worth creating an instance for? An empty path is a
    /// component someone added and has not pointed anywhere yet — a normal
    /// intermediate state in the inspector, not an error.
    pub fn is_runnable(&self) -> bool {
        self.enabled && !self.graph.trim().is_empty()
    }
}

/// Runs a Claw script on the object.
// It loads, saves and shows whether or not scripts are compiled in. It is read and changed
// through functions, so that the runner need not look at every script every frame to find the
// one that changed.
/// Runs a Claw script on the object. Only in an editor that was built with Claw, in the
/// scene that it started with, and with the Claw Scripting plugin on.
#[derive(Debug, Clone, PartialEq, Schema)]
#[schema(upgrade = clean_script, group = "Scripting")]
pub struct ClawScript {
    /// The script that runs.
    #[schema(asset = "claw")]
    script: String,
    /// Off, it does not run. On again, the script starts anew.
    enabled: bool,
    #[schema(skip)]
    gone: Gone,
}

/// Raised whenever any [`ClawScript`] may have changed.
static CLAW_SCRIPT_CHANGES: AtomicU32 = AtomicU32::new(0);

/// How often that was, to see whether there is something new.
#[cfg(feature = "claw")]
fn claw_script_changes() -> u32 {
    CLAW_SCRIPT_CHANGES.load(Ordering::Relaxed)
}

/// Also notices a component that is replaced as a whole: the old one is dropped.
#[derive(Debug, Clone, PartialEq)]
struct Gone;
impl Drop for Gone {
    fn drop(&mut self) {
        CLAW_SCRIPT_CHANGES.fetch_add(1, Ordering::Relaxed);
    }
}

impl Default for ClawScript {
    fn default() -> Self {
        Self::new("", true)
    }
}

impl ClawScript {
    pub fn new(script: &str, enabled: bool) -> Self {
        Self {
            script: normalize_graph_path(script),
            enabled,
            gone: Gone,
        }
    }

    /// Content-relative, e.g. `scripts/Door.claw`.
    pub fn script(&self) -> &str {
        &self.script
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Another script, or on and off.
    pub fn set(&mut self, script: &str, enabled: bool) {
        *self = Self::new(script, enabled);
    }

    pub fn is_runnable(&self) -> bool {
        self.enabled && !self.script.trim().is_empty()
    }
}

/// Whether Claw scripts run in the world these resources belong to.
pub fn claw_runs(resources: &crate::engine::ecs::resources::Resources) -> bool {
    #[cfg(feature = "claw")]
    return resources.get::<claw::ClawRuntime>().is_some();
    #[cfg(not(feature = "claw"))]
    {
        let _ = resources;
        false
    }
}

fn clean_graph(node: &mut Node) {
    clean_path(node, "graph");
}

fn clean_script(node: &mut Node) {
    clean_path(node, "script");
}

/// Files may write the path in `field` as Windows does.
pub(crate) fn clean_path(node: &mut Node, field: &'static str) {
    let path = node.field(field).map(Node::unwrapped);
    let Some(path) = path.and_then(Node::as_text) else {
        return;
    };
    let clean = normalize_graph_path(path);
    if clean != path {
        node.set_text(field, clean);
    }
}

/// The name under which the caches have a graph, a script or a clip. One outside
/// the content folder keeps its root.
pub fn normalize_graph_path(path: &str) -> String {
    let name = crate::engine::assets::asset_source::clean(path);
    let root = if path.starts_with(['/', '\\']) {
        "/"
    } else {
        ""
    };
    format!("{root}{name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_of_a_file_has_forward_slashes() {
        use schema::Schema;
        for text in [r#"(graph: "g\\a.graph")"#, r#"(graph: Some("g\\a.graph"))"#] {
            let node = Node::parse(text).expect("a text");
            let runner = GraphRunner::describe().read(&node, "type");
            let path = runner.field("graph").and_then(schema::Value::as_text);
            assert_eq!(path, Some("g/a.graph"), "{text}");
        }
    }

    #[test]
    fn a_number_that_is_none_is_no_value() {
        assert_eq!(ObjectValue::of(PropValue::Float(f32::NAN)), None);
        let v = PropValue::Vec3([0.0, f32::INFINITY, 0.0]);
        assert_eq!(ObjectValue::of(v), None);
        let one = ObjectValue::Float { value: 1.0 };
        assert_eq!(ObjectValue::of(PropValue::Float(1.0)), Some(one));
    }

    #[test]
    fn paths_normalize_and_empty_runners_are_not_runnable() {
        assert_eq!(
            GraphRunner::new("graphs\\lib\\demo.graph").graph,
            "graphs/lib/demo.graph"
        );

        let mut r = GraphRunner::new("graphs/demo.graph");
        assert!(r.is_runnable());
        r.enabled = false;
        assert!(
            !r.is_runnable(),
            "disabled keeps the reference but does not run"
        );

        // A component added in the inspector and not yet pointed anywhere is
        // a normal intermediate state, not an error.
        assert!(!GraphRunner::default().is_runnable());
        assert!(!GraphRunner::new("   ").is_runnable());
    }
}
