//! The collision of the scenes in Git, cooked from nothing. CI runs this on Linux and on
//! Windows, which have to give the same.

use cook::collision::{cook, cook_with_cache, kept};
use game_shared::collision::cooked::CookedWorld;
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::assets::MeshImportSettings;
use std::path::{Path, PathBuf};

/// The cells of each scene and their hash. A change of a scene, of a mesh in it or of the
/// cook changes them: `cargo xtask cook` prints the new ones. If the scene and its meshes
/// are the same, the rule in `cook::collision` needs another version.
const SCENES: [(&str, usize, u64); 10] = [
    ("scenes/bench/bench.scene", 0, 0xcbf2_9ce4_8422_2325),
    ("scenes/claw_door.scene", 4, 0x182a_e393_b01a_873b),
    ("scenes/demo.scene", 0, 0xcbf2_9ce4_8422_2325),
    ("scenes/depth_order.scene", 0, 0xcbf2_9ce4_8422_2325),
    ("scenes/greybox.scene", 81, 0x3e23_66b0_d142_8905),
    ("scenes/lamps.scene", 4, 0x9bfd_1616_89a5_ac5f),
    ("scenes/locomotion_demo.scene", 4, 0xac8f_e24a_675d_b19d),
    ("scenes/main.scene", 2, 0x66b2_d2e7_d11d_633a),
    ("scenes/precision.scene", 0, 0xcbf2_9ce4_8422_2325),
    ("scenes/two_doors.scene", 4, 0xc20e_f5b0_b6af_cc41),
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

    // A cell of a streamed world that cannot be read is a hole, and the others stay.
    let world = |id: &str| {
        let cell = |x: i32, id: &str| {
            format!(
                r#"(coord: ({x}, 0), zone_id: 0, root_entity_guid: "{id}", mesh: "models/a.glb", collision_chunk: "")"#
            )
        };
        let good = cell(0, "7d9c4b62-3f1a-4e08-9b5d-2c8a61f0e4d3");
        format!(
            r#"(version: 1, scene: "{A}", cell_size: 64.0, controller_ref: (slope_limit_deg: 45.0, step_height: 0.3, jump_gap: 2.0), zones: [], spawn_points: [], cells: [{good}, {}])"#,
            cell(1, id)
        )
    };
    let manifest = "content/world/x/a.world.ron";
    project.write(
        manifest,
        world("8d9c4b62-3f1a-4e08-9b5d-2c8a61f0e4d3").as_bytes(),
    );
    assert_eq!(cooked(A).missing, [""; 0]);
    project.write(manifest, world("no id").as_bytes());
    let hole = cooked(A);
    assert_eq!(hole.missing.len(), 1, "{:?}", hole.missing);
    assert!(hole.missing[0].contains("[1, 0]"), "{:?}", hole.missing);
    assert_ne!(hole.hash(), newer.hash(), "it has the good cell");
    let of_another = world("8d9c4b62-3f1a-4e08-9b5d-2c8a61f0e4d3").replace(A, "scenes/b.scene");
    for unused in ["broken", &of_another] {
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
