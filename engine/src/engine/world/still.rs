//! What stands still and is drawn, as triangles with a colour each: what light meets on its
//! way. Collision is something else: most props have none, and a collider may have no picture.
//!
//! A colour is the share of light that a surface sends back in all directions: the mean of the
//! material's texture, and none of it where that is metal, as the lighting pass has it for the
//! sun and the lamps. What metal mirrors is not in it.

use super::paint::read_list;
use crate::engine::assets::asset_source::{clean, AssetFiles};
use crate::engine::assets::import::ImportFile;
use crate::engine::assets::model_loader::{read_model, Model};
use crate::engine::assets::texture::{self, Holds};
use crate::engine::collision::{scene_name, world_manifest_rel};
use crate::engine::ecs::components::{EntityGuid, MeshRenderer, Transform};
use crate::engine::ecs::hierarchy::{get_world_transform, is_editor_visible};
use crate::engine::ecs::ComponentRegistry;
use crate::engine::physics::{RigidBody, RigidBodyType, StaticCollision};
use crate::engine::rendering::rendering_3d::material::MISSING_COLOR;
use crate::engine::rendering::rendering_3d::mesh::create_primitive;
use crate::engine::rendering::rendering_3d::read_material;
use crate::engine::scene::{read_scene_with, scene_serializer::spawn_scene};
use crate::engine::world::StreamedGround;
use game_shared::collision::heights::{corners, SPACING, SQUARES, TRIANGLES};
use game_shared::paint::{Paint, Texel, LAYERS};
use game_shared::props::{self, Prop, PropKind};
use game_shared::terrain::{sector_of, Terrain};
use game_shared::world_grid::chunk_coord;
use game_shared::world_manifest::WorldManifest;
use glam::{IVec2, Mat4, Vec3, Vec4};
use light_trace::Triangle;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::error::Error;
use std::sync::Arc;

/// What stands still in a scene, or in a part of it.
#[derive(Default)]
pub struct Still {
    pub triangles: Vec<Triangle>,
    /// So many of them, the first ones, are of entities, and so many after those of the ground.
    /// The others are props.
    pub of_entities: usize,
    pub of_ground: usize,
    /// What could not be read, and why.
    pub missing: BTreeSet<String>,
}

/// All of a scene's file that stands still. Of the world that it streams, if it has one, the
/// ground and, if they are wanted, the props of these cells.
pub fn read(
    files: &AssetFiles,
    scene: &str,
    cells: &[IVec2],
    has_props: bool,
) -> Result<Still, String> {
    let scene = clean(scene);
    // The scene, its ground and its paint are to be of one save, and an editor that saves waits
    // for this.
    let saves = files.finish_saves().map_err(|e| e.to_string())?;
    let file = files.read_bytes(&scene).map_err(|e| e.to_string())?;
    let registry = ComponentRegistry::engine();
    let file = read_scene_with(&registry, file, &scene, &mut |path| files.read_bytes(path))?;
    let mut surfaces = Surfaces::new(files);
    surfaces.still.missing.extend(file.missing.iter().cloned());
    let streamed = match streamed_by(files, &scene).filter(|_| !cells.is_empty()) {
        Some(path) => {
            let missing = &mut surfaces.still.missing;
            Some(Streamed::read(
                files, &scene, &path, cells, has_props, missing,
            )?)
        }
        None => None,
    };
    // What is left, models and textures, no save of a world writes. It takes the longest.
    drop(saves);

    let mut world = hecs::World::new();
    spawn_scene(&registry, &mut world, file);
    surfaces.add_entities(&world);
    surfaces.still.of_entities = surfaces.still.triangles.len();
    if let Some(streamed) = streamed {
        surfaces.add_cells(&streamed, cells);
    }
    Ok(surfaces.still)
}

/// The manifest of the world that a scene streams, if it has one.
pub fn streamed_by(files: &AssetFiles, scene: &str) -> Option<String> {
    world_manifest_rel(scene).filter(|path| files.exists(path))
}

