//! What Add creates.

use crate::engine::assets::asset_source::{with_slashes, AssetFiles};
use crate::engine::assets::AssetType;
use std::collections::HashSet;

use glam::{Quat, Vec3};
use hecs::{Entity, World};
use uuid::Uuid;

use super::asset_browser::{AssetFilter, AssetRegistry};
use super::viewport::EditorCamera;
use crate::engine::ecs::components::{
    Camera, DirectionalLight, EntityGuid, MeshRenderer, Name, PointLight, Sky, SpotLight, Transform,
};
use crate::engine::ecs::{sky, ComponentRegistry};
use crate::engine::rendering::rendering_3d::mesh::{
    PRIMITIVE_CUBE, PRIMITIVE_PLANE, PRIMITIVE_SPHERE,
};
use crate::engine::scene::prefab::new_instance;
use crate::engine::scene::scene_serializer::serialize_subtree;
use crate::engine::scene::EntityData;

/// Ground nearer than this is under the camera, and further than
/// [`FAR`] a new entity would be a speck.
const NEAR: f32 = 1.0;
const FAR: f32 = 50.0;
/// How far ahead a new entity goes when the camera looks at no ground.
const AHEAD: f32 = 10.0;

/// One entry of the Add list.
#[derive(Debug, Clone, PartialEq)]
pub enum NewEntity {
    Empty,
    Cube,
    Sphere,
    Plane,
    PointLight,
    SpotLight,
    DirectionalLight,
    Sky,
    Camera,
    /// A prefab, by its path in the content folder.
    Prefab(String),
}

/// Something that Add offers.
pub struct Addition {
    pub entity: NewEntity,
    /// Its row in the list.
    pub name: String,
    /// Why it cannot be added now.
    pub blocked: Option<&'static str>,
}

/// All that Add offers: the entities that need no asset, then the prefabs of the project.
pub fn additions(assets: &AssetRegistry, world: &World) -> Vec<Addition> {
    let has_sky = sky::has_own_sky(world);
    let built_in = NewEntity::BUILT_IN.map(|entity| Addition {
        name: match entity {
            NewEntity::Empty => "Empty Entity".to_string(),
            _ => entity.label().to_string(),
        },
        // The same words as in Add Component, which will not add a second either.
        blocked: (entity == NewEntity::Sky && has_sky).then_some("The scene has a Sky"),
        entity,
    });
    let filter = AssetFilter {
        asset_types: Some(vec![AssetType::Prefab]),
        sort_ascending: true,
        ..Default::default()
    };
    let prefabs = assets.query(&filter).into_iter().map(|prefab| Addition {
        // `lamp_pair` as a name: Lamp Pair.
        name: title_case(&prefab.display_name),
        entity: NewEntity::Prefab(with_slashes(&prefab.path)),
        blocked: None,
    });
    built_in.into_iter().chain(prefabs).collect()
}

/// Each word of a file's name with a capital, and spaces between them.
fn title_case(name: &str) -> String {
    let word = |word: &str| {
        let mut letters = word.chars();
        let first = letters.next().map(|first| first.to_uppercase());
        first
            .into_iter()
            .flatten()
            .chain(letters)
            .collect::<String>()
    };
    let words = name.split(['_', '-', ' ']).filter(|word| !word.is_empty());
    words.map(word).collect::<Vec<_>>().join(" ")
}

/// Where it is to stand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Placement {
    /// Of the scene, or of what it is below.
    Origin,
    /// Where somebody looks at the ground, or in front of them.
    InView {
        eye: Vec3,
        forward: Vec3,
    },
    Point(Vec3),
}

impl Placement {
    pub fn in_view(camera: &EditorCamera) -> Self {
        Self::InView {
            eye: camera.position(),
            forward: camera.direction,
        }
    }
}

impl NewEntity {
    /// The entries that need no asset, in the order of the list: those of one group are one
    /// after the other.
    pub const BUILT_IN: [Self; 9] = [
        Self::Empty,
        Self::Cube,
        Self::Sphere,
        Self::Plane,
        Self::PointLight,
        Self::SpotLight,
        Self::DirectionalLight,
        Self::Sky,
        Self::Camera,
    ];

