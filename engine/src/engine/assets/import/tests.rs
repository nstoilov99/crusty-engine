use super::pack::for_the_pak;
use super::rule::{files_named_in, name_clips, run};
use super::*;
use crate::engine::assets::import;
use crate::engine::assets::mesh_import::{load_mesh_binary_from_bytes, read_anim, UpAxis};
use crate::engine::assets::model_loader::{read_model, AnimationChannel, Model, RawAnimationClip};
use game_shared::hash::fnv1a_64;
use glam::{Quat, Vec3};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A project with an empty content folder. Removed when dropped.
struct Project {
    dir: PathBuf,
}

impl Project {
    fn new(test: &str) -> Self {
        let name = format!("crusty_import_{test}_{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("content")).expect("created");
        Self { dir }
    }

    fn files(&self) -> AssetFiles {
        AssetFiles::in_folder(self.dir.join("content"))
    }

    /// Writes a file below the project, whose content is in `content/`.
    fn write(&self, path: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let file = self.dir.join(path);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("created");
        std::fs::write(&file, bytes).expect("written");
        file
    }

    fn text(&self, path: &str) -> String {
        std::fs::read_to_string(self.dir.join(path)).expect(path)
    }

    fn delete_cache(&self) {
        std::fs::remove_dir_all(self.dir.join(".cache")).expect("there was a cache");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const TRIANGLE: &str = "mtllib sub/paint.mtl\nv 1 0 0\nv 0 1 0\nv 0 0 1\nusemtl red\nf 1 2 3\n";
const RED: &str = "newmtl red\nKd 1 0 0\n";

fn defeated() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../content/Defeated.fbx")
}

fn positions(model: &Model) -> Vec<Vec3> {
    let vertices = &model.meshes[0].vertices;
    vertices.iter().map(|v| v.position.into()).collect()
}

/// Collision is cooked from meshes, so Linux and Windows have to agree on every bit.
/// The hashes change with the reader, the format and the two files, and then
/// `IMPORT` needs another version.
#[test]
fn the_meshes_are_the_same_bytes_on_every_system() {
    // Copies, for a cache of their own: that of the project may have the old results.
    let project = Project::new("hashes");
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../content");
    let expected = [
        ("models/Duck.glb", 0xd6665995e47bbbb1),
        ("Defeated.fbx", 0xad59d4569b484f4b),
    ];
    for (source, hash) in expected {
        for file in [source.to_string(), ImportFile::path(source)] {
            let bytes = std::fs::read(content.join(&file)).expect(&file);
            project.write(&format!("content/{file}"), bytes);
        }
        let mesh = import::read(&project.files(), source).expect(source);
        let found = fnv1a_64(&mesh);
        assert_eq!(found, hash, "{source} is {found:#x}");
    }
}

#[test]
fn a_model_follows_its_source_its_settings_and_what_it_names() {
    let project = Project::new("follows");
    let files = project.files();
    project.write("content/models/a.obj", TRIANGLE);
    let read = || read_model(&files, "models\\a.obj").expect("reads");
    let color = |model: &Model| model.materials.first().map(|m| m.base_color_factor);
    // X right, Y up, Z to the back.
    assert_eq!(positions(&read()), [Vec3::Y, Vec3::Z, Vec3::NEG_X]);
    assert_eq!(color(&read()), None, "its material is not there");

    let before = contents(&files, "models/a.obj").expect("imported");
    let inputs = [
        "models/a.obj",
        "models/a.obj.import",
        "models/sub/paint.mtl",
    ];
    assert_eq!(before.inputs, inputs, "also those that are missing");
    project.write("content/models/sub/paint.mtl", RED);
    assert_eq!(color(&read()), Some([1.0, 0.0, 0.0, 1.0]));
    let after = contents(&files, "models/a.obj").expect("imported");
    assert_ne!(after.hash, before.hash);
    forget(&files, "models/a.obj").expect("forgotten");
    let again = contents(&files, "models/a.obj").expect("imported");
    assert_eq!(again, after, "the same import");
    let of_windows = TRIANGLE.replace("sub/", "sub\\");
    project.write("content/models/a.obj", of_windows);
    assert_eq!(color(&read()), Some([1.0, 0.0, 0.0, 1.0]));

    // Z up and Y to the front, which an OBJ has no word for.
    let edit = |change: fn(&mut ImportFile)| {
        ImportFile::edit(&files, "models/a.obj", change).expect("written")
    };
    edit(|import| import.settings.up_axis = UpAxis::ZUp);
    assert_eq!(positions(&read()), [Vec3::Y, Vec3::X, Vec3::Z]);
    edit(|import| import.settings.scale = 2.0);
    let twice = [Vec3::Y, Vec3::X, Vec3::Z].map(|v| v * 2.0);
    assert_eq!(positions(&read()), twice);
    project.delete_cache();
    assert_eq!(positions(&read()), twice);

    let path = "content/models/a.obj.import";
    let newer = project.text(path).replace("version: 1", "version: 2");
    project.write(path, &newer);
    let refused = read_model(&files, "models/a.obj")
        .map(|_| ())
        .expect_err("too new");
    assert!(refused.to_string().contains("version 2"), "{refused}");
    ImportFile::edit(&files, "models/a.obj", |_| {}).expect_err("would lose what is in it");
    assert_eq!(project.text(path), newer);
}

#[test]
fn a_source_is_added_with_all_that_it_needs() {
    let project = Project::new("added");
    let files = project.files();
    let from = project.write("elsewhere/a.obj", TRIANGLE);
    project.write("elsewhere/sub/paint.mtl", RED);
    let settings = MeshImportSettings::default();

    let added = add(&files, &from, "models", &settings).expect("added");
    assert_eq!(
        (added.source.as_str(), added.materials),
        ("models/a.obj", 1)
    );
    assert!(added.contents.has_mesh && added.contents.clips.is_empty());
    std::fs::remove_dir_all(project.dir.join("elsewhere")).expect("removed");
    project.delete_cache();
    let model = read_model(&files, "models/a.obj").expect("needs nothing from there");
    assert_eq!(model.materials.len(), 1);
    let import = ImportFile::read(&files, "models/a.obj").expect("reads");
    assert_eq!(import.materials[0].material_path, "models/a_red.material");
    let refused = move_asset(&files, "models/a.obj", "a.obj").expect_err("its paint stays");
    assert!(refused.to_string().contains("sub/paint.mtl"), "{refused}");
    move_asset(&files, "models/a.obj", "models/b.obj").expect("beside it");
    move_asset(&files, "models/b.obj", "models/a.obj").expect("and back");

    // Another file of that name gets its own, and nothing that is there is lost.
    let edited = project
        .text("content/models/a_red.material")
        .replace("red", "mine");
    project.write("content/models/a_red.material", &edited);
    let from = project.write("elsewhere/a.obj", TRIANGLE.replace("v 1", "v 3"));
    project.write("elsewhere/sub/paint.mtl", RED);
    let added = add(&files, &from, "models", &settings).expect("added");
    assert_eq!(added.source, "models/a_1.obj");
    assert_eq!(project.text("content/models/a.obj"), TRIANGLE);
    assert_eq!(project.text("content/models/a_red.material"), edited);
    project.write("elsewhere/sub/paint.mtl", "newmtl blue\n");
    let refused = add(&files, &from, "models", &settings).expect_err("another paint.mtl");
    assert!(refused.to_string().contains("sub/paint.mtl"), "{refused}");
    assert_eq!(project.text("content/models/sub/paint.mtl"), RED);

    // One that lies in the content folder already stays where it is.
    let from = project.write("content/b.obj", "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n");
    let added = add(&files, &from, "", &settings).expect("added");
    assert_eq!(added.source, "b.obj");

    // One can be called something else.
    let from = project.write("elsewhere/c.obj", "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n");
    let added = add_as(&files, &from, Some("tree.obj"), "", &settings).expect("added");
    assert_eq!(added.source, "tree.obj");
    assert!(!files.exists("c.obj"));
    // Another one there is not written over, nor is this one called `tree_1`.
    project.write("content/rock.obj", TRIANGLE);
    let refused = add_as(&files, &from, Some("rock.obj"), "", &settings).expect_err("taken");
    assert!(refused.to_string().contains("rock.obj"), "{refused}");
    assert_eq!(project.text("content/rock.obj"), TRIANGLE);
    assert!(!files.exists("rock_1.obj") && !files.exists("rock.obj.import"));

    let from = project.write("elsewhere/c.obj", TRIANGLE.replace("sub/", "../"));
    project.write("paint.mtl", RED);
    let refused = add(&files, &from, "models", &settings).expect_err("outside its folder");
    assert!(refused.to_string().contains("../paint.mtl"), "{refused}");
    assert!(!files.exists("models/c.obj"));

    // A copy that fails leaves no source that would be imported without its settings.
    let from = project.write("elsewhere/d.obj", TRIANGLE.replace("sub/", "full/"));
    project.write("elsewhere/full/paint.mtl", RED);
    project.write("content/models/full", "no folder");
    add(&files, &from, "models", &settings).expect_err("nowhere to put its material");
    assert!(!files.exists("models/d.obj") && !files.exists("models/d.obj.import"));
}

#[test]
fn a_source_with_nothing_in_it_is_an_error() {
    let project = Project::new("empty");
    let files = project.files();
    let empty = project.write("content/empty.obj", "v 0 0 0\n");
    import::read(&files, "empty.obj").expect_err("no mesh");
    let settings = MeshImportSettings::default();
    add(&files, &empty, "models", &settings).expect_err("no mesh");
    assert!(!files.exists("models/empty.obj.import"));
}

#[test]
fn no_edit_is_lost_when_many_come_at_once() {
    let project = Project::new("edits");
    let files = project.files();
    std::thread::scope(|threads| {
        for i in 0..16 {
            let files = &files;
            threads.spawn(move || {
                let clip = ImportedClip {
                    name: format!("{i}"),
                    source: String::new(),
                    take: Take {
                        seconds: 1.0,
                        keys: 2,
                        sum: 0.0,
                        shape: 0.0,
                    },
                    events: Vec::new(),
                };
                ImportFile::edit(files, "a.fbx", |import| import.clips.push(clip))
                    .expect("written");
            });
        }
    });
    let import = ImportFile::read(&files, "a.fbx").expect("reads");
    assert_eq!(import.clips.len(), 16);
}

#[test]
fn a_gltf_is_added_with_its_buffer() {
    let project = Project::new("gltf");
    let files = project.files();
    let bytes: Vec<u8> = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let gltf = r#"{"asset": {"version": "2.0"}, "buffers": [{"uri": "a%20b.bin", "byteLength": 36}],
        "bufferViews": [{"buffer": 0, "byteLength": 36}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0, 0, 0], "max": [1, 1, 0]}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 0}}]}],
        "nodes": [{"mesh": 0}], "scenes": [{"nodes": [0]}]}"#;
    let from = project.write("elsewhere/a.gltf", gltf);
    let buffer = project.write("elsewhere/a b.bin", &bytes);
    add(&files, &from, "", &Default::default()).expect("added");
    assert!(files.exists("a b.bin"));
    std::fs::remove_file(self::beside_content(&project, "a b.bin")).expect("removed");
    let missing = read_model(&files, "a.gltf")
        .map(|_| ())
        .expect_err("no buffer");
    assert!(
        missing.to_string().contains("'a b.bin' is missing"),
        "{missing}"
    );

    project.write("content/a b.bin", &bytes);
    read_model(&files, "a.gltf").expect("there again");
    // It is there and can be read, but another computer has no such path.
    let path = buffer.to_string_lossy().replace('\\', "/");
    let absolute = gltf.replace("a%20b.bin", &path);
    let refused = files_named_in("b.gltf", absolute.as_bytes()).expect_err("absolute");
    assert!(refused.to_string().contains("no path from"), "{refused}");
    let from = project.write("elsewhere/b.gltf", absolute);
    add(&files, &from, "", &Default::default()).expect_err("absolute");
}

