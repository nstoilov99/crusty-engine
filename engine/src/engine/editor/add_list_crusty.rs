//! The list of everything that can be added to a scene: shapes, lights, prefabs. The Hierarchy
//! opens it. While that is closed, the search of the editor has the same rows.

use std::collections::HashMap;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::Rect;
use crusty_gui::paint::TextureId;

use super::asset_browser::AssetRegistry;
use super::new_entity::{additions, NewEntity};
pub(super) use super::pick_list::toggle;
use super::pick_list::{self, Pick, PickList, Picked, Picture};
use crate::engine::ecs::SceneView;

/// The list below `anchor`, that [`toggle`] opens on the empty entity. It ends above `end` where
/// that leaves it enough room. `into`: where what is added goes, above the rows. Returns what was
/// chosen.
pub(super) fn add_list(
    ui: &mut Ui,
    id: Id,
    (anchor, end): (Rect, f32),
    into: &str,
    (assets, icons): (&AssetRegistry, &HashMap<String, TextureId>),
    scene: SceneView<'_>,
) -> Option<NewEntity> {
    let picks: Vec<_> = additions(assets, scene.world())
        .into_iter()
        .map(|it| {
            let (group, icon) = look(&it.entity);
            // A script names a prefab by its path, and the search finds it by that too: two
            // folders may each have one of the same name.
            let path = match &it.entity {
                NewEntity::Prefab(path) => Some(path.clone()),
                _ => None,
            };
            Pick {
                key: it.entity,
                widget: path.clone().unwrap_or_else(|| it.name.clone()),
                words: path.unwrap_or_default(),
                name: it.name,
                note: it.blocked.map(str::to_string),
                picture: Picture::Icon(icons.get(icon).copied()),
                group: group.to_string(),
                blocked: it.blocked,
            }
        })
        .collect();
    let rows_to = |end: f32| (end - anchor.max.y - 64.0 - pick_list::FOOTER_H) / pick_list::ROW_H;
    let rows = match rows_to(end) {
        rows if rows >= 8.0 => rows,
        _ => rows_to(ui.ctx().screen_rect().max.y),
    };
    let list = PickList {
        id,
        anchor,
        nothing: None,
        hint: "Search what to add",
        empty: "Nothing to add",
        mixed: false,
        rows: rows.clamp(8.0, 24.0) as usize,
    };
    match list.show_titled(ui, into, &picks, None) {
        Some(Picked::This(entity)) => Some(entity),
        _ => None,
    }
}

/// The group of an entity in the list, and the name of its icon.
fn look(entity: &NewEntity) -> (&'static str, &'static str) {
    match entity {
        NewEntity::Empty => ("Basic", "empty"),
        NewEntity::Cube | NewEntity::Sphere | NewEntity::Plane => ("Shapes", "mesh"),
        NewEntity::PointLight => ("Lights", "point-light"),
        NewEntity::SpotLight => ("Lights", "light"),
        NewEntity::DirectionalLight => ("Lights", "directional-light"),
        NewEntity::Sky => ("Environment", "directional-light"),
        NewEntity::Camera => ("Cameras", "camera"),
        NewEntity::Prefab(_) => ("Prefabs", "prefab"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_of_a_group_are_one_after_the_other() {
        let groups = NewEntity::BUILT_IN.map(|it| look(&it).0);
        let mut seen = Vec::new();
        for group in groups {
            if seen.last() != Some(&group) {
                assert!(!seen.contains(&group), "{group} is there twice");
                seen.push(group);
            }
        }
        assert_eq!(groups[0], "Basic");
    }
}
