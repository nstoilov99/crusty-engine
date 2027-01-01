//! How a model file is read: the same rows in the import window and in the mesh editor.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::widgets::{
    format_number, segmented_width, Checkbox, DragValue, FormRow, Note, SegmentedControl,
};
use glam::Vec3;

use super::pick_list::line_text;
use super::property_panel::chevron;
use super::row_layout::{draw_label, LabelOf, END_W, LABEL_ABOVE_H};
use super::settings_rows::{choice, GAP};
use crate::engine::assets::mesh_import::{MeshImportSettings, UpAxis};
use crate::engine::math::axes::FROM_Z_UP_READ_AS_Y_UP;
use crusty_gui::math::{Pos2, Vec2};
use crusty_gui::ui_tree::WidgetKind;

/// In metres, of a model that somebody gives a height.
const HEIGHTS: std::ops::RangeInclusive<f32> = 0.001..=100_000.0;
/// Of a list, beside the text of its value.
const LIST_ROOM: f32 = 32.0;

/// What is taken from the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ImportWhat {
    All,
    Mesh,
    Animations,
}

impl ImportWhat {
    /// The first two are for a file whose mesh is there already.
    pub const ALL: [Self; 3] = [Self::All, Self::Mesh, Self::Animations];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Mesh and animations",
            Self::Mesh => "Mesh",
            Self::Animations => "Animations",
        }
    }

    pub fn of(settings: &MeshImportSettings) -> Self {
        match (settings.animation_only, settings.import_animations) {
            (true, _) => Self::Animations,
            (false, true) => Self::All,
            (false, false) => Self::Mesh,
        }
    }

    pub fn set(self, settings: &mut MeshImportSettings) {
        settings.animation_only = self == Self::Animations;
        settings.import_animations = self != Self::Mesh;
    }
}

/// The unit that the file is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileUnit {
    Metres,
    Centimetres,
    Custom,
}

impl FileUnit {
    const ALL: [Self; 3] = [Self::Metres, Self::Centimetres, Self::Custom];

    fn label(self) -> &'static str {
        match self {
            Self::Metres => "m",
            Self::Centimetres => "cm",
            Self::Custom => "Custom",
        }
    }

    /// What a script calls it.
    fn name(self) -> &'static str {
        match self {
            Self::Metres => "Metres",
            Self::Centimetres => "Centimetres",
            Self::Custom => "Custom",
        }
    }

    fn of(scale: f32) -> Self {
        match scale {
            1.0 => Self::Metres,
            0.01 => Self::Centimetres,
            _ => Self::Custom,
        }
    }

    /// So many metres is 1 of the file.
    fn scale(self) -> Option<f32> {
        match self {
            Self::Metres => Some(1.0),
            Self::Centimetres => Some(0.01),
            Self::Custom => None,
        }
    }
}

/// Why a model of this height, in metres, is in another unit than `scale` says, and in which
/// one, if that gives it a size that things have.
fn strange_height(height: f32, scale: f32) -> Option<(&'static str, Option<FileUnit>)> {
    const HIGH: f32 = 50.0;
    const SMALL: f32 = 0.05;
    let (why, unit) = match () {
        _ if height >= HIGH => (
            "Very high. Is the file in centimeters?",
            FileUnit::Centimetres,
        ),
        _ if height <= SMALL => ("Very small. Is the file in meters?", FileUnit::Metres),
        _ => return None,
    };
    let other = unit.scale().map(|it| height / scale * it);
    match other {
        Some(other) if (SMALL..HIGH).contains(&other) => Some((why, Some(unit))),
        _ if height >= HIGH => Some(("Very high. Is the scale right?", None)),
        _ => Some(("Very small. Is the scale right?", None)),
    }
}

/// The scale has three rows: its unit, its number and the height that comes of it. The arrow back
/// is at the one where somebody changed it, and at no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScaleRow {
    Unit,
    Number,
    Height,
}

impl ScaleRow {
    /// `typed`: where it was changed, if that is known. It is not after the editor was closed.
    fn with_the_arrow(typed: Option<Self>, has_number: bool) -> Self {
        match typed {
            Some(Self::Number) if !has_number => Self::Unit,
            Some(typed) => typed,
            None if has_number => Self::Number,
            None => Self::Unit,
        }
    }
}

/// OBJ files do not say which way is up. The readers of the others heed what the file says.
fn says_what_is_up(source: &str) -> bool {
    !source.to_ascii_lowercase().ends_with(".obj")
}

