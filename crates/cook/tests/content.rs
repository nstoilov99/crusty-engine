//! The pak of the project in Git. In a program of its own, for the whole program is on one
//! project.

use cook::{content, Content, Package};
use game_shared::hash::fnv1a_64;
use game_shared::paint::{
    Far, PaintList, PaintMaterial, PaintedSector, Weights, PAINT_LIST_VERSION,
};
use game_shared::terrain::Sector;
use rust_engine::engine::assets::asset_source;
use rust_engine::engine::assets::pak::PakReader;
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::scene::scene_serializer::load_scene;
use rust_engine::engine::world::streamer::load_world;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::SystemTime;

/// What the ground of the test world is drawn with.
const GROUND: &str = "materials/floor.material";

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("created");
    for entry in fs::read_dir(from).expect("listed") {
        let from = entry.expect("listed").path();
        let to = to.join(from.file_name().expect("a name"));
        match from.is_dir() {
            true => copy(&from, &to),
            false => drop(fs::copy(&from, &to).expect("copied")),
        }
    }
}

/// When the result of each rule and job was written.
fn records(cache: &Path) -> BTreeMap<String, SystemTime> {
    let mut records = BTreeMap::new();
    for kind in ["import", "cook"] {
        for job in fs::read_dir(cache.join(kind)).expect("listed") {
            let file = job.expect("listed").path().join("record.ron");
            let time = fs::metadata(&file).and_then(|of| of.modified());
            let text = fs::read_to_string(&file).expect("read");
            // Its first lines: the rule and the job.
            let name: Vec<_> = text.lines().skip(1).take(2).map(str::trim).collect();
            records.insert(name.concat(), time.expect("has a time"));
        }
    }
    records
}

