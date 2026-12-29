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

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::Hash;
use std::sync::atomic::{AtomicU32, Ordering};

use node_graph_types::PropValue;
use serde::{Deserialize, Deserializer, Serialize};

use crate::engine::ecs::components::EntityGuid;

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

/// Attaches a `.graph` asset to an entity. Serialized config only — the
/// running state lives in a separate, never-serialized component created by
/// the runner on the first playing tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphRunner {
    /// Content-relative path with forward slashes, e.g.
    /// `graphs/runner_demo.graph` — the same key form the graph editor's
    /// tabs, the resolver and hot-reload matching all use.
    pub graph: String,
    /// Off means "attached but not running". Disabling is not the same as
    /// removing: the reference survives, which is what makes it a debugging
    /// switch rather than a destructive edit.
    pub enabled: bool,
    /// What this object sets the variables to that its graph leaves to each
    /// object, by slug. One that is not here has the default of the graph.
    pub values: ObjectValues,
}

pub type ObjectValues = BTreeMap<String, ObjectValue>;

/// What one object sets a graph variable to. Tagged as a component is, because
/// it is saved inside one: serde cannot read a plain enum back from there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ObjectValue {
    /// Another object of the scene, by its `EntityGuid`.
    Object {
        id: String,
    },
    Float {
        value: f32,
    },
    Int {
        value: i32,
    },
    Bool {
        value: bool,
    },
    Text {
        value: String,
    },
    Vec3 {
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

impl ObjectValue {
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

/// The values out of a file, without those that are no number.
pub(crate) fn read_values<'de, D: Deserializer<'de>>(file: D) -> Result<ObjectValues, D::Error> {
    let mut values = ObjectValues::deserialize(file)?;
    values.retain(|_, v| v.constant().is_none_or(|c| is_finite(&c)));
    Ok(values)
}

/// The ids that more than one object has: they name none of them.
pub(crate) fn shared_ids<T: Copy + Eq + Hash>(ids: impl Iterator<Item = T>) -> HashSet<T> {
    let mut seen = HashSet::new();
    ids.filter(|id| !seen.insert(*id)).collect()
}

/// The objects of the scene with the ids that are wanted, without
/// [`shared_ids`].
pub(crate) fn objects_by_id(
    world: &hecs::World,
    wanted: impl Fn(&EntityGuid) -> bool,
) -> HashMap<EntityGuid, hecs::Entity> {
    let mut query = world.query::<&EntityGuid>();
    let found: Vec<_> = query.iter().filter(|(_, id)| wanted(id)).collect();
    let shared = shared_ids(found.iter().map(|&(_, id)| id));
    let named = found.into_iter().filter(|(_, id)| !shared.contains(id));
    named.map(|(entity, id)| (id.clone(), entity)).collect()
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

/// Attaches a `.claw` script to an entity. Config only, on the same terms as
/// [`GraphRunner`]: it loads, saves and shows whether or not scripts are
/// compiled in.
///
/// Read and changed through functions, so that the runner need not look at
/// every script every frame to find the one that changed.
#[derive(Debug, Clone, PartialEq)]
pub struct ClawScript {
    script: String,
    enabled: bool,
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

/// Content-relative, forward slashes. Windows hands back `\` from every path
/// API, and a scene authored on Windows must load on Linux.
pub fn normalize_graph_path(path: &str) -> String {
    path.replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_that_two_objects_have_names_neither() {
        let mut world = hecs::World::new();
        let (one, two) = (EntityGuid::new(), EntityGuid::new());
        let alone = world.spawn((one.clone(),));
        for _ in 0..3 {
            world.spawn((two.clone(),));
        }
        let found = objects_by_id(&world, |_| true);
        assert_eq!(found, HashMap::from([(one, alone)]));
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