    /// The menu row and the name of the entity. For a prefab it is the path,
    /// which only error messages show: its row has the asset's name, and its
    /// entity the template's.
    pub fn label(&self) -> &str {
        match self {
            Self::Empty => "Empty",
            Self::Cube => "Cube",
            Self::Sphere => "Sphere",
            Self::Plane => "Plane",
            Self::PointLight => "Point Light",
            Self::SpotLight => "Spot Light",
            Self::DirectionalLight => "Directional Light",
            Self::Sky => "Sky",
            Self::Camera => "Camera",
            Self::Prefab(path) => path,
        }
    }

    /// The entity, ready to go into the scene of `world`, with a name nothing in `world` has
    /// yet. `below`: the one it will be under, which is a root. `messages` gets what the user
    /// should know.
    pub fn build(
        &self,
        registry: &ComponentRegistry,
        world: &World,
        taken: &HashSet<Uuid>,
        placement: Placement,
        below: Option<Entity>,
        messages: &mut Vec<String>,
    ) -> Result<Vec<EntityData>, String> {
        let (ground, on_ground) = match placement {
            Placement::Origin => (Vec3::ZERO, true),
            Placement::InView { eye, forward } => place(eye, forward),
            Placement::Point(point) => (point, true),
        };
        let below = below.and_then(|it| world.get::<&Transform>(it).ok());
        let below = below.filter(|_| placement != Placement::Origin);
        let below = below.map_or_else(Transform::default, |it| *it);
        let turned_back = below.rotation.inverse();
        let below = below.local_matrix().inverse();
        if !below.is_finite() {
            return Err("The root has a scale of 0, so nothing can be placed below it.".into());
        }
        let at = |lift: f32| Transform {
            position: below.transform_point3(ground + Vec3::Z * if on_ground { lift } else { 0.0 }),
            ..Default::default()
        };

        // The scene format's own writer turns the components into scene data.
        let mut scratch = World::new();
        let entity = match self {
            Self::Prefab(path) => {
                let at = below.transform_point3(ground);
                return prefab(registry, path, (world, taken), at, messages);
            }
            Self::Empty => scratch.spawn((at(0.0),)),
            Self::Cube => scratch.spawn((at(0.5), primitive(PRIMITIVE_CUBE))),
            Self::Sphere => scratch.spawn((at(0.5), primitive(PRIMITIVE_SPHERE))),
            Self::Plane => scratch.spawn((at(0.0), primitive(PRIMITIVE_PLANE))),
            Self::PointLight => scratch.spawn((at(2.0), PointLight::default())),
            Self::SpotLight => {
                // Straight down.
                let transform = Transform {
                    rotation: turned_back * Quat::from_rotation_arc(Vec3::X, Vec3::NEG_Z),
                    ..at(3.0)
                };
                scratch.spawn((transform, SpotLight::default()))
            }
            Self::DirectionalLight => scratch.spawn((at(3.0), DirectionalLight::default())),
            Self::Sky if sky::has_own_sky(world) => {
                return Err("The scene has a Sky already, and can have one only.".into());
            }
            Self::Sky => scratch.spawn((at(3.0), Sky::default())),
            Self::Camera => {
                let forward = match placement {
                    Placement::InView { forward, .. } => forward,
                    Placement::Origin | Placement::Point(_) => Vec3::X,
                };
                let camera = Camera {
                    // A second active camera would take the picture from the
                    // one the game has.
                    active: crate::engine::camera::active_camera(world).is_none(),
                    ..Default::default()
                };
                let transform = Transform {
                    rotation: turned_back * Quat::from_rotation_z(forward.y.atan2(forward.x)),
                    ..at(1.5)
                };
                scratch.spawn((transform, camera))
            }
        };
        let name = Name::new(unique_name(world, self.label()));
        scratch
            .insert(entity, (name, EntityGuid::fresh(&mut taken.clone())))
            .map_err(|e| e.to_string())?;
        Ok(serialize_subtree(registry, &scratch, entity))
    }
}

fn primitive(mesh: &str) -> MeshRenderer {
    MeshRenderer {
        mesh_path: mesh.to_string(),
        metallic_factor: 0.0,
        ..Default::default()
    }
}

