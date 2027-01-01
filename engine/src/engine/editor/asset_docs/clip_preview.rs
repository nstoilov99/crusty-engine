//! The character that plays the clip of a tab: which one, and its pose at a moment. The host
//! draws it.

use std::collections::HashMap;

use crate::engine::animation::components::{LocalBoneTransform, SkeletonInstance};
use crate::engine::animation::graph::{AnimAssetLoader, ClipSet};
use crate::engine::animation::sampling::sample_channels;
use crate::engine::assets::import::asset_label;
use crate::engine::assets::model_loader::RawAnimationClip;
use crate::engine::editor::mesh_editor::MeshPreviewState;

#[derive(Default)]
pub struct ClipPreview {
    /// What the user chose. Empty: the one that fits best.
    chosen: String,
    pub mesh: Option<String>,
    /// Why there is no character to see.
    pub status: Option<String>,
    pub skeleton: Option<SkeletonInstance>,
    /// Where the bones are that the clip does not move.
    rest: Vec<LocalBoneTransform>,
    /// Their channels are for the bones of this character.
    clips: Vec<RawAnimationClip>,
    /// The registry revision it was chosen from. None forces a new choice.
    revision: Option<u64>,
    meshes: Vec<String>,
    /// The names of the bones in each mesh.
    known: HashMap<String, Vec<String>>,
    /// The render target of the host, and the mesh that it was made for.
    pub gpu: Option<MeshPreviewState>,
    pub gpu_mesh: Option<String>,
}

impl ClipPreview {
    pub fn choose(&mut self, mesh: String) {
        self.chosen = mesh;
        self.revision = None;
    }

    /// Files changed: all is read again.
    pub fn forget(&mut self) {
        let chosen = std::mem::take(&mut self.chosen);
        *self = Self {
            chosen,
            ..Self::default()
        };
    }

    /// Finds the character, if the project has other meshes now or another one was chosen.
    pub(super) fn update(
        &mut self,
        path: &str,
        bones: &[String],
        clips: &[RawAnimationClip],
        (revision, list): (u64, impl FnOnce() -> Vec<String>),
        loader: &dyn AnimAssetLoader,
    ) {
        if self.revision == Some(revision) {
            return;
        }
        let meshes = list();
        let unchanged = self.revision.is_some() && self.meshes == meshes;
        self.revision = Some(revision);
        if unchanged {
            return;
        }
        self.mesh = match self.chosen.is_empty() {
            true => self.best(path, bones, &meshes, loader),
            false => Some(self.chosen.clone()),
        };
        self.meshes = meshes;
        self.skeleton = None;
        self.status = None;
        let Some(mesh) = &self.mesh else {
            let text = "No character here has the bones of this clip. Choose one at the right";
            self.status = Some(text.into());
            return;
        };
        let name = asset_label(mesh);
        let skeleton = loader.load_skeleton(mesh).filter(|it| !it.is_empty());
        let Some(skeleton) = skeleton.map(SkeletonInstance::from_bones) else {
            self.status = Some(format!("{name} has no bones. Choose another character"));
            return;
        };
        let names = skeleton.bones.iter().map(|bone| bone.name.clone());
        if count_shared(&names.collect::<Vec<_>>(), bones) == 0 {
            let text = "has other bones than this clip. Choose another character";
            self.status = Some(format!("{name} {text}"));
            return;
        }
        let set = ClipSet {
            bone_names: bones.to_vec(),
            clips: clips.to_vec(),
        };
        let armed = set.armed_for(&skeleton.bones).map(|(armed, _)| armed);
        self.clips = armed.unwrap_or(set).clips;
        self.rest = skeleton.local_transforms.clone();
        self.skeleton = Some(skeleton);
    }

    /// The model that the clip came with, or else the mesh with the most of its bones.
    fn best(
        &mut self,
        path: &str,
        bones: &[String],
        meshes: &[String],
        loader: &dyn AnimAssetLoader,
    ) -> Option<String> {
        let mut best: Option<(usize, &String)> = None;
        let own = meshes.iter().filter(|mesh| *mesh == path);
        for mesh in own.chain(meshes) {
            let known = self.known.entry(mesh.clone()).or_insert_with(|| {
                let bones = loader.load_skeleton(mesh).unwrap_or_default();
                bones.into_iter().map(|bone| bone.name).collect()
            });
            let shared = count_shared(known, bones);
            if shared > best.map_or(0, |(most, _)| most) {
                best = Some((shared, mesh));
            }
            if shared == bones.len() {
                break;
            }
        }
        best.map(|(_, mesh)| mesh.clone())
    }

