//! The files of the world, which are a project of their own.

use crate::{height, paint, props, random, textures, village};
use game_shared::collision::heights::{SPACING, SQUARES};
use game_shared::props::{counts, to_bytes, Prop, PropKind, PropList};
use game_shared::terrain::{Sector, SCULPTED, SECTOR_CELLS};
use game_shared::world_grid::CHUNK_SIZE;
use game_shared::world_manifest::{
    CellEntry, ControllerRef, SectorEntry, SpawnPoint, WorldManifest, WORLD_MANIFEST_VERSION,
};
use glam::{IVec2, Quat, Vec3};
use rust_engine::engine::assets::import::ImportFile;
use rust_engine::engine::assets::mesh_import::{
    mesh_binary_bytes, MaterialDefinition, MaterialSlot,
};
use rust_engine::engine::ecs::components::{
    Camera, DirectionalLight, MeshRenderer, Sky, Transform,
};
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::scene::{EntityData, SceneFile};
use rust_engine::engine::world::ground::cells_of;
use serde::Serialize;

pub const SCENE: &str = "scenes/big_world.scene";

/// The meshes of the props from close by to far away, and a camera path that looks at them.
const PROPS_SCENE: &str = "scenes/props.scene";
const PROPS_PATH: &str = "props.camera.ron";

/// A path in the project's folder and what is in that file.
pub type File = (String, Vec<u8>);

/// What is not as in the world of the gate.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Change {
    /// This height is 10 cm above where it belongs.
    pub raised: Option<IVec2>,
    /// [`height::rough`].
    pub rough: bool,
    /// Its sectors show four materials, and not one each.
    pub painted: bool,
    /// Houses stand in the middle of it, and its hours pass.
    pub village: bool,
}

/// All files of the middle of the world, `cells` along each side.
pub fn files(cells: i32, change: Change) -> Result<impl Iterator<Item = File>, String> {
    if !(SECTOR_CELLS * 2..=height::CELLS).contains(&cells) || cells % (SECTOR_CELLS * 2) != 0 {
        let (step, most) = (SECTOR_CELLS * 2, height::CELLS);
        return Err(format!(
            "{cells} cells along each side: it has to be a multiple of {step}, up to {most}"
        ));
    }
    if let Some(at) = change.raised {
        let edge = cells / 2 * SQUARES as i32;
        let is_there = |at: i32| (-edge..=edge).contains(&at);
        if !is_there(at.x) || !is_there(at.y) {
            return Err(format!(
                "no height is at {}, {}: they go from -{edge} to {edge} each way, one for each {SPACING} m",
                at.x, at.y
            ));
        }
    }
    if change.village && cells < village::LEAST_CELLS {
        return Err(format!("{cells} cells are too few for the village"));
    }
    let height = if change.rough {
        height::rough
    } else {
        height::height
    };
    let houses = match change.village {
        true => village::houses(height),
        false => Vec::new(),
    };
    let mut large = Vec::new();
    let mut small = Vec::new();
    for at in square(cells / SECTOR_CELLS) {
        let props = cells_of(at).flat_map(|cell| props::in_cell(cell, height));
        let props = props.filter(|prop| village::is_free(&houses, prop));
        let (these, others): (Vec<_>, Vec<_>) = props.partition(props::is_large);
        large.extend(these);
        small.push(list(&format!("{}_{}", at.x, at.y), &others));
    }
    let (large, large_file) = list("large", &large);
    let (small, small_files): (Vec<_>, Vec<_>) = small.into_iter().unzip();
    let content = |(path, bytes): File| (format!("content/{path}"), bytes);
    let sectors = square(cells / SECTOR_CELLS);
    let sectors = sectors.map(move |at| (sector_path(at), sector(at, change)));
    let painted = if change.painted {
        cells / SECTOR_CELLS
    } else {
        0
    };
    let mut lists = Vec::new();
    let painted: Vec<File> = square(painted)
        .flat_map(|at| {
            let (listed, [weights, far]) = paint::sector("big_world", at);
            let files = [(listed.weights.clone(), weights), (listed.far.clone(), far)];
            lists.push(listed);
            files
        })
        .collect();
    let mut files = vec![
        (
            "project.ron".to_string(),
            format!("(\n    name: \"Big World\",\n    default_scene: \"{SCENE}\",\n)\n").into(),
        ),
        content(("input/default.input".into(), INPUT.to_vec())),
        content((
            SCENE.into(),
            scene(&houses).to_text(&ComponentRegistry::engine()).into(),
        )),
        content((
            PROPS_SCENE.into(),
            props_scene().to_text(&ComponentRegistry::engine()).into(),
        )),
        (
            PROPS_PATH.into(),
            include_bytes!("props.camera.ron").to_vec(),
        ),
        content((
            "world/big_world.world.ron".into(),
            text(&manifest(cells, small, large))?,
        )),
        content(large_file),
    ];
    if change.painted {
        let list = text(&paint::list(lists))?;
        files.push(content(("world/big_world.paint.ron".into(), list)));
    }
    if change.village {
        files.extend(village::files()?.into_iter().map(content));
    }
    for material in 0..textures::EACH * 2 {
        files.extend(material_files(material)?.map(content));
    }
    for (kind, mesh) in props::meshes().iter().enumerate() {
        let path = props::mesh_path(kind);
        let mut import = ImportFile::default();
        import.materials.push(MaterialSlot {
            name: "rock".into(),
            material_path: material_path(textures::EACH + kind % textures::EACH),
        });
        files.push(content((ImportFile::path(&path), text(&import)?)));
        files.push(content((path, mesh_binary_bytes(mesh))));
    }
    for (kind, mesh) in props::collision_meshes().iter().enumerate() {
        let path = props::collision_path(kind);
        files.push(content((path, mesh_binary_bytes(mesh))));
    }
    let files = files
        .into_iter()
        .chain(small_files.into_iter().map(content))
        .chain(painted.into_iter().map(content));
    Ok(files.chain(sectors.map(content)))
}

