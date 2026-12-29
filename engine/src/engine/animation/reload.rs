//! What a world lets go of when the files of its models change.

use super::graph::{AnimClipCache, AnimGraphPlanCache, BlendSpaceCache};
use super::SkeletonInstance;
use crate::engine::assets::asset_source::content_key;
use crate::engine::assets::model_loader::BoneData;
use crate::engine::ecs::components::MeshRenderer;
use crate::engine::ecs::game_world::GameWorld;
use std::collections::BTreeSet;

/// Gives the characters of a world the bones that their models have now, and lets go
/// of its clips and of what was made with them. `changed` has the `content_key` of each
/// model, and `bones_of` reads one.
pub fn invalidate_models(
    world: &mut GameWorld,
    bones_of: impl Fn(&str) -> Option<Vec<BoneData>>,
    changed: &BTreeSet<String>,
    clips: &[String],
) {
    let mut has_new_bones = false;
    let mut posed = world
        .hecs_mut()
        .query::<(&mut SkeletonInstance, &MeshRenderer)>();
    for (_, (skeleton, mesh)) in posed.iter() {
        if changed.contains(&content_key(&mesh.mesh_path)) {
            if let Some(bones) = bones_of(&mesh.mesh_path) {
                *skeleton = SkeletonInstance::from_bones(bones);
                has_new_bones = true;
            }
        }
    }
    drop(posed);
    let resources = world.resources_mut();
    if let Some(cache) = resources.get_mut::<AnimClipCache>() {
        clips.iter().for_each(|clip| cache.invalidate(clip));
    }
    // This starts every machine of the world again, so not for a prop.
    if clips.is_empty() && !has_new_bones {
        return;
    }
    if let Some(spaces) = resources.get_mut::<BlendSpaceCache>() {
        spaces.invalidate_all();
    }
    if let Some(plans) = resources.get_mut::<AnimGraphPlanCache>() {
        plans.invalidate_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;

    #[test]
    fn a_prop_that_changes_restarts_no_character() {
        let mut world = GameWorld::new();
        world.resources_mut().insert(AnimGraphPlanCache::default());
        let mesh = MeshRenderer {
            mesh_path: "Hero.fbx".to_string(),
            ..Default::default()
        };
        let hero = world
            .hecs_mut()
            .spawn((SkeletonInstance::from_bones(Vec::new()), mesh));
        let bones = |_: &str| {
            Some(vec![BoneData {
                name: "root".to_string(),
                parent_index: None,
                inverse_bind_matrix: Mat4::IDENTITY,
            }])
        };
        let mut state = |file: &str, clips: &[String]| {
            invalidate_models(&mut world, bones, &[content_key(file)].into(), clips);
            let plans = world.resources().get::<AnimGraphPlanCache>();
            let generation = plans.expect("inserted").generation();
            let skeleton = world.hecs().get::<&SkeletonInstance>(hero);
            (generation, skeleton.expect("posed").bones.len())
        };
        assert_eq!(state("crate.obj", &[]), (0, 0));
        assert_eq!(state("moves.fbx", &["moves.fbx#Walk".to_string()]), (1, 0));
        assert_eq!(state("Hero.fbx", &[]), (2, 1));
    }
}
