//! The tabs of assets that need no other panel: a picture of the asset at the left, and what
//! there is to know and to set at the right. One [`AssetDocument`] is what is open in a tab,
//! [`asset_doc_panel`] draws it, and the host does what needs the GPU.

mod clip;
mod clip_crusty;
mod clip_preview;
pub(super) mod facts;
mod material;
mod material_crusty;
mod material_preview;
mod sound;
mod sound_crusty;
mod texture;
mod texture_crusty;
mod timeline;
pub(super) mod transport;

pub use clip::ClipDoc;
pub use clip_preview::ClipPreview;
pub use material::{is_instance, MaterialDoc, TextureSlot};
pub use material_preview::MaterialPreviewRenderer;
pub use sound::SoundDoc;
pub use texture::TextureDoc;

use std::collections::HashMap;

use crusty_gui::context::{Direction, InputState, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::widgets::{Button, Note};

use super::asset_browser::AssetBrowserPanel;
use super::command_palette::EditorAction;
use super::inspector_panel::InspectorPanel;
use super::keymap::{Action, Context, Keymap};
use super::property_panel::beside_bars;
use super::row_layout::{note_start, END_W};
use super::secondary_kind::AssetDocKind;
use crate::engine::assets::asset_source::AssetFiles;

/// Why there is no copy of unsaved work of one that is only looked at.
const CANNOT_CHANGE: &str = "nothing in it can be changed here";

/// What is open in the tab of an asset.
pub enum AssetDocument {
    Material(Box<MaterialDoc>),
    Texture(Box<TextureDoc>),
    Sound(Box<SoundDoc>),
    Clip(Box<ClipDoc>),
}

impl AssetDocument {
    pub fn open(kind: AssetDocKind, files: AssetFiles, path: &str) -> Result<Self, String> {
        match kind {
            AssetDocKind::Material => {
                MaterialDoc::open(files, path).map(|doc| Self::Material(Box::new(doc)))
            }
            AssetDocKind::Texture => {
                TextureDoc::open(files, path).map(|doc| Self::Texture(Box::new(doc)))
            }
            AssetDocKind::Sound => {
                SoundDoc::open(files, path).map(|doc| Self::Sound(Box::new(doc)))
            }
            AssetDocKind::Clip => ClipDoc::open(files, path).map(|doc| Self::Clip(Box::new(doc))),
        }
    }

    /// From a copy of work that was not saved.
    pub fn restore(
        kind: AssetDocKind,
        files: AssetFiles,
        path: &str,
        text: &str,
    ) -> Result<Self, String> {
        match kind {
            AssetDocKind::Material => {
                MaterialDoc::restore(files, path, text).map(|doc| Self::Material(Box::new(doc)))
            }
            AssetDocKind::Clip => {
                ClipDoc::restore(files, path, text).map(|doc| Self::Clip(Box::new(doc)))
            }
            AssetDocKind::Texture | AssetDocKind::Sound => Err(CANNOT_CHANGE.into()),
        }
    }

    pub fn is_dirty(&self) -> bool {
        match self {
            Self::Material(doc) => doc.is_dirty(),
            Self::Clip(doc) => doc.is_dirty(),
            Self::Texture(_) | Self::Sound(_) => false,
        }
    }

    /// For a copy of unsaved work.
    pub fn text(&self) -> Result<String, String> {
        match self {
            Self::Material(doc) => doc.text(),
            Self::Clip(doc) => doc.text(),
            Self::Texture(_) | Self::Sound(_) => Err(CANNOT_CHANGE.into()),
        }
    }

    pub fn save(&mut self) -> Result<(), String> {
        match self {
            Self::Material(doc) => doc.save(),
            Self::Clip(doc) => doc.save(),
            Self::Texture(_) | Self::Sound(_) => Ok(()),
        }
    }

    /// What the Edit menu and its keys do. There is nothing to copy here.
    pub fn edit(&mut self, action: EditorAction) {
        match action {
            EditorAction::Undo => self.undo(),
            EditorAction::Redo => self.redo(),
            EditorAction::Delete => self.delete(),
            _ => {}
        }
    }

    /// Whether something is selected that [`edit`](Self::edit) can delete.
    pub fn can_delete(&self) -> bool {
        matches!(self, Self::Clip(doc) if doc.selected().is_some())
    }

    fn delete(&mut self) {
        if let Self::Clip(doc) = self {
            if let Some(marker) = doc.selected() {
                doc.delete_marker(marker);
            }
        }
    }

    pub fn undo(&mut self) {
        match self {
            Self::Material(doc) => doc.undo(),
            Self::Clip(doc) => doc.undo(),
            Self::Texture(_) | Self::Sound(_) => {}
        }
    }

    pub fn redo(&mut self) {
        match self {
            Self::Material(doc) => doc.redo(),
            Self::Clip(doc) => doc.redo(),
            Self::Texture(_) | Self::Sound(_) => {}
        }
    }

    /// What undo and redo would do, `None` for nothing.
    pub fn steps(&self) -> (Option<String>, Option<String>) {
        match self {
            Self::Material(doc) => {
                let stack = doc.stack();
                (stack.undo_description(), stack.redo_description())
            }
            Self::Clip(doc) => {
                let stack = doc.stack();
                (stack.undo_description(), stack.redo_description())
            }
            Self::Texture(_) | Self::Sound(_) => (None, None),
        }
    }
}

pub struct AssetDocCtx<'a> {
    pub doc: &'a mut AssetDocument,
    /// The picture that the host makes, in the registry of this window.
    pub texture: Option<TextureId>,
    pub assets: &'a mut AssetBrowserPanel,
    /// Has the colors that the user keeps, and the eyedropper.
    pub inspector: &'a mut InspectorPanel,
    pub icons: &'a HashMap<String, TextureId>,
    /// The files that have this one in them. `None` before somebody looked.
    pub used_by: Option<&'a [String]>,
    /// The keys are for this tab.
    pub focused: bool,
    /// In a float window, where no menu does undo and redo: the keys for them.
    pub keymap: Option<&'a Keymap>,
}

