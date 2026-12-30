//! The rows for what an object sets the variables of its graph to, in the Graph
//! Runner section of the inspector, and the objects of the scene to pick from.

use std::collections::HashMap;

use crusty_gui::context::Ui;
use crusty_gui::paint::TextureId;
use hecs::{Entity, World};

use super::hierarchy_panel::HierarchyPanel;
use super::object_values::{describe, shown, stored};
use super::pick_list::Picture;
use super::rows::{Object, Objects, Request, Rows};
use crate::engine::ecs::components::{name_of, EntityGuid, Name};
use crate::engine::ecs::guid::objects_by_id;
use crate::engine::ecs::hierarchy::Parent;
use crate::engine::ecs::ComponentRegistry;
use crate::engine::node_graph::{PinType, VarDecl};
use crate::engine::scripting::ObjectValues;
use crate::engine::world::StreamedCell;

/// The objects of a scene.
pub(super) struct SceneObjects<'a> {
    pub world: &'a World,
    pub registry: &'a ComponentRegistry,
    pub icons: &'a HashMap<String, TextureId>,
}

impl SceneObjects<'_> {
    fn object(&self, entity: Entity) -> Object {
        let world = self.world;
        let parent = world.get::<&Parent>(entity).ok().map(|p| p.0);
        let name = name_of(world, entity);
        let icon = HierarchyPanel::entity_icon_stem(world, entity);
        Object {
            key: entity,
            note: parent.map(|parent| name_of(world, parent)),
            picture: Picture::Icon(self.icons.get(icon).copied()),
            widget: name.clone(),
            words: String::new(),
            name,
        }
    }
}

impl Objects for SceneObjects<'_> {
    fn find(&self, id: &str) -> Option<Object> {
        let id = EntityGuid::from_string(id)?;
        let found = objects_by_id(self.world, |other| *other == id);
        found.get(&id).map(|&entity| self.object(entity))
    }

    fn all(&self, with: Option<&str>) -> Vec<Object> {
        let component = with.and_then(|with| self.registry.get(with));
        let fits = |entity| component.is_none_or(|it| it.read(self.world, entity).is_some());
        let mut query = self.world.query::<&Name>().without::<&StreamedCell>();
        let entities = query.iter().map(|(entity, _)| entity);
        let mut objects: Vec<_> = entities
            .filter(|&entity| fits(entity))
            .map(|entity| self.object(entity))
            .collect();
        objects.sort_by_cached_key(|it| (it.name.to_lowercase(), it.note.clone(), it.key));
        objects
    }
}

/// What the user did in the rows that needs the scene.
pub(super) enum ObjectRequest {
    Set {
        slug: String,
        object: Entity,
    },
    /// Take up the eyedropper for this variable.
    Pick {
        slug: String,
    },
    StopPicking,
}

/// One row for each variable the graph leaves to its objects.
pub(super) fn object_value_rows(
    ui: &mut Ui,
    rows: &mut Rows<'_>,
    variables: &[VarDecl],
    values: &mut ObjectValues,
) -> Option<ObjectRequest> {
    rows.only_set = true;
    let mut asked = None;
    for variable in variables {
        let Some(field) = describe(variable) else {
            continue;
        };
        let slug = &variable.slug;
        let is_object = variable.ty == PinType::Entity;
        // One of another type is from before the variable got this one.
        let own = values.get(slug).filter(|value| match value.constant() {
            Some(value) => value.matches_type(&variable.ty),
            None => is_object,
        });
        let is_set = own.is_some();
        rows.field(ui, &variable.label, &field, own.map(shown).as_ref());
        for request in rows.take() {
            let slug = slug.clone();
            match request {
                Request::Edit(edit) => {
                    let after = edit
                        .after
                        .filter(|value| !is_object || value.as_text() != Some(""));
                    match after.map(|value| stored(&variable.ty, &value)) {
                        Some(Some(value)) => {
                            values.insert(slug, value);
                        }
                        Some(None) => {}
                        None if is_set => {
                            values.remove(&slug);
                        }
                        None => {}
                    }
                }
                Request::SetObject(_, object) => asked = Some(ObjectRequest::Set { slug, object }),
                Request::StartEyedropper(_) => asked = Some(ObjectRequest::Pick { slug }),
                Request::StopEyedropper => asked = Some(ObjectRequest::StopPicking),
            }
        }
    }
    asked
}
