//! In a program of its own, for `pack` reads the project that the whole program is on.

use cook::{pack, Package};
use rust_engine::engine::assets::asset_source;
use rust_engine::engine::utils::stoppable::Stop;

/// The game would have the collision of the cells and no ground to show.
#[test]
fn a_change_while_scenes_are_cooked_stops_the_package() {
    let name = format!("crusty_package_{}", std::process::id());
    let project = std::env::temp_dir().join(name);
    let write = |path: &str, text: &str| {
        let file = project.join(path);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("created");
        std::fs::write(file, text).expect(path);
    };
    for scene in ["a", "b"] {
        let path = format!("content/scenes/{scene}.scene");
        write(&path, r#"(name: "a", entities: [])"#);
    }
    write("content/input/default.input", "(actions: {}, contexts: [])");
    write("content/a.wav", "()");
    write("content/new.wav", "()");
    write("built/game", "a program");
    asset_source::init_filesystem(project.join("content"));
    let package = Package {
        output: project.join("out"),
        scene: "scenes/a.scene".into(),
        more_scenes: vec!["scenes/b.scene".into()],
        server: None,
    };
    let world = r#"(version: 2, scene: "scenes/b.scene", cell_size: 64.0,
        controller_ref: (slope_limit_deg: 45.0, step_height: 0.3, jump_gap: 2.0),
        zones: [], spawn_points: [], sectors: [], cells: [])"#;
    let log = |line: String| {
        if line.contains("scenes/a.scene") {
            write("content/world/b.world.ron", world);
        }
    };
    let packed = |log: &(dyn Fn(String) + Sync)| {
        pack(&package, &project.join("built/game"), log, &Stop::never())
    };
    let error = packed(&log).expect_err("the pak has no world/b.world.ron");
    assert!(error.contains("world/b.world.ron is new"), "{error}");
    assert!(!package.output.exists());

    // A file that is packed names another by now. Both scenes are cooked again.
    let names = |name: &str| format!(r#"(name: "{name}", entities: [])"#);
    write("content/scenes/a.scene", &names("a.wav"));
    let log = |line: String| {
        if line.contains("scenes/a.scene") {
            write("content/scenes/a.scene", &names("new.wav"));
        }
    };
    let error = packed(&log).expect_err("the pak has no new.wav");
    assert!(error.contains("changed while it was packed"), "{error}");
    packed(&|_| {}).expect("now it has");
    std::fs::remove_dir_all(&project).expect("removed");
}