    pub(super) fn pose(&mut self, clip: usize, time: f32) {
        let (Some(skeleton), Some(clip)) = (&mut self.skeleton, self.clips.get(clip)) else {
            return;
        };
        skeleton.local_transforms.clone_from(&self.rest);
        sample_channels(&clip.channels, time, &mut skeleton.local_transforms);
        skeleton.compute_palette();
    }
}

fn count_shared(mesh: &[String], clip: &[String]) -> usize {
    clip.iter().filter(|bone| mesh.contains(bone)).count()
}

#[cfg(test)]
mod tests {

    #[test]
    fn mesh_revision() {
        let mut p = ClipPreview::default();
        let meshes = Meshes(vec![]);
        p.update("a.anim", &[], &[], (0, Vec::new), &meshes);
        p.update(
            "a.anim",
            &[],
            &[],
            (0, || panic!("already listed")),
            &meshes,
        );
        let mut changed = false;
        p.update(
            "a.anim",
            &[],
            &[],
            (1, || {
                changed = true;
                Vec::new()
            }),
            &meshes,
        );
        assert!(changed);
    }

    use super::*;
    use crate::engine::assets::model_loader::{AnimationChannel, BoneData};
    use glam::{Mat4, Vec3};
    use node_graph_types::GraphDoc;

    struct Meshes(Vec<(&'static str, &'static [&'static str])>);

    impl AnimAssetLoader for Meshes {
        fn load_graph(&self, _: &str) -> Option<GraphDoc> {
            None
        }

        fn load_clips(&self, _: &str) -> Option<ClipSet> {
            None
        }

        fn load_skeleton(&self, mesh: &str) -> Option<Vec<BoneData>> {
            let (_, bones) = self.0.iter().find(|(name, _)| *name == mesh)?;
            let bones = bones.iter().map(|name| BoneData {
                name: name.to_string(),
                parent_index: None,
                inverse_bind_matrix: Mat4::IDENTITY,
            });
            Some(bones.collect())
        }
    }

    fn all(meshes: &Meshes) -> Vec<String> {
        meshes.0.iter().map(|(name, _)| name.to_string()).collect()
    }

    fn preview(meshes: &Meshes, path: &str, chosen: &str) -> ClipPreview {
        let mut preview = ClipPreview::default();
        preview.choose(chosen.into());
        // Its second bone goes one to the side in a second.
        let clip = RawAnimationClip {
            name: "Walk".into(),
            duration_seconds: 1.0,
            channels: vec![AnimationChannel {
                bone_index: 1,
                position_keys: vec![(0.0, Vec3::ZERO), (1.0, Vec3::X)],
                rotation_keys: vec![],
                scale_keys: vec![],
            }],
            events: vec![],
        };
        let bones = ["hip".to_string(), "foot".to_string()];
        preview.update(path, &bones, &[clip], (0, || all(meshes)), meshes);
        preview
    }

    #[test]
    fn the_character_with_the_most_bones_plays_it() {
        let meshes = Meshes(vec![
            ("crate.mesh", &[]),
            ("half.mesh", &["hip"]),
            ("hero.mesh", &["foot", "hip"]),
            ("own.fbx", &["hip", "foot"]),
        ]);
        assert_eq!(
            preview(&meshes, "a.anim", "").mesh.as_deref(),
            Some("hero.mesh")
        );
        assert_eq!(
            preview(&meshes, "own.fbx", "").mesh.as_deref(),
            Some("own.fbx")
        );
        let chosen = preview(&meshes, "a.anim", "half.mesh");
        assert_eq!(chosen.mesh.as_deref(), Some("half.mesh"));
        assert!(chosen.status.is_none(), "a part of the bones will do");
    }

    #[test]
    fn it_says_why_there_is_no_character() {
        let meshes = Meshes(vec![("crate.mesh", &[]), ("dog.mesh", &["tail"])]);
        assert!(preview(&meshes, "a.anim", "").status.is_some());
        for (chosen, why) in [("crate.mesh", "no bones"), ("dog.mesh", "other bones")] {
            let status = preview(&meshes, "a.anim", chosen).status;
            assert!(status.is_some_and(|it| it.contains(why)), "{chosen}");
        }
    }

    #[test]
    fn the_pose_is_that_of_the_moment() {
        // The bones are in another order than in the clip.
        let meshes = Meshes(vec![("hero.mesh", &["foot", "hip"])]);
        let mut preview = preview(&meshes, "a.anim", "");
        preview.pose(0, 0.5);
        let skeleton = preview.skeleton.as_ref().expect("a skeleton");
        let at = |bone: usize| skeleton.local_transforms[bone].translation;
        assert_eq!((at(0), at(1)), (Vec3::X * 0.5, Vec3::ZERO));
    }
}