/// What the files of a streamed world say of some of its cells.
struct Streamed {
    terrain: Terrain,
    /// With the materials of its layers.
    paint: Option<(Paint, Vec<String>)>,
    props: Vec<Prop>,
    kinds: Vec<PropKind>,
}

impl Streamed {
    fn read(
        files: &AssetFiles,
        scene: &str,
        manifest: &str,
        cells: &[IVec2],
        has_props: bool,
        missing: &mut BTreeSet<String>,
    ) -> Result<Self, String> {
        let world: WorldManifest = files.read_content(manifest)?;
        world.check(scene)?;
        let name = scene_name(scene).unwrap_or_default();
        let paint = read_list(files, &name, &world)?;

        let sectors: BTreeSet<[i32; 2]> = cells.iter().map(|it| sector_of(*it).into()).collect();
        let near = world.sectors.iter();
        let near: Vec<_> = near.filter(|it| sectors.contains(&it.coord)).collect();
        let read = |path: &str| files.read_bytes(path).map_err(|e| format!("'{path}': {e}"));

        let entries: Vec<_> = near.iter().map(|it| (*it).clone()).collect();
        let (terrain, unread) = Terrain::read(&entries, read);
        missing.extend(unread);
        let paint = paint.map(|list| {
            let mut paint = Paint::new(near.iter().map(|it| it.coord.into()));
            for sector in list.sectors.iter().filter(|it| sectors.contains(&it.coord)) {
                let weights = read(&sector.weights);
                match weights.and_then(|file| list.weights(sector, &file)) {
                    Ok(weights) => {
                        paint.insert(sector.coord.into(), weights);
                    }
                    Err(e) => {
                        paint.set_unread(sector.coord.into());
                        missing.insert(e);
                    }
                }
            }
            let materials = list.materials.into_iter().map(|it| it.material);
            (paint, materials.collect())
        });
        let cells: HashSet<IVec2> = cells.iter().copied().collect();
        let mut props = Vec::new();
        let lists = near.iter().filter_map(|it| it.props.as_ref());
        for list in lists.chain(&world.large_props).filter(|_| has_props) {
            match read(&list.path).and_then(|file| props::read(&file, &list.counts)) {
                Ok(all) => {
                    let all = all.into_iter();
                    props.extend(all.filter(|it| cells.contains(&chunk_coord(it.place))));
                }
                Err(e) => {
                    missing.insert(format!("'{}': {e}", list.path));
                }
            }
        }
        Ok(Self {
            terrain,
            paint,
            props,
            kinds: world.prop_kinds,
        })
    }
}

/// Whether light takes this entity for something that never moves.
fn stands_still(world: &hecs::World, entity: hecs::Entity) -> bool {
    let body = world.get::<&RigidBody>(entity);
    world.satisfies::<&StaticCollision>(entity).unwrap_or(false)
        || body.is_ok_and(|body| body.body_type == RigidBodyType::Static)
}

/// Gathers them. What several have, a mesh or a material, is read once.
struct Surfaces<'a> {
    files: &'a AssetFiles,
    models: HashMap<String, Option<Arc<Model>>>,
    surfaces: HashMap<String, Vec4>,
    still: Still,
}

impl<'a> Surfaces<'a> {
    fn new(files: &'a AssetFiles) -> Self {
        Self {
            files,
            models: HashMap::new(),
            surfaces: HashMap::new(),
            still: Still::default(),
        }
    }

