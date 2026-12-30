//! With a seed, the ids that a prefab draws. Alone in its program: the seed is
//! that of all of it.

use glam::Vec3;
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::ecs::components::EntityGuid;
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::scene::prefab::spawn_prefab;
use rust_engine::engine::scene::{read_scene_with, EntityData, Prefab};
use rust_engine::engine::utils::run_seed;

/// The next run draws the ids again that the scene was given in this one.
#[test]
fn a_prefab_gets_no_id_that_the_scene_has() {
    let mut world = hecs::World::new();
    run_seed::set(7);
    let there = world.spawn((EntityGuid::new(),));
    run_seed::set(7);
    let folder = std::env::temp_dir().join("rust_engine_seeded_prefab");
    std::fs::create_dir_all(&folder).expect("a folder");
    let prefab = Prefab {
        name: "p".into(),
        description: String::new(),
        entities: vec![EntityData::new("p")],
        editor: Default::default(),
    };
    let registry = ComponentRegistry::engine();
    std::fs::write(folder.join("p.prefab"), prefab.to_text(&registry)).expect("written");
    let files = AssetFiles::in_folder(&folder);
    let new = spawn_prefab(&registry, &files, &mut world, "p.prefab", Vec3::ZERO);
    let new = new.expect("spawns");
    let id = |entity| world.get::<&EntityGuid>(entity).expect("an id").0;
    assert_ne!(id(new), id(there));

    #[cfg(feature = "editor")]
    {
        run_seed::set(7);
        let new = rust_engine::engine::editor::NewEntity::Empty.build(
            &registry,
            &world,
            &rust_engine::engine::ecs::guid::ids_in(&world),
            rust_engine::engine::editor::Placement::Origin,
            None,
            &mut Vec::new(),
        );
        assert_ne!(new.expect("builds")[0].id(), Some(id(there)));

        // Nor that of a folder, which an earlier run made.
        use rust_engine::engine::editor::document::{Roots, SceneDocument};
        use rust_engine::engine::scene::editor_data::{EditorData, Folder, OutlinerEdit};
        run_seed::set(8);
        let folder = EntityGuid::new().0;
        let mut editor = EditorData::default();
        editor.set(OutlinerEdit::Folder(folder, Some(Folder::default())));
        let doc = SceneDocument {
            world: &mut hecs::World::new(),
            roots: &mut Roots::with(Vec::new(), editor),
            registry: &registry,
            files: &files,
            path: "",
        };
        run_seed::set(8);
        assert_ne!(EntityGuid::fresh(&mut doc.taken_ids()).0, folder);
    }

    // What is not in the file is computed from it. If it was drawn, it would be what the
    // scene of before drew.
    let link = r#"(name: "of a link", prefab: "p.prefab", overrides: [])"#;
    let text =
        format!(r#"(version: 2, name: "s", entities: [(name: "no id", components: []), {link}])"#);
    let read = || {
        let mut prefab = |path: &str| files.read_bytes(path);
        let scene = read_scene_with(&registry, &text, "s.scene", &mut prefab).expect("reads");
        let entities = scene.file.entities.into_iter();
        entities.map(|e| e.guid.expect("an id")).collect::<Vec<_>>()
    };
    run_seed::set(7);
    let ids = read();
    assert_eq!(EntityGuid::new().0, id(there), "nothing was drawn");
    assert_eq!((ids.len(), read()), (2, ids));
}
