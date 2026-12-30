//! The rows for what an object sets the variables of its graph to, in the Graph
//! Runner section of the inspector, and the objects of the scene to pick from.

use std::collections::HashMap;

use crusty_gui::context::Ui;
use crusty_gui::paint::TextureId;
use hecs::Entity;
use schema::{Data, Field, Step, Value};

use super::hierarchy_panel::HierarchyPanel;
use super::object_values::{describe, entry, shown, stored};
use super::pick_list::Picture;
use super::rows::{Edit, Object, Objects, Request, Rows};
use crate::engine::ecs::components::{EntityGuid, Name};
use crate::engine::ecs::guid::objects_by_id;
use crate::engine::ecs::hierarchy::Parent;
use crate::engine::ecs::{ComponentRegistry, SceneView};
use crate::engine::node_graph::{PinType, VarDecl};
use crate::engine::scripting::ObjectValue;
use crate::engine::world::StreamedCell;

/// The objects of a scene.
pub(super) struct SceneObjects<'a> {
    pub scene: SceneView<'a>,
    pub registry: &'a ComponentRegistry,
    pub icons: &'a HashMap<String, TextureId>,
}

impl SceneObjects<'_> {
    fn object(&self, entity: Entity) -> Object {
        let scene = self.scene;
        let parent = scene.get::<&Parent>(entity).ok().map(|p| p.0);
        let name = scene.name_of(entity);
        let icon = HierarchyPanel::entity_icon_stem(scene, entity);
        Object {
            key: entity,
            note: parent.map(|parent| scene.name_of(parent)),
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
        let found = objects_by_id(self.scene.world(), |other| *other == id);
        found.get(&id).map(|&entity| self.object(entity))
    }

    fn all(&self, with: Option<&str>) -> Vec<Object> {
        let component = with.and_then(|with| self.registry.get(with));
        let fits =
            |entity| component.is_none_or(|it| it.read(self.scene.world(), entity).is_some());
        let mut query = self.scene.query::<&Name>().without::<&StreamedCell>();
        let entities = query.iter().map(|(entity, _)| entity);
        let mut objects: Vec<_> = entities
            .filter(|&entity| fits(entity))
            .map(|entity| self.object(entity))
            .collect();
        objects.sort_by_cached_key(|it| (it.name.to_lowercase(), it.note.clone(), it.key));
        objects
    }
}

/// One row for each of the `variables` that the graph leaves to its objects. `field` is
/// the one of the component that has them, with the value `now`.
pub(super) fn object_value_rows(
    ui: &mut Ui,
    rows: &mut Rows<'_>,
    variables: &[VarDecl],
    field: &Field,
    now: Option<&Value>,
) -> Vec<Request> {
    let mut asked = Vec::new();
    let place = |slug: &str| vec![Step::Field(field.key.clone()), Step::Key(slug.into())];
    let earlier = rows.eyedropper_at.take();
    rows.only_set = true;
    // A variable can have the key of a field of the component.
    let id = rows.id;
    rows.id = id.with("values");
    for variable in variables {
        let Some(row) = describe(variable) else {
            continue;
        };
        let slug = &variable.slug;
        let own = now.and_then(|now| now.at(&[Step::Key(slug.clone())]));
        let known = own.and_then(|own| ObjectValue::from_value(own, &mut Default::default()));
        let is_object = variable.ty == PinType::Entity;
        // One of another type is from before the variable got this one.
        let known = known.filter(|value| match value.constant() {
            Some(value) => value.matches_type(&variable.ty),
            None => is_object,
        });
        // The row has the slug alone as its path.
        let here = vec![Step::Field(slug.clone().into())];
        rows.eyedropper_at = (earlier.as_ref() == Some(&place(slug))).then_some(here);
        rows.field(
            ui,
            &variable.label,
            &row,
            known.as_ref().map(shown).as_ref(),
        );
        for request in rows.take() {
            let path = place(slug);
            asked.push(match request {
                Request::Edit(edit) => {
                    let after = edit.after;
                    let after = after.filter(|it| !is_object || it.as_text() != Some(""));
                    let after = match after.map(|value| stored(&variable.ty, &value)) {
                        Some(Some(value)) => Some(entry(own, value.to_value())),
                        Some(None) => continue,
                        None if known.is_none() => continue,
                        None => None,
                    };
                    let before = own.cloned();
                    Request::Edit(Edit {
                        path,
                        before,
                        after,
                    })
                }
                Request::SetObject(_, object) => Request::SetObject(path, object),
                Request::StartEyedropper(_) => Request::StartEyedropper(path),
                Request::StopEyedropper => Request::StopEyedropper,
            });
        }
    }
    rows.id = id;
    rows.eyedropper_at = earlier;
    rows.only_set = false;
    asked
}