    /// Those that `prepare_mesh_data` of the game draws and that stand still, in the order of
    /// their ids.
    fn add_entities(&mut self, world: &hecs::World) {
        let mut renderers = world
            .query::<(Option<&EntityGuid>, &MeshRenderer)>()
            .with::<&Transform>()
            .without::<&StreamedGround>();
        let mut drawn: Vec<_> = renderers
            .iter()
            .filter(|(entity, (_, renderer))| {
                renderer.visible
                    && !renderer.mesh_path.is_empty()
                    && stands_still(world, *entity)
                    && is_editor_visible(world, *entity)
            })
            .collect();
        drawn.sort_by_key(|(entity, (id, _))| (id.map(|id| id.0), *entity));
        for (entity, (_, renderer)) in drawn {
            let materials = self.materials(renderer);
            let place = get_world_transform(world, entity);
            if let Some((vertices, indices)) = create_primitive(&renderer.mesh_path) {
                let color = self.color(materials.first());
                let at = |i: u32| Vec3::from(vertices[i as usize].position);
                self.add_mesh(&indices, at, place, color);
                continue;
            }
            let Some(model) = self.model(&renderer.mesh_path) else {
                continue;
            };
            for (i, mesh) in model.meshes.iter().enumerate() {
                // One that bends is not where its vertices say.
                if mesh.skinning.is_none() {
                    let color = self.color(materials.get(i));
                    let at = |i: u32| Vec3::from(mesh.vertices[i as usize].position);
                    self.add_mesh(&mesh.indices, at, place, color);
                }
            }
        }
    }

    /// Those that it is drawn with, one for each part of its mesh.
    fn materials(&mut self, renderer: &MeshRenderer) -> Vec<String> {
        let mesh = &renderer.mesh_path;
        let is_known = renderer.own_materials().is_some() || mesh.starts_with("__primitive__/");
        if !renderer.names_no_material() || is_known {
            return renderer.materials().to_vec();
        }
        match ImportFile::read(self.files, mesh) {
            Ok(import) => {
                let slots = import.materials.into_iter();
                slots.map(|slot| slot.material_path).collect()
            }
            Err(e) => {
                let missing = format!("the materials of '{mesh}': {e}");
                self.still.missing.insert(missing);
                Vec::new()
            }
        }
    }

    fn model(&mut self, path: &str) -> Option<Arc<Model>> {
        if let Some(known) = self.models.get(path) {
            return known.clone();
        }
        let model = read_model(self.files, path)
            .map_err(|e| self.still.missing.insert(format!("'{path}': {e}")));
        let model = model.ok().map(Arc::new);
        self.models.insert(path.to_string(), model.clone());
        model
    }

    /// Of a material, or of a surface without one.
    fn color(&mut self, material: Option<&String>) -> Vec3 {
        sent_back(self.surface(material))
    }

    /// The colour of a material and how much of it is metal, both as means.
    fn surface(&mut self, material: Option<&String>) -> Vec4 {
        let Some(path) = material.filter(|path| !path.is_empty()) else {
            return Vec3::ONE.extend(0.0);
        };
        if let Some(known) = self.surfaces.get(path) {
            return *known;
        }
        let missing = &mut self.still.missing;
        let surface = surface_of(self.files, path, missing).unwrap_or_else(|e| {
            missing.insert(format!("'{path}': {e}"));
            // It is drawn so, too.
            Vec3::from_slice(&MISSING_COLOR).extend(0.0)
        });
        self.surfaces.insert(path.clone(), surface);
        surface
    }

    fn add_mesh(&mut self, indices: &[u32], at: impl Fn(u32) -> Vec3, place: Mat4, color: Vec3) {
        let is_mirrored = place.determinant() < 0.0;
        let triangles = indices.as_chunks::<3>().0.iter().map(|corners| {
            let mut corners = corners.map(|corner| place.transform_point3(at(corner)));
            if is_mirrored {
                corners.swap(1, 2);
            }
            Triangle { corners, color }
        });
        self.still.triangles.extend(triangles);
    }

    fn add_cells(&mut self, world: &Streamed, cells: &[IVec2]) {
        let painted = world.paint.as_ref().map(|(paint, materials)| {
            let mut layers = [Vec4::ZERO; LAYERS];
            for (layer, material) in layers.iter_mut().zip(materials) {
                *layer = self.surface(Some(material));
            }
            (paint, layers)
        });
        for cell in cells {
            self.add_ground(&world.terrain, *cell, painted.as_ref());
        }
        self.still.of_ground = self.still.triangles.len() - self.still.of_entities;
        for prop in &world.props {
            self.add_prop(prop, &world.kinds);
        }
    }