/// A package has to have one, and it is the same for every project of this engine.
const INPUT: &[u8] = include_bytes!("../../../content/input/default.input");

pub(crate) fn text(content: &impl Serialize) -> Result<Vec<u8>, String> {
    // Windows would get other line ends.
    let pretty = ron::ser::PrettyConfig::default().new_line("\n".into());
    let text = ron::ser::to_string_pretty(content, pretty);
    Ok(text.map_err(|e| e.to_string())?.into_bytes())
}

/// The places of a square around the origin, row by row.
fn square(side: i32) -> impl Iterator<Item = IVec2> {
    (0..side * side).map(move |i| IVec2::new(i % side, i / side) - side / 2)
}

fn sector_path(at: IVec2) -> String {
    format!("terrain/big_world/{}_{}.heights", at.x, at.y)
}

/// Of the file that is there once somebody has changed the heights by hand.
pub fn sculpted_path() -> String {
    format!("content/terrain/big_world/{SCULPTED}")
}

fn sector(at: IVec2, Change { raised, rough, .. }: Change) -> Vec<u8> {
    let material = material_path(random(at.x, at.y, 50) as usize % textures::EACH);
    let height = if rough { height::rough } else { height::height };
    let height = height::in_sector(height, at);
    let raised = raised.map(|raised| raised - at * height::SECTOR);
    let sector = Sector::new(&material, |x, y| match raised == Some(IVec2::new(x, y)) {
        true => height(x, y) + 0.1,
        false => height(x, y),
    });
    sector.to_bytes()
}

fn material_name(material: usize) -> String {
    match material.checked_sub(textures::EACH) {
        None => format!("ground_{material}"),
        Some(rock) => format!("rock_{rock}"),
    }
}

pub(crate) fn material_path(material: usize) -> String {
    format!("materials/{}.material", material_name(material))
}

fn material_files(material: usize) -> Result<[File; 3], String> {
    let name = material_name(material);
    let [colors, normals] = textures::pictures(material);
    let definition = MaterialDefinition {
        name: name.clone(),
        base_color_factor: [1.0; 4],
        metallic_factor: 0.0,
        roughness_factor: 0.9,
        emissive_factor: [0.0; 3],
        albedo_texture: format!("{name}_color.png"),
        normal_texture: format!("{name}_normal.png"),
        metallic_roughness_texture: String::new(),
        ao_texture: String::new(),
    };
    Ok([
        (
            format!("materials/{}", definition.albedo_texture),
            textures::png(&colors)?,
        ),
        (
            format!("materials/{}", definition.normal_texture),
            textures::png(&normals)?,
        ),
        (material_path(material), text(&definition)?),
    ])
}

fn id(at: IVec2, what: u32) -> String {
    let mut bytes = [0; 16];
    for (i, part) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *part = random(at.x, at.y, what * 10 + i as u32).to_le_bytes();
    }
    uuid::Builder::from_random_bytes(bytes)
        .into_uuid()
        .to_string()
}

pub(crate) fn entity(name: &str, number: i32) -> EntityData {
    EntityData::new(name).with_id(id(IVec2::new(number, 0), 1))
}

