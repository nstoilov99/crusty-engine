//! `.matinst` files: another material's textures with factors of its own
//! (RON contents; legacy `.matinst.ron` accepted).

use crate::engine::assets::asset_source::AssetFiles;

/// On-disk representation of a material instance (`.matinst`).
///
/// Example:
/// ```ron
/// MaterialInstanceDef(
///     base_material: "materials/metal.material",
///     base_color_factor: (1.0, 1.0, 1.0, 1.0),
///     metallic_factor: 1.0,
///     roughness_factor: 0.5,
///     emissive_factor: (0.0, 0.0, 0.0),
/// )
/// ```
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MaterialInstanceDef {
    /// Content-relative path to the base material asset.
    pub base_material: String,
    #[serde(default = "default_base_color")]
    pub base_color_factor: [f32; 4],
    #[serde(default = "default_one")]
    pub metallic_factor: f32,
    #[serde(default = "default_half")]
    pub roughness_factor: f32,
    #[serde(default)]
    pub emissive_factor: [f32; 3],
}

fn default_base_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}
fn default_one() -> f32 {
    1.0
}
fn default_half() -> f32 {
    0.5
}

impl content_format::Content for MaterialInstanceDef {
    const KIND: &'static str = "material instance";
}

impl MaterialInstanceDef {
    /// The `.matinst` file at this path below the content folder.
    pub fn read(files: &AssetFiles, relative: &str) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(content_format::read(&files.read_bytes(relative)?)?)
    }

    /// Save to a `.matinst` file.
    pub fn save(&self, path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
        let pretty = ron::ser::PrettyConfig::new()
            .depth_limit(3)
            .struct_names(true);
        let contents = ron::ser::to_string_pretty(self, pretty)?;
        crate::engine::utils::atomic_file::atomic_write(path, contents)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matinst_ron_roundtrip() {
        let def = MaterialInstanceDef {
            base_material: "materials/metal.material".to_string(),
            base_color_factor: [0.8, 0.2, 0.1, 1.0],
            metallic_factor: 0.9,
            roughness_factor: 0.3,
            emissive_factor: [1.0, 0.5, 0.0],
        };

        let files = AssetFiles::in_folder(std::env::temp_dir());
        let temp = std::env::temp_dir().join("test_matinst_roundtrip.matinst");
        def.save(&temp).expect("save");

        let loaded =
            MaterialInstanceDef::read(&files, "test_matinst_roundtrip.matinst").expect("load");
        assert_eq!(loaded.base_material, def.base_material);
        assert_eq!(loaded.base_color_factor, def.base_color_factor);
        assert!((loaded.metallic_factor - def.metallic_factor).abs() < 1e-6);
        assert!((loaded.roughness_factor - def.roughness_factor).abs() < 1e-6);
        assert_eq!(loaded.emissive_factor, def.emissive_factor);

        let _ = std::fs::remove_file(&temp);
    }

    #[test]
    fn matinst_ron_defaults() {
        let ron_str = r#"MaterialInstanceDef(base_material: "materials/test.material")"#;
        let def: MaterialInstanceDef = ron::from_str(ron_str).expect("parse with defaults");
        assert_eq!(def.base_color_factor, [1.0, 1.0, 1.0, 1.0]);
        assert!((def.metallic_factor - 1.0).abs() < 1e-6);
        assert!((def.roughness_factor - 0.5).abs() < 1e-6);
        assert_eq!(def.emissive_factor, [0.0, 0.0, 0.0]);
    }
}
