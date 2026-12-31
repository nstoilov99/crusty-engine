//! The collision of the scenes in Git, cooked from nothing. CI runs this on Linux and on
//! Windows, which have to give the same.

use cook::collision::{cook, cook_with_cache, kept, Cooked};
use game_shared::brush::Brush;
use game_shared::collision::cooked::CookedWorld;
use game_shared::hash::fnv1a_64;
use game_shared::paint::{PaintList, PaintMaterial, PaintedSector, Weights, PAINT_LIST_VERSION};
use game_shared::props::{self, Prop};
use game_shared::sculpt::{Sculpt, Stroke, Tool};
use game_shared::terrain::{Sector, Terrain};
use glam::{Vec2, Vec3};
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::assets::mesh_import::mesh_binary_bytes;
use rust_engine::engine::assets::model_loader::{LoadedMesh, Model};
use rust_engine::engine::assets::MeshImportSettings;
use rust_engine::engine::rendering::rendering_3d::Vertex3D;
use std::path::{Path, PathBuf};

/// The cells of each scene and their hash. A change of a scene, of a mesh in it or of the
/// cook changes them: `cargo xtask cook` prints the new ones. If the scene and its meshes
/// are the same, the rule in `cook::collision` needs another version.
const SCENES: [(&str, usize, u64); 10] = [
    ("scenes/bench/bench.scene", 0, 0xcbf2_9ce4_8422_2325),
    ("scenes/claw_door.scene", 4, 0x8d81_f26b_c6ea_38b4),
    ("scenes/demo.scene", 0, 0xcbf2_9ce4_8422_2325),
    ("scenes/depth_order.scene", 0, 0xcbf2_9ce4_8422_2325),
    ("scenes/greybox.scene", 64, 0x023d_4890_03e8_cc84),
    ("scenes/lamps.scene", 4, 0xd4f5_05db_4444_93ec),
    ("scenes/locomotion_demo.scene", 4, 0x988d_66b9_1fb8_bfcd),
    ("scenes/main.scene", 2, 0xb959_ba5c_c029_99d4),
    ("scenes/precision.scene", 0, 0xcbf2_9ce4_8422_2325),
    ("scenes/two_doors.scene", 4, 0x59bf_2931_661b_5b14),
];

/// A folder of its own. Removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let name = format!("crusty_collision_{test}_{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir(&folder).expect("a folder of its own");
        Self(folder)
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        let file = self.0.join(path);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("created");
        std::fs::write(file, bytes).expect(path);
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn content() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

/// What a small world comes to, on every system: as it is, and raised at one place.
const LEVEL: u64 = 0x4380_7a8d_ab19_0d46;
const MIDDLE: u64 = 0x1814_1153_b25b_9edd;

