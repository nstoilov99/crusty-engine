//! What an object sets the variables of its graph to, for the inspector: which
//! variables there are, and picking an object for one of them in the scene.

use std::collections::HashMap;
use std::time::SystemTime;

use schema::{Data, Field, IntType, Kind, Step, Value};
use uuid::Uuid;

use super::graph_editor::{GraphDomain, GraphEditorState};
use crate::engine::node_graph::{load_graph, GraphDoc, PinType, PropValue, VarDecl};
use crate::engine::scripting::ObjectValue;

/// Whether a variable in a graph of this kind can be left to the objects: only
/// script graphs run on an object.
pub(crate) fn may_be_per_object(domain: GraphDomain, ty: &PinType) -> bool {
    domain == GraphDomain::Script && ObjectValue::can_hold(ty)
}

/// How a row shows a variable. `None` for a type that no object can set.
pub(super) fn describe(variable: &VarDecl) -> Option<Field> {
    let kind = match &variable.ty {
        PinType::Entity => Kind::Entity { with: None },
        PinType::Float => Kind::F32,
        PinType::Int => Kind::Int(IntType::I32),
        PinType::Bool => Kind::Bool,
        PinType::String => Kind::Text,
        PinType::Vec3 => Kind::Vector(3),
        _ => return None,
    };
    let default = variable.default.clone();
    let default = default.or_else(|| PropValue::zero_of(&variable.ty));
    let default = default.and_then(ObjectValue::of).as_ref().map(shown);
    let default = default.unwrap_or_else(|| kind.new_value());
    Some(Field::new(variable.slug.clone(), kind, default))
}

/// The value as a row has it: without the name of its type.
pub(super) fn shown(value: &ObjectValue) -> Value {
    match value {
        ObjectValue::Object { id } => id.to_value(),
        ObjectValue::Float { value } => value.to_value(),
        ObjectValue::Int { value } => value.to_value(),
        ObjectValue::Bool { value } => value.to_value(),
        ObjectValue::Text { value } => value.to_value(),
        ObjectValue::Vec3 { value } => value.to_value(),
    }
}

/// The other way round.
pub(super) fn stored(ty: &PinType, value: &Value) -> Option<ObjectValue> {
    fn read<T: Data>(value: &Value) -> Option<T> {
        T::from_value(value, &mut Default::default())
    }
    Some(match ty {
        PinType::Entity => ObjectValue::Object { id: read(value)? },
        PinType::Float => ObjectValue::Float {
            value: read(value)?,
        },
        PinType::Int => ObjectValue::Int {
            value: read(value)?,
        },
        PinType::Bool => ObjectValue::Bool {
            value: read(value)?,
        },
        PinType::String => ObjectValue::Text {
            value: read(value)?,
        },
        PinType::Vec3 => ObjectValue::Vec3 {
            value: read(value)?,
        },
        _ => return None,
    })
}

/// The variables that one graph leaves to its objects.
#[derive(Default)]
pub(crate) struct ObjectVariables {
    graph: String,
    /// Of the file they are from. `None` while a tab has the graph open.
    modified: Option<SystemTime>,
    pub list: Vec<VarDecl>,
}

impl ObjectVariables {
    /// Looks at the open document of `graph`, else at its file if that changed.
    pub fn refresh(&mut self, graph: &str, open: &HashMap<String, GraphEditorState>) {
        let of = |doc: &GraphDoc| {
            let variables = doc.variables.iter();
            variables
                .filter(|v| v.per_object && may_be_per_object(GraphDomain::Script, &v.ty))
                .cloned()
                .collect()
        };
        if let Some(open) = open.get(graph) {
            self.modified = None;
            self.list = of(&open.doc);
        } else {
            let path = std::path::Path::new("content").join(graph);
            let modified = path.metadata().and_then(|file| file.modified()).ok();
            if modified.is_none() || modified != self.modified || graph != self.graph {
                self.modified = modified;
                let doc = modified.and_then(|_| load_graph(&path).ok());
                self.list = doc.as_ref().map(of).unwrap_or_default();
            }
        }
        if graph != self.graph {
            self.graph = graph.to_string();
        }
    }
}

/// The entry of a variable with the value `new`, in place of `old`. What nobody knows
/// of the old one stays, if it is of the same type.
pub(super) fn entry(old: Option<&Value>, new: Value) -> Value {
    match (old, new) {
        (Some(Value::Choice(old, had)), Value::Choice(case, fields)) if *old == case => {
            let mut entry = Value::Choice(case, had.clone());
            for (key, value) in fields {
                entry.set(key, value);
            }
            entry
        }
        (_, new) => new,
    }
}

