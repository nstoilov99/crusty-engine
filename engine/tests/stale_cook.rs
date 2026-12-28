//! A cook of a scene file that has changed meanwhile must not replace the
//! cook on disk.

use rust_engine::engine::assets::asset_source;
use rust_engine::engine::collision::output::{cook_is_current, cook_scene_file};
use std::path::Path;

#[test]
fn a_cook_of_an_older_file_is_not_written() {
    let content = Path::new(env!("CARGO_TARGET_TMPDIR")).join("stale-cook");
    std::fs::create_dir_all(content.join("scenes")).expect("writable");
    let _ = std::fs::remove_dir_all(content.join("collision"));
    asset_source::init_filesystem(content.clone());

    let scene = "scenes/a.scene";
    let first = std::fs::read_to_string("../content/scenes/demo.scene").expect("in the repo");
    let save = |text: &str| std::fs::write(content.join(scene), text).expect("writable");
    save(&first);
    let cook = || cook_scene_file(scene, &|_| {}).expect("it cooks");
    cook().write().expect("writable");
    assert!(cook_is_current(scene));

    save(&first.replace("Demo Scene", "Edited"));
    let of_the_edit = cook();
    save(&first);
    assert!(!of_the_edit.is_current());
    assert!(of_the_edit.write().is_err());
    assert!(cook_is_current(scene), "the first cook is still there");
}