/// The manifest of a scene that streams these sectors, all cells of each.
fn world(scene: &str, sectors: &[(i32, i32)]) -> String {
    let listed = sectors.iter().map(|at| {
        let (x, y) = at;
        format!(r#"(coord: {at:?}, heights: "terrain/{x}_{y}.heights"),"#)
    });
    let cells = sectors.iter().flat_map(|(x, y)| {
        (0..16).map(move |i| {
            let at = (x * 4 + i % 4, y * 4 + i / 4);
            let id = "67e55044-10b1-426f-9247-bb680e5fe0c8";
            format!(
                r#"(coord: {at:?}, zone_id: 0, root_entity_guid: "{id}", collision_chunk: ""),"#
            )
        })
    });
    let [listed, cells] = [listed.collect::<String>(), cells.collect()];
    format!(
        r#"(version: 2, scene: "{scene}", cell_size: 64.0, controller_ref: (slope_limit_deg: 45.0, step_height: 0.3, jump_gap: 2.0), zones: [], spawn_points: [], sectors: [{listed}], cells: [{cells}])"#
    )
}

/// A brush over the corner of four cells and the edge of the two sectors.
#[test]
fn a_stroke_cooks_exactly_the_cells_that_it_names() {
    const SCENE: &str = "scenes/a.scene";
    let project = Folder::new("stroke");
    let files = AssetFiles::in_folder(project.0.join("content"));
    project.write("content/scenes/a.scene", br#"(name: "a", entities: [])"#);
    let manifest = world(SCENE, &[(0, 0), (1, 0)]);
    project.write("content/world/a.world.ron", manifest.as_bytes());

    let mut ground = Terrain::default();
    for x in 0..2 {
        let from = x * 128;
        let bumps = move |x: i32, y: i32| ((from + x) * 3 + y * 7).rem_euclid(11) as f32 * 0.25;
        ground.insert((x, 0).into(), Sector::new("", bumps));
    }
    // The cells that the cook writes with the heights of now.
    let cook = |ground: &Terrain| {
        for (at, sector) in ground.sectors() {
            let file = format!("content/terrain/{}_{}.heights", at.x, at.y);
            project.write(&file, &sector.to_bytes());
        }
        let written = cook(&files, SCENE, &|_| {}).expect("cooked").written;
        let cells = written.iter().filter_map(|name| name.strip_suffix(".ccol"));
        let mut cells: Vec<_> = cells.map(str::to_string).collect();
        cells.sort();
        cells
    };
    assert_eq!(cook(&ground).len(), 32);

    for (tool, place) in [
        (Tool::Raise, (12_800, 6_400)),
        (Tool::Lower, (25_600, 0)),
        (Tool::Smooth, (12_900, 3_300)),
        (Tool::Flatten, (3_200, 6_390)),
    ] {
        let brush = Brush {
            radius: 900,
            falloff: 0.5,
        };
        let sculpt = Sculpt {
            tool,
            brush,
            strength: 1.0,
        };
        let mut stroke = Stroke::new(sculpt, &ground);
        stroke.press(&mut ground, place.into());
        let change = stroke.change(&ground);
        let named = change.cells(&ground).into_iter();
        let mut named: Vec<_> = named.map(|at| format!("{}_{}", at.x, at.y)).collect();
        named.sort();
        assert!((1..=4).contains(&named.len()), "{tool:?}: {named:?}");
        assert_eq!(cook(&ground), named, "{tool:?}");
        change.revert(&mut ground);
        assert_eq!(cook(&ground), named, "{tool:?}, taken back");
    }

    // Whoever paints on it saves these, and the editor asks whether to cook then.
    let cooked = cook::collision::cook(&files, SCENE, &|_| {}).expect("cooked");
    let weights = Weights::new(|_, _| [0, 255, 0, 0]).to_bytes();
    let sector = PaintedSector::new("a", [0, 0], fnv1a_64(&weights));
    let material = |name: &str| PaintMaterial {
        material: format!("{name}.material"),
        metres: 4.0,
    };
    project.write(&format!("content/{}", sector.weights), &weights);
    let list = PaintList {
        version: PAINT_LIST_VERSION,
        materials: vec![material("a"), material("b")],
        sectors: vec![sector],
    };
    let list = ron::to_string(&list).expect("text");
    project.write("content/world/a.paint.ron", list.as_bytes());
    assert!(cooked.is_good(&files));
    assert_eq!(cook(&ground), [""; 0]);
}

fn flat(height: f32) -> Sector {
    Sector::new("", |_, _| height)
}

#[test]
fn a_changed_height_cooks_only_the_cells_that_have_it() {
    const SCENE: &str = "scenes/a.scene";
    let project = Folder::new("heights");
    let files = AssetFiles::in_folder(project.0.join("content"));
    project.write("content/scenes/a.scene", br#"(name: "a", entities: [])"#);
    let manifest = world(SCENE, &[(0, 0), (1, 0)]);
    project.write("content/world/a.world.ron", manifest.as_bytes());
    // Raised at one place of the grid, if at all. Both sectors have the one between them.
    let write = |raised: Option<(i32, i32)>, sectors: &[i32]| {
        for &sector in sectors {
            let heights = Sector::new("", |x, y| {
                let at = (x + sector * 128, y);
                let slope = at.0 as f32 * 0.25 - at.1 as f32 * 0.5;
                slope + f32::from(raised == Some(at))
            });
            let file = format!("content/terrain/{sector}_0.heights");
            project.write(&file, &heights.to_bytes());
        }
    };
    let written = || {
        let cooked = cook(&files, SCENE, &|_| {}).expect("cooked");
        assert!(cooked.missing.is_empty(), "{:?}", cooked.missing);
        let cells = cooked.written.iter();
        let cells = cells.filter_map(|name| name.strip_suffix(".ccol"));
        (cells.collect::<Vec<_>>().join(" "), cooked.hash())
    };
    write(None, &[0, 1]);
    let (all, level) = written();
    assert_eq!((all.split(' ').count(), level), (32, LEVEL));
    for (at, cells, hash) in [
        ((40, 40), "1_1", MIDDLE),
        // Beside an edge, on one, and where four cells meet. Then the same between sectors.
        ((33, 40), "1_1", 0),
        ((32, 40), "0_1 1_1", 0),
        ((32, 32), "0_0 0_1 1_0 1_1", 0),
        ((127, 40), "3_1", 0),
        ((128, 40), "3_1 4_1", 0),
        ((128, 32), "3_0 3_1 4_0 4_1", 0),
        // Where the world ends.
        ((0, 0), "0_0", 0),
    ] {
        write(Some(at), &[0, 1]);
        let (changed, cooked) = written();
        assert_eq!(changed, cells, "{at:?}");
        assert!(hash == 0 || cooked == hash, "{at:?}: {cooked:#x}");
        write(None, &[0, 1]);
        // The other way round it is the same cells.
        assert_eq!(written(), (cells.to_string(), level), "{at:?}");
    }

    // A save that a crash cut short, with none or one of its files in place: the cook ends
    // it first.
    for old in [&[0, 1][..], &[1]] {
        write(Some((128, 40)), &[0, 1]);
        let mut list = String::new();
        for sector in 0..2 {
            let file = format!("content/terrain/{sector}_0.heights");
            let new = std::fs::read(project.0.join(file)).expect("written");
            project.write(&format!(".saving/content/files/{sector}"), &new);
            let hash = fnv1a_64(&new);
            list += &format!(r#"("terrain/{sector}_0.heights",{hash}),"#);
        }
        let list = format!("[{list}]");
        project.write(".saving/content/list.ron", list.as_bytes());
        write(None, old);
        assert_eq!(written().0, "3_1 4_1", "{old:?}");
        write(None, &[0, 1]);
        assert_eq!(written().1, level);
    }

    write(Some((128, 40)), &[1]);
    let error = cook(&files, SCENE, &|_| {}).err().expect("a crack");
    assert!(error.contains("[128, 40]"), "{error}");
    write(Some((129, 40)), &[1]);
    assert_eq!(written().0, "4_1");
}

/// Four or eight sides around the Z axis, between a lower and an upper radius, on the ground.
fn pillar(sides: usize, [low, high]: [f32; 2], height: f32) -> Model {
    // Without a sine, which systems round differently.
    const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
    const AROUND: [(f32, f32); 8] = [
        (D, D),
        (0.0, 1.0),
        (-D, D),
        (-1.0, 0.0),
        (-D, -D),
        (0.0, -1.0),
        (D, -D),
        (1.0, 0.0),
    ];
    let mut places = Vec::new();
    for (radius, z) in [(low, 0.0), (high, height)] {
        let corners = AROUND.iter().step_by(8 / sides);
        places.extend(corners.map(|(x, y)| [x * radius, y * radius, z]));
    }
    places.push([0.0, 0.0, height]);
    let n = sides as u32;
    let around = |i: u32| {
        let next = (i + 1) % n;
        [
            i,
            next,
            i + n,
            next,
            next + n,
            i + n,
            i + n,
            next + n,
            2 * n,
        ]
    };
    let vertex = |position| Vertex3D {
        position,
        ..Default::default()
    };
    let mut model = Model::new(String::new());
    model.meshes.push(LoadedMesh {
        vertices: places.into_iter().map(vertex).collect(),
        indices: (0..n).flat_map(around).collect(),
        material_index: None,
        center: Vec3::ZERO,
        radius: 1.0,
        aabb_min: Vec3::ZERO,
        aabb_max: Vec3::ONE,
        skinning: None,
        levels: None,
    });
    model
}

/// Flat ground with a rock and a tree on it, which are props.
fn cook_props(project: &Folder) -> Cooked {
    const SCENE: &str = "scenes/a.scene";
    let write = |path: &str, bytes: &[u8]| project.write(&format!("content/{path}"), bytes);
    write(SCENE, br#"(name: "a", entities: [])"#);
    for sector in ["0_0", "1_0"] {
        write(&format!("terrain/{sector}.heights"), &flat(0.0).to_bytes());
    }
    write(
        "rock.mesh",
        &mesh_binary_bytes(&pillar(8, [1.0, 0.5], 0.45)),
    );
    write(
        "tree.mesh",
        &mesh_binary_bytes(&pillar(4, [0.5f32.sqrt(); 2], 8.0)),
    );
    let prop = |kind, x, size, heading| Prop {
        kind,
        place: Vec3::new(x, 10.0, 0.0),
        size,
        heading,
    };
    let rock = prop(0, 10.0, 2.0, Vec2::new(0.6, 0.8));
    let tree = prop(1, 16.0, 0.5, Vec2::Y);
    // Nobody bumps into a flower.
    let flower = |x| prop(2, x, 1.0, Vec2::X);
    let list = |name: &str, props: &[Prop]| {
        let path = format!("props/{name}.props");
        write(&path, &props::to_bytes(props));
        let counts = props::counts(props, 4);
        format!(r#"Some((path: "{path}", counts: {counts:?}))"#)
    };
    let large = list("large", &[rock, flower(14.0)]);
    let [west, east] = [list("west", &[tree]), list("east", &[flower(300.0)])];
    let kind = |collision| {
        format!(r#"(mesh: "no.mesh", material: "no.material", collision: {collision}),"#)
    };
    let kinds = [
        r#"Some("rock.mesh")"#,
        r#"Some("tree.mesh")"#,
        "None",
        // There is none of this one.
        r#"Some("house.mesh")"#,
    ];
    let mut manifest = world(SCENE, &[(0, 0), (1, 0)]);
    for (sector, props) in [("0_0", west), ("1_0", east)] {
        let heights = format!(r#"heights: "terrain/{sector}.heights""#);
        manifest = manifest.replace(&heights, &format!("{heights}, props: {props}"));
    }
    let manifest = format!(
        "{}, prop_kinds: [{}], large_props: {large})",
        manifest.strip_suffix(')').expect("a bracket"),
        kinds.map(kind).concat()
    );
    write("world/a.world.ron", manifest.as_bytes());
    let files = AssetFiles::in_folder(project.0.join("content"));
    cook(&files, SCENE, &|_| {}).expect("cooked")
}

/// That of the trace in `game_shared::motion`, which has these numbers of its own.
const PROPS_CELL: &str = "../../game_shared/src/motion/traces/props.ccol";

#[test]
fn props_are_cooked_into_the_cell_of_the_trace_and_again_when_a_list_or_a_mesh_changes() {
    let project = Folder::new("props");
    let cooked = cook_props(&project);
    assert_eq!((cooked.missing.len(), cooked.warnings.len()), (0, 0));
    let kept = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(PROPS_CELL));
    assert!(
        cooked.files()["0_0.ccol"] == kept.expect(PROPS_CELL),
        "run write_the_cell_of_the_trace"
    );
    // Nothing of what is drawn: the meshes are not there.
    let inputs: Vec<_> = cooked.inputs().collect();
    for (input, is_read) in [
        ("props/large.props", true),
        ("props/west.props", true),
        ("props/east.props", false),
        ("rock.mesh", true),
        ("house.mesh", false),
        ("no.mesh", false),
    ] {
        assert_eq!(inputs.contains(&input), is_read, "{input}: {inputs:?}");
    }
    assert!(cooked.is_current());

    // What is broken is missing, and the rest is there.
    let files = AssetFiles::in_folder(project.0.join("content"));
    let mut bad_index = pillar(4, [1.0; 2], 1.0);
    bad_index.meshes[0].indices[4] = 9999;
    let nothing = mesh_binary_bytes(&Model::new(String::new()));
    for (file, bytes, says) in [
        ("rock.mesh", mesh_binary_bytes(&bad_index), "9999"),
        ("rock.mesh", nothing, "nothing to collide with"),
        ("props/large.props", b"no list".to_vec(), "no list of props"),
    ] {
        project.write(&format!("content/{file}"), &bytes);
        let broken = cook(&files, "scenes/a.scene", &|_| {}).expect("cooked without it");
        let [missing] = &broken.missing[..] else {
            panic!("{file}: {:?}", broken.missing);
        };
        assert!(
            missing.contains(file) && missing.contains(says),
            "{missing}"
        );
        assert!(broken.files()["0_0.ccol"] != cooked.files()["0_0.ccol"]);
    }
}

/// Run after a change of the format, and then `record_props_trace` in `game_shared`.
#[test]
#[ignore = "writes the cell with props of the trace"]
fn write_the_cell_of_the_trace() {
    let cooked = cook_props(&Folder::new("props_written"));
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(PROPS_CELL);
    std::fs::write(path, &cooked.files()["0_0.ccol"]).expect("written");
}

#[test]
fn each_scene_has_the_collision_that_is_written_down() {
    let (files, cache) = (AssetFiles::in_folder(content()), Folder::new("scenes"));
    let cooked = cook::scenes_of(&content()).expect("listed").into_iter();
    let cooked: Vec<_> = cooked
        .map(|scene| {
            let cooked = cook_with_cache(&files, &scene, &cache.0).expect("cooked");
            assert!(cooked.ran && cooked.missing.is_empty(), "{scene}");
            assert!(!cooked.differs_in_content(&files), "run `cargo xtask cook`");
            let file = |name: &str| {
                cooked
                    .files()
                    .get(name)
                    .cloned()
                    .ok_or("missing".to_string())
            };
            let read = CookedWorld::read_with(&scene, file).expect("whole");
            assert_eq!(read.hash, cooked.hash());
            (scene, cooked.manifest.chunks.len(), cooked.hash())
        })
        .collect();
    let known = SCENES.map(|(scene, cells, hash)| (scene.to_string(), cells, hash));
    assert_eq!(cooked, known, "{cooked:#x?}");
}

/// The prefabs are inputs, those inside another one too.
#[test]
fn a_scene_is_cooked_again_when_a_prefab_in_it_changes() {
    let project = Folder::new("prefabs");
    let files = AssetFiles::in_folder(project.0.join("content"));
    let cooked = || cook(&files, "scenes/a.scene", &|_| {}).expect("cooked");
    let file = |entity: &str| format!(r#"(version: 2, name: "a", entities: [{entity}])"#);
    let prefab =
        |entity: &str| file(entity).replacen("entities", r#"description: "", entities"#, 1);
    let link = |path: &str| format!(r#"(name: "a", prefab: "{path}", overrides: [])"#);
    let block = |half: f32| {
        let collider = format!(
            r#"(type: "Collider", shape: {{"type": "Cuboid", "half_extents": ({half:?}, 1.0, 1.0)}})"#
        );
        let body = r#"(type: "RigidBody", body_type: "Static")"#;
        format!(r#"(name: "a", components: [(type: "Transform"), {body}, {collider}])"#)
    };
    project.write(
        "content/scenes/a.scene",
        file(&link("outer.prefab")).as_bytes(),
    );
    project.write(
        "content/outer.prefab",
        prefab(&link("block.prefab")).as_bytes(),
    );

    for ran in [true, false] {
        let hole = cooked();
        assert_eq!((hole.ran, hole.missing.len()), (ran, 1));
        assert!(
            hole.missing[0].contains("block.prefab"),
            "{:?}",
            hole.missing
        );
    }
    project.write("content/block.prefab", prefab(&block(1.0)).as_bytes());
    let first = cooked();
    assert!(first.ran && first.missing.is_empty(), "{:?}", first.missing);
    assert!(!first.manifest.chunks.is_empty() && !cooked().ran);
    project.write("content/block.prefab", prefab(&block(2.0)).as_bytes());
    assert!(!first.is_current());
    let wider = cooked();
    assert!(wider.ran && wider.hash() != first.hash());

    // The same as with the block in the scene itself.
    project.write("content/scenes/a.scene", file(&block(2.0)).as_bytes());
    assert_eq!(cooked().hash(), wider.hash());
}

#[test]
fn a_scene_is_cooked_again_when_its_file_or_a_mesh_changes() {
    let project = Folder::new("changes");
    let scene = |mesh: &str| {
        let components =
            format!(r#"(type: "MeshRenderer", mesh_path: "{mesh}"), (type: "StaticCollision")"#);
        format!(r#"(name: "a", entities: [(name: "a", components: [{components}])])"#)
    };
    let duck = std::fs::read(content().join("models/Duck.glb")).expect("in the repo");
    project.write("content/models/a.glb", &duck);
    project.write("content/models/other.glb", &duck);
    project.write("content/scenes/x/a.scene", scene("models/a.glb").as_bytes());
    let files = AssetFiles::in_folder(project.0.join("content"));
    let cooked = |path: &str| cook(&files, path, &|_| {}).expect("cooked");
    const A: &str = "scenes/x/a.scene";
    let is_cooked = || kept(&files, A).is_some();

    assert!(!is_cooked());
    let first = cooked(A);
    assert!(first.ran && first.missing.is_empty(), "{:?}", first.missing);
    assert_eq!(first.dir, "collision/x/a");
    assert!(!first.manifest.chunks.is_empty());
    assert!(is_cooked() && !cooked(A).ran);
    // Nothing is written where the project's own files are.
    assert!(!project.0.join("content/collision").exists());

    // What the import of a mesh does not make another of, or what the scene does not name.
    project.write("content/models/other.glb", b"no model");
    assert!(is_cooked());
    let import = |scale: f32| {
        let settings = MeshImportSettings {
            scale,
            ..Default::default()
        };
        let settings = ron::to_string(&settings).expect("RON");
        let file = format!("(version: 1, settings: {settings})");
        project.write("content/models/a.glb.import", file.as_bytes());
    };
    import(1.0);
    assert!(is_cooked());
    import(2.0);
    assert!(!is_cooked());
    let large = cooked(A);
    assert_ne!(large.hash(), first.hash());

    // One that is gone is told each time, and it is cooked again when it is there.
    project.write(
        "content/scenes/x/a.scene",
        scene("models/new.glb").as_bytes(),
    );
    for ran in [true, false] {
        let hole = cooked(A);
        assert_eq!((hole.ran, hole.missing.len()), (ran, 1));
        assert!(hole.missing[0].contains("models/new.glb"));
    }
    project.write("content/models/new.glb", &duck);
    assert!(!is_cooked());
    assert_eq!(cooked(A).hash(), first.hash());

    // Where no mesh was picked yet is no hole.
    project.write("content/scenes/x/a.scene", scene("").as_bytes());
    let empty = cooked(A);
    assert_eq!((empty.missing.len(), empty.warnings.len()), (0, 1));
    project.write(
        "content/scenes/x/a.scene",
        scene("models/new.glb").as_bytes(),
    );

    // What was made of an older file knows it, also when somebody cooked the newer one.
    let older = cooked(A);
    assert!(older.is_current());
    project.write("content/scenes/x/a.scene", scene("models/a.glb").as_bytes());
    assert!(!older.is_current());
    let newer = cooked(A);
    assert!(newer.is_current() && !older.is_current());

    // Another program works in the cache. What the game has is still good.
    let folders = std::fs::read_dir(project.0.join(".cache/cook")).expect("the cache");
    let locks = folders.map(|folder| {
        let lock = std::fs::File::open(folder.expect("readable").path().join("lock"));
        let lock = lock.expect("each folder has one");
        lock.lock().expect("locked");
        lock
    });
    let locks: Vec<_> = locks.collect();
    assert!(!is_cooked() && newer.is_good(&files) && !older.is_good(&files));
    drop(locks);
    assert!(is_cooked());

    // A sector of a streamed world that cannot be read is a hole, and the others stay. So is
    // a cell without one.
    let manifest = "content/world/x/a.world.ron";
    let two = world(A, &[(0, 0), (1, 0)]);
    project.write(manifest, two.as_bytes());
    project.write("content/terrain/0_0.heights", &flat(0.0).to_bytes());
    project.write("content/terrain/1_0.heights", &flat(0.0).to_bytes());
    let whole = cooked(A);
    assert_eq!(whole.missing, [""; 0]);
    project.write("content/terrain/1_0.heights", b"no heights");
    let hole = cooked(A);
    assert_eq!(hole.missing.len(), 1, "{:?}", hole.missing);
    assert!(hole.missing[0].contains("terrain/1_0.heights"));
    let cells = |cooked: &Cooked| cooked.manifest.chunks.len();
    assert_eq!(cells(&hole), cells(&whole) - 16, "it has the good sector");
    let unlisted = two.replace("(coord: (1, 0), heights", "(coord: (7, 0), heights");
    project.write("content/terrain/1_0.heights", &flat(0.0).to_bytes());
    project.write(manifest, unlisted.as_bytes());
    let hole = cooked(A);
    // The 16 cells without a sector, and the sector without its cells.
    assert_eq!(hole.missing.len(), 16 + 1, "{:?}", hole.missing);
    assert!(hole.missing[0].contains("[4, 0]"), "{:?}", hole.missing);
    assert!(hole.missing[16].contains("[28, 0]"), "{:?}", hole.missing);
    let of_another = two.replace(A, "scenes/b.scene");
    let older = two.replace("version: 2", "version: 1");
    for unused in ["broken", &of_another, &older] {
        project.write(manifest, unused.as_bytes());
        assert_eq!(cooked(A).missing.len(), 1);
    }
    std::fs::remove_file(project.0.join(manifest)).expect("removed");
    assert_eq!(cooked(A).hash(), newer.hash());

    // Another scene of the same name has collision of its own.
    project.write(
        "content/scenes/a.scene",
        scene("__primitive__/Cube").as_bytes(),
    );
    assert_ne!(cooked("scenes/a.scene").hash(), first.hash());
    assert!(!cooked(A).ran);
    for no_scene in ["scenes/none.scene", "a.scene", "scenes/a..scene"] {
        assert!(cook(&files, no_scene, &|_| {}).is_err(), "{no_scene}");
    }
}
