//! What a scene looks like, for its card on the start screen and in the asset
//! browser: the viewport as it was when the scene was last saved, kept in
//! `.thumbnails/`. The samples and the templates come with a picture.

use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use super::asset_browser::RgbaImage;
use super::scene_template::SceneTemplate;
use crate::engine::assets::asset_source::{self, content_key};
use crate::engine::rendering::frame_packet::CapturedFrame;
use crate::engine::utils::user_files;

const DIR: &str = ".thumbnails";
const SIZE: [u32; 2] = [480, 270];
const FRAMES_TO_LOAD: u32 = 120;
/// What a square has to cut from each side of a picture, as a part of its width.
pub const SQUARE_CUT: f32 = (1.0 - 9.0 / 16.0) / 2.0;

/// The graph sample again, as a square.
pub const GRAPH_SQUARE: &str = "graphs/runner_demo.graph/square";

/// What a scene's picture is known by, however the path of the scene is spelled.
pub fn key(scene: &str) -> String {
    content_key(scene)
}

/// The picture of the scene with this [`key`], of a
/// [template](SceneTemplate::picture), or of a sample that is not a scene.
pub fn load(key: &str) -> Option<RgbaImage> {
    let own = file(key).and_then(|file| image::open(file).ok());
    let image = own.or_else(|| image::load_from_memory(shipped(key)?).ok())?;
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(RgbaImage {
        size,
        rgba: rgba.into_raw(),
    })
}

/// Keeps the middle of `frame`, which is from `at`, as the picture of the scene
/// with this [`key`].
pub fn save(
    key: &str,
    frame: CapturedFrame,
    at: SystemTime,
) -> Result<(), Box<dyn std::error::Error>> {
    let Some(file) = file(key) else {
        return Ok(());
    };
    let [width, height] = frame.size;
    let frame = image::RgbaImage::from_raw(width, height, frame.rgba).ok_or("too few pixels")?;
    let picture = image::DynamicImage::from(frame).resize_to_fill(
        SIZE[0],
        SIZE[1],
        image::imageops::FilterType::Triangle,
    );
    let mut png = Cursor::new(Vec::new());
    picture
        .to_rgb8()
        .write_to(&mut png, image::ImageFormat::Png)?;
    std::fs::create_dir_all(file.parent().ok_or("no folder")?)?;
    Ok(replace(&file, png.get_ref(), at)?)
}

/// Not `atomic_write`, which follows a link to a file: nobody asked for this
/// write, so it must not reach a file that is not a picture.
fn replace(file: &Path, png: &[u8], at: SystemTime) -> std::io::Result<()> {
    // With `.png`: a scene's own new file has the same name without it.
    let new = file.with_extension(format!("png.{}.tmp", std::process::id()));
    write_new(&new, png, at)
        .and_then(|()| std::fs::rename(&new, file))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&new);
        })
}

/// Its time is that of the frame: the scene may have been saved again since.
fn write_new(file: &Path, png: &[u8], at: SystemTime) -> std::io::Result<()> {
    // From a run that was stopped in the middle.
    let _ = std::fs::remove_file(file);
    let mut file = std::fs::File::create_new(file)?;
    file.write_all(png)?;
    file.set_modified(at)
}

/// `None` for a scene outside the content folder, whose picture would land
/// outside [`DIR`], and in a run that leaves the files of the user alone.
fn file(key: &str) -> Option<PathBuf> {
    let mut parts = Path::new(key).components();
    let inside = !key.is_empty() && parts.all(|part| matches!(part, Component::Normal(_)));
    (inside && !user_files::ignored()).then(|| Path::new(DIR).join(format!("{key}.png")))
}

/// Whether the scene has no picture, or was saved after it.
fn is_outdated(key: &str, scene: &str) -> bool {
    let changed = |file: &Path| file.metadata().and_then(|data| data.modified()).ok();
    let Some(scene) = changed(&asset_source::resolve(scene)) else {
        return false;
    };
    match file(key).map(|file| changed(&file)) {
        None => false,
        Some(None) => shipped(key).is_none(),
        Some(Some(picture)) => picture <= scene,
    }
}

fn shipped(key: &str) -> Option<&'static [u8]> {
    let picture: &[u8] = match key {
        "scenes/locomotion_demo.scene" => include_bytes!("scene_pictures/locomotion.png"),
        "scenes/greybox.scene" => include_bytes!("scene_pictures/greybox.png"),
        "scenes/main.scene" => include_bytes!("scene_pictures/main.png"),
        "graphs/runner_demo.graph" => include_bytes!("scene_pictures/graph.png"),
        GRAPH_SQUARE => include_bytes!("scene_pictures/graph_square.png"),
        _ if key == SceneTemplate::Basic.picture() => include_bytes!("scene_pictures/basic.png"),
        _ if key == SceneTemplate::Empty.picture() => include_bytes!("scene_pictures/empty.png"),
        _ => return None,
    };
    Some(picture)
}

/// A frame's viewport, asked for as the picture of a scene.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewportPicture {
    /// Its [`key`].
    pub scene: String,
    /// When that frame was made.
    pub at: SystemTime,
}

struct Wanted {
    /// The last one asked for, if it can still come.
    asked: Option<SystemTime>,
    /// To wait before it is asked for.
    frames: u32,
}

/// The scenes that need a new picture. They wait until they are in the viewport
/// as their file has them. One that is closed before that gets its picture when
/// it is opened again.
#[derive(Default)]
pub struct PictureQueue(HashMap<String, Wanted>);