#[test]
fn a_package_has_what_its_scene_uses_and_only_what_changed_is_made_again() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let name = format!("crusty_content_{}", std::process::id());
    let project = std::env::temp_dir().join(name);
    copy(&repo.join("content"), &project.join("content"));
    let settings = fs::read_to_string(repo.join("project.ron")).expect("read");
    let settings_file = project.join("project.ron");
    fs::write(&settings_file, &settings).expect("written");
    asset_source::init_filesystem(project.join("content"));
    let package = Package {
        output: project.join("out"),
        scene: "scenes/main.scene".into(),
        more_scenes: Vec::new(),
        server: None,
    };
    let cook = || -> Content { content(&package, &|_| {}).expect("cooked") };
    let cache = project.join(".cache");

    let first = cook();
    let file = project.join("a.pak");
    fs::write(&file, &first.pak).expect("written");
    let pak = PakReader::open(&file).expect("a pak");
    assert_eq!(pak.start_scene(), Some("scenes/main.scene"));
    for path in pak.paths() {
        let is_source = [".fbx", ".glb", ".gltf", ".obj", ".png"];
        let is_source = is_source.iter().any(|end| path.ends_with(end));
        let bytes = pak.read(path).expect("read");
        let is_ron = ron::de::from_bytes::<ron::Value>(&bytes).is_ok();
        assert!(!is_source && !is_ron, "{path}");
    }
    for path in [
        "input/default.input",
        "data/abilities.table",
        "sounds/gold.mp3",
        "graphs/character.animgraph",
        "terrain/greybox/-1_0.heights",
        "models/Duck_blinn3-fx_albedo.png#color",
    ] {
        assert!(pak.contains(path), "{path}");
    }
    let demo = "scenes/locomotion_demo.scene".to_string();
    assert!(!pak.contains(&demo) && first.left_out.contains(&demo));
    let of_demo = Package {
        output: package.output.clone(),
        scene: demo,
        more_scenes: Vec::new(),
        server: None,
    };
    let why = content(&of_demo, &|_| {}).expect("cooked").why;
    // Named in a map whose keys are numbers.
    for clip in ["anims/Walking.anim", "anims/Running.anim"] {
        assert!(why.contains_key(clip), "{clip}");
    }

    let made = records(&cache);
    let again = cook();
    assert!(again.ran.is_empty() && again.pak == first.pak);
    assert_eq!(records(&cache), made);

    // The game takes it from its place, spelled as it is.
    let table = |name: &str| project.join("content/data").join(name);
    fs::rename(table("abilities.table"), table("Abilities.table")).expect("renamed");
    let error = content(&package, &|_| {}).err().expect("another case");
    assert!(error.contains("Abilities.table"), "{error}");
    fs::rename(table("Abilities.table"), table("abilities.table")).expect("renamed");

    let texture = "models/Duck_blinn3-fx_albedo.png";
    let picture = project.join("content").join(texture);
    let old = fs::read(&picture).expect("read");
    fs::copy(project.join("content/scenes/bench/00.png"), &picture).expect("another picture");
    let touched = cook();
    let rules = [
        format!("texture {texture}#color"),
        format!("pak {}", package.scene),
    ];
    assert_eq!(touched.ran, rules);
    let after = records(&cache);
    let changed = after
        .iter()
        .filter(|(job, time)| made.get(*job) != Some(*time));
    assert_eq!(changed.count(), 2, "{made:#?} {after:#?}");
    assert!(touched.pak != first.pak);

    fs::write(&picture, old).expect("as it was");
    fs::remove_dir_all(&cache).expect("removed");
    assert!(cook().pak == first.pak, "two cooks from nothing differ");

    // What is listed has to be there, and a folder is all that is in it.
    let list = |entry: &str| settings.replace("\"Defeated.fbx\"", &format!("\"{entry}\""));
    fs::write(&settings_file, list("scenes/bench/")).expect("written");
    let why = cook().why;
    assert!(why.contains_key("scenes/bench/00.png"));
    fs::write(&settings_file, list("scenes/bench")).expect("written");
    let error = content(&package, &|_| {}).err().expect("is no file");
    assert!(
        error.contains("'scenes/bench' in `always_packed`"),
        "{error}"
    );
    fs::write(&settings_file, &settings).expect("written");

    // The ground is painted with a material that nothing else names.
    let content_dir = project.join("content");
    let write = |path: &str, bytes: &[u8]| {
        let file = content_dir.join(path);
        fs::create_dir_all(file.parent().expect("a folder")).expect("made");
        fs::write(file, bytes).expect("written");
    };
    let moss = "materials/moss.material";
    write(
        moss,
        &fs::read(content_dir.join(GROUND)).expect("a material"),
    );
    let paint = |weights: &Weights| {
        let of = |material: &str| PaintMaterial {
            material: material.into(),
            metres: 2.0,
        };
        let bytes = weights.to_bytes();
        let list = PaintList {
            version: PAINT_LIST_VERSION,
            materials: vec![of(GROUND), of(moss)],
            sectors: vec![PaintedSector::new("greybox", [0, 0], fnv1a_64(&bytes))],
        };
        write("paint/greybox/0_0.weights", &bytes);
        write("paint/greybox/0_0.far", &Far::of(weights).to_bytes());
        let list = ron::to_string(&list).expect("RON");
        write("world/greybox.paint.ron", list.as_bytes());
    };
    let of_greybox = Package {
        output: package.output.clone(),
        scene: "scenes/greybox.scene".into(),
        more_scenes: Vec::new(),
        server: None,
    };
    let pack = || content(&of_greybox, &|_| {});
    let spot = |at: i32| {
        Weights::new(|x, y| match (x, y) == (at, 9) {
            true => [55, 200, 0, 0],
            false => [255, 0, 0, 0],
        })
    };
    paint(&spot(40));
    let packed = pack().expect("cooked");
    assert_eq!(packed.check_current(&of_greybox), Ok(()));
    fs::write(&file, &packed.pak).expect("written");
    let pak = PakReader::open(&file).expect("a pak");
    for path in [
        moss,
        "world/greybox.paint.ron",
        "paint/greybox/0_0.weights",
        "paint/greybox/0_0.far",
    ] {
        assert!(pak.contains(path), "{path}");
    }
    let list = pak.read("world/greybox.paint.ron").expect("read");
    assert!(content_format::is_binary(&list));
    let list: PaintList = content_format::read(&list).expect("a list");
    assert_eq!(list.materials[1].material, moss);

    let refused = |what: &str| {
        let error = pack().err().expect("they do not go together");
        assert!(error.contains(what), "{error}");
    };
    let world = "world/greybox.world.ron";
    let old = fs::read(content_dir.join(world)).expect("read");
    write(world, &[&*old, b" "].concat());
    assert!(packed.check_current(&of_greybox).is_err(), "another world");
    write(world, &old);
    assert_eq!(packed.check_current(&of_greybox), Ok(()));
    paint(&spot(41));
    let error = packed
        .check_current(&of_greybox)
        .expect_err("painted since");
    assert!(error.contains("greybox.paint.ron changed"), "{error}");
    let old = fs::read(content_dir.join(moss)).expect("read");
    fs::remove_file(content_dir.join(moss)).expect("removed");
    refused("materials/moss.material is not there");
    write(moss, &old);
    let list = fs::read_to_string(content_dir.join("world/greybox.paint.ron")).expect("read");
    let list = list.replace("moss.material", "moss.matinst");
    write("world/greybox.paint.ron", list.as_bytes());
    write(
        "materials/moss.matinst",
        b"(base_material: \"materials/gone.material\")",
    );
    refused("materials/moss.matinst: content/materials/gone.material is not there");
    // On an edge, so the next sector would have to have it too.
    paint(&spot(0));
    refused("greybox.paint.ron: sector [-1, 0] has the weights");
    paint(&spot(40));
    write("paint/greybox/0_0.far", &Far::of(&spot(80)).to_bytes());
    refused("0_0.far is not made from");
    paint(&spot(40));
    write("paint/greybox/0_0.weights", &spot(80).to_bytes());
    refused("saved with");
    fs::remove_file(content_dir.join("world/greybox.paint.ron")).expect("removed");

    // Whoever reads the scene or its world ends a save that was cut short.
    let saving = project.join(".saving/content");
    let cut_short = |path: &str, bytes: &[u8]| {
        fs::create_dir_all(saving.join("files")).expect("made");
        fs::write(saving.join("files/0"), bytes).expect("written");
        fs::write(
            saving.join("list.ron"),
            format!("[(\"{path}\",{})]", fnv1a_64(bytes)),
        )
        .expect("written");
    };
    let is_ended = || !saving.join("list.ron").exists();
    let streamed = "scenes/greybox.scene";
    let sector = "terrain/greybox/0_0.heights";
    let files = [streamed, sector].map(|path| project.join("content").join(path));
    let before = files.clone().map(|file| fs::read(file).expect("read"));
    let raised = Sector::new("", |_, _| 77.0).to_bytes();
    cut_short(sector, &raised);
    let (loaded, _) = load_world(streamed);
    let heights = loaded
        .expect("a world")
        .ground
        .heights()
        .height((9, 9).into());
    assert!(heights == Some(77.0) && is_ended(), "{heights:?}");

    cut_short(streamed, br#"(name: "after", entities: [])"#);
    let mut world = hecs::World::new();
    let loaded = load_scene(&ComponentRegistry::engine(), &mut world, streamed);
    assert_eq!(loaded.expect("a scene").name, "after");
    assert!(is_ended());

    for (file, bytes) in files.iter().zip(before) {
        fs::write(file, bytes).expect("as it was");
    }
    let old = fs::read(table("abilities.table")).expect("read");
    fs::remove_file(table("abilities.table")).expect("removed");
    cut_short("data/abilities.table", &old);
    assert!(cook().pak == first.pak && is_ended());
    fs::remove_dir_all(&project).expect("removed");
}