/// An hour passes each minute where there are houses.
fn scene(houses: &[village::House]) -> SceneFile {
    let ground = height::height(IVec2::ZERO);
    let camera = Transform::new(Vec3::new(0.0, 0.0, ground + 20.0));
    let day_minutes = if houses.is_empty() { 0.0 } else { 24.0 };
    let mut entities = Vec::from(light_and_camera(camera, day_minutes));
    entities.extend(village::entities(houses, entities.len() as i32));
    SceneFile {
        name: "Big World".into(),
        entities,
        editor: Default::default(),
    }
}

fn light_and_camera(camera: Transform, day_minutes: f32) -> [EntityData; 3] {
    [
        entity("Sun", 0).with(&DirectionalLight {
            intensity: 4.0,
            shadow_enabled: true,
            ..Default::default()
        }),
        // The sun stands 30 degrees over the horizon.
        entity("Sky", 1).with(&Sky {
            hour: 12.0,
            day_minutes,
            tilt: 60.0,
            ..Default::default()
        }),
        entity("Main Camera", 2).with(&camera).with(&Camera {
            far: 12_000.0,
            ..Default::default()
        }),
    ]
}

/// A column for each mesh, spread like a fan: small ones of 70 cm from 3 m on, and large ones of
/// 5 m from 40 m on, each row 1.3 times as far away as the one before it.
fn props_scene() -> SceneFile {
    let camera = Transform::new(Vec3::new(0.0, 0.0, 2.0));
    let mut entities = Vec::from(light_and_camera(camera, 0.0));
    let mut place = |mesh: &str, material: usize, transform: Transform| {
        let number = entities.len() as i32;
        let drawn = MeshRenderer {
            mesh_path: mesh.into(),
            material_paths: vec![material_path(material)],
            ..Default::default()
        };
        let entity = entity(&format!("Prop {number}"), number);
        entities.push(entity.with(&transform).with(&drawn));
    };
    let ground = Transform::new(Vec3::new(1500.0, 0.0, -0.5));
    place(
        "__primitive__/Cube",
        0,
        ground.with_scale(Vec3::new(5000.0, 5000.0, 1.0)),
    );
    let mut far = 3.0;
    for row in 0..25 {
        for column in 0..props::KINDS as i32 * 2 {
            // A large one, a small one, and so on.
            let kind = column as usize / 2 + column as usize % 2 * props::KINDS;
            let size = if kind < props::KINDS { 5.0 } else { 0.7 };
            if size > 1.0 && far < 40.0 {
                continue;
            }
            // Without a sine, which systems round differently.
            let part = |what: u32| (random(row, column, what) >> 8) as f32 / (1 << 24) as f32;
            let turn = Quat::from_xyzw(0.0, 0.0, part(60) - 0.5, part(61) - 0.5).normalize();
            let at = Vec3::new(far, far * (column as f32 - 7.5) * 0.1, 0.0);
            let transform = Transform::new(at).with_rotation(turn);
            let material = textures::EACH + kind % textures::EACH;
            place(
                &props::mesh_path(kind),
                material,
                transform.with_scale(Vec3::splat(size)),
            );
        }
        far *= 1.3;
    }
    SceneFile {
        name: "Props".into(),
        entities,
        editor: Default::default(),
    }
}

fn list(name: &str, props: &[Prop]) -> (PropList, File) {
    let list = PropList {
        path: format!("props/big_world/{name}.props"),
        counts: counts(props, props::KINDS * 2),
    };
    let file = (list.path.clone(), to_bytes(props));
    (list, file)
}