pub fn asset_doc_panel(ui: &mut Ui, rect: Rect, ctx: AssetDocCtx) {
    let is_typing = ui.ctx().text_has_keys();
    let has_keys = ctx.focused && !is_typing && !ui.ctx().input_blocked_by_modal();
    if let Some(keymap) = ctx.keymap.filter(|_| has_keys) {
        edit_by_key(&ui.ctx().input, ctx.doc, keymap);
    }
    let panel = Panel {
        texture: ctx.texture,
        assets: ctx.assets,
        inspector: ctx.inspector,
        icons: ctx.icons,
        used_by: ctx.used_by,
        has_keys,
    };
    match ctx.doc {
        AssetDocument::Material(doc) => material_crusty::show(ui, rect, doc, panel),
        AssetDocument::Texture(doc) => texture_crusty::show(ui, rect, doc, panel),
        AssetDocument::Sound(doc) => sound_crusty::show(ui, rect, doc, panel),
        AssetDocument::Clip(doc) => clip_crusty::show(ui, rect, doc, panel),
    }
}

/// What all of them draw with.
struct Panel<'a> {
    texture: Option<TextureId>,
    assets: &'a mut AssetBrowserPanel,
    inspector: &'a mut InspectorPanel,
    icons: &'a HashMap<String, TextureId>,
    used_by: Option<&'a [String]>,
    has_keys: bool,
}

impl Panel<'_> {
    fn icon(&self, name: &str) -> Option<TextureId> {
        self.icons.get(name).copied()
    }

    /// Whether the key was pressed for this tab.
    fn has_key(&self, ui: &Ui, key: Key) -> bool {
        self.has_keys && plain_key(ui, key)
    }
}

fn plain_key(ui: &Ui, key: Key) -> bool {
    ui.ctx().input.modifiers.is_empty() && ui.ctx().input.key_pressed(key)
}

