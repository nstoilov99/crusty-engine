//! `--headless` end to end, on the built binary: a run writes the frames it
//! was asked for, passes Vulkan validation, and a second run with the same
//! arguments writes the same bytes.
//!
//! Built with `--features editor` the same test drives the editor.
//!
//! Needs a Vulkan device (Mesa's lavapipe will do). Without one the tests
//! skip, unless `CRUSTY_REQUIRE_GPU_TESTS` is set, as it is in the Linux CI
//! job: there a missing device is a failure, not a quiet pass.

mod common;

use common::{
    client, client_with_anti_aliasing, repo_root, vulkan_support, Client, CLIENTS_AT_ONCE,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

const FRAMES: &[&str] = &["frame_00000.png", "frame_00015.png", "frame_00029.png"];

/// Too many at once run a PC out of memory, and then they crash. A started
/// client keeps its place until the test lets go of it, not until it ends: these
/// end at their arguments, before they have a device.
#[test]
fn only_so_many_clients_run_at_once() {
    let (running, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|threads| {
        for _ in 0..3 * CLIENTS_AT_ONCE {
            threads.spawn(|| {
                let mut command = client();
                command.stdout(Stdio::null()).stderr(Stdio::null());
                let started = command.args(["--size", "wide"]).spawn();
                let mut client = started.expect("the client starts");
                most.fetch_max(running.fetch_add(1, SeqCst) + 1, SeqCst);
                std::thread::sleep(Duration::from_millis(20));
                assert!(!client.wait().expect("the client ends").success());
                running.fetch_sub(1, SeqCst);
            });
        }
    });
    let most = most.into_inner();
    assert!((1..=CLIENTS_AT_ONCE).contains(&most), "{most} at once");
}

/// Run 30 frames of the client headless, capturing `frames` into `dir`, and
/// return every file it wrote.
fn capture(scene: &str, dir: &Path, frames: &str, validate: bool) -> BTreeMap<String, Vec<u8>> {
    capture_from(&repo_root(), scene, dir, frames, validate)
}

/// [`capture`] of the game whose files are found from the folder `game`.
fn capture_from(
    game: &Path,
    scene: &str,
    dir: &Path,
    frames: &str,
    validate: bool,
) -> BTreeMap<String, Vec<u8>> {
    let mut command = client_with_anti_aliasing();
    command
        .current_dir(game)
        .args(["--scene", scene, "--size", "640x360"])
        .args(["--frames", "30", "--capture-frames", frames, "--capture"])
        .arg(dir);
    files_of(command, dir, validate).0
}

/// Runs a client that captures into `dir`, and gives every file it wrote and what it said.
fn files_of(
    mut command: Client,
    dir: &Path,
    validate: bool,
) -> (BTreeMap<String, Vec<u8>>, String) {
    let _ = std::fs::remove_dir_all(dir);
    if validate {
        command.arg("--validate");
    }
    let output = command.output().expect("the client starts");
    assert!(
        output.status.success(),
        "{command:?} failed ({}):\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let files = std::fs::read_dir(dir)
        .expect("capture directory")
        .map(|entry| {
            let path = entry.expect("directory entry").path();
            let name = path.file_name().expect("file name").to_string_lossy();
            (name.into_owned(), std::fs::read(&path).expect("readable"))
        })
        .collect();
    (files, String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The `counters` entry of `counters.json` for one frame.
fn counters_of(files: &BTreeMap<String, Vec<u8>>, frame: u64) -> serde_json::Value {
    let file: serde_json::Value =
        serde_json::from_slice(&files["counters.json"]).expect("counters.json is JSON");
    file["frames"]
        .as_array()
        .expect("a frames array")
        .iter()
        .find(|entry| entry["frame"] == frame)
        .unwrap_or_else(|| panic!("no counters for frame {frame}"))["counters"]
        .clone()
}

fn same_bytes_twice(scene: &str, name: &str) {
    let Some(validate) = vulkan_support() else {
        return;
    };
    let tracked = [
        "editor_layout_crusty.ron",
        "window_config.ron",
        "project.ron",
    ];
    let read_tracked = || tracked.map(|file| std::fs::read(repo_root().join(file)).ok());
    let tracked_before = read_tracked();

    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let first = capture(scene, &dir.join("first"), "0,15,29", validate);
    let second = capture(scene, &dir.join("second"), "0,15,29", validate);

    let mut expected: Vec<&str> = FRAMES.to_vec();
    expected.push("counters.json");
    expected.sort_unstable();
    assert_eq!(
        first.keys().map(String::as_str).collect::<Vec<_>>(),
        expected
    );

    // A blank frame would also be the same twice: make sure something drew.
    for (frame, file) in [0, 15, 29].into_iter().zip(FRAMES) {
        let counters = counters_of(&first, frame);
        assert!(counters["draw_calls"].as_u64() > Some(0), "{counters}");
        assert!(
            counters["gpu_memory_bytes"].as_u64() > Some(0),
            "{counters}"
        );
        assert!(first[*file].len() > 4096, "{file} looks blank");
    }

    for (file, bytes) in &first {
        assert!(
            second.get(file) == Some(bytes),
            "{scene}: {file} differs between two runs (see {})",
            dir.display()
        );
    }

    // Reading a frame back must not change what later frames are: frame 29
    // is the same whether or not frames 0 and 15 were captured before it.
    let alone = capture(scene, &dir.join("alone"), "29", validate);
    assert!(
        alone[FRAMES[2]] == first[FRAMES[2]],
        "{scene}: frame 29 depends on which earlier frames were captured"
    );
    assert_eq!(counters_of(&alone, 29), counters_of(&first, 29));

    assert!(
        tracked_before == read_tracked(),
        "a headless run changed a tracked configuration file"
    );
}

#[test]
fn locomotion_demo_is_the_same_twice() {
    same_bytes_twice("scenes/locomotion_demo.scene", "headless-locomotion");

    // The standalone client plays the scene, so time must be seen to pass:
    // a run frozen on its first frame would also be "the same twice". (The
    // editor stays in Edit mode, where the scene holds still.)
    if !cfg!(feature = "editor") && vulkan_support().is_some() {
        let first = Path::new(env!("CARGO_TARGET_TMPDIR")).join("headless-locomotion/first");
        let frame = |name: &str| std::fs::read(first.join(name)).expect("captured");
        assert!(
            frame(FRAMES[0]) != frame(FRAMES[2]),
            "nothing moved in 30 frames"
        );
    }
}

/// What nothing names leaves after some seconds. What the scene names must not.
#[test]
fn a_scene_keeps_its_materials() {
    let Some(validate) = vulkan_support() else {
        return;
    };
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("headless-keeps");
    let mut command = client_with_anti_aliasing();
    command
        // No picture is compared, and with it lavapipe can break its heap (CRU-255).
        .env_remove("LP_NATIVE_VECTOR_WIDTH")
        .args(["--scene", "scenes/main.scene"])
        .args(["--size", "64x36", "--frames", "621"])
        .args(["--capture-frames", "10,620", "--capture"])
        .arg(&dir);
    let (files, said) = files_of(command, &dir, validate);
    let memory = |frame| counters_of(&files, frame)["gpu_memory_bytes"].as_u64();
    assert!(memory(10).is_some() && memory(10) == memory(620));
    // Nor may they leave and come back.
    let mut loaded: Vec<_> = said
        .lines()
        .filter(|l| l.contains("Loaded material"))
        .collect();
    let all = loaded.len();
    loaded.sort_unstable();
    loaded.dedup();
    assert!(all > 0 && loaded.len() == all, "{said}");
}

/// The streamed world: cells and collision chunks load through the streamer.
#[test]
fn streamed_greybox_world_is_the_same_twice() {
    same_bytes_twice("scenes/greybox.scene", "headless-greybox");
}

/// The game has gravity and time step from the project, so it stops on one that
/// it cannot read.
#[cfg(not(feature = "editor"))]
#[test]
fn the_game_reads_the_settings_of_its_project() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = common::project::project("headless-project", &[]);
    let run = |project: &str| {
        std::fs::write(dir.join("project.ron"), project).expect("writable");
        let mut game = common::client();
        game.current_dir(&dir);
        let run = game.args(["--scene", "scenes/demo.scene"]).output();
        run.expect("the client starts")
    };
    let good = run("(gravity_z: -1.62)");
    assert!(good.status.success(), "{}", common::stderr(&good));
    let without_physics = run(r#"(plugins: [(id: "physics_rapier", enabled: false)])"#);
    let error = common::stderr(&without_physics);
    assert!(
        !without_physics.status.success() && error.contains("physics_rapier"),
        "{error}"
    );
    let bad = run("(gravity_z: down)");
    assert!(!bad.status.success());
    let error = common::stderr(&bad);
    assert!(error.contains("project.ron"), "{error}");
}

/// Every kind of file must be read from the pak: one that is not is missing
/// from the frame, for there is no folder to find it in. The pak has what the
/// models are imported as, and not the models.
#[cfg(not(feature = "editor"))]
#[test]
fn a_game_in_a_pak_draws_what_it_draws_from_the_folder() {
    let Some(validate) = vulkan_support() else {
        return;
    };
    let dir = common::scratch("headless-pak");
    let content = dir.join("content");
    common::copy_folder(&repo_root().join("content"), &content);
    // As the packager does, but with all of it.
    let project = repo_root().join("project.ron");
    std::fs::copy(project, content.join("project.ron")).expect("project.ron");
    let program = Path::new(env!("CARGO_BIN_EXE_game"));
    let other = program.with_file_name("game.pak");
    assert!(!other.exists(), "every run reads {}", other.display());
    let game = dir.join("game");
    let pack = || {
        let _ = std::fs::create_dir(&game);
        rust_engine::engine::assets::import::pack_directory(&content, &game.join("game.pak"))
            .expect("packed");
    };
    pack();
    let pak = rust_engine::engine::assets::pak::PakReader::open(&game.join("game.pak"));
    for path in pak.expect("opens").paths() {
        let source = [".fbx", ".glb", ".gltf", ".obj"].iter();
        assert!(!source.into_iter().any(|e| path.ends_with(e)), "{path}");
    }
    // The particles of `main` are drawn in the order that threads made them, so
    // only its first frame, which has none, is the same twice.
    let scenes = [
        ("locomotion_demo", "0,29"),
        ("main", "0"),
        ("greybox", "0,29"),
    ];
    std::thread::scope(|threads| {
        for (scene, frames) in scenes {
            let (dir, game) = (dir.join(scene), &game);
            threads.spawn(move || {
                let path = format!("scenes/{scene}.scene");
                let folder = capture(&path, &dir.join("folder"), frames, validate);
                let pak = capture_from(game, &path, &dir.join("pak"), frames, validate);
                let drawn = &counters_of(&folder, 0)["draw_calls"];
                assert!(drawn.as_u64() > Some(1), "{scene}: {drawn} draws");
                assert!(folder.keys().eq(pak.keys()));
                for (file, bytes) in &folder {
                    assert!(pak[file] == *bytes, "{file} differs in {}", dir.display());
                }
            });
        }
    });

    // What `verify --packaged` relies on: a run fails when it reads a file that
    // is not there, whether or not that shows in a frame.
    let material = "models/Duck_blinn3-fx.material";
    std::fs::remove_file(content.join(material)).expect(material);
    pack();
    let output = common::client()
        .current_dir(&game)
        .args(["--scene", "scenes/main.scene", "--frames", "2"])
        .output()
        .expect("the client starts");
    let stderr = common::stderr(&output);
    assert!(
        !output.status.success() && stderr.contains(material),
        "{stderr}"
    );
}

/// Also a client without networking, which has no other place for its numbers.
#[cfg(not(feature = "editor"))]
#[test]
fn a_game_in_a_pak_reads_its_tables() {
    use game_shared::table::{types, CheckedTable};
    use rust_engine::engine::assets::pak::{self, Source};
    use rust_engine::engine::assets::tables;
    if vulkan_support().is_none() {
        return;
    }
    let dir = common::scratch("headless-tables");
    let path = types()[0].path;
    let ours = std::fs::read_to_string(repo_root().join("content").join(path)).expect(path);
    let text = ours.replace("cooldown_secs: 8.0", "cooldown_secs: 6.5, note: 1");
    let hash = CheckedTable::parse(&text, types()).expect("right").hash();
    let packed = tables::to_binary(text.as_bytes(), types()).expect("right");
    assert!(!packed.windows(4).any(|bytes| bytes == b"note"));
    let cut = packed[..packed.len() / 2].to_vec();

    let scene = "scenes/empty.scene";
    let run = |table: Vec<u8>| {
        let empty = r#"(version: "1.0", name: "a", entities: [])"#;
        let input = std::fs::read(repo_root().join("content/input/default.input"));
        let files = [
            (path, table),
            (scene, empty.into()),
            ("input/default.input", input.expect("there")),
            ("project.ron", "()".into()),
        ];
        let files = files.map(|(path, file)| (path.to_string(), Source::Bytes(file)));
        let pak = pak::to_bytes(&files.into(), Some(scene)).expect("packed");
        std::fs::write(dir.join("game.pak"), pak).expect("written");
        let mut game = common::client();
        let run = game.current_dir(&dir).args(["--frames", "1"]).output();
        let run = run.expect("the client starts");
        assert!(run.status.success(), "{}", common::stderr(&run));
        (
            String::from_utf8_lossy(&run.stdout).into_owned(),
            common::stderr(&run),
        )
    };
    let (said, _) = run(packed);
    let line = format!("table {path}: 4 rows, hash {hash:016x}");
    assert!(said.lines().any(|said| said == line), "{line}\n{said}");
    let (_, said) = run(cut);
    assert!(said.contains(&format!("'{path}': ")), "{said}");
}

#[test]
fn an_unknown_scene_or_bad_argument_is_an_error() {
    if vulkan_support().is_none() {
        return;
    }
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_game"))
            .current_dir(repo_root())
            .args(args)
            .output()
            .expect("the client starts")
    };
    let bad_size = run(&["--headless", "--size", "wide"]);
    assert!(!bad_size.status.success());
    assert!(String::from_utf8_lossy(&bad_size.stderr).contains("--size"));

    // Both builds refuse a scene they cannot find; with a window the
    // standalone client would fall back to its test world instead.
    let missing = run(&["--headless", "--scene", "scenes/no_such.scene"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no_such"));
}