/// The mesh is made without its pictures, and another picture does not make it again.
#[test]
fn the_pictures_of_a_gltf_are_in_its_materials_alone() {
    let project = Project::new("gltf_pictures");
    let files = project.files();
    let bytes: Vec<u8> = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let gltf = r#"{"asset": {"version": "2.0"}, "buffers": [{"uri": "a.bin", "byteLength": 36}],
        "bufferViews": [{"buffer": 0, "byteLength": 36}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0, 0, 0], "max": [1, 1, 0]}],
        "images": [{"uri": "grey%20one.png"}], "textures": [{"source": 0}],
        "materials": [{"name": "plain"}, {"name": "paint",
            "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 0}, "material": 1}]}],
        "nodes": [{"mesh": 0}], "scenes": [{"nodes": [0]}]}"#;
    let from = project.write("elsewhere/a.gltf", gltf);
    project.write("elsewhere/a.bin", &bytes);
    let paint = |path: &str, grey: u8| {
        let picture = image::GrayAlphaImage::from_pixel(64, 64, image::LumaA([grey, 128]));
        picture.save(project.dir.join(path)).expect("saved");
    };
    paint("elsewhere/grey one.png", 90);

    let added = add(&files, &from, "", &Default::default()).expect("added");
    assert_eq!(added.materials, 2);
    assert!(files.exists("grey one.png"), "the source names it");
    let folder = project.dir.join("content");
    let exported = image::open(folder.join("a_paint_albedo.png")).expect("exported");
    assert_eq!(exported.to_rgba8().get_pixel(9, 9).0, [90, 90, 90, 128]);
    let plain = project.text("content/a_plain.material");
    assert!(plain.contains("albedo_texture: \"\""), "{plain}");

    let mesh = import::read(&files, "a.gltf").expect("imported");
    assert!(mesh.len() < 64 * 64, "{} bytes", mesh.len());
    assert_eq!(added.contents.inputs, ["a.bin", "a.gltf", "a.gltf.import"]);
    paint("content/grey one.png", 200);
    let again = run(&folder, "a.gltf", |_| true).expect("kept");
    assert!(!again.ran);
    std::fs::remove_file(folder.join("a.bin")).expect("removed");
    let refused = move_asset(&files, "a.gltf", "b/a.gltf").expect_err("its picture stays");
    assert!(refused.to_string().contains("grey one.png"), "{refused}");
    project.write("content/a.bin", &bytes);
    std::fs::remove_file(folder.join("grey one.png")).expect("removed");
    project.delete_cache();
    assert_eq!(
        import::read(&files, "a.gltf").expect("needs no picture"),
        mesh
    );

    // To add it needs all, for all is copied.
    std::fs::remove_file(project.dir.join("elsewhere/grey one.png")).expect("removed");
    let bare = MeshImportSettings {
        import_materials: false,
        ..Default::default()
    };
    for settings in [Default::default(), bare] {
        add(&files, &from, "c", &settings).expect_err("no picture");
        assert!(!folder.join("c").exists());
    }
}

