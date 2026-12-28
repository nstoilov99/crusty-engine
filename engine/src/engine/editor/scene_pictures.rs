//! What a scene looks like, for its card on the start screen and in the asset
//! browser: the viewport as it was when the scene was last saved, kept in
//! `.thumbnails/`. The samples and the templates come with a picture.

use std::path::{Path, PathBuf};

use super::asset_browser::thumbnail::RgbaImage;
use super::scene_template::SceneTemplate;
use crate::engine::rendering::frame_packet::CapturedFrame;
use crate::engine::utils::user_files;

const DIR: &str = ".thumbnails";
const SIZE: [u32; 2] = [480, 270];
const FRAMES_TO_LOAD: u32 = 120;
/// What a square has to cut from each side of a picture, as a part of its width.
pub const SQUARE_CUT: f32 = (1.0 - 9.0 / 16.0) / 2.0;

/// The graph sample again, as a square.
pub const GRAPH_SQUARE: &str = "graphs/runner_demo.graph/square";

/// A scene's path in the content folder, the same on every system.
pub fn key(scene: &Path) -> String {
    scene.to_string_lossy().replace('\\', "/")
}

/// The picture of the scene at this path in the content folder, of a
/// [template](SceneTemplate::picture), or of a sample that is not a scene.
pub fn load(scene: &str) -> Option<RgbaImage> {
    let image = image::open(file(scene)).ok();
    let image = image.filter(|_| !user_files::ignored());
    let image = image.or_else(|| image::load_from_memory(shipped(scene)?).ok())?;
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(RgbaImage {
        size,
        rgba: rgba.into_raw(),
    })
}

/// Keeps the middle of `frame` as the scene's picture.
pub fn save(scene: &str, frame: CapturedFrame) -> Result<(), Box<dyn std::error::Error>> {
    if user_files::ignored() {
        return Ok(());
    }
    let [width, height] = frame.size;
    let frame = image::RgbaImage::from_raw(width, height, frame.rgba).ok_or("too few pixels")?;
    let picture = image::DynamicImage::from(frame).resize_to_fill(
        SIZE[0],
        SIZE[1],
        image::imageops::FilterType::Triangle,
    );
    let file = file(scene);
    std::fs::create_dir_all(file.parent().ok_or("no folder")?)?;
    picture.to_rgb8().save(file)?;
    Ok(())
}

fn file(scene: &str) -> PathBuf {
    Path::new(DIR).join(format!("{scene}.png"))
}

fn shipped(scene: &str) -> Option<&'static [u8]> {
    let picture: &[u8] = match scene {
        "scenes/locomotion_demo.scene" => include_bytes!("scene_pictures/locomotion.png"),
        "scenes/greybox.scene" => include_bytes!("scene_pictures/greybox.png"),
        "scenes/main.scene" => include_bytes!("scene_pictures/main.png"),
        "graphs/runner_demo.graph" => include_bytes!("scene_pictures/graph.png"),
        GRAPH_SQUARE => include_bytes!("scene_pictures/graph_square.png"),
        _ if scene == SceneTemplate::Basic.picture() => include_bytes!("scene_pictures/basic.png"),
        _ if scene == SceneTemplate::Empty.picture() => include_bytes!("scene_pictures/empty.png"),
        _ => return None,
    };
    Some(picture)
}

/// Which scene the next picture is of, and when it is due.
#[derive(Default)]
pub struct PictureQueue {
    due: Option<(String, u32)>,
    asked: Option<String>,
}

impl PictureQueue {
    /// For a scene that was just opened: it needs a picture when it has none,
    /// and time to load before it.
    pub fn for_scene(scene: &str) -> Self {
        let mut queue = Self::default();
        if !scene.is_empty() && !file(scene).exists() {
            queue.ask(scene, FRAMES_TO_LOAD);
        }
        queue
    }

    /// After this many frames.
    pub fn ask(&mut self, scene: &str, frames: u32) {
        self.due = Some((scene.to_string(), frames));
    }

    /// Whether this frame's viewport is to be the picture. `active` is the
    /// scene it shows, or `None` while the game runs in it.
    pub fn is_due(&mut self, active: Option<&str>) -> bool {
        let Some((scene, frames)) = &mut self.due else {
            return false;
        };
        if active != Some(scene.as_str()) {
            self.due = None;
            return false;
        }
        if *frames > 0 {
            *frames -= 1;
            return false;
        }
        self.asked = self.due.take().map(|(scene, _)| scene);
        true
    }

    /// The scene that the picture which came back is of.
    pub fn answered(&mut self) -> Option<String> {
        self.asked.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_of_the_scene_it_was_asked_for() {
        let mut queue = PictureQueue::default();
        queue.ask("a.scene", 1);
        assert!(!queue.is_due(Some("a.scene")));
        assert!(queue.is_due(Some("a.scene")));
        assert!(!queue.is_due(Some("a.scene")));
        assert_eq!(queue.answered().as_deref(), Some("a.scene"));
        assert_eq!(queue.answered(), None);
        // Another scene is in the viewport, or the game runs.
        for active in [Some("b.scene"), None] {
            queue.ask("a.scene", 0);
            assert!(!queue.is_due(active));
            assert!(!queue.is_due(Some("a.scene")));
        }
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