/// The entry of a variable of this type after an edit made its row say `after`. The outer
/// `None` is for what no variable can have, the inner one for no entry.
pub(super) fn entry_after(
    ty: &PinType,
    default: &Value,
    old: Option<&Value>,
    after: Option<Value>,
) -> Option<Option<Value>> {
    let after = after.filter(|it| *ty != PinType::Entity || it.as_text() != Some(""));
    // Nobody set it, and an edit of several objects at once leaves this one as it is.
    let after = after.filter(|it| old.is_some() || it != default);
    let Some(after) = after else {
        return Some(None);
    };
    let after = stored(ty, &after)?;
    Some(Some(entry(old, after.to_value())))
}

/// A field that names an object waits for the one the user clicks next, in the
/// viewport or in the hierarchy.
#[derive(Debug, Clone)]
pub struct ObjectPick {
    /// Whose field it is: of all of them together.
    pub(crate) ids: Vec<Uuid>,
    pub(crate) component: schema::Name,
    pub(crate) path: Vec<Step>,
    /// Name of the object under the pointer in the viewport.
    pub under_pointer: Option<String>,
    /// Its row is there to see: not hidden in a section, by the filter or because the
    /// graph has another variable now.
    pub(crate) is_drawn: bool,
}

impl ObjectPick {
    pub(crate) fn new(ids: Vec<Uuid>, component: schema::Name, path: Vec<Step>) -> Self {
        Self {
            ids,
            component,
            path,
            under_pointer: None,
            is_drawn: true,
        }
    }