fn beside_content(project: &Project, path: &str) -> PathBuf {
    project.dir.join("content").join(path)
}

#[test]
fn a_clip_keeps_its_name_and_its_events() {
    let project = Project::new("events");
    let files = project.files();
    let settings = MeshImportSettings {
        scale: 0.01,
        animation_only: true,
        ..Default::default()
    };
    let added = add(&files, &defeated(), "", &settings).expect("added");
    // Mixamo calls every clip `mixamo.com`.
    let only = Contents {
        has_mesh: false,
        clips: vec!["Defeated".to_string()],
        missing: vec![],
        ..added.contents.clone()
    };
    assert_eq!((added.contents, added.materials), (only, 0));
    assert!(read_model(&files, "Defeated.fbx").is_err());

    let (bones, mut clips) = read_clips(&files, "Defeated.fbx").expect("reads");
    assert_eq!((bones.len(), clips.len()), (added.bones, 1));
    clips[0].events.push(AnimEventMarker {
        time_seconds: 0.5,
        name: "fall".to_string(),
    });
    save_events(&files, "Defeated.fbx", &bones, &clips).expect("saved");
    let path = "content/Defeated.fbx.import";
    // A clip is told by what it looks like in the source, whatever the scale here.
    let recorded = project.text(path);
    record_clips(&files, "Defeated.fbx").expect("nothing to do");
    assert_eq!(project.text(path), recorded);
    let renamed = project.text(path).replace("\"Defeated\"", "\"Fall\"");
    project.write(path, renamed);
    project.delete_cache();
    let (_, read) = read_anim(&files, "Defeated.fbx#Fall").expect("reads");
    assert_eq!((read.len(), &read[0].events), (1, &clips[0].events));
    let gone = read_anim(&files, "Defeated.fbx#Defeated")
        .map(|_| ())
        .expect_err("renamed");
    assert!(gone.to_string().contains("Fall"), "{gone}");

    // Moved and deleted together with what was decided about it.
    move_asset(&files, "Defeated.fbx", "Falls.fbx").expect("moved");
    let (_, read) = read_anim(&files, "Falls.fbx#Fall").expect("reads");
    assert_eq!(read[0].events, clips[0].events);
    project.write("content/Other.fbx.import", "somebody's");
    move_asset(&files, "Falls.fbx", "Other.fbx").expect_err("would lose that");
    delete_asset(&files, "Falls.fbx").expect("deleted");
    assert!(!files.exists("Falls.fbx") && !files.exists("Falls.fbx.import"));
}

