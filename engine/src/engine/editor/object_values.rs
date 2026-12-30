//! What an object sets the variables of its graph to, for the inspector: which
//! variables there are, and picking an object for one of them in the scene.

use std::collections::HashMap;
use std::time::SystemTime;

use hecs::{Entity, World};
use schema::{Data, Field, IntType, Kind, Value};

use super::graph_editor::{GraphDomain, GraphEditorState};
use crate::engine::ecs::components::EntityGuid;
use crate::engine::node_graph::{load_graph, GraphDoc, PinType, PropValue, VarDecl};
use crate::engine::scripting::{GraphRunner, ObjectValue};
use crate::engine::world::StreamedCell;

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

/// A variable of `entity` waits for the object the user clicks next, in the
/// viewport or in the hierarchy.
pub struct ObjectPick {
    pub(crate) entity: Entity,
    pub(crate) slug: String,
    /// Name of the object under the pointer in the viewport.
    pub under_pointer: Option<String>,
}

impl ObjectPick {
    pub(crate) fn new(entity: Entity, slug: String) -> Self {
        Self {
            entity,
            slug,
            under_pointer: None,
        }
    }

    /// Of the row that waits.
    pub(crate) fn path(&self) -> [schema::Step; 1] {
        [schema::Step::Field(self.slug.clone().into())]
    }
}

/// The id of an object, which gets one if it has none.
fn id_of(world: &mut World, entity: Entity) -> Option<EntityGuid> {
    if let Ok(id) = world.get::<&EntityGuid>(entity) {
        return Some((*id).clone());
    }
    let id = EntityGuid::new();
    world.insert_one(entity, id.clone()).ok()?;
    Some(id)
}

/// Sets a variable of `entity` to the object `target`. Not to a part of the
/// streamed world: it comes and goes, and is nothing the scene can name.
pub(crate) fn set_object(world: &mut World, entity: Entity, slug: &str, target: Entity) -> bool {
    let streamed = world.get::<&StreamedCell>(target).is_ok();
    if streamed || world.get::<&GraphRunner>(entity).is_err() {
        return false;
    }
    let Some(id) = id_of(world, target) else {
        return false;
    };
    let Ok(mut runner) = world.get::<&mut GraphRunner>(entity) else {
        return false;
    };
    let value = ObjectValue::Object {
        id: id.0.to_string(),
    };
    runner.values.insert(slug.to_string(), value);
    true
}

#[cfg(test)]
mod tests {
    use super::super::{InspectorPanel, Selection};
    use super::*;
    use crate::engine::ecs::ComponentRegistry;

    fn scene() -> (World, Entity, Entity) {
        let mut world = World::new();
        let button = world.spawn((GraphRunner::new("graphs/t.graph"), EntityGuid::new()));
        let door = world.spawn((EntityGuid::new(),));
        (world, button, door)
    }

    fn door_of(world: &World, button: Entity) -> Option<ObjectValue> {
        let runner = world.get::<&GraphRunner>(button).unwrap();
        runner.values.get("door").cloned()
    }

    #[test]
    fn the_object_that_is_clicked_is_the_answer() {
        let (mut world, button, door) = scene();
        let registry = ComponentRegistry::engine();
        let mut panel = InspectorPanel::new();
        panel.answer_object_pick(&registry, &mut world, door);
        assert_eq!(door_of(&world, button), None, "nothing asked");

        panel.object_pick = Some(ObjectPick::new(button, "door".into()));
        let cell = world.spawn((StreamedCell {
            coord: glam::IVec2::ZERO,
        },));
        panel.answer_object_pick(&registry, &mut world, cell);
        assert!(panel.object_pick.is_some() && !panel.take_edited_scene());

        // Without an id until it is needed.
        world.remove_one::<EntityGuid>(door).unwrap();
        panel.answer_object_pick(&registry, &mut world, door);
        assert!(panel.object_pick.is_none() && panel.take_edited_scene());
        let id = world.get::<&EntityGuid>(door).unwrap().0.to_string();
        assert_eq!(door_of(&world, button), Some(ObjectValue::Object { id }));
    }

    #[test]
    fn a_picked_object_replaces_a_value_that_nobody_knows() {
        let registry = ComponentRegistry::engine();
        let runner = registry.get("GraphRunner").expect("known");
        let text = r#"(graph: "t.graph", values: {"door": (type: "Colour")})"#;
        let node = schema::Node::parse(text).expect("a text");
        let mut world = World::new();
        let value = runner.ty.read(&node, "type");
        let button = world.spawn(registry.build([(&runner.ty.key, &value)]).build());
        let door = world.spawn((EntityGuid::new(),));
        let mut panel = InspectorPanel::new();
        panel.object_pick = Some(ObjectPick::new(button, "door".into()));
        panel.answer_object_pick(&registry, &mut world, door);
        assert!(door_of(&world, button).is_some());

        // Taken away again, it has none.
        world
            .get::<&mut GraphRunner>(button)
            .expect("there")
            .values
            .clear();
        let value = runner.read(&world, button).expect("there");
        let none = schema::Value::Map(Default::default());
        assert_eq!(value.field("values"), Some(&none));
    }

    #[test]
    fn it_ends_when_something_else_is_selected_or_the_game_starts() {
        let (mut world, button, door) = scene();
        let mut selection = Selection::new();
        for (selected, can_edit, stays) in [
            (Some(button), true, true),
            (Some(button), false, false),
            (Some(door), true, false),
            (None, true, false),
        ] {
            selection.clear();
            selected.into_iter().for_each(|e| selection.select(e));
            let mut panel = InspectorPanel::new();
            panel.object_pick = Some(ObjectPick::new(button, "door".into()));
            panel.check_object_pick(&world, &selection, can_edit);
            assert_eq!(
                panel.object_pick.is_some(),
                stays,
                "{selected:?} {can_edit}"
            );
        }

        selection.select(button);
        world.remove_one::<GraphRunner>(button).unwrap();
        let mut panel = InspectorPanel::new();
        panel.object_pick = Some(ObjectPick::new(button, "door".into()));
        panel.check_object_pick(&world, &selection, true);
        assert!(panel.object_pick.is_none(), "without its component");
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