/// `small` are those of the sectors, row by row.
fn manifest(cells: i32, small: Vec<PropList>, large: PropList) -> WorldManifest {
    let cell = |at: IVec2| CellEntry {
        coord: at.into(),
        zone_id: 0,
        root_entity_guid: id(at, 2),
        collision_chunk: format!("collision/big_world/{}_{}.ccol", at.x, at.y),
    };
    let sector = |(at, props): (IVec2, PropList)| SectorEntry {
        coord: at.into(),
        heights: sector_path(at),
        props: Some(props),
    };
    let kind = |kind: usize| PropKind {
        mesh: props::mesh_path(kind),
        material: material_path(textures::EACH + kind % textures::EACH),
        collision: (kind < props::KINDS).then(|| props::collision_path(kind)),
    };
    let ground = height::height(IVec2::ZERO);
    WorldManifest {
        version: WORLD_MANIFEST_VERSION,
        scene: SCENE.into(),
        cell_size: CHUNK_SIZE,
        controller_ref: ControllerRef {
            slope_limit_deg: 45.0,
            step_height: 0.4,
            jump_gap: 3.0,
        },
        sectors: square(cells / SECTOR_CELLS)
            .zip(small)
            .map(sector)
            .collect(),
        cells: square(cells).map(cell).collect(),
        // No server has this world.
        zones: Vec::new(),
        spawn_points: vec![SpawnPoint {
            name: "default_spawn".into(),
            position: [0.0, 0.0, ground + 0.5],
        }],
        prop_kinds: (0..props::KINDS * 2).map(kind).collect(),
        large_props: Some(large),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::collision::heights::ground_under;
    use game_shared::hash::fnv1a_64;
    use game_shared::paint::{Far, Paint, PaintList};
    use game_shared::terrain::{sector_of, Terrain};
    use game_shared::world_grid::chunk_coord;
    use std::collections::{BTreeMap, BTreeSet};

    fn raise(at: IVec2) -> Change {
        Change {
            raised: Some(at),
            ..Default::default()
        }
    }

    /// One hash for both systems. After a change that was meant, put the new one here.
    #[test]
    fn the_world_is_the_one_that_was_measured() {
        let mut hashes = Vec::new();
        for (path, bytes) in files(height::CELLS, Change::default()).expect("all made") {
            if path.ends_with(".input") {
                continue; // It is that of the repository.
            }
            // How small a picture is packed is not for this crate to say.
            let bytes = match path.ends_with(".png") {
                true => image::load_from_memory(&bytes)
                    .expect("a picture")
                    .into_bytes(),
                false => bytes,
            };
            hashes.extend(fnv1a_64(path.as_bytes()).to_le_bytes());
            hashes.extend(fnv1a_64(&bytes).to_le_bytes());
        }
        assert_eq!(hashes.len(), (6 + 8 * 3 + 16 * 2 + 8 + 1024 * 2) * 16);
        for cell in square(height::CELLS) {
            let props = props::in_cell(cell, height::height);
            assert!(
                props.iter().all(|it| chunk_coord(it.place) == cell),
                "{cell}"
            );
        }
        assert_eq!(format!("{:016x}", fnv1a_64(&hashes)), "8776933c9c6a4534");
    }

    #[test]
    fn a_small_world_is_the_middle_of_the_large_one() {
        let small: BTreeMap<_, _> = files(16, Change::default()).expect("all made").collect();
        let manifest = &small["content/world/big_world.world.ron"];
        let manifest: WorldManifest = content_format::read(manifest).expect("a manifest");
        assert_eq!(manifest.check(SCENE), Ok(()));
        assert_eq!(manifest.cells.len(), 256);
        let read = |path: &str| Ok(small[&format!("content/{path}")].clone());
        let (terrain, missing) = Terrain::read(&manifest.sectors, read);
        assert_eq!((missing.len(), terrain.check_edges()), (0, Ok(())));
        for cell in &manifest.cells {
            assert!(terrain.cell(cell.coord.into()).is_some(), "{cell:?}");
        }
        // Each list has what the manifest says, where its sector is.
        let read = |list: &PropList| {
            let bytes = &small[&format!("content/{}", list.path)];
            game_shared::props::read(bytes, &list.counts).expect("a list")
        };
        assert_eq!(
            read(manifest.large_props.as_ref().expect("a list")).len(),
            256 * 16
        );
        for sector in &manifest.sectors {
            let props = read(sector.props.as_ref().expect("a list"));
            assert_eq!(props.len(), 16 * 64);
            let is_there = |it: &Prop| sector_of(chunk_coord(it.place)) == sector.coord.into();
            assert!(props.iter().all(is_there), "{:?}", sector.coord);
        }
        for kind in &manifest.prop_kinds {
            for path in [&kind.mesh, &kind.material]
                .into_iter()
                .chain(&kind.collision)
            {
                assert!(small.contains_key(&format!("content/{path}")), "{path}");
            }
        }
        for (path, bytes) in files(height::CELLS, Change::default()).expect("all made") {
            if let Some(same) = small
                .get(&path)
                .filter(|_| !path.contains("/world/") && !path.ends_with("large.props"))
            {
                assert!(*same == bytes, "{path}");
            }
        }
        // One height at a corner is in four sectors, and in no other file.
        let raised = files(16, raise(IVec2::splat(-128))).expect("all made");
        let changed = raised.filter(|(path, bytes)| small[path] != *bytes);
        assert_eq!(changed.count(), 4);
        for wrong in [0, 4, 20, 136] {
            assert!(files(wrong, Change::default()).is_err(), "{wrong}");
        }
        for (at, is_there) in [
            (256, true),
            (257, false),
            (i32::MAX, false),
            (i32::MIN, false),
        ] {
            for raised in [IVec2::new(at, 0), IVec2::new(0, -at.max(-i32::MAX))] {
                assert_eq!(files(16, raise(raised)).is_ok(), is_there, "{raised}");
            }
        }
    }

    #[test]
    fn the_painted_world_has_the_ground_of_the_other_and_no_line_in_it() {
        let painted = Change {
            painted: true,
            ..Default::default()
        };
        let plain: BTreeMap<_, _> = files(8, Change::default()).expect("all made").collect();
        let files: BTreeMap<_, _> = files(8, painted).expect("all made").collect();
        assert!(plain.iter().all(|(path, bytes)| files[path] == *bytes));
        assert_eq!(files.len(), plain.len() + 1 + 2 * 4);
        let file = |path: &str| &files[&format!("content/{path}")];
        let list = file("world/big_world.paint.ron");
        let list: PaintList = content_format::read(list).expect("a list");
        assert_eq!(list.check("big_world"), Ok(()));
        let sectors = list.sectors.iter().map(|it| it.coord.into());
        let mut paint = Paint::new(sectors);
        let mut hashes = Vec::new();
        for sector in &list.sectors {
            let weights = list.weights(sector, file(&sector.weights));
            let weights = weights.expect("weights");
            assert_eq!(list.far(file(&sector.far)), Ok(Far::of(&weights)));
            hashes.extend(sector.hash.to_le_bytes());
            // All four are there.
            for layer in 0..4 {
                let is_there = |texel: &[u8; 4]| texel[layer] == 255;
                assert!(weights.texels().iter().any(is_there), "{layer}");
            }
            assert!(paint.insert(sector.coord.into(), weights));
        }
        assert_eq!(paint.check_edges(), Ok(()));
        assert_eq!(format!("{:016x}", fnv1a_64(&hashes)), "fe2b59e8df4c6e31");
    }

    #[test]
    fn the_props_of_the_rough_world_stand_on_its_ground() {
        let rough = Change {
            rough: true,
            ..Default::default()
        };
        let files: BTreeMap<_, _> = files(16, rough).expect("all made").collect();
        let manifest = &files["content/world/big_world.world.ron"];
        let manifest: WorldManifest = content_format::read(manifest).expect("a manifest");
        let read = |path: &str| Ok(files[&format!("content/{path}")].clone());
        let (terrain, _) = Terrain::read(&manifest.sectors, read);
        let large = manifest.large_props.expect("a list");
        let bytes = &files[&format!("content/{}", large.path)];
        for prop in game_shared::props::read(bytes, &large.counts).expect("a list") {
            let ground = ground_under(prop.place.truncate(), |at| terrain.height(at));
            assert_eq!(ground, Some(prop.place.z));
        }
    }

    #[test]
    fn the_large_world_has_as_many_cells_and_materials_as_the_gate_says() {
        let all: BTreeMap<_, _> = files(height::CELLS, Change::default())
            .expect("all made")
            .collect();
        let manifest = &all["content/world/big_world.world.ron"];
        let manifest: WorldManifest = content_format::read(manifest).expect("a manifest");
        let cells: BTreeSet<_> = manifest.cells.iter().map(|cell| cell.coord).collect();
        assert_eq!((cells.len(), manifest.sectors.len()), (128 * 128, 32 * 32));
        assert_eq!(
            (cells.first(), cells.last()),
            (Some(&[-64; 2]), Some(&[63; 2]))
        );

        let sectors = manifest
            .sectors
            .iter()
            .map(|it| &all[&format!("content/{}", it.heights)]);
        let of_ground =
            sectors.map(|it| Sector::read(it).expect("a sector").material().to_string());
        let mut materials: BTreeSet<String> = of_ground.collect();
        let imports = all.iter().filter(|(path, _)| path.ends_with(".import"));
        materials.extend(imports.map(|(_, bytes)| {
            let import: ImportFile = content_format::read(bytes).expect("an import");
            import.materials[0].material_path.clone()
        }));
        assert_eq!(materials.len(), 8);
        for path in materials {
            let material = &all[&format!("content/{path}")];
            let material: MaterialDefinition = content_format::read(material).expect("a material");
            for (texture, _) in material.textures(&path).all() {
                assert!(all.contains_key(&format!("content/{texture}")), "{texture}");
            }
        }
    }
}