#[test]
fn every_part_of_a_mesh_has_a_slot() {
    let project = Project::new("slots");
    let (red, blue) = ("usemtl red\nf 1 2 3\n", "usemtl blue\nf 3 2 1\n");
    let vertices = "mtllib a.mtl\nv 1 0 0\nv 0 1 0\nv 0 0 1\n";
    let parts = format!("{vertices}o a\n{blue}o b\n{red}o c\n{red}");
    let from = project.write("elsewhere/a.obj", parts);
    project.write("elsewhere/a.mtl", format!("{RED}newmtl blue\nKd 0 0 1\n"));
    let files = project.files();
    add(&files, &from, "", &Default::default()).expect("added");
    let slots = ImportFile::read(&files, "a.obj").expect("reads").materials;
    let names: Vec<&str> = slots.iter().map(|slot| slot.name.as_str()).collect();
    assert_eq!(names, ["blue", "red", "red"]);
    assert_eq!(slots[2].material_path, "a_red.material");
}

#[test]
fn a_rename_never_takes_the_place_of_another_asset() {
    let project = Project::new("rename");
    let files = project.files();
    for (path, text) in [("a.fbx", "a"), ("a.fbx.import", "of a"), ("b.fbx", "b")] {
        project.write(&format!("content/{path}"), text);
    }
    move_asset(&files, "b.fbx", "a.fbx").expect_err("taken");
    if !files.exists("A.fbx") {
        project.write("content/A.fbx", "another");
        move_asset(&files, "a.fbx", "A.fbx").expect_err("another file on this system");
        assert_eq!(project.text("content/A.fbx"), "another");
        std::fs::remove_file(beside_content(&project, "A.fbx")).expect("removed");
    }
    move_asset(&files, "a.fbx", "A.fbx").expect("only the case is another");
    assert_eq!(project.text("content/A.fbx"), "a");
    assert_eq!(project.text("content/A.fbx.import"), "of a");
}

