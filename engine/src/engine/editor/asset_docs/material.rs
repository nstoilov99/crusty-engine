//! What is open in the tab of a `.material` or a `.matinst`: its values, their history, and
//! for an instance which of them are its own. `material_crusty` draws it.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use vulkano::image::view::ImageView;

use crate::engine::assets::asset_source::{clean, with_slashes, AssetFiles};
use crate::engine::assets::mesh_import::MaterialDefinition;
use crate::engine::assets::texture::Holds;
use crate::engine::editor::edit_stack::{EditStack, ReversibleEdit};
use crate::engine::editor::mesh_editor::MeshPreviewState;
use crate::engine::rendering::rendering_3d::material_instance::MaterialInstanceDef;
use crate::engine::utils::atomic_file::atomic_write;

/// The numbers that a material and an instance both have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Factors {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
}

impl Factors {
    /// Those of a material that was just made.
    pub const NEW: Self = Self {
        base_color: [1.0; 4],
        metallic: 0.0,
        roughness: 1.0,
        emissive: [0.0; 3],
    };

    fn is_same(&self, other: &Self, what: MaterialField) -> bool {
        match what {
            MaterialField::BaseColor => self.base_color == other.base_color,
            MaterialField::Metallic => self.metallic == other.metallic,
            MaterialField::Roughness => self.roughness == other.roughness,
            MaterialField::Emissive => self.emissive == other.emissive,
            MaterialField::All => self == other,
            MaterialField::Texture(_) | MaterialField::Parent => true,
        }
    }