fn prefab(
    registry: &ComponentRegistry,
    path: &str,
    (world, taken): (&World, &HashSet<Uuid>),
    at: Vec3,
    messages: &mut Vec<String>,
) -> Result<Vec<EntityData>, String> {
    let (mut link, _) = new_instance(registry, &AssetFiles::game(), path, taken, at, messages)?;
    link.name = unique_name(world, &link.name);
    Ok(vec![link])
}

/// Where the camera looks at the ground (z = 0), or a point ahead of it when
/// that is too near, too far or nowhere. The flag tells which one it is.
fn place(eye: Vec3, forward: Vec3) -> (Vec3, bool) {
    let distance = -eye.z / forward.z;
    if (NEAR..=FAR).contains(&distance) {
        let hit = eye + forward * distance;
        return (Vec3::new(hit.x, hit.y, 0.0), true);
    }
    (eye + forward * AHEAD, false)
}

/// `base`, or `base 2`, `base 3`… when that is taken.
fn unique_name(world: &World, base: &str) -> String {
    let mut query = world.query::<&Name>();
    let taken: HashSet<&str> = query.iter().map(|(_, name)| name.0.as_str()).collect();
    if !taken.contains(base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !taken.contains(name.as_str()))
        .unwrap_or_else(|| base.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::guid::ids_in;
    use crate::engine::editor::document::{Roots, SceneDocument};
    use crate::engine::editor::{CommandHistory, SpawnCommand};
    use crate::engine::scene::scene_serializer::spawn_subtree;

    /// The camera as a new scene has it: 10 m back and 5 m up, looking at the
    /// origin.
    fn view() -> Placement {
        Placement::in_view(&EditorCamera::new(1280.0, 720.0))
    }

    fn add(world: &mut World, history: &mut CommandHistory, what: &NewEntity) -> hecs::Entity {
        let registry = &ComponentRegistry::engine();
        let data = what.build(
            registry,
            world,
            &ids_in(world),
            view(),
            None,
            &mut Vec::new(),
        );
        let data = data.expect("buildable");
        let id = data[0].id().expect("an id");
        let doc = &mut SceneDocument {
            world,
            roots: &mut Roots::default(),
            registry,
            files: &AssetFiles::game(),
            path: "",
        };
        let command = SpawnCommand::of_new("Add", data, doc.end_of(None));
        let done = history.execute(Box::new(command), doc).expect("added");
        assert_eq!(done.new, [id], "its own, and no copy's");
        doc.find(done.new[0]).expect("in the scene")
    }

    #[test]
    fn every_entry_is_one_undo_step_named_after_what_it_adds() {
        for what in NewEntity::BUILT_IN {
            let mut world = World::new();
            let mut history = CommandHistory::new(10);
            let entity = add(&mut world, &mut history, &what);
            assert_eq!(world.get::<&Name>(entity).unwrap().0, what.label());
            assert_eq!(
                history.undo_description(),
                Some(format!("Add {}", what.label()).as_str())
            );
            let mut roots = Roots::new(vec![entity]);
            let doc = &mut SceneDocument {
                world: &mut world,
                roots: &mut roots,
                registry: &ComponentRegistry::engine(),
                files: &AssetFiles::game(),
                path: "",
            };
            history.undo(doc).expect("undone");
            assert_eq!(doc.world.len(), 0);
            history.redo(doc).expect("done again");
            assert_eq!(doc.world.len(), 1);
        }
    }

    #[test]
    fn a_cube_stands_on_the_ground_where_the_camera_looks() {
        let mut world = World::new();
        let mut history = CommandHistory::new(10);
        let cube = add(&mut world, &mut history, &NewEntity::Cube);
        let position = world.get::<&Transform>(cube).unwrap().position;
        assert!(position.abs_diff_eq(Vec3::new(0.0, 0.0, 0.5), 1e-4));
        assert_eq!(
            world.get::<&MeshRenderer>(cube).unwrap().mesh_path,
            PRIMITIVE_CUBE
        );
    }

    /// The root of a prefab need not be at the origin.
    #[test]
    fn it_is_where_the_camera_looks_also_below_something() {
        let mut world = World::new();
        let turned = Transform {
            position: Vec3::new(5.0, 0.0, 0.0),
            rotation: Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            ..Default::default()
        };
        let root = world.spawn((turned,));
        let registry = &ComponentRegistry::engine();
        let data = NewEntity::Cube.build(
            registry,
            &world,
            &ids_in(&world),
            view(),
            Some(root),
            &mut Vec::new(),
        );
        let data = data.expect("buildable");
        let cube = spawn_subtree(registry, &mut world, &data).expect("one");
        let own = world.get::<&Transform>(cube).expect("one").position;
        let place = turned.local_matrix().transform_point3(own);
        assert!(place.abs_diff_eq(Vec3::Z * 0.5, 1e-4), "{place}");
        // And what has a direction has the same as in a scene.
        for (new, wanted) in [
            (NewEntity::SpotLight, Vec3::NEG_Z),
            (NewEntity::Camera, Vec3::X),
        ] {
            let data = new.build(
                registry,
                &world,
                &ids_in(&world),
                view(),
                Some(root),
                &mut Vec::new(),
            );
            let new = spawn_subtree(registry, &mut world, &data.expect("buildable"));
            let own = world.get::<&Transform>(new.expect("one")).expect("one");
            let forward = turned.rotation * own.rotation * Vec3::X;
            assert!(forward.abs_diff_eq(wanted, 1e-4), "{forward}");
        }

        // No place below this one is there.
        let flat = Transform {
            scale: Vec3::new(0.0, 1.0, 1.0),
            ..Default::default()
        };
        let flat = world.spawn((flat,));
        let refused = NewEntity::Cube.build(
            registry,
            &world,
            &ids_in(&world),
            view(),
            Some(flat),
            &mut Vec::new(),
        );
        assert!(refused.expect_err("nowhere").contains("scale of 0"));
    }

    #[test]
    fn a_new_spot_light_shines_on_the_ground_below_it() {
        let mut world = World::new();
        let mut history = CommandHistory::new(10);
        let light = add(&mut world, &mut history, &NewEntity::SpotLight);
        let transform = *world.get::<&Transform>(light).unwrap();
        assert!(transform.position.abs_diff_eq(Vec3::Z * 3.0, 1e-4));
        assert!((transform.rotation * Vec3::X).abs_diff_eq(Vec3::NEG_Z, 1e-4));
        assert!(world.get::<&SpotLight>(light).is_ok());
    }

    #[test]
    fn a_camera_that_sees_no_near_ground_gets_the_entity_ahead_of_it() {
        let eye = Vec3::new(0.0, 0.0, 5.0);
        let down = Vec3::new(1.0, 0.0, -1.0).normalize();
        assert_eq!(place(eye, down), (Vec3::new(5.0, 0.0, 0.0), true));
        // Level, up, almost level, and straight down from just above.
        for (eye, forward) in [
            (eye, Vec3::X),
            (eye, Vec3::new(1.0, 0.0, 1.0).normalize()),
            (eye, Vec3::new(1.0, 0.0, -0.01).normalize()),
            (Vec3::Z * 0.5, Vec3::NEG_Z),
            (Vec3::ZERO, Vec3::X),
        ] {
            assert_eq!(place(eye, forward), (eye + forward * AHEAD, false));
        }
    }

    #[test]
    fn names_do_not_repeat() {
        let mut world = World::new();
        let mut history = CommandHistory::new(10);
        let names: Vec<String> = (0..3)
            .map(|_| {
                let e = add(&mut world, &mut history, &NewEntity::Cube);
                world.get::<&Name>(e).unwrap().0.clone()
            })
            .collect();
        assert_eq!(names, ["Cube", "Cube 2", "Cube 3"]);
    }

    #[test]
    fn a_new_camera_leaves_the_picture_to_the_one_that_has_it() {
        let mut world = World::new();
        let mut history = CommandHistory::new(10);
        let first = add(&mut world, &mut history, &NewEntity::Camera);
        let second = add(&mut world, &mut history, &NewEntity::Camera);
        assert!(world.get::<&Camera>(first).unwrap().active);
        assert!(!world.get::<&Camera>(second).unwrap().active);
    }

    #[test]
    fn a_scene_gets_one_sky_only() {
        let mut world = World::new();
        add(&mut world, &mut CommandHistory::new(10), &NewEntity::Sky);
        let registry = ComponentRegistry::engine();
        let second = NewEntity::Sky.build(
            &registry,
            &world,
            &ids_in(&world),
            view(),
            None,
            &mut Vec::new(),
        );
        assert!(second.is_err());
    }
}
