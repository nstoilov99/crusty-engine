//! Quality presets: a frame size and the settings of the renderer, as a
//! named file in `presets/`.

use crate::engine::rendering::rendering_3d::shadow::ShadowSettings;
use crate::engine::rendering::rendering_3d::{PostProcessingSettings, RENDER_SCALE_PERCENT};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityPreset {
    /// Size of the rendered frame in pixels.
    pub size: [u32; 2],
    pub post_processing: PostProcessingSettings,
    pub shadows: ShadowSettings,
}

impl QualityPreset {
    /// Read `presets/<name>.ron` from the project folder.
    pub fn load(name: &str) -> Result<Self, String> {
        Self::read(&Path::new("presets").join(format!("{name}.ron")))
    }

    fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let preset: Self = ron::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if preset.size.contains(&0) {
            return Err(format!("{}: the size must not be 0", path.display()));
        }
        let percent = preset.post_processing.render_scale_percent;
        if !RENDER_SCALE_PERCENT.contains(&percent) {
            return Err(format!(
                "{}: render_scale_percent is {percent}, and has to be 50 to 100",
                path.display()
            ));
        }
        let checked = preset.shadows.check();
        checked.map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(preset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The floor preset is what the game does today, at 1080p. A change to
    /// either has to be made in both, on purpose.
    #[test]
    fn the_floor_preset_is_the_default_at_1080p() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/floor.ron");
        assert_eq!(
            QualityPreset::read(&path),
            Ok(QualityPreset {
                size: [1920, 1080],
                post_processing: PostProcessingSettings::default(),
                shadows: ShadowSettings::default(),
            })
        );
    }

    #[test]
    fn the_other_floor_presets_differ_in_one_thing() {
        let read = |name| {
            let presets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets");
            QualityPreset::read(&presets.join(name)).expect("reads")
        };
        let floor = read("floor.ron");
        let mut expected = floor.clone();
        expected.post_processing.ssao_enabled = true;
        assert_eq!(read("floor_ssao.ron"), expected);
        let mut expected = floor;
        expected.post_processing.render_scale_percent = 67;
        assert_eq!(read("floor_67.ron"), expected);
    }
}