#[test]
fn what_is_new_in_a_source_is_recorded_and_what_is_gone_is_missed() {
    let project = Project::new("recorded");
    let files = project.files();
    // As somebody copies it there.
    let source = std::fs::read(defeated()).expect("reads");
    project.write("content/a.fbx", source);
    record_clips(&files, "a.fbx").expect("recorded");
    let import = "content/a.fbx.import";
    let recorded = project.text(import);
    assert!(recorded.contains("name: \"a\""), "{recorded}");
    record_clips(&files, "a.fbx").expect("nothing to do");
    assert_eq!(project.text(import), recorded);

    ImportFile::edit(&files, "a.fbx", |import| {
        let mut gone = import.clips[0].clone();
        (gone.name, gone.source) = ("Walk".to_string(), "Walk".to_string());
        import.clips.push(gone);
    })
    .expect("written");
    record_clips(&files, "a.fbx").expect("that one stays");
    let contents = contents(&files, "a.fbx").expect("the others are there");
    assert_eq!(
        (&*contents.clips, &*contents.missing),
        (&["a".into()][..], &["Walk".into()][..])
    );
    read_model(&files, "a.fbx").expect("so is the mesh");
    let gone = import::read(&files, "a.fbx#Walk").expect_err("it is gone");
    assert!(gone.to_string().contains("a.fbx.import"), "{gone}");
    let unknown = import::read(&files, "a.fbx#Run").expect_err("it never was there");
    assert!(unknown.to_string().contains("no clip 'Run'"), "{unknown}");
    let refused = for_the_pak(&files, "a.fbx")
        .map(drop)
        .expect_err("a game without it");
    assert!(refused.to_string().contains("a.fbx.import"), "{refused}");
}