    fn add_prop(&mut self, prop: &Prop, kinds: &[PropKind]) {
        let Some(kind) = kinds.get(prop.kind as usize) else {
            return;
        };
        let color = self.color(Some(&kind.material));
        let Some(model) = self.model(&kind.mesh) else {
            return;
        };
        // The game draws no prop at all if one has several.
        let [mesh] = model.meshes.as_slice() else {
            let parts = model.meshes.len();
            let missing = format!("{} has {parts} parts, and a prop has one", kind.mesh);
            self.still.missing.insert(missing);
            return;
        };
        let at = |i: u32| Vec3::from(mesh.vertices[i as usize].position);
        self.add_mesh(&mesh.indices, at, prop.matrix(), color);
    }

    /// The triangles of a cell that are drawn close by, which are those that one walks on.
    fn add_ground(
        &mut self,
        terrain: &Terrain,
        cell: IVec2,
        paint: Option<&(&Paint, [Vec4; LAYERS])>,
    ) {
        let sector = terrain.sector(sector_of(cell));
        let Some(material) = sector.map(|it| it.material().to_string()) else {
            return;
        };
        let plain = match paint {
            Some((_, layers)) => sent_back(layers[0]),
            None => self.color(Some(&material)),
        };
        let from = cell * SQUARES as i32;
        for triangle in 0..TRIANGLES {
            let places = corners(triangle).map(|(x, y)| from + IVec2::new(x as i32, y as i32));
            let [Some(a), Some(b), Some(c)] = places.map(|place| {
                let height = terrain.height(place)?;
                Some((place.as_vec2() * SPACING).extend(height))
            }) else {
                continue;
            };
            let color = paint.and_then(|(paint, layers)| painted(paint, layers, places));
            self.still.triangles.push(Triangle {
                corners: [a, b, c],
                color: color.unwrap_or(plain),
            });
        }
    }
}

/// The mean colour of a triangle of painted ground. `None` where nothing is painted, or what is
/// cannot be read.
fn painted(paint: &Paint, layers: &[Vec4; LAYERS], [a, b, c]: [IVec2; 3]) -> Option<Vec3> {
    // A texel every metre, blended between four as `gbuffer.frag` does, so the two beyond the
    // longest side count too. From the corner with the right angle, which is the last: how many
    // steps to each of the others, and the texel's share in 48ths, which is its integral.
    const _: () = assert!(SPACING == 2.0);
    const SHARES: [(i32, i32, f32); 8] = [
        (0, 0, 6.0),
        (1, 0, 11.0),
        (0, 1, 11.0),
        (1, 1, 12.0),
        (2, 0, 3.0),
        (0, 2, 3.0),
        (2, 1, 1.0),
        (1, 2, 1.0),
    ];
    // Colour and metal each have a sum, as in the shader.
    let mut sum = Vec4::ZERO;
    for (to_a, to_b, share) in SHARES {
        let weights: Texel = paint.texel(c * 2 + (a - c) * to_a + (b - c) * to_b)?;
        for (weight, layer) in weights.into_iter().zip(layers) {
            sum += *layer * (f32::from(weight) / 255.0 * share / 48.0);
        }
    }
    Some(sent_back(sum))
}

/// What is left of a colour where a share of it is metal.
fn sent_back(surface: Vec4) -> Vec3 {
    let color = surface.truncate() * (1.0 - surface.w.clamp(0.0, 1.0));
    color.clamp(Vec3::ZERO, Vec3::ONE)
}

