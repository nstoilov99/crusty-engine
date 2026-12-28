//! What a scene looks like, for its card on the start screen and in the asset
//! browser: the viewport as it was when the scene was last saved, kept in
//! `.thumbnails/`. The samples and the templates come with a picture.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use super::asset_browser::thumbnail::RgbaImage;
use super::scene_template::SceneTemplate;
use crate::engine::assets::asset_source::{self, content_key};
use crate::engine::rendering::frame_packet::CapturedFrame;
use crate::engine::utils::atomic_file::atomic_write;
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
    atomic_write(&file, png.into_inner())?;
    // Not when it was written: the scene may have been saved again since.
    let file = std::fs::File::options().write(true).open(file)?;
    Ok(file.set_modified(at)?)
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

/// The scenes that need a new picture, each with the frames to wait for it.
/// They wait until they are in the viewport as their file has them. One that
/// is closed before that gets its picture when it is opened again.
#[derive(Default)]
pub struct PictureQueue(HashMap<String, u32>);

impl PictureQueue {
    /// It gets a picture unless it has one, and time to load before.
    pub fn opened(&mut self, scene: &str) {
        let key = key(scene);
        if is_outdated(&key, scene) {
            self.0.insert(key, FRAMES_TO_LOAD);
        }
    }

    pub fn saved(&mut self, scene: &str) {
        self.0.insert(key(scene), 0);
    }

    /// The picture that this frame's viewport is to be. `shown` is the scene in
    /// it, or `None` when it is not what the file has: the game runs in it, or
    /// it has unsaved changes.
    pub fn next(&mut self, shown: Option<&str>) -> Option<ViewportPicture> {
        if self.0.is_empty() {
            return None;
        }
        let key = key(shown?);
        let frames = self.0.get_mut(&key)?;
        if *frames > 0 {
            *frames -= 1;
            return None;
        }
        self.0.remove(&key);
        Some(ViewportPicture {
            scene: key,
            at: SystemTime::now(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_saved_scene_waits_for_its_own_frame() {
        let mut queue = PictureQueue::default();
        let next = |queue: &mut PictureQueue, shown| queue.next(shown).map(|p| p.scene);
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
            "one is enough"
        );
        let picture = next(&mut queue, Some("scenes/b.scene"));
        assert_eq!(picture.as_deref(), Some("scenes/b.scene"));
    }

    #[test]
    fn an_opened_scene_has_time_to_load() {
        let mut queue = PictureQueue(HashMap::from([("a.scene".to_string(), 2)]));
        let frames = [(); 4].map(|()| queue.next(Some("a.scene")).is_some());
        assert_eq!(frames, [false, false, true, false]);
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