#[test]
fn a_package_gets_what_the_game_asks_for() {
    let project = Project::new("package");
    let files = project.files();
    let settings = MeshImportSettings::default();
    add(&files, &defeated(), "", &settings).expect("added");
    let packed = for_the_pak(&files, "Defeated.fbx").expect("packed");
    let packed: BTreeMap<_, _> = packed.into_iter().collect();
    let names: Vec<&str> = packed.keys().map(String::as_str).collect();
    let expected = [
        "Defeated.fbx#Defeated.anim",
        "Defeated.fbx.import",
        "Defeated.fbx.mesh",
    ];
    assert_eq!(names, expected);
    for name in ["Defeated.fbx", "Defeated.fbx#Defeated"] {
        let product = product(name).expect("an import");
        assert_eq!(packed[&product], import::read(&files, name).expect(name));
    }
    let mesh = &packed["Defeated.fbx.mesh"];
    let mesh = load_mesh_binary_from_bytes(mesh, "Defeated.fbx").expect("a mesh");
    let import = ImportFile::parse(&packed["Defeated.fbx.import"]).expect("reads");
    let slots: Vec<&str> = import.materials.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(slots, ["Beta_HighLimbsGeoSG3", "Beta_Joints_MAT1"]);
    assert_eq!(import.materials.len(), mesh.meshes.len());
    assert!(
        import.clips.is_empty(),
        "the clips have their events in them"
    );
}

fn clip(name: &str, x: f32) -> RawAnimationClip {
    RawAnimationClip {
        name: name.to_string(),
        duration_seconds: 1.0,
        channels: vec![AnimationChannel {
            bone_index: 0,
            position_keys: vec![(0.0, Vec3::X * x)],
            rotation_keys: vec![(0.0, Quat::IDENTITY)],
            scale_keys: vec![],
        }],
        events: vec![],
    }
}

/// The names that the clips get, and for each the first key of what it is.
fn named(recorded: &[ImportedClip], found: &[RawAnimationClip]) -> Vec<(String, f32)> {
    let named = name_clips(recorded, found, "file").expect("each is found");
    let key = |clip: &RawAnimationClip| clip.channels[0].position_keys[0].1.x;
    let names = named.into_iter().zip(found);
    let mut names: Vec<_> = names.map(|(named, clip)| (named.name, key(clip))).collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    names
}

#[test]
fn a_clip_is_never_another_one() {
    let is = |name: &str, x: f32| (name.to_string(), x);
    let found = [clip("Walk", 1.0), clip("walk", 2.0), clip("Walk", 3.0)];
    let recorded = name_clips(&[], &found, "file").expect("named");
    let walks = [is("Walk", 1.0), is("Walk-3", 3.0), is("walk-2", 2.0)];
    assert_eq!(named(&[], &found), walks);

    // In another order, with a new one before them, and with the last bit off.
    let [a, b, c] = found.clone();
    let other = clip("Walk", 9.0);
    let near = clip("Walk", 1.000_000_1);
    let moved = [other.clone(), c.clone(), b.clone(), near];
    let mut expected = walks.to_vec();
    expected[0].1 = 1.000_000_1;
    expected.insert(2, is("Walk-4", 9.0));
    let mut found = named(&recorded, &moved);
    found.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(found, expected);

    // One of two that share a name is gone, or is another one now.
    let two = [is("Walk", 1.0), is("walk-2", 2.0)];
    assert_eq!(named(&recorded, &[a.clone(), b.clone()]), two);
    let three = [is("Walk", 1.0), is("Walk-4", 9.0), is("walk-2", 2.0)];
    assert_eq!(named(&recorded, &[a.clone(), b.clone(), other]), three);
    // To the left and to the right have the same sizes.
    let left = clip("Walk", -3.0);
    let three = [is("Walk", 1.0), is("Walk-4", -3.0), is("walk-2", 2.0)];
    assert_eq!(named(&recorded, &[a.clone(), b.clone(), left]), three);

    // The only clip of its name may change: that is a better version of it.
    let recorded = name_clips(&[], &[clip("Run", 1.0)], "file").expect("named");
    assert_eq!(named(&recorded, &[clip("Run", 5.0)]), [is("Run", 5.0)]);

    let broken = [clip("Run", f32::NAN)];
    assert!(
        name_clips(&[], &broken, "file").is_err(),
        "never like itself"
    );

    // Equal ones cannot be told apart, and need not be.
    let twins = [clip("Run", 1.0), clip("Run", 1.0)];
    let recorded = name_clips(&[], &twins, "file").expect("named");
    assert_eq!(named(&recorded, &twins), [is("Run", 1.0), is("Run-2", 1.0)]);
}