/// A material's colour and metal. What a texture that cannot be read leaves of it is drawn so, too.
fn surface_of(
    files: &AssetFiles,
    path: &str,
    missing: &mut BTreeSet<String>,
) -> Result<Vec4, Box<dyn Error>> {
    let (material, beside) = read_material(files, path, &mut Vec::new())?;
    let textures = material.textures(&beside);
    // Without one the factors alone say it.
    let mut mean = |slot: Option<(String, Holds)>, without: Vec3| match slot {
        None => Some(without),
        Some((file, holds)) => match texture::read(files, &clean(&file), holds) {
            Ok(texels) => Some(Vec3::from(texels.mean)),
            Err(e) => {
                missing.insert(format!("'{path}': {e}"));
                None
            }
        },
    };
    let color = match mean(textures.albedo, Vec3::ONE) {
        Some(mean) => mean * Vec3::from_slice(&material.base_color_factor),
        None => Vec3::from_slice(&MISSING_COLOR),
    };
    let metal = mean(textures.metallic_roughness, Vec3::ONE).map_or(1.0, |mean| mean.z);
    Ok(color.extend(metal * material.metallic_factor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::assets::mesh_import::MaterialSlot;
    use crate::engine::assets::model_loader::LoadedMesh;
    use crate::engine::ecs::components::EditorHidden;
    use crate::engine::ecs::hierarchy::set_parent;
    use crate::engine::physics::Collider;
    use crate::engine::rendering::rendering_3d::create_cube;
    use game_shared::paint::{Weights, BASE};
    use game_shared::terrain::Sector;
    use std::path::PathBuf;

    /// A content folder that goes with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("still_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(folder.join("content")).expect("a folder");
            Self(folder)
        }

        fn files(&self) -> AssetFiles {
            AssetFiles::in_folder(self.0.join("content"))
        }

        fn write(&self, path: &str, bytes: impl AsRef<[u8]>) {
            std::fs::write(self.0.join("content").join(path), bytes).expect("written");
        }

        fn material(&self, name: &str, color: [f32; 3], metal: f32, textures: [&str; 2]) {
            let [r, g, b] = color;
            let [albedo, metallic_roughness] = textures;
            let text = format!(
                "(name: \"{name}\", base_color_factor: ({r}, {g}, {b}, 1.0), \
                 metallic_factor: {metal}, roughness_factor: 0.5, albedo_texture: \"{albedo}\", \
                 normal_texture: \"\", metallic_roughness_texture: \"{metallic_roughness}\", \
                 ao_texture: \"\")"
            );
            self.write(&format!("{name}.material"), text);
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn cube(material: &str) -> MeshRenderer {
        MeshRenderer {
            mesh_path: "__primitive__/Cube".into(),
            material_paths: vec![material.into()],
            ..Default::default()
        }
    }

    fn body(body_type: RigidBodyType) -> RigidBody {
        RigidBody {
            body_type,
            ..Default::default()
        }
    }

    #[test]
    fn a_color_is_what_the_material_sends_back() {
        let folder = Folder::new("colors");
        let save = |name: &str, colors: [[u8; 4]; 2]| {
            let picture =
                image::RgbaImage::from_fn(8, 8, |x, _| image::Rgba(colors[usize::from(x >= 4)]));
            let to = folder.0.join("content").join(name);
            picture.save(to).expect("a picture");
        };
        save("half.png", [[255, 255, 255, 255], [0, 255, 0, 255]]);
        // Metal is in blue: a quarter of it, on average.
        save("metal.png", [[0, 255, 0, 255], [0, 255, 128, 255]]);
        folder.material("plain", [0.8, 0.4, 0.2], 0.0, ["", ""]);
        folder.material("all_metal", [0.8, 0.4, 0.2], 1.0, ["", ""]);
        folder.material("half", [0.8, 0.4, 0.2], 0.0, ["half.png", ""]);
        folder.material("metal", [0.8, 0.4, 0.2], 1.0, ["", "metal.png"]);
        folder.material("bright", [3.0, 0.5, 0.5], 0.0, ["", ""]);
        folder.material("broken", [1.0; 3], 0.0, ["none.png", ""]);
        folder.material("lost_metal", [0.8, 0.4, 0.2], 1.0, ["", "none.png"]);
        folder.write(
            "other.matinst",
            "(base_material: \"half.material\", base_color_factor: (0.1, 0.2, 0.3, 1.0), \
             metallic_factor: 0.5)",
        );
        let files = folder.files();
        let mut surfaces = Surfaces::new(&files);
        let quarter = 1.0 - 128.0 / 255.0 / 2.0;
        for (material, expected) in [
            ("plain.material", Vec3::new(0.8, 0.4, 0.2)),
            // Without a texture the factor alone says how much is metal.
            ("all_metal.material", Vec3::ZERO),
            ("half.material", Vec3::new(0.4, 0.4, 0.1)),
            ("metal.material", Vec3::new(0.8, 0.4, 0.2) * quarter),
            ("bright.material", Vec3::new(1.0, 0.5, 0.5)),
            ("other.matinst", Vec3::new(0.05, 0.2, 0.15) / 2.0),
            ("", Vec3::ONE),
        ] {
            let color = surfaces.color(Some(&material.to_string()));
            assert!(color.abs_diff_eq(expected, 1e-5), "{material}: {color}");
        }
        assert_eq!(surfaces.still.missing, BTreeSet::new());
        // One whose texture is missing is drawn as without it.
        let lost = surfaces.color(Some(&"lost_metal.material".into()));
        assert_eq!(lost, Vec3::ZERO);
        assert_eq!(std::mem::take(&mut surfaces.still.missing).len(), 1);
        for (i, material) in ["broken.material", "none.material"].iter().enumerate() {
            let color = surfaces.color(Some(&material.to_string()));
            assert_eq!(color, Vec3::new(1.0, 0.0, 1.0));
            assert_eq!(surfaces.still.missing.len(), i + 1);
        }
    }

    #[test]
    fn what_is_drawn_and_never_moves_is_there_and_nothing_else() {
        let folder = Folder::new("entities");
        for (name, color) in [("red", [1.0, 0.0, 0.0]), ("blue", [0.0, 0.0, 1.0])] {
            folder.material(name, color, 0.0, ["", ""]);
        }
        // Two parts, and a third that bends.
        let (vertices, indices) = create_cube();
        let part = |skinning| LoadedMesh {
            vertices: vertices.clone(),
            indices: indices.clone(),
            material_index: None,
            center: Vec3::ZERO,
            radius: 1.0,
            aabb_min: Vec3::splat(-0.5),
            aabb_max: Vec3::splat(0.5),
            skinning,
            levels: None,
        };
        let mut model = Model::new("parts".into());
        model.meshes = vec![part(None), part(None), part(Some(Vec::new()))];
        let mut import = ImportFile::default();
        import.materials = ["blue.material", "red.material"]
            .map(|material| MaterialSlot {
                name: String::new(),
                material_path: material.into(),
            })
            .into();
        folder.write(
            &ImportFile::path("parts.mesh"),
            ron::to_string(&import).expect("a text"),
        );
        let files = folder.files();
        let of = |fill: &dyn Fn(&mut hecs::World)| {
            let mut world = hecs::World::new();
            fill(&mut world);
            let mut surfaces = Surfaces::new(&files);
            surfaces.add_entities(&world);
            assert_eq!(surfaces.still.missing, BTreeSet::new());
            surfaces.still.triangles
        };
        let at = Transform::new(Vec3::new(3.0, 0.0, 0.0));
        let red = || cube("red.material");

        for (what, count, fill) in [
            (
                "a mesh with collision",
                12,
                &(|world: &mut hecs::World| {
                    world.spawn((at, red(), StaticCollision));
                }) as &dyn Fn(&mut hecs::World),
            ),
            (
                "a body that stands still, without a collider",
                12,
                &|world| {
                    world.spawn((at, red(), body(RigidBodyType::Static)));
                },
            ),
            ("a body that falls", 0, &|world| {
                world.spawn((at, red(), body(RigidBodyType::Dynamic), Collider::default()));
            }),
            ("a mesh that may move", 0, &|world| {
                world.spawn((at, red()));
            }),
            ("a collider without a mesh", 0, &|world| {
                world.spawn((at, body(RigidBodyType::Static), Collider::default()));
            }),
            ("one that is not visible", 0, &|world| {
                let hidden = MeshRenderer {
                    visible: false,
                    ..red()
                };
                world.spawn((at, hidden, StaticCollision));
            }),
            ("one below something hidden", 0, &|world| {
                let parent = world.spawn((at, EditorHidden));
                let child = world.spawn((at, red(), StaticCollision));
                set_parent(world, child, parent);
            }),
            ("no mesh yet", 0, &|world| {
                world.spawn((at, MeshRenderer::default(), StaticCollision));
            }),
        ] {
            let triangles = of(fill);
            assert_eq!(triangles.len(), count, "{what}");
            assert!(triangles.iter().all(|it| it.color == Vec3::X), "{what}");
        }

        // Each part in its material, which the import says: the one that bends is not there.
        let mut world = hecs::World::new();
        let renderer = MeshRenderer {
            mesh_path: "parts.mesh".into(),
            ..Default::default()
        };
        world.spawn((at, renderer, StaticCollision));
        let mut surfaces = Surfaces::new(&files);
        let known = Some(Arc::new(model));
        surfaces.models.insert("parts.mesh".into(), known);
        surfaces.add_entities(&world);
        assert_eq!(surfaces.still.missing, BTreeSet::new());
        let parts = surfaces.still.triangles;
        let colors: Vec<_> = parts.iter().map(|it| it.color).collect();
        assert_eq!(colors, [[Vec3::Z; 12], [Vec3::X; 12]].concat());
    }

    #[test]
    fn a_front_stays_outside_where_a_mesh_is_mirrored() {
        let folder = Folder::new("mirror");
        let files = folder.files();
        for scale in [Vec3::ONE, Vec3::new(-2.0, 1.0, 1.0), Vec3::splat(-1.0)] {
            let mut world = hecs::World::new();
            let parent = world.spawn((Transform::new(Vec3::X * 10.0).with_scale(scale),));
            let child = world.spawn((Transform::new(Vec3::X), cube(""), StaticCollision));
            set_parent(&mut world, child, parent);
            let mut surfaces = Surfaces::new(&files);
            surfaces.add_entities(&world);
            let middle = Vec3::X * (10.0 + scale.x);
            for triangle in &surfaces.still.triangles {
                let [a, b, c] = triangle.corners;
                let out = (c - a).cross(b - a);
                let from_middle = (a + b + c) / 3.0 - middle;
                assert!(out.dot(from_middle) > 0.0, "{scale}: {triangle:?}");
            }
        }
    }

    /// The colours of a large world take seconds, and the editor gives up after ten.
    #[test]
    #[cfg(target_os = "linux")]
    fn a_save_need_not_wait_for_the_colors() {
        use crate::engine::utils::save_together::Saving;
        let folder = Folder::new("save");
        let scene = |material: &str| {
            format!(
                r#"(version: "1.0", name: "", entities: [(name: "", guid: None, components: [
                    (type: "Transform", position: (0.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0),
                     scale: (1.0, 1.0, 1.0)),
                    (type: "MeshRenderer", mesh_path: "__primitive__/Cube",
                     material_paths: ["{material}"]),
                    (type: "StaticCollision"),
                ])])"#
            )
        };
        folder.write("a.scene", scene("slow.material"));
        folder.material("ready", [0.0, 1.0, 0.0], 0.0, ["", ""]);
        let content = folder.0.join("content");
        // A file that whoever opens it waits for, until the other side is there.
        let slow = content.join("slow.material");
        let made = std::process::Command::new("mkfifo").arg(&slow).status();
        assert!(made.expect("it runs").success());
        let files = folder.files();
        let still = std::thread::scope(|scope| {
            let reader = scope.spawn(|| read(&files, "a.scene", &[], true));
            let mut pipe = std::fs::File::create(&slow).expect("the reader is at it");
            drop(Saving::start(&content).expect("nobody reads what it writes"));
            let material = std::fs::read(content.join("ready.material")).expect("there");
            std::io::Write::write_all(&mut pipe, &material).expect("written");
            drop(pipe);
            reader.join().expect("no panic").expect("readable")
        });
        assert_eq!(still.missing, BTreeSet::new());
        assert_eq!(still.triangles.len(), 12);
        assert!(still.triangles.iter().all(|it| it.color == Vec3::Y));
    }

    #[test]
    fn ground_has_the_mean_of_its_paint() {
        let folder = Folder::new("ground");
        let files = folder.files();
        let mut surfaces = Surfaces::new(&files);
        let mut terrain = Terrain::default();
        terrain.insert(IVec2::ZERO, Sector::new("", |x, _| x as f32 * 0.5));
        surfaces.add_ground(&terrain, IVec2::new(1, 2), None);
        assert_eq!(surfaces.still.triangles.len(), TRIANGLES);
        for triangle in &surfaces.still.triangles {
            let [a, b, c] = triangle.corners;
            assert!(
                (c - a).cross(b - a).z > 0.0,
                "its front is above: {triangle:?}"
            );
            for corner in triangle.corners {
                assert!((64.0..=128.0).contains(&corner.x) && (128.0..=192.0).contains(&corner.y));
                assert_eq!(corner.z, corner.x / SPACING * 0.5);
            }
        }

        // A path of one texel, which lies between the heights and so touches no corner.
        let mut paint = Paint::new([IVec2::ZERO]);
        let weights = Weights::new(|x, _| if x == 5 { [0, 255, 0, 0] } else { BASE });
        assert!(paint.insert(IVec2::ZERO, weights));
        let layers = [Vec4::X, Vec4::Y, Vec4::ZERO, Vec4::ZERO];
        let painted = |corners| painted(&paint, &layers, corners).expect("it is painted");
        // Two metres wide with its sides: over the square from 4 to 6 half of it is path.
        let square = [IVec2::new(2, 1), IVec2::new(3, 0), IVec2::new(2, 0)];
        let other = [IVec2::new(3, 0), IVec2::new(2, 1), IVec2::new(3, 1)];
        let both = (painted(square) + painted(other)) / 2.0;
        assert!(both.abs_diff_eq(Vec3::new(0.5, 0.5, 0.0), 1e-6), "{both}");
        // Half white metal and half grey: the shader mixes the two and then takes the metal off.
        let layers = [
            Vec4::ONE,
            Vec3::splat(0.5).extend(0.0),
            Vec4::ZERO,
            Vec4::ZERO,
        ];
        let mixed = super::painted(&paint, &layers, square).expect("it is painted");
        assert!(mixed.abs_diff_eq(Vec3::splat(0.75 * 0.5), 1e-6), "{mixed}");
        let beside = painted([IVec2::new(4, 1), IVec2::new(5, 0), IVec2::new(4, 0)]);
        assert_eq!(beside, Vec3::X);
    }

    /// Against very many places in two triangles, each blended as the shader does it.
    #[test]
    fn paint_is_blended_as_the_shader_blends_it() {
        let weights = Weights::new(|x, y| {
            let green = ((x * 7 + y * 13) * 37 % 256) as u8;
            [255 - green, green, 0, 0]
        });
        let mut paint = Paint::new([IVec2::ZERO]);
        assert!(paint.insert(IVec2::ZERO, weights.clone()));
        let green = |x: i32, y: i32| f32::from(((x * 7 + y * 13) * 37 % 256) as u8) / 255.0;
        let layers = [Vec4::X, Vec4::Y, Vec4::ZERO, Vec4::ZERO];
        for half in 0..2 {
            let corners = corners(half).map(|(x, y)| IVec2::new(x as i32, y as i32));
            let found = painted(&paint, &layers, corners).expect("it is painted").y;
            let (mut sum, mut count) = (0.0, 0.0);
            for i in 0..400 * 400 {
                let [x, y] = [i % 400, i / 400].map(|i| (i as f32 + 0.5) / 200.0);
                if (x + y < 2.0) != (half == 1) {
                    continue;
                }
                let (left, low) = (x.floor() as i32, y.floor() as i32);
                let (part_x, part_y) = (x.fract(), y.fract());
                let row = |y| green(left, y) * (1.0 - part_x) + green(left + 1, y) * part_x;
                sum += f64::from(row(low) * (1.0 - part_y) + row(low + 1) * part_y);
                count += 1.0;
            }
            let expected = (sum / count) as f32;
            assert!(
                (found - expected).abs() < 2e-3,
                "{half}: {found}, not {expected}"
            );
        }
    }
}