/// The rows of a model's import settings.
///
/// ```ignore
/// ImportRows {
///     id: Id::new("import").with(&path),
///     source: &path,
///     what: if has_clips { &ImportWhat::ALL[..2] } else { &[] },
///     size: Some(size_in_the_file),
///     was: Some(&original.settings),
///     label_w: 116.0,
/// }
/// .show(ui, &mut settings);
/// ```
pub(super) struct ImportRows<'a> {
    /// Another one for each file: `Custom` stays chosen while its number is that of a unit.
    pub id: Id,
    /// The name or the path of the file.
    pub source: &'a str,
    /// What can be taken from the file. The row is not there if it is empty.
    pub what: &'a [ImportWhat],
    /// How long, wide and high it is as the file has it, before the scale and if Y is up.
    pub size: Option<Vec3>,
    /// What the arrows go back to. Without it there are none, as in a dialog.
    pub was: Option<&'a MeshImportSettings>,
    pub label_w: f32,
}

impl ImportRows<'_> {
    /// As far apart as all rows, whatever the panel has between other things.
    pub fn show(&self, ui: &mut Ui, settings: &mut MeshImportSettings) {
        ui.vertical(|ui| {
            ui.set_spacing(GAP);
            self.rows(ui, settings);
        });
    }

    fn rows(&self, ui: &mut Ui, settings: &mut MeshImportSettings) {
        if !self.what.is_empty() {
            self.what_row(ui, settings);
        }
        self.unit_rows(ui, settings);
        self.height_row(ui, settings);
        if !says_what_is_up(self.source) {
            self.up_row(ui, settings);
        }
        // Clips alone have none of this.
        if !settings.animation_only {
            self.mesh_rows(ui, settings);
        }
    }

    fn row<'b>(&self, label: &'b str, help: &'b str) -> FormRow<'b> {
        let row = FormRow::new(label).help(help).label_width(self.label_w);
        match self.was {
            Some(_) => row.reset_to("the imported value"),
            None => row.no_reset(),
        }
    }

    /// How high the model is in the game, in metres. A wrong unit or a wrong axis shows here.
    fn height(&self, settings: &MeshImportSettings) -> Option<f32> {
        let size = self.size?;
        let is_turned = settings.up_axis == UpAxis::ZUp && !says_what_is_up(self.source);
        let size = match is_turned {
            true => FROM_Z_UP_READ_AS_Y_UP.abs() * size,
            false => size,
        };
        let height = size.z * settings.scale;
        (height.is_finite() && height > 0.0).then_some(height)
    }

    /// The label of a row that has it above its field, close to that.
    fn label_above(&self, ui: &mut Ui, label: &str, help: &str, is_changed: bool) {
        let line = ui.allocate(Vec2::new(self.width(ui), LABEL_ABOVE_H - GAP));
        let about = LabelOf {
            text: label,
            help,
            is_changed,
            ..Default::default()
        };
        draw_label(ui, line, line, about, line.width());
    }

    /// Of a label and its field.
    fn width(&self, ui: &Ui) -> f32 {
        ui.available_size().x - if self.was.is_some() { END_W } else { 0.0 }
    }

    fn what_row(&self, ui: &mut Ui, settings: &mut MeshImportSettings) {
        let help = match self.what.contains(&ImportWhat::Animations) {
            true => "Take only the animations if the project has the model already",
            false => "Whether the animations of the file are clips of the project, too",
        };
        let mut what = ImportWhat::of(settings);
        let was = self.was.map(ImportWhat::of).filter(|was| *was != what);
        // The value is read whole: with less room the label is above it, as that of the units.
        let font = ui.style().fonts.body;
        let text = ui.painter().measure_text(what.label(), font, None).x;
        let above = self.width(ui) - self.label_w < text + LIST_ROOM;
        let row = self.row("Contents", help).name("what");
        let mut row = row.reset(was.map(ImportWhat::label));
        if above {
            self.label_above(ui, "Contents", help, was.is_some());
            row = row.label_width(0.0);
        }
        let row = row.show(ui, |ui| {
            choice(ui, "import what", &mut what, self.what, ImportWhat::label);
        });
        if what != ImportWhat::of(settings) {
            what.set(settings);
        }
        if let Some(was) = was.filter(|_| row.reset) {
            was.set(settings);
        }
    }

    /// The scale to go back to, for the one row that has the arrow.
    fn scale_before(
        &self,
        ui: &mut Ui,
        settings: &MeshImportSettings,
        row: ScaleRow,
        has_number: bool,
    ) -> Option<f32> {
        // Asked for with `mut`: it is kept as long as the rows are there.
        let memory = &mut ui.ctx_mut().memory;
        let typed = memory.data_get_mut(self.id.with("typed")).copied();
        let was = self.was.map(|was| was.scale);
        was.filter(|was| *was != settings.scale)
            .filter(|_| ScaleRow::with_the_arrow(typed, has_number) == row)
    }

    fn typed_in(&self, ui: &mut Ui, row: ScaleRow) {
        let id = self.id.with("typed");
        ui.ctx_mut().memory.data_insert(id, row);
    }

    fn unit_rows(&self, ui: &mut Ui, settings: &mut MeshImportSettings) {
        // The scale when `Custom` was clicked. One that somebody set since then and that is that
        // of a unit gets its name, but not while it is dragged.
        let own = self.id.with("own scale");
        let chosen = ui.ctx().memory.data_get::<f32>(own).copied();
        let is_own = chosen.is_some_and(|at| {
            at == settings.scale
                || ui.ctx().input.pointer_down
                || FileUnit::of(settings.scale) == FileUnit::Custom
        });
        let before = match is_own {
            true => FileUnit::Custom,
            false => FileUnit::of(settings.scale),
        };
        let mut unit = before;
        let has_number = before == FileUnit::Custom;
        let was = self.scale_before(ui, settings, ScaleRow::Unit, has_number);
        let was_label = was.map(|was| match FileUnit::of(was) {
            FileUnit::Custom => format_number(was, 1, 4),
            unit => unit.label().into(),
        });
        let help = "The units used by the source file. The game uses meters.";
        let labels = FileUnit::ALL.map(FileUnit::label);
        // Beside its label if it can be, as the rows around it.
        let above = segmented_width(ui, &labels) > self.width(ui) - self.label_w;
        let label = "Units in file";
        if above {
            self.label_above(ui, label, help, was.is_some());
        }
        let mut row = self
            .row(label, help)
            .name("The file is in")
            .reset(was_label);
        if above {
            row = row.label_width(0.0);
        }
        let row = row.show(ui, |ui| {
            let size = Vec2::new(ui.available_size().x, ui.style().metrics.control_height);
            let rect = ui.allocate(size);
            let named = FileUnit::ALL.map(|unit| (unit.name(), unit.label()));
            let active = FileUnit::ALL
                .iter()
                .position(|it| *it == unit)
                .unwrap_or_default();
            if let Some(i) = SegmentedControl::named("import unit", &named).show(ui, rect, active) {
                unit = FileUnit::ALL[i];
            }
        });
        if unit != before {
            settings.scale = unit.scale().unwrap_or(settings.scale);
            self.typed_in(ui, ScaleRow::Unit);
        }
        let mut is_own = unit == FileUnit::Custom;
        if let Some(was) = was.filter(|_| row.reset) {
            settings.scale = was;
            is_own = false;
        }
        if !is_own {
            ui.ctx_mut().memory.data_remove::<f32>(own);
            return;
        }
        let was = self.scale_before(ui, settings, ScaleRow::Number, true);
        let before_it = settings.scale;
        let row = self.row("Meters per unit", "So many meters is 1 of the file");
        let row = row.reset(was.map(|was| format_number(was, 1, 4)));
        let row = row.show(ui, |ui| {
            let width = ui.available_size().x;
            DragValue::new(&mut settings.scale)
                .speed(0.01)
                .decimals(4)
                .min_decimals(1)
                .range(0.001..=1000.0)
                .range_line(false)
                .width(width)
                .show(ui);
        });
        if settings.scale != before_it {
            self.typed_in(ui, ScaleRow::Number);
        }
        if let Some(was) = was.filter(|_| row.reset) {
            settings.scale = was;
            ui.ctx_mut().memory.data_remove::<f32>(own);
            return;
        }
        let chosen = match unit == before {
            true => chosen.filter(|at| *at == settings.scale),
            false => Some(settings.scale),
        };
        let chosen = chosen.unwrap_or(f32::NAN);
        ui.ctx_mut().memory.data_insert(own, chosen);
    }

    /// Right below the units, which it is the proof of: a wrong one is said here, with the answer.
    fn height_row(&self, ui: &mut Ui, settings: &mut MeshImportSettings) {
        let Some(height) = self.height(settings) else {
            return;
        };
        let (why, unit) = strange_height(height, settings.scale).unzip();
        let unit = unit.flatten();
        let does = unit.map(|unit| {
            let label = unit.label();
            if self.was.is_some() {
                return format!("Use {label}");
            }
            let meters = height / settings.scale * unit.scale().unwrap_or(settings.scale);
            format!("Use {label} · {} m", format_number(meters, 1, 2))
        });
        let row = self.row(
            "Height in the game",
            "How high the model is with these units. Type another one to scale it",
        );
        // Whether the number has a row makes no difference to this one.
        let was = self.scale_before(ui, settings, ScaleRow::Height, true);
        let was_height = was.map(|was| {
            let was = height / settings.scale * was;
            format!("{} m", format_number(was, 2, 2))
        });
        let note = why.map(|why| Note::new(why).warning().button(does.as_deref()));
        let row = row.name("Height").note(note);
        let row = row.reset(was_height);
        let mut typed = height;
        let row = row.show(ui, |ui| {
            let width = ui.available_size().x;
            // As among the facts below, if that says enough.
            let digits = if height < 0.1 { 3 } else { 2 };
            DragValue::new(&mut typed)
                .decimals(digits)
                .speed(f64::from(height) * 0.01)
                .unit("m")
                .range(HEIGHTS)
                .range_line(false)
                .width(width)
                .show_full(ui)
                .changed
        });
        if row.inner {
            let scale = settings.scale * (typed / height);
            if !scale.is_finite() || scale <= 0.0 {
                return;
            }
            settings.scale = scale;
            self.typed_in(ui, ScaleRow::Height);
        }
        let back = was.filter(|_| row.reset);
        let fixed = unit.and_then(FileUnit::scale).filter(|_| row.fix);
        if let Some(scale) = back.or(fixed) {
            settings.scale = scale;
            self.typed_in(ui, ScaleRow::Unit);
            ui.ctx_mut()
                .memory
                .data_remove::<f32>(self.id.with("own scale"));
        }
    }

    fn up_row(&self, ui: &mut Ui, settings: &mut MeshImportSettings) {
        let label = |axis| match axis {
            UpAxis::YUp => "Y",
            UpAxis::ZUp => "Z",
        };
        let up = &mut settings.up_axis;
        let was = self.was.map(|was| was.up_axis).filter(|was| was != up);
        let row = self.row(
            "Up in the file",
            "The wrong one leaves the model on its back",
        );
        let row = row.reset(was.map(label)).show(ui, |ui| {
            choice(ui, "import up axis", up, &[UpAxis::YUp, UpAxis::ZUp], label);
        });
        if let Some(was) = was.filter(|_| row.reset) {
            *up = was;
        }
    }

    fn mesh_rows(&self, ui: &mut Ui, settings: &mut MeshImportSettings) {
        self.switch_row(
            ui,
            "Import materials",
            "Import materials",
            "Also the colors and the textures of the file",
            &mut settings.import_materials,
            self.was.map(|was| was.import_materials),
        );
        let was = self.was;
        let is_changed = was.is_some_and(|was| {
            let of = |it: &MeshImportSettings| (it.generate_tangents, it.flip_uvs);
            of(was) != of(settings)
        });
        // In the window of an import there is room for all, and it is the one time to see them.
        if was.is_some() && !self.advanced(ui, is_changed) {
            return;
        }
        for (label, name, help, value, was) in [
            (
                "Generate tangents",
                "Compute tangents",
                "Computes the tangents of the mesh. Without them the fine bumps of a normal map \
                 get the light from the wrong side",
                &mut settings.generate_tangents,
                was.map(|was| was.generate_tangents),
            ),
            (
                "Flip UVs vertically",
                "Flip textures",
                "Turns textures upside down, for files that have them the other way",
                &mut settings.flip_uvs,
                was.map(|was| was.flip_uvs),
            ),
        ] {
            self.switch_row(ui, label, name, help, value, was);
        }
    }

    fn switch_row(
        &self,
        ui: &mut Ui,
        label: &str,
        name: &str,
        help: &str,
        value: &mut bool,
        was: Option<bool>,
    ) {
        let was = was.filter(|was| was != value);
        let default = was.map(|was| if was { "on" } else { "off" });
        let row = self.row(label, help).name(name).reset(default);
        let row = row.show(ui, |ui| Checkbox::new(value, "").show(ui));
        if let Some(was) = was.filter(|_| row.reset) {
            *value = was;
        }
    }

    /// What hardly any file needs is folded, and says when something in it is changed. Returns
    /// whether it is open.
    fn advanced(&self, ui: &mut Ui, is_changed: bool) -> bool {
        /// Between the mark that opens it and its name.
        const MARK: f32 = 14.0;
        const TITLE: &str = "Advanced";
        let height = ui.style().metrics.control_height;
        let row = ui.allocate(Vec2::new(self.width(ui), height));
        let id = self.id.with("advanced");
        ui.name_next(TITLE);
        let (response, _) = ui.interact_focusable(id, row);
        let memory = ui.ctx_mut().memory.get_or_default(id);
        memory.bool_state ^= response.clicked;
        let is_open = memory.bool_state;
        if let Some(node) = ui.record(id, WidgetKind::Header, TITLE, row) {
            node.checked = Some(is_open);
        }
        let at = Pos2::new(row.min.x + 5.0, row.center().y);
        chevron(ui, at, is_open, response.hovered);
        let palette = ui.style().palette;
        let (left, room) = (row.min.x + MARK, row.width() - MARK);
        line_text(ui, left, row, room, TITLE, palette.label());
        if is_changed && !is_open {
            let left = row.min.x + self.label_w;
            let room = row.max.x - left;
            line_text(ui, left, row, room, "Changed", palette.text_secondary);
        }
        is_open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strange_height_is_found_whatever_the_unit_is_called() {
        let unit = |height, scale| strange_height(height, scale).map(|(_, unit)| unit);
        assert_eq!(unit(180.92, 1.0), Some(Some(FileUnit::Centimetres)));
        assert_eq!(unit(1.81, 0.01), None);
        assert_eq!(unit(0.018, 0.01), Some(Some(FileUnit::Metres)));
        // Its own scale, and it is as high as before.
        assert_eq!(unit(180.92, 0.5), Some(Some(FileUnit::Centimetres)));
        // A mountain in metres: neither unit is the answer.
        assert_eq!(unit(90_000.0, 1.0), Some(None));
    }

    #[test]
    fn the_arrow_back_is_where_the_scale_was_changed() {
        let arrow = ScaleRow::with_the_arrow;
        assert_eq!(arrow(Some(ScaleRow::Height), true), ScaleRow::Height);
        assert_eq!(arrow(Some(ScaleRow::Height), false), ScaleRow::Height);
        assert_eq!(arrow(Some(ScaleRow::Number), true), ScaleRow::Number);
        // That row is gone: its number is that of a unit.
        assert_eq!(arrow(Some(ScaleRow::Number), false), ScaleRow::Unit);
        assert_eq!(arrow(None, true), ScaleRow::Number);
        assert_eq!(arrow(None, false), ScaleRow::Unit);
    }

    #[test]
    fn what_is_taken_comes_back_from_the_settings() {
        let mut settings = MeshImportSettings::default();
        for what in ImportWhat::ALL {
            what.set(&mut settings);
            assert_eq!(ImportWhat::of(&settings), what);
        }
    }

    #[test]
    fn only_a_file_that_does_not_say_it_has_an_axis_that_is_up() {
        assert!(!says_what_is_up("models/Tree.OBJ"));
        assert!(says_what_is_up("Tree.fbx") && says_what_is_up("Tree.glb"));
        let mut settings = MeshImportSettings {
            up_axis: UpAxis::ZUp,
            ..Default::default()
        };
        settings.scale = 2.0;
        let height = |source| {
            let rows = ImportRows {
                id: Id::new(""),
                source,
                what: &[],
                size: Some(Vec3::new(1.0, 2.0, 3.0)),
                was: None,
                label_w: 0.0,
            };
            rows.height(&settings)
        };
        assert_eq!(height("tree.fbx"), Some(6.0));
        assert_ne!(height("tree.obj"), Some(6.0));
    }

    #[test]
    fn flat_models_have_no_height_control() {
        let rows = ImportRows {
            id: Id::new("height"),
            source: "ground.fbx",
            what: &[],
            size: Some(Vec3::new(4.0, 3.0, 0.0)),
            was: None,
            label_w: 0.0,
        };
        assert_eq!(rows.height(&MeshImportSettings::default()), None);
    }
}
