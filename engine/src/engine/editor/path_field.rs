//! The field for a file or a folder of the computer: the path, which can be typed, and
//! "Browse…", which opens the dialog of the system. The dialog has a thread of its own, so
//! that the editor goes on while it is open.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect};
use crusty_gui::text::FontFamily;
use crusty_gui::widgets::{show_tooltip_for, Button, TextEdit, TextEditOutput};

use super::row_layout::GAP;
use crate::engine::assets::asset_source::{self, with_slashes};

/// Whether a dialog can open. A headless run and a test never say so: nobody could answer.
static HAS_WINDOW: AtomicBool = AtomicBool::new(false);

/// From now on "Browse…" opens a dialog. For a run with a window.
pub fn allow_dialogs() {
    HAS_WINDOW.store(true, Ordering::Relaxed);
}

/// What the user looks for.
#[derive(Clone, Copy)]
pub(super) enum Browse<'a> {
    Folder,
    /// A file that is there, with one of these endings: `("Tables", &["csv"])`.
    Open(&'a str, &'a [&'a str]),
    /// A file to write.
    Save(&'a str, &'a [&'a str]),
}

/// ```ignore
/// PathField::new("output", &mut settings.output_dir, Browse::Folder)
///     .relative_to(&project)
///     .show(ui);
/// ```
///
/// For a script the text is the field itself, and the button is `browse`.
pub(super) struct PathField<'a> {
    id_source: &'a str,
    path: &'a mut String,
    browse: Browse<'a>,
    base: Option<&'a Path>,
    /// What `base` itself is written as.
    base_name: &'a str,
    /// It is the one field of a dialog, and whether that has just opened.
    alone: Option<bool>,
    /// See [`Self::whole_path`].
    whole: bool,
    width: Option<f32>,
}

/// A dialog that is open, or how the last one ended.
#[derive(Clone)]
enum Dialog {
    Open(Arc<Mutex<Option<Answer>>>),
    /// It was gone before anybody could have seen it.
    Missing,
}

struct Answer {
    chosen: Option<PathBuf>,
    took: Duration,
}

/// Nobody cancels a dialog in less than this.
const AT_ONCE: Duration = Duration::from_millis(250);

impl<'a> PathField<'a> {
    pub fn new(id_source: &'a str, path: &'a mut String, browse: Browse<'a>) -> Self {
        Self {
            id_source,
            path,
            browse,
            base: None,
            base_name: ".",
            alone: None,
            whole: false,
            width: None,
        }
    }

    /// Width of the complete field, including Browse.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Show project paths relative to the project, with the full path in the tooltip.
    pub fn whole_path(mut self) -> Self {
        self.whole = true;
        self
    }

    /// A path in this folder is written from there on.
    pub fn relative_to(mut self, base: &'a Path) -> Self {
        self.base = Some(base);
        self
    }

    /// The one field of a dialog, which keeps the keyboard after Enter. `just_opened`: it
    /// gets it now.
    pub fn alone(mut self, just_opened: bool) -> Self {
        self.alone = Some(just_opened);
        self
    }

    /// In a row, with all the width that is left.
    pub fn show(self, ui: &mut Ui) -> TextEditOutput {
        let id = Id::new(("path field", self.id_source));
        let dialog: Option<Dialog> = ui.ctx().memory.data_get(id).cloned();
        let mut why = match HAS_WINDOW.load(Ordering::Relaxed) {
            true => None,
            false => Some("There is no window for a dialog. Type the path"),
        };
        match &dialog {
            Some(Dialog::Open(answer)) => {
                let answer = answer.lock().ok().and_then(|mut answer| answer.take());
                match answer {
                    Some(Answer { chosen, took }) => {
                        ui.ctx_mut().memory.data_remove::<Dialog>(id);
                        if chosen.is_none() && took < AT_ONCE {
                            ui.ctx_mut().memory.data_insert(id, Dialog::Missing);
                        }
                        if let Some(chosen) = chosen {
                            *self.path = shown(&chosen, self.base, self.base_name);
                        }
                    }
                    None => {
                        why = Some("The dialog is open");
                        ui.ctx_mut()
                            .request_repaint_after(Duration::from_millis(100));
                    }
                }
            }
            Some(Dialog::Missing) => why = Some("This system has no file dialog. Type the path"),
            None => {}
        }
        let button = Button::new("Browse\u{2026}")
            .tooltip(match self.browse {
                Browse::Folder => "Choose a folder",
                Browse::Open(..) | Browse::Save(..) => "Choose a file",
            })
            .blocked(why);
        let button_w = button.desired_size(ui).x;
        let room = ui.available_size().x.min(self.width.unwrap_or(f32::MAX));
        let width = (room - button_w - GAP).max(0.0);
        let base = self.base.unwrap_or(Path::new(""));
        let whole = std::path::absolute(base.join(&*self.path)).ok();
        ui.horizontal(|ui| {
            ui.set_spacing(GAP);
            let field = TextEdit::new(self.path).width(width);
            let out = field
                .keep_focus_on_submit(self.alone.is_some())
                .request_focus(self.alone.unwrap_or(false))
                .show_full(ui);
            ui.mark_row_field(out.response.rect);
            if let (true, false, Some(whole)) = (self.whole, out.focused, &whole) {
                let relative = shown(whole, self.base, self.base_name);
                say_whole(
                    ui,
                    out.response.rect,
                    &relative,
                    &whole.display().to_string(),
                );
            }
            ui.name_next("browse");
            if button.show(ui).clicked {
                let answer = open(self.browse, base.join(&*self.path));
                ui.ctx_mut().memory.data_insert(id, Dialog::Open(answer));
            }
            out
        })
    }
}

/// Over a field that nobody types in: where its path is on this computer, with its end in
/// sight. A click still goes to the field, which shows then what can be typed.
fn say_whole(ui: &mut Ui, field: Rect, path: &str, whole: &str) {
    let style = ui.style();
    let palette = style.palette;
    let inside = field.shrink(style.metrics.border);
    let font = style.fonts.body;
    let family = FontFamily::Ui;
    ui.painter()
        .rect_filled(inside, style.rounding.widget, palette.input);
    let room = inside.width() - 12.0;
    let shown = path_end(path, |text| {
        ui.painter().measure_text(text, font, None).x <= room
    })
    .unwrap_or_else(|| super::row_layout::cut_path(ui, path, font, room));
    let mut painter = ui.painter();
    let line = painter.measure_text_family(&shown, font, None, family).y;
    let at = Pos2::new(field.min.x + 6.0, inside.center().y - line * 0.5);
    painter.text_family(at, &shown, font, palette.text, None, family);
    if shown != whole && ui.contains_pointer(field) {
        show_tooltip_for(ui, field, whole);
    }
}

fn path_end(path: &str, mut fits: impl FnMut(&str) -> bool) -> Option<String> {
    if fits(path) {
        return Some(path.to_owned());
    }
    path.match_indices(['/', '\\'])
        .map(|(i, _)| format!("…{}", &path[i..]))
        .find(|short| fits(short))
}

#[test]
fn keep_whole_folders_at_the_end() {
    let fits = |s: &str| s.chars().count() <= 14;
    assert_eq!(
        path_end("/a/b/test/map.png", fits).as_deref(),
        Some("…/test/map.png")
    );
    assert_eq!(path_end("map.png", fits).as_deref(), Some("map.png"));
}

/// The field for a folder below the content folder, which has its name there: "Content".
/// `folder` starts as [`asset_source::folder_shown`] and is read with
/// [`asset_source::folder_in_content`].
pub(super) fn content_folder(ui: &mut Ui, id_source: &str, folder: &mut String) -> TextEditOutput {
    let root = asset_source::resolve("");
    let mut field = PathField::new(id_source, folder, Browse::Folder).relative_to(&root);
    field.base_name = asset_source::CONTENT_NAME;
    field.show(ui)
}

/// The path as the field has it.
fn shown(path: &Path, base: Option<&Path>, base_name: &str) -> String {
    let base = base.and_then(|base| std::path::absolute(base).ok());
    let inside = base.and_then(|base| path.strip_prefix(base).ok());
    match inside {
        Some(inside) if inside.as_os_str().is_empty() => base_name.into(),
        Some(inside) => with_slashes(inside),
        None => with_slashes(path),
    }
}

/// Opens the dialog where `now` is. Its answer is there once the user gave one.
fn open(browse: Browse<'_>, now: PathBuf) -> Arc<Mutex<Option<Answer>>> {
    let answer = Arc::new(Mutex::new(None));
    let mut dialog = rfd::FileDialog::new();
    // The nearest folder that there is.
    let now = std::path::absolute(&now).unwrap_or(now);
    if let Some(folder) = now.ancestors().find(|folder| folder.is_dir()) {
        dialog = dialog.set_directory(folder);
    }
    if let Browse::Open(name, endings) | Browse::Save(name, endings) = browse {
        dialog = dialog.add_filter(name, endings);
    }
    if let (Browse::Save(..), Some(file)) = (browse, now.file_name()) {
        dialog = dialog.set_file_name(file.to_string_lossy());
    }
    let ask: fn(rfd::FileDialog) -> Option<PathBuf> = match browse {
        Browse::Folder => rfd::FileDialog::pick_folder,
        Browse::Open(..) => rfd::FileDialog::pick_file,
        Browse::Save(..) => rfd::FileDialog::save_file,
    };
    let theirs = answer.clone();
    std::thread::spawn(move || {
        let start = Instant::now();
        let chosen = ask(dialog);
        let took = start.elapsed();
        if let Ok(mut answer) = theirs.lock() {
            *answer = Some(Answer { chosen, took });
        }
    });
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_in_the_project_is_written_from_there_on() {
        let base = std::path::absolute("project").unwrap();
        let shown = |path: PathBuf| shown(&path, Some(&base), "Content");
        assert_eq!(shown(base.join("build").join("game")), "build/game");
        assert_eq!(shown(base.clone()), "Content");
        let other = std::path::absolute("elsewhere").unwrap();
        assert_eq!(shown(other.clone()), with_slashes(&other));
    }
}