    fn take(&mut self, other: &Self, what: MaterialField) {
        match what {
            MaterialField::BaseColor => self.base_color = other.base_color,
            MaterialField::Metallic => self.metallic = other.metallic,
            MaterialField::Roughness => self.roughness = other.roughness,
            MaterialField::Emissive => self.emissive = other.emissive,
            MaterialField::All => *self = *other,
            MaterialField::Texture(_) | MaterialField::Parent => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TextureSlot {
    BaseColor,
    Normal,
    MetalRough,
    Occlusion,
}

impl TextureSlot {
    pub const ALL: [Self; 4] = [
        Self::BaseColor,
        Self::Normal,
        Self::MetalRough,
        Self::Occlusion,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::BaseColor => "Color map",
            Self::Normal => "Normal map",
            Self::MetalRough => "Metal-rough map",
            Self::Occlusion => "Occlusion map",
        }
    }

    /// The name with all that it has, if that is longer.
    pub fn whole_label(self) -> Option<&'static str> {
        (self == Self::MetalRough).then_some("Metallic and roughness map")
    }

    /// What the shader takes the texture for.
    pub fn holds(self) -> Holds {
        match self {
            Self::BaseColor => Holds::Color,
            Self::Normal => Holds::Normal,
            Self::MetalRough | Self::Occlusion => Holds::Data,
        }
    }

    fn of(self, material: &MaterialDefinition) -> &str {
        match self {
            Self::BaseColor => &material.albedo_texture,
            Self::Normal => &material.normal_texture,
            Self::MetalRough => &material.metallic_roughness_texture,
            Self::Occlusion => &material.ao_texture,
        }
    }

    fn of_mut(self, material: &mut MaterialDefinition) -> &mut String {
        match self {
            Self::BaseColor => &mut material.albedo_texture,
            Self::Normal => &mut material.normal_texture,
            Self::MetalRough => &mut material.metallic_roughness_texture,
            Self::Occlusion => &mut material.ao_texture,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterialField {
    BaseColor,
    Metallic,
    Roughness,
    Emissive,
    Texture(TextureSlot),
    Parent,
    /// All of [`FACTORS`](Self::FACTORS), which go back to the parent.
    All,
}

impl MaterialField {
    /// Those that an instance has of its own.
    pub const FACTORS: [Self; 4] = [
        Self::BaseColor,
        Self::Metallic,
        Self::Roughness,
        Self::Emissive,
    ];

    fn change(self) -> &'static str {
        match self {
            Self::BaseColor => "Set Base Color",
            Self::Metallic => "Set Metallic",
            Self::Roughness => "Set Roughness",
            Self::Emissive => "Set Glow Color",
            Self::Texture(TextureSlot::BaseColor) => "Set Color Map",
            Self::Texture(TextureSlot::Normal) => "Set Normal Map",
            Self::Texture(TextureSlot::MetalRough) => "Set Metal-Rough Map",
            Self::Texture(TextureSlot::Occlusion) => "Set Occlusion Map",
            Self::Parent => "Set Parent",
            Self::All => "Revert All",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MaterialFile {
    Whole(MaterialDefinition),
    Instance(MaterialInstanceDef),
}

impl MaterialFile {
    fn read(files: &AssetFiles, path: &str) -> Result<Self, String> {
        match is_instance(path) {
            true => files.read_content(path).map(Self::Instance),
            false => files.read_content(path).map(Self::Whole),
        }
    }

    fn from_text(path: &str, text: &str) -> Result<Self, String> {
        let file = match is_instance(path) {
            true => ron::from_str(text).map(Self::Instance),
            false => ron::from_str(text).map(Self::Whole),
        };
        file.map_err(|e| e.to_string())
    }

    fn text(&self) -> Result<String, String> {
        let pretty = crate::engine::utils::project_ron::pretty();
        let text = match self {
            Self::Whole(it) => ron::ser::to_string_pretty(it, pretty),
            Self::Instance(it) => ron::ser::to_string_pretty(it, pretty.struct_names(true)),
        };
        text.map_err(|e| e.to_string())
    }

    pub fn factors(&self) -> Factors {
        match self {
            Self::Whole(it) => factors_of(it),
            Self::Instance(it) => Factors {
                base_color: it.base_color_factor,
                metallic: it.metallic_factor,
                roughness: it.roughness_factor,
                emissive: it.emissive_factor,
            },
        }
    }

    fn set_factors(&mut self, new: Factors) {
        let (color, metallic, roughness, emissive) = match self {
            Self::Whole(it) => (
                &mut it.base_color_factor,
                &mut it.metallic_factor,
                &mut it.roughness_factor,
                &mut it.emissive_factor,
            ),
            Self::Instance(it) => (
                &mut it.base_color_factor,
                &mut it.metallic_factor,
                &mut it.roughness_factor,
                &mut it.emissive_factor,
            ),
        };
        *color = new.base_color;
        *metallic = new.metallic;
        *roughness = new.roughness;
        *emissive = new.emissive;
    }

    fn parent(&self) -> Option<&str> {
        match self {
            Self::Whole(_) => None,
            Self::Instance(it) => Some(&it.base_material),
        }
    }
}

fn factors_of(material: &MaterialDefinition) -> Factors {
    Factors {
        base_color: material.base_color_factor,
        metallic: material.metallic_factor,
        roughness: material.roughness_factor,
        emissive: material.emissive_factor,
    }
}

pub fn is_instance(path: &str) -> bool {
    path.ends_with(".matinst") || path.ends_with(".matinst.ron")
}

pub struct MaterialEdit {
    what: MaterialField,
    before: MaterialFile,
    after: MaterialFile,
}

impl ReversibleEdit for MaterialEdit {
    type Doc = MaterialFile;

    fn apply(&self, doc: &mut MaterialFile) {
        *doc = self.after.clone();
    }

    fn revert(&self, doc: &mut MaterialFile) {
        *doc = self.before.clone();
    }

    fn description(&self) -> String {
        self.what.change().into()
    }
}

/// What the preview shows it on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewShape {
    #[default]
    Sphere,
    Cube,
    Plane,
}

impl PreviewShape {
    pub const ALL: [Self; 3] = [Self::Sphere, Self::Cube, Self::Plane];
    pub const LABELS: [&'static str; 3] = ["Sphere", "Cube", "Plane"];

    pub fn mesh(self) -> &'static str {
        use crate::engine::rendering::rendering_3d::mesh::{
            PREVIEW_BALL, PRIMITIVE_CUBE, PRIMITIVE_PLANE,
        };
        match self {
            Self::Sphere => PREVIEW_BALL,
            Self::Cube => PRIMITIVE_CUBE,
            Self::Plane => PRIMITIVE_PLANE,
        }
    }

    /// Where the floor is, for one around the origin that reaches this far from it.
    pub fn lowest(self, radius: f32) -> f32 {
        match self {
            Self::Sphere => -radius,
            Self::Cube => -radius / 3.0_f32.sqrt(),
            Self::Plane => 0.0,
        }
    }
}

pub struct MaterialDoc {
    /// Below the content folder.
    pub path: String,
    files: AssetFiles,
    file: MaterialFile,
    /// What the file on the disk has, `None` if that cannot be read.
    saved: Option<MaterialFile>,
    stack: EditStack<MaterialEdit>,
    /// The field that a drag changes, which is one step back however long it takes.
    dragged: Option<MaterialField>,
    /// The parent of an instance, or why it cannot be read.
    parent: Option<Result<MaterialDefinition, String>>,
    /// The color and strength of the light that it gives, as the user set them: their product
    /// in the file does not say which part is which.
    glow: ([f32; 3], f32),
    /// Another program changed the file, and here are changes that are not saved.
    pub changed_on_disk: bool,
    pub problem: Option<String>,
    pub shape: PreviewShape,
    /// The render target, and the shape that it was made for.
    pub preview: Option<(PreviewShape, MeshPreviewState)>,
    /// The tab was drawn, so it wants a picture.
    pub is_drawn: bool,
    /// What the preview shows, by the paths, or why it cannot.
    pub textures: BTreeMap<TextureSlot, (String, Result<Arc<ImageView>, String>)>,
    /// Textures that cannot be shown.
    pub problems: Vec<(TextureSlot, String)>,
}

impl MaterialDoc {
    pub fn open(files: AssetFiles, path: &str) -> Result<Self, String> {
        let file = MaterialFile::read(&files, path)?;
        Ok(Self::with(files, path, file))
    }

    /// From a copy of work that was not saved.
    pub fn restore(files: AssetFiles, path: &str, text: &str) -> Result<Self, String> {
        let saved = MaterialFile::read(&files, path).ok();
        let mut doc = Self::with(files, path, MaterialFile::from_text(path, text)?);
        doc.saved = saved;
        Ok(doc)
    }

    fn with(files: AssetFiles, path: &str, file: MaterialFile) -> Self {
        let mut doc = Self {
            path: path.into(),
            files,
            saved: Some(file.clone()),
            file,
            stack: EditStack::new(),
            dragged: None,
            parent: None,
            glow: ([0.0; 3], 1.0),
            changed_on_disk: false,
            problem: None,
            shape: PreviewShape::default(),
            preview: None,
            is_drawn: false,
            textures: BTreeMap::new(),
            problems: Vec::new(),
        };
        doc.read_parent();
        doc
    }

    pub fn stack(&self) -> &EditStack<MaterialEdit> {
        &self.stack
    }

    /// Whether it is not what the file has, however it came to be so.
    pub fn is_dirty(&self) -> bool {
        self.saved.as_ref() != Some(&self.file)
    }

    pub fn text(&self) -> Result<String, String> {
        self.file.text()
    }

    pub fn save(&mut self) -> Result<(), String> {
        let folder = self.files.folder().ok_or("the game files are packed")?;
        let path = folder.join(&self.path);
        let mut text = self.text()?;
        // Files written by hand end with a line break, imported ones do not: it stays as it was.
        if std::fs::read(&path).is_ok_and(|old| old.ends_with(b"\n")) {
            text.push('\n');
        }
        atomic_write(&path, text).map_err(|e| e.to_string())?;
        self.saved = Some(self.file.clone());
        self.stack.mark_saved();
        self.problem = None;
        self.changed_on_disk = false;
        Ok(())
    }

    pub fn undo(&mut self) {
        self.stack.undo(&mut self.file);
        self.after_step();
    }

    pub fn redo(&mut self) {
        self.stack.redo(&mut self.file);
        self.after_step();
    }

    fn after_step(&mut self) {
        self.dragged = None;
        self.read_parent();
    }

    /// Of an instance, which has the textures of another material.
    pub fn is_instance(&self) -> bool {
        self.file.parent().is_some()
    }

    pub fn parent_path(&self) -> Option<&str> {
        self.file.parent()
    }

    pub fn parent_problem(&self) -> Option<&str> {
        self.parent.as_ref()?.as_ref().err().map(String::as_str)
    }

    pub fn factors(&self) -> Factors {
        self.file.factors()
    }

    /// What a value goes back to: the one of the parent, or that of a new material. `None`:
    /// the parent cannot be read.
    pub fn default_factors(&self) -> Option<Factors> {
        match &self.parent {
            None => Some(Factors::NEW),
            Some(parent) => parent.as_ref().ok().map(factors_of),
        }
    }

    /// Whether it is not the default: for an instance, whether it is its own.
    pub fn is_own(&self, what: MaterialField) -> bool {
        match (what, self.default_factors()) {
            (MaterialField::Texture(slot), _) => self.own_texture(slot).is_some(),
            (_, Some(default)) => !self.factors().is_same(&default, what),
            (_, None) => false,
        }
    }

    /// Which of the color and the strength of the glow is not the default. A file has both as
    /// one value, and the panel a row for each.
    pub fn is_glow_own(&mut self) -> [bool; 2] {
        let default = self.default_glow();
        let Some(default) = default.filter(|_| self.is_own(MaterialField::Emissive)) else {
            return [false; 2];
        };
        let (color, strength) = self.glow();
        [color != default.0, strength != default.1]
    }

    /// The color and the strength of the glow that are the default.
    pub fn default_glow(&self) -> Option<([f32; 3], f32)> {
        Some(split_glow(self.default_factors()?.emissive))
    }

    /// Back to the default color, or to the default strength of the glow.
    pub fn reset_glow(&mut self, strength: bool) {
        let own = self.is_glow_own();
        if !own[usize::from(!strength)] {
            // The other one is as before: the value is that of the default to the last digit.
            return self.reset(MaterialField::Emissive);
        }
        let Some(default) = self.default_glow() else {
            return;
        };
        let now = self.glow();
        match strength {
            true => self.set_glow(now.0, default.1),
            false => self.set_glow(default.0, now.1),
        }
        self.dragged = None;
    }

    /// The rows of the panel with a value that an instance can have of its own.
    pub const ROWS: usize = MaterialField::FACTORS.len() + 1;

    /// How many of the [`ROWS`](Self::ROWS) have a value of the instance's own.
    pub fn count_own(&mut self) -> usize {
        let glow = self.is_glow_own().into_iter().filter(|own| *own).count();
        let others = MaterialField::FACTORS.into_iter();
        let others = others.filter(|what| *what != MaterialField::Emissive);
        others.filter(|what| self.is_own(*what)).count() + glow
    }

    /// All that an instance has of its own is as in its parent again: one step back.
    pub fn revert_all(&mut self) {
        self.dragged = None;
        self.reset(MaterialField::All);
    }

    fn own_texture(&self, slot: TextureSlot) -> Option<&str> {
        match &self.file {
            MaterialFile::Whole(it) => Some(slot.of(it)).filter(|path| !path.is_empty()),
            MaterialFile::Instance(_) => None,
        }
    }

    /// The path of the texture below the content folder, empty without one. An instance has
    /// those of its parent.
    pub fn texture(&self, slot: TextureSlot) -> String {
        let (material, path) = match (&self.file, &self.parent) {
            (MaterialFile::Whole(it), _) => (it, self.path.as_str()),
            (MaterialFile::Instance(it), Some(Ok(parent))) => (parent, it.base_material.as_str()),
            (MaterialFile::Instance(_), _) => return String::new(),
        };
        match slot.of(material) {
            "" => String::new(),
            texture => clean(&with_slashes(&folder_of(path).join(texture))),
        }
    }

    /// The color of the light that it gives, and how strong it is.
    pub fn glow(&mut self) -> ([f32; 3], f32) {
        let now = self.factors().emissive;
        let (color, strength) = self.glow;
        if color.map(|it| it * strength) != now {
            self.glow = split_glow(now);
        }
        self.glow
    }

    pub fn set_glow(&mut self, color: [f32; 3], strength: f32) {
        self.glow = (color, strength);
        self.change(MaterialField::Emissive, |factors| {
            factors.emissive = color.map(|it| it * strength);
        });
    }

    pub fn change(&mut self, what: MaterialField, change: impl FnOnce(&mut Factors)) {
        self.edit(what, |file| {
            let mut factors = file.factors();
            change(&mut factors);
            file.set_factors(factors);
        });
    }

    /// `texture` is a path below the content folder, or empty for none.
    pub fn set_texture(&mut self, slot: TextureSlot, texture: &str) {
        let texture = match texture {
            "" => String::new(),
            path => path_from(&folder_of(&self.path), path),
        };
        self.edit(MaterialField::Texture(slot), |file| {
            if let MaterialFile::Whole(it) = file {
                *slot.of_mut(it) = texture;
            }
        });
    }

    /// An instance of an instance has no textures: nothing reads it.
    pub fn set_parent(&mut self, parent: &str) -> Result<(), String> {
        if is_instance(parent) {
            return Err(format!(
                "{parent} is an instance itself. The parent must be a material"
            ));
        }
        self.edit(MaterialField::Parent, |file| {
            if let MaterialFile::Instance(it) = file {
                it.base_material = parent.into();
            }
        });
        self.read_parent();
        Ok(())
    }

    /// Back to the parent, or to what a new material has.
    pub fn reset(&mut self, what: MaterialField) {
        if let MaterialField::Texture(slot) = what {
            return self.set_texture(slot, "");
        }
        if let Some(default) = self.default_factors() {
            self.change(what, |factors| factors.take(&default, what));
            self.dragged = None;
        }
    }

    fn edit(&mut self, what: MaterialField, change: impl FnOnce(&mut MaterialFile)) {
        let before = self.file.clone();
        change(&mut self.file);
        if self.file == before {
            return;
        }
        let goes_on = self.dragged == Some(what);
        let last = self.stack.last_unsaved().filter(|_| goes_on);
        if let Some(last) = last.filter(|last| last.what == what) {
            last.after = self.file.clone();
        } else {
            self.stack.record(MaterialEdit {
                what,
                before,
                after: self.file.clone(),
            });
        }
        self.dragged = Some(what);
    }

    /// No button of the mouse is down: the next change is a step of its own.
    pub fn end_drag(&mut self) {
        self.dragged = None;
    }

    fn read_parent(&mut self) {
        self.parent = self.file.parent().map(|parent| match parent {
            "" => Err("It has no parent, so it has no textures. Choose a material".into()),
            path => {
                let read = self.files.read_content::<MaterialDefinition>(path);
                read.map_err(|why| format!("Cannot read {path}: {why}"))
            }
        });
    }

    /// Another program, or another tab, wrote one of these files. Returns whether what this
    /// one shows is another now.
    pub fn files_changed(&mut self, is_changed: impl Fn(&str) -> bool) -> bool {
        let mut has_changed = false;
        if self.file.parent().is_some_and(&is_changed) {
            self.read_parent();
            has_changed = true;
        }
        if !is_changed(&self.path) {
            return has_changed;
        }
        let Ok(file) = MaterialFile::read(&self.files, &self.path) else {
            return has_changed;
        };
        self.problem = None;
        if file == self.file {
            self.saved = Some(file);
            self.changed_on_disk = false;
            return has_changed;
        }
        if self.is_dirty() {
            self.saved = Some(file);
            self.changed_on_disk = true;
            return has_changed;
        }
        self.take_file(file);
        true
    }

    /// What is in the file now, instead of what is here.
    pub fn read_again(&mut self) -> Result<(), String> {
        let file = MaterialFile::read(&self.files, &self.path)
            .inspect_err(|why| self.problem = Some(why.clone()))?;
        self.take_file(file);
        Ok(())
    }

    fn take_file(&mut self, file: MaterialFile) {
        self.saved = Some(file.clone());
        self.file = file;
        self.stack = EditStack::new();
        self.problem = None;
        self.changed_on_disk = false;
        self.after_step();
    }
}

/// A color that is not brighter than white, and how many times that is there.
fn split_glow(emissive: [f32; 3]) -> ([f32; 3], f32) {
    let most = emissive.into_iter().fold(0.0_f32, f32::max);
    match most > 1.0 {
        true => (emissive.map(|it| it / most), most),
        false => (emissive, 1.0),
    }
}

fn folder_of(path: &str) -> PathBuf {
    Path::new(path).parent().unwrap_or(Path::new("")).into()
}

/// The way from `folder` to `path`, both below the content folder.
fn path_from(folder: &Path, path: &str) -> String {
    let path = PathBuf::from(clean(path));
    let names = |path: &Path| -> Vec<String> {
        let names = path.components().filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        });
        names.collect()
    };
    let (folder, path) = (names(folder), names(&path));
    let same = folder.iter().zip(&path).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..", folder.len() - same);
    let down = path[same..].iter().map(String::as_str);
    up.chain(down).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {

    #[test]
    fn reload_problem() {
        let (folder, files) = content();
        let mut doc = open(&files, "materials/floor.material");
        doc.change(MaterialField::Metallic, |m| m.metallic = 1.0);
        let path = folder.0.join(&doc.path);
        std::fs::write(&path, "broken").unwrap();
        let why = doc.read_again().unwrap_err();
        assert_eq!(doc.problem.as_ref(), Some(&why));
        assert_eq!(doc.factors().metallic, 1.0);
        std::fs::write(path, FLOOR).unwrap();
        doc.read_again().unwrap();
        assert!(doc.problem.is_none());
    }

    use super::*;

    const FLOOR: &str = r#"(
        name: "Floor", base_color_factor: (0.5, 0.5, 0.5, 1.0), metallic_factor: 0.0,
        roughness_factor: 0.9, emissive_factor: (0.0, 0.0, 0.0),
        albedo_texture: "wood.png", normal_texture: "../shared/bumps.png",
        metallic_roughness_texture: "", ao_texture: "",
    )"#;
    const RED: &str = r#"MaterialInstanceDef(
        base_material: "materials/floor.material", base_color_factor: (1.0, 0.0, 0.0, 1.0),
        metallic_factor: 0.0, roughness_factor: 0.9, emissive_factor: (0.0, 0.0, 0.0),
    )"#;

    /// A content folder that goes with the test.
    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn content() -> (Folder, AssetFiles) {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("crusty_material_{}_{number}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(name));
        for (path, text) in [
            ("materials/floor.material", FLOOR),
            ("materials/other.material", FLOOR),
            ("props/red.matinst", RED),
        ] {
            let path = folder.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let files = AssetFiles::in_folder(&folder.0);
        (folder, files)
    }

    fn open(files: &AssetFiles, path: &str) -> MaterialDoc {
        MaterialDoc::open(files.clone(), path).unwrap()
    }

    #[test]
    fn a_drag_is_one_step_back() {
        let (_folder, files) = content();
        let mut doc = open(&files, "materials/floor.material");
        for value in [0.8, 0.7, 0.6] {
            doc.change(MaterialField::Roughness, |it| it.roughness = value);
        }
        doc.end_drag();
        doc.change(MaterialField::Roughness, |it| it.roughness = 0.1);
        assert_eq!(doc.stack().undo_len(), 2);
        doc.undo();
        assert_eq!(doc.factors().roughness, 0.6);
        doc.undo();
        assert_eq!(doc.factors().roughness, 0.9);
        assert!(!doc.is_dirty());
        doc.redo();
        assert_eq!(doc.factors().roughness, 0.6);
        assert!(doc.is_dirty());
    }

    #[test]
    fn what_the_file_has_is_not_unsaved_however_it_came_back() {
        let (_folder, files) = content();
        let mut doc = open(&files, "props/red.matinst");
        doc.change(MaterialField::Roughness, |it| it.roughness = 0.2);
        assert!(doc.is_dirty());
        doc.end_drag();
        doc.reset(MaterialField::Roughness);
        assert!(!doc.is_dirty());
        assert_eq!(doc.stack().undo_len(), 2, "both steps can still be undone");
        doc.undo();
        assert!(doc.is_dirty());
        // A copy that is the same as the file is none.
        doc.redo();
        let text = doc.text().unwrap();
        let back = MaterialDoc::restore(files, "props/red.matinst", &text).unwrap();
        assert!(!back.is_dirty());
    }

    #[test]
    fn a_save_ends_the_step() {
        let (_folder, files) = content();
        let mut doc = open(&files, "materials/floor.material");
        doc.change(MaterialField::Metallic, |it| it.metallic = 0.5);
        doc.save().unwrap();
        assert!(!doc.is_dirty());
        // The button of the mouse is still down.
        doc.change(MaterialField::Metallic, |it| it.metallic = 0.7);
        assert!(doc.is_dirty());
        doc.undo();
        assert!(!doc.is_dirty());
        let again = open(&files, "materials/floor.material");
        assert_eq!(again.factors(), doc.factors());
        assert_eq!(again.texture(TextureSlot::BaseColor), "materials/wood.png");
    }

    #[test]
    fn an_instance_has_what_differs_from_its_parent() {
        let (_folder, files) = content();
        let mut doc = open(&files, "props/red.matinst");
        assert!(doc.is_own(MaterialField::BaseColor));
        assert!(!doc.is_own(MaterialField::Roughness));
        assert_eq!(doc.count_own(), 1);
        doc.reset(MaterialField::BaseColor);
        assert_eq!(doc.factors().base_color, [0.5, 0.5, 0.5, 1.0]);
        assert_eq!(doc.count_own(), 0);
        doc.undo();
        assert_eq!(doc.count_own(), 1);
        // Two rows, and one value in the file.
        doc.set_glow([0.5; 3], 3.0);
        assert_eq!(doc.count_own(), 3);
        doc.reset(MaterialField::BaseColor);
        let own = doc.factors();
        doc.revert_all();
        assert_eq!(doc.count_own(), 0);
        doc.undo();
        assert_eq!((doc.factors(), doc.count_own()), (own, 2));
    }

    #[test]
    fn color_and_strength_of_the_glow_go_back_one_by_one() {
        let (_folder, files) = content();
        let mut doc = open(&files, "props/red.matinst");
        doc.reset(MaterialField::BaseColor);
        let default = doc.default_glow().unwrap();
        doc.set_glow([0.5, 0.25, 0.1], 3.0);
        assert_eq!(doc.is_glow_own(), [true, true]);
        doc.reset_glow(true);
        assert_eq!(doc.glow(), ([0.5, 0.25, 0.1], default.1));
        assert_eq!((doc.is_glow_own(), doc.count_own()), ([true, false], 1));
        doc.reset_glow(false);
        assert_eq!(doc.count_own(), 0);
        assert_eq!(doc.factors(), doc.default_factors().unwrap());
        doc.undo();
        assert_eq!(doc.is_glow_own(), [true, false]);
    }

    #[test]
    fn an_instance_shows_the_textures_of_its_parent() {
        let (_folder, files) = content();
        let doc = open(&files, "props/red.matinst");
        assert_eq!(doc.texture(TextureSlot::BaseColor), "materials/wood.png");
        assert_eq!(doc.texture(TextureSlot::Normal), "shared/bumps.png");
        assert!(!doc.is_own(MaterialField::Texture(TextureSlot::Normal)));
    }

    #[test]
    fn the_parent_must_be_a_material_that_is_there() {
        let (_folder, files) = content();
        let mut doc = open(&files, "props/red.matinst");
        assert!(doc.set_parent("props/other.matinst").is_err());
        assert!(!doc.is_dirty());
        doc.set_parent("materials/gone.material").unwrap();
        let why = doc.parent_problem().unwrap();
        assert!(why.contains("materials/gone.material"), "{why}");
        assert_eq!(doc.default_factors(), None);
        doc.undo();
        assert_eq!(doc.parent_problem(), None);
    }

    #[test]
    fn a_change_of_the_parent_shows_in_the_instance() {
        let (_folder, files) = content();
        let mut doc = open(&files, "props/red.matinst");
        let mut parent = open(&files, "materials/floor.material");
        parent.change(MaterialField::Roughness, |it| it.roughness = 0.2);
        parent.save().unwrap();
        assert!(doc.files_changed(|path| path == "materials/floor.material"));
        assert!(doc.is_own(MaterialField::Roughness));
        assert!(!doc.is_dirty());
    }

    #[test]
    fn a_file_that_changed_does_not_take_unsaved_work() {
        let (_folder, files) = content();
        let mut mine = open(&files, "materials/floor.material");
        let mut other = open(&files, "materials/floor.material");
        other.change(MaterialField::Metallic, |it| it.metallic = 1.0);
        other.save().unwrap();
        mine.change(MaterialField::Roughness, |it| it.roughness = 0.3);
        assert!(!mine.files_changed(|_| true));
        assert!(mine.changed_on_disk);
        assert_eq!(mine.factors().metallic, 0.0);
        mine.reset(MaterialField::Roughness);
        mine.change(MaterialField::Roughness, |it| it.roughness = 0.9);
        assert!(mine.is_dirty(), "the file has another metallic now");
        mine.read_again().unwrap();
        assert_eq!(mine.factors(), other.factors());
        assert!(!mine.is_dirty() && !mine.changed_on_disk);
    }

    #[test]
    fn a_texture_is_written_from_the_folder_of_the_material() {
        let (_folder, files) = content();
        let mut doc = open(&files, "materials/floor.material");
        doc.set_texture(TextureSlot::BaseColor, "materials/sub/oak.png");
        doc.set_texture(TextureSlot::Occlusion, "textures/dirt.png");
        let text = doc.text().unwrap();
        assert!(text.contains("\"sub/oak.png\""), "{text}");
        assert!(text.contains("\"../textures/dirt.png\""), "{text}");
        assert_eq!(doc.texture(TextureSlot::Occlusion), "textures/dirt.png");
        doc.reset(MaterialField::Texture(TextureSlot::Occlusion));
        assert_eq!(doc.texture(TextureSlot::Occlusion), "");
    }

    #[test]
    fn color_and_strength_of_the_light_stay_as_they_were_set() {
        let (_folder, files) = content();
        let mut doc = open(&files, "materials/floor.material");
        doc.set_glow([0.5, 0.25, 0.0], 4.0);
        assert_eq!(doc.factors().emissive, [2.0, 1.0, 0.0]);
        assert_eq!(doc.glow(), ([0.5, 0.25, 0.0], 4.0));
        doc.undo();
        assert_eq!(doc.glow(), ([0.0; 3], 1.0));
        assert_eq!(split_glow([2.0, 1.0, 0.0]), ([1.0, 0.5, 0.0], 2.0));
    }

    #[test]
    fn the_end_of_the_file_stays_as_it_was() {
        let (folder, files) = content();
        let path = folder.0.join("materials/floor.material");
        for ending in ["", "\n"] {
            std::fs::write(&path, format!("{FLOOR}{ending}")).unwrap();
            let mut doc = open(&files, "materials/floor.material");
            doc.change(MaterialField::Metallic, |it| it.metallic = 0.4);
            doc.save().unwrap();
            let saved = std::fs::read_to_string(&path).unwrap();
            assert!(saved.ends_with(&format!("){ending}")), "{saved}");
        }
    }

    #[test]
    fn unsaved_work_comes_back_from_its_copy() {
        let (_folder, files) = content();
        let mut doc = open(&files, "props/red.matinst");
        doc.change(MaterialField::Metallic, |it| it.metallic = 0.4);
        let text = doc.text().unwrap();
        let back = MaterialDoc::restore(files, "props/red.matinst", &text).unwrap();
        assert!(back.is_dirty());
        assert_eq!(back.factors().metallic, 0.4);
    }
}