#[test]
fn a_clip_gets_a_name_that_can_be_a_file() {
    let found = [
        clip("mixamo.com", 1.0),
        clip("Take 001", 2.0),
        clip("Armature|Walk", 3.0),
        clip("file-2", 4.0),
    ];
    let names: Vec<String> = named(&[], &found)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, ["Armature_Walk", "file", "file-2", "file-2-2"]);

    let mut recorded = name_clips(&[], &found, "file").expect("named");
    recorded[1].name = "FILE".to_string();
    assert!(
        name_clips(&recorded, &found, "file").is_err(),
        "one name, twice"
    );
    recorded[1].name = "a#b".to_string();
    assert!(name_clips(&recorded, &found, "file").is_err(), "no name");
}

#[test]
fn a_clip_is_labelled_by_its_own_name() {
    assert_eq!(asset_label("anims/moves.fbx#Walk"), "Walk");
    assert_eq!(asset_label("anims/moves.fbx"), "moves");
    assert_eq!(asset_label("anims/Idle.anim"), "Idle");
}

#[test]
fn replacement_is_bound_to_the_reviewed_file_and_settings() -> Result<(), Box<dyn Error>> {
    let project = Project::new("replace");
    let root = project.dir.join("content");
    let input = project.write("tree.obj", TRIANGLE);
    let old = project.write("content/tree.obj", "old");
    let review = Replacement::review(&root, &input, &old)?;
    let replace = || review.model(&project.files(), &Default::default());
    project.write("content/tree.obj", "another editor's work");
    assert!(replace().is_err());
    assert_eq!(project.text("content/tree.obj"), "another editor's work");
    project.write("content/tree.obj", "old");
    project.write("content/tree.obj.import", "new settings");
    assert!(replace().is_err());
    assert_eq!(project.text("content/tree.obj.import"), "new settings");
    assert_eq!(project.text("content/tree.obj"), "old");
    assert!(Replacement::review(&root, &old, &old).is_err());
    assert!(Replacement::review(&root, &old, &input).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn replacement_refuses_links_out_of_content() -> Result<(), Box<dyn Error>> {
    let project = Project::new("replace_link");
    let root = project.dir.join("content");
    let input = project.write("tree.ron", "new");
    let target = project.write("content/tree.ron", "old");
    let other = project.write("other.ron", "other");
    let review = Replacement::review(&root, &input, &target)?;
    std::fs::remove_file(&target)?;
    std::os::unix::fs::symlink(&other, &target)?;
    assert!(review.copy().is_err());
    assert!(Replacement::review(&root, &input, &target).is_err());
    assert_eq!(project.text("other.ron"), "other");
    Ok(())
}

#[test]
fn failed_model_replacement_restores_settings() -> Result<(), Box<dyn Error>> {
    let project = Project::new("restore_settings");
    let root = project.dir.join("content");
    let input = project.write("tree.obj", TRIANGLE);
    project.write("sub/paint.mtl", RED);
    let old = project.write("content/tree.obj", "original");
    let files = project.files();
    ImportFile::edit(&files, "tree.obj", |_| {})?;
    let saved = project.text("content/tree.obj.import");
    let review = Replacement::review(&root, &input, &old)?;
    let permissions = old.metadata()?.permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    std::fs::set_permissions(&old, readonly)?;
    let result = review.model(&files, &Default::default());
    std::fs::set_permissions(&old, permissions)?;
    let error = result.expect_err("the source is read-only");
    assert_eq!(
        error.downcast_ref::<std::io::Error>().map(|e| e.kind()),
        Some(std::io::ErrorKind::PermissionDenied)
    );
    assert_eq!(project.text("content/tree.obj"), "original");
    assert_eq!(project.text("content/tree.obj.import"), saved);
    Ok(())
}