impl PictureQueue {
    /// It gets a picture unless it has one, and time to load before.
    pub fn opened(&mut self, scene: &str) {
        let key = key(scene);
        if is_outdated(&key, scene) {
            self.want(key, FRAMES_TO_LOAD);
        }
    }

    pub fn saved(&mut self, scene: &str) {
        self.want(key(scene), 0);
    }

    fn want(&mut self, key: String, frames: u32) {
        let asked = None;
        self.0.insert(key, Wanted { asked, frames });
    }

    /// It came, so its scene needs no other, unless it was saved after it.
    pub fn arrived(&mut self, picture: &ViewportPicture) {
        self.0
            .retain(|key, wanted| *key != picture.scene || wanted.asked != Some(picture.at));
    }

    /// The picture that this frame's viewport is to be. `shown` is the scene in
    /// it, or `None` when it is not what the file has: the game runs in it, or
    /// it has unsaved changes. While it is `loading`, it waits.
    pub fn next(&mut self, shown: Option<&str>, loading: bool) -> Option<ViewportPicture> {
        if self.0.is_empty() {
            return None;
        }
        let key = key(shown?);
        let wanted = self.0.get_mut(&key)?;
        if loading {
            wanted.frames = FRAMES_TO_LOAD;
        }
        if wanted.frames > 0 {
            wanted.frames -= 1;
            return None;
        }
        // Then it is asked for again: a frame can be dropped, as when the
        // window changes its size.
        wanted.frames = FRAMES_TO_LOAD;
        let at = SystemTime::now();
        wanted.asked = Some(at);
        Some(ViewportPicture { scene: key, at })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_saved_scene_waits_for_its_own_frame() {
        let mut queue = PictureQueue::default();
        let next = |queue: &mut PictureQueue, shown| queue.next(shown, false).map(|p| p.scene);
        // As Save All does it, with the first scene in front again after it.
        queue.saved("scenes/a.scene");
        queue.saved("scenes/./b.scene");
        assert_eq!(next(&mut queue, None), None, "it plays, or has changes");
        assert_eq!(next(&mut queue, Some("scenes/other.scene")), None);
        let picture = next(&mut queue, Some("scenes/a.scene"));
        assert_eq!(picture.as_deref(), Some("scenes/a.scene"));
        assert_eq!(
            next(&mut queue, Some("scenes/a.scene")),
            None,
            "it is on its way"
        );
        let picture = next(&mut queue, Some("scenes/b.scene"));
        assert_eq!(picture.as_deref(), Some("scenes/b.scene"));
    }

    #[test]
    fn an_opened_scene_has_time_to_load() {
        let mut queue = PictureQueue::default();
        queue.want("a.scene".to_string(), 2);
        let mut next = |loading| queue.next(Some("a.scene"), loading).is_some();
        assert_eq!([(); 4].map(|()| next(false)), [false, false, true, false]);
        // As a world that streams in, however long it takes.
        assert!((0..1000).all(|_| !next(true)));
        assert!((1..FRAMES_TO_LOAD).all(|_| !next(false)));
        assert!(next(false));
    }

    #[test]
    fn a_picture_is_asked_for_until_it_arrives() {
        let mut queue = PictureQueue::default();
        queue.saved("a.scene");
        let next = |queue: &mut PictureQueue| queue.next(Some("a.scene"), false).map(|p| p.at);
        next(&mut queue).expect("the first, which is lost");
        let again = (0..=FRAMES_TO_LOAD).find_map(|_| next(&mut queue));
        let arrived = |queue: &mut PictureQueue, at: Option<SystemTime>| {
            let scene = "a.scene".to_string();
            let at = at.expect("asked for");
            queue.arrived(&ViewportPicture { scene, at });
            queue.0.is_empty()
        };
        // Saved after that frame, it needs one more.
        queue.saved("a.scene");
        assert!(!arrived(&mut queue, again));
        let last = next(&mut queue);
        assert!(arrived(&mut queue, last));
    }

    #[test]
    fn a_picture_replaces_a_link_and_has_the_time_of_its_frame() {
        let dir = std::env::temp_dir().join(format!("scene_picture_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let [picture, other] = ["a.png", "other"].map(|name| dir.join(name));
        std::fs::write(&other, "other").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&other, &picture).unwrap();
        let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        replace(&picture, b"new", at).unwrap();
        assert_eq!(std::fs::read(&picture).unwrap(), b"new");
        assert_eq!(std::fs::metadata(&picture).unwrap().modified().unwrap(), at);
        assert_eq!(std::fs::read(&other).unwrap(), b"other");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_picture_stays_in_its_folder() {
        let inside = Path::new(DIR).join("scenes/a.scene.png");
        assert_eq!(file(&key("scenes/./a.scene")), Some(inside));
        assert_eq!(file(&key("../a.scene")), None);
        assert_eq!(file(&key("")), None);
        assert_eq!(file("/tmp/a.scene"), None);
        #[cfg(windows)]
        assert_eq!(file(&key(r"C:\a.scene")), None);
    }

    #[test]
    fn what_comes_with_the_engine_has_a_picture() {
        let templates = SceneTemplate::ALL.map(SceneTemplate::picture);
        let samples = ["scenes/locomotion_demo.scene", "scenes/greybox.scene"];
        for scene in templates.into_iter().chain(samples) {
            let picture = shipped(scene).map(image::load_from_memory);
            let picture = picture.expect(scene).expect(scene);
            assert_eq!(picture.width() * 9, picture.height() * 16, "{scene}");
        }
        assert!(shipped("scenes/other.scene").is_none());
    }
}