    /// The object `target` as this field has it, in place of `old`. A variable of a
    /// graph also says of which type it is.
    pub(crate) fn value(&self, target: Uuid, old: Option<&Value>) -> Value {
        let id = target.to_string();
        match (&*self.component, self.path.first()) {
            ("GraphRunner", Some(Step::Field(field))) if field == "values" => {
                entry(old, ObjectValue::Object { id }.to_value())
            }
            _ => Value::Text(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::engine::ecs::SceneView;
    use hecs::{Entity, World};
    use schema::Schema;

    use super::super::document::{Roots, SceneDocument};
    use super::super::{CommandHistory, InspectorPanel, Selection};
    use super::*;
    use crate::engine::ecs::components::EntityGuid;
    use crate::engine::ecs::ComponentRegistry;
    use crate::engine::scripting::GraphRunner;
    use crate::engine::world::StreamedCell;

    fn id(world: &World, entity: Entity) -> Uuid {
        world.get::<&EntityGuid>(entity).expect("it has one").0
    }

    /// The eyedropper for the variable `door` of `button`.
    fn pick(world: &World, button: Entity) -> ObjectPick {
        let path = vec![Step::Field("values".into()), Step::Key("door".into())];
        let component = GraphRunner::describe().key.clone();
        ObjectPick::new(vec![id(world, button)], component, path)
    }

    /// Does what the panel was asked for.
    fn edits(world: &mut World, panel: &mut InspectorPanel) -> usize {
        let (edits, _) = panel.edits.take();
        let count = edits.len();
        let mut doc = SceneDocument {
            world,
            roots: &mut Roots::default(),
            registry: &ComponentRegistry::engine(),
            files: &crate::engine::assets::asset_source::AssetFiles::game(),
            path: "",
        };
        for edit in edits {
            let done = CommandHistory::default().edit(edit, &mut doc);
            done.expect("it can be done");
        }
        count
    }

    #[test]
    fn the_object_that_is_clicked_is_the_answer() {
        let registry = ComponentRegistry::engine();
        let component = registry.get("GraphRunner").expect("known");
        // In place of a value that nobody knows, too.
        let old = r#"{"door": (type: "Object", id: "x", future: 7)}"#;
        for values in ["{}", r#"{"door": (type: "Colour")}"#, old] {
            let text = format!("(graph: \"t.graph\", values: {values})");
            let node = schema::Node::parse(&text).expect("a text");
            let value = component.ty.read(&node, "type");
            let mut world = World::new();
            let button = world.spawn(registry.build([(&component.ty.key, &value)]).build());
            world.insert_one(button, EntityGuid::new()).expect("there");
            let door = world.spawn((EntityGuid::new(),));
            let mut panel = InspectorPanel::new();
            panel.answer_object_pick(&registry, SceneView::new(&world), door);
            assert_eq!(edits(&mut world, &mut panel), 0, "nothing asked");

            panel.object_pick = Some(pick(&world, button));
            let coord = glam::IVec2::ZERO;
            let cell = world.spawn((StreamedCell { coord }, EntityGuid::new()));
            panel.answer_object_pick(&registry, SceneView::new(&world), cell);
            assert_eq!(edits(&mut world, &mut panel), 0);
            assert!(panel.object_pick.is_some());

            panel.answer_object_pick(&registry, SceneView::new(&world), door);
            assert!(panel.object_pick.is_none());
            assert_eq!(edits(&mut world, &mut panel), 1);
            let runner = world.get::<&GraphRunner>(button).expect("there");
            let id = id(&world, door).to_string();
            let door = ObjectValue::Object { id };
            assert_eq!(runner.values.get("door"), Some(&door));
            let value = component.read(&world, button).expect("there");
            let entry = value.at(&pick(&world, button).path).expect("an entry");
            let future = Value::Raw("7".into());
            assert_eq!(entry.field("future") == Some(&future), values == old);
        }
    }

    #[test]
    fn it_ends_when_something_else_is_selected_or_the_game_starts() {
        let mut world = World::new();
        let runner = GraphRunner::new("graphs/t.graph");
        let button = world.spawn((runner, EntityGuid::new()));
        let door = world.spawn((EntityGuid::new(),));
        let mut selection = Selection::new();
        let mut stays = |world: &World, selected: Option<Entity>, can_edit| {
            selection.clear();
            selected.into_iter().for_each(|e| selection.select(e));
            let mut panel = InspectorPanel::new();
            panel.object_pick = Some(pick(world, button));
            let registry = ComponentRegistry::engine();
            // Not the one that was shown before.
            panel.check_shown(&registry, world, &selection, can_edit);
            panel.object_pick = Some(pick(world, button));
            panel.check_shown(&registry, world, &selection, can_edit);
            panel.object_pick.is_some()
        };
        assert!(stays(&world, Some(button), true));
        assert!(!stays(&world, Some(button), false));
        assert!(!stays(&world, Some(door), true));
        assert!(!stays(&world, None, true));
        world.remove_one::<GraphRunner>(button).expect("there");
        assert!(!stays(&world, Some(button), true), "without its component");
    }

    #[test]
    fn only_a_variable_that_somebody_changes_gets_an_entry() {
        let after = |old: Option<f32>, new: Option<f32>| {
            let of = |value| ObjectValue::Float { value }.to_value();
            let (old, new) = (old.map(of), new.map(Value::F32));
            let entry = entry_after(&PinType::Float, &Value::F32(5.0), old.as_ref(), new);
            entry.expect("a number").map(|entry| {
                let value = ObjectValue::from_value(&entry, &mut Default::default());
                value.as_ref().map(shown)
            })
        };
        assert_eq!(after(None, Some(5.0)), None);
        assert_eq!(after(None, Some(6.0)), Some(Some(Value::F32(6.0))));
        // The default is a value like any other for one that has its own.
        assert_eq!(after(Some(7.0), Some(5.0)), Some(Some(Value::F32(5.0))));
        assert_eq!(after(Some(7.0), None), None);
        let text = Some(Value::Text("5".into()));
        assert_eq!(
            entry_after(&PinType::Float, &Value::F32(5.0), None, text),
            None
        );
    }

    #[test]
    fn the_variables_are_those_of_the_open_graph_that_are_per_object() {
        let mut state = GraphEditorState::from_doc(
            "graphs/t.graph".into(),
            GraphDoc::default(),
            GraphDomain::Script,
            &crate::engine::node_graph::NodeRegistry::default(),
        );
        let variable = |slug: &str, ty, per_object| VarDecl {
            slug: slug.into(),
            label: slug.into(),
            ty,
            default: None,
            group: None,
            per_object,
        };
        state.doc.variables = vec![
            variable("door", PinType::Entity, true),
            variable("count", PinType::Int, false),
            variable("names", PinType::Array(Box::new(PinType::String)), true),
        ];
        let open = HashMap::from([("graphs/t.graph".to_string(), state)]);
        let mut variables = ObjectVariables::default();
        variables.refresh("graphs/t.graph", &open);
        let slugs: Vec<&str> = variables.list.iter().map(|v| v.slug.as_str()).collect();
        assert_eq!(slugs, ["door"]);

        variables.refresh("graphs/not there.graph", &open);
        assert!(variables.list.is_empty());
    }
}