/// What a key does is what the user chose. The host saves by the same keys: one press never
/// does two things.
fn edit_by_key(input: &InputState, doc: &mut AssetDocument, keymap: &Keymap) {
    for (_, action) in keymap.pressed(input, Context::Global) {
        match action {
            Action::UNDO => doc.edit(EditorAction::Undo),
            Action::REDO => doc.edit(EditorAction::Redo),
            Action::DELETE => doc.edit(EditorAction::Delete),
            _ => {}
        }
    }
}

/// The bar above a picture, for what changes how it is shown. Returns the bar and the rest.
pub(super) fn split_bar(ui: &mut Ui, rect: Rect) -> (Rect, Rect) {
    let style = ui.style();
    let height = style.metrics.control_height + style.spacing.padding;
    let edge = (rect.min.y + height).min(rect.max.y);
    let bar = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, edge));
    let rest = Rect::from_min_max(Pos2::new(rect.min.x, edge), rect.max);
    ui.painter().rect_filled(bar, 0.0, style.palette.header);
    (bar, rest)
}

/// A button with just an icon, as high as a field, at the height of the middle of `bar`.
fn bar_button(
    ui: &mut Ui,
    bar: Rect,
    left: f32,
    name: &str,
    icon: Option<TextureId>,
    tip: &str,
) -> Button {
    let size = ui.style().metrics.control_height;
    let at = Pos2::new(left, bar.center().y - size * 0.5);
    ui.name_next(name);
    Button::new(if icon.is_some() { "" } else { name })
        .icon(icon)
        .ghost()
        .tooltip(tip)
        .takes_focus(false)
        .at(Rect::from_min_size(at, Vec2::splat(size)))
}

/// About the whole document, above the first section. Returns whether its button was clicked.
fn top_note(ui: &mut Ui, words: Note) -> bool {
    beside_bars(ui, |ui| note(ui, words))
}

/// Another program changed the file: says so, and returns whether the user wants what that wrote.
fn read_again(ui: &mut Ui, what: &str) -> bool {
    let text = format!(
        "Another program changed {what}. A save writes what you see here; to read the file \
         again drops your changes."
    );
    top_note(ui, Note::new(&text).warning().button(Some("Read Again")))
}

/// Ends where the fields of the rows do. Returns whether its button was clicked.
pub(crate) fn note(ui: &mut Ui, note: Note) -> bool {
    let size = Vec2::new((ui.available_size().x - END_W).max(1.0), 0.0);
    let place = Rect::from_min_size(ui.cursor(), size);
    let id = ui.alloc_id("note in a form");
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let (is_clicked, used) = ui.run_at(place, Direction::TopDown, id, options, |ui| note.show(ui));
    ui.allocate(Vec2::new(size.x, used.height()));
    is_clicked
}

/// [`note`] about the rows above it: it begins where their fields do, if it is short.
pub(crate) fn note_of_rows(ui: &mut Ui, text: &str, is_warning: bool) {
    let start = note_start(ui, &[text], if is_warning { 22.0 } else { 0.0 });
    let size = Vec2::new((ui.available_size().x - END_W - start).max(1.0), 0.0);
    let place = Rect::from_min_size(ui.cursor() + Vec2::new(start, 0.0), size);
    let id = ui.alloc_id(("note of rows", text));
    let note = match is_warning {
        true => Note::new(text).warning(),
        false => Note::new(text),
    };
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let (_, used) = ui.run_at(place, Direction::TopDown, id, options, |ui| note.show(ui));
    ui.allocate(Vec2::new(start + size.x, used.height()));
}

/// Draws a widget at a place of its own.
fn in_place<R>(ui: &mut Ui, id: Id, place: Rect, draw: impl FnOnce(&mut Ui) -> R) -> R {
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 6.0,
    };
    ui.run_at(place, Direction::LeftToRight, id, options, draw)
        .0
}
