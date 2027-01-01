//! What an imported file is called in the content folder. Both import windows ask for it with
//! the same row. Only an explicit confirmation may replace a file.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crusty_gui::context::Ui;
use crusty_gui::math::Pos2;

use crusty_gui::widgets::{FormRow, Note, TextEdit};

use super::dialogs_crusty::ReplacementUsers;
use super::input_editors_crusty::Icons;
use super::settings_rows::below;
use crate::engine::assets::asset_source::free_file_name;
use crate::engine::assets::import::Replacement;
use crate::engine::utils::clock;

#[derive(Default, Debug, Clone)]
pub(crate) struct ReplacePrompt {
    pub pending: Option<Replacement>,
    pub error: Option<String>,
    pub users: ReplacementUsers,
    preview: Option<NamePreview>,
}

impl ReplacePrompt {
    pub fn confirmed(&mut self, ui: &mut Ui, icons: &Icons) -> bool {
        let Some(review) = &self.pending else {
            return false;
        };
        match self.users.review(ui, review.asset(), icons) {
            Some(true) => true,
            Some(false) => {
                self.pending = None;
                false
            }
            None => false,
        }
    }

    /// The last look before `row.show` is believed: whether nobody has put a `file` there
    /// while the dialog was open. If one is there, the row looks again and offers what can
    /// be done.
    pub(super) fn is_still_free(
        &mut self,
        folder: &Path,
        adopted: Option<&Path>,
        file: &str,
    ) -> bool {
        let is_free = !Place { folder, adopted }.is_taken(file);
        if !is_free {
            self.preview = None;
        }
        is_free
    }
}

/// What was seen on the disk counts for this long.
pub(super) const CHECK_AGAIN: Duration = Duration::from_secs(1);

pub(super) fn is_old(at: Instant) -> bool {
    clock::elapsed(at) >= CHECK_AGAIN
}

/// A preview lasts for a moment and these inputs. Replacement still reviews the
/// actual files, and importing a new file requires a free destination at write time.
#[derive(Debug, Clone)]
struct NamePreview {
    at: Instant,
    folder: PathBuf,
    source: PathBuf,
    adopts: bool,
    usual: String,
    text: String,
    problem: Option<&'static str>,
    free: Option<String>,
    can_replace: bool,
}

/// Before the ending and after it.
const PAD: f32 = 8.0;

/// The row `File name`.
pub(super) struct NameRow<'a> {
    /// Where the file goes, on this computer.
    pub folder: &'a Path,
    pub root: &'a Path,
    pub replace: &'a mut ReplacePrompt,
    pub source: &'a Path,
    /// A source that lies there without its settings is taken as it is, and not copied.
    pub adopts: bool,
    pub label_w: f32,
}

impl NameRow<'_> {
    /// `name` is what the user wants instead of the usual one, which is that of the source or
    /// the next free one. Returns the name with its ending, or why it cannot be had.
    pub fn show(self, ui: &mut Ui, name: &mut Option<String>) -> Result<String, &'static str> {
        let [stem, ending] = [self.source.file_stem(), self.source.extension()]
            .map(|part| part.unwrap_or_default().to_string_lossy());
        let place = Place {
            folder: self.folder,
            adopted: self.adopts.then_some(self.source),
        };
        let preview = &mut self.replace.preview;
        if preview.as_ref().is_some_and(|last| {
            last.folder != self.folder
                || last.source != self.source
                || last.adopts != self.adopts
                || is_old(last.at)
        }) {
            *preview = None;
        }
        let usual = preview.as_ref().map_or_else(
            || place.free_name(&stem, &ending),
            |last| last.usual.clone(),
        );
        let mut text = name.clone().unwrap_or_else(|| usual.clone());
        let field = FormRow::new("File name")
            .name("name")
            .help("What the copy is called in Content. Its ending stays")
            .label_width(self.label_w)
            .no_reset()
            .show(ui, |ui| {
                name_field(ui, &mut text, &format!(".{ending}"), false)
                    .response
                    .rect
            })
            .inner;
        // It can have been typed for another folder.
        let target = self.folder.join(format!("{}.{ending}", text.trim()));
        if preview.as_ref().is_some_and(|last| last.text != text) {
            *preview = None;
        }
        let checked = preview.get_or_insert_with(|| {
            let problem = place.name_problem(&text, &ending);
            let is_taken = problem == Some(TAKEN);
            NamePreview {
                at: clock::now(),
                folder: self.folder.to_owned(),
                source: self.source.to_owned(),
                adopts: self.adopts,
                usual: usual.clone(),
                text: text.clone(),
                problem,
                free: is_taken.then(|| place.free_name(text.trim(), &ending)),
                can_replace: is_taken
                    && target.symlink_metadata().is_ok_and(|it| it.is_file())
                    && target.canonicalize().ok() != self.source.canonicalize().ok(),
            }
        });
        let mut problem = checked.problem;
        let (use_name, replace) = match &checked.free {
            Some(next) => below(ui, self.label_w, f32::MAX, |ui| {
                ui.named("name", |ui| {
                    super::dialogs_crusty::taken_name(
                        ui,
                        field,
                        next,
                        checked.can_replace.then_some("Replace…"),
                    )
                })
            }),
            None => {
                if let Some(why) = problem {
                    below(ui, self.label_w, f32::MAX, |ui| {
                        Note::new(why).blocking_at(ui, field).show(ui)
                    });
                }
                (false, false)
            }
        };
        if replace {
            self.replace.users = ReplacementUsers::default();
            match Replacement::review(self.root, self.source, &target) {
                Ok(review) => self.replace.pending = Some(review),
                Err(error) => self.replace.error = Some(error.to_string()),
            }
        }
        if problem != Some(TAKEN) {
            self.replace.error = None;
        }
        if let Some(error) = &self.replace.error {
            below(ui, self.label_w, f32::MAX, |ui| {
                Note::new(error).warning().show(ui)
            });
        }
        if problem.is_none() && *stem != *text && text == usual {
            let there = format!("Will be saved as {usual}.{ending}. The original stays.");
            below(ui, self.label_w, f32::MAX, |ui| Note::new(&there).show(ui));
        }
        if let Some(free) = checked.free.as_ref().filter(|_| use_name) {
            text.clone_from(free);
            problem = place.name_problem(&text, &ending);
        }
        *name = (text != usual).then(|| text.clone());
        match problem {
            Some(why) => Err(why),
            None => Ok(format!("{}.{ending}", text.trim())),
        }
    }
}

/// The ending is in the field, as a unit is, and cannot be changed.
pub(super) fn name_field(
    ui: &mut Ui,
    name: &mut String,
    ending: &str,
    focus: bool,
) -> crusty_gui::widgets::TextEditOutput {
    let style = ui.style();
    let font = style.fonts.body;
    let size = ui.painter().measure_text(ending, font, None);
    let field = TextEdit::new(name).width(ui.available_size().x);
    let out = field
        .request_focus(focus)
        .keep_focus_on_submit(true)
        .inert_end(size.x + 2.0 * PAD)
        .show_full(ui);
    let rect = out.response.rect;
    let at = Pos2::new(rect.max.x - PAD - size.x, rect.center().y - size.y * 0.5);
    let dim = style.palette.text_secondary;
    ui.painter().text(at, ending, font, dim, None);
    out
}

const TAKEN: &str = "This name is taken";

struct Place<'a> {
    folder: &'a Path,
    /// This file is no other one.
    adopted: Option<&'a Path>,
}

impl Place<'_> {
    /// Also by the settings of a model that is not there any more: they would be used.
    fn is_taken(&self, file: &str) -> bool {
        let path = self.folder.join(file);
        let is_same = |source: &Path| {
            let both = [source, &path].map(|it| it.canonicalize().ok());
            both[0].is_some() && both[0] == both[1]
        };
        let is_there = path.exists() && !self.adopted.is_some_and(is_same);
        is_there || self.folder.join(format!("{file}.import")).exists()
    }

    /// Without its ending: `name`, or else the first of `name_1`, `name_2` and so on that is
    /// free.
    fn free_name(&self, name: &str, ending: &str) -> String {
        let ends_in_number = name.rsplit_once('_').filter(|(_, number)| {
            !number.is_empty() && number.chars().all(|digit| digit.is_ascii_digit())
        });
        let base = match ends_in_number {
            Some((base, _)) if self.is_taken(&format!("{name}.{ending}")) => base,
            _ => name,
        };
        let free = free_file_name(base, ending, |file| self.is_taken(file));
        let stem = free.strip_suffix(&format!(".{ending}"));
        stem.unwrap_or(&free).to_string()
    }

    /// Why a copy cannot be called `name`. Its ending is that of the source.
    fn name_problem(&self, name: &str, ending: &str) -> Option<&'static str> {
        let name = name.trim();
        if name.is_empty() {
            return Some("Give the file a name");
        }
        if name.contains(['/', '\\', ':']) || name.ends_with('.') {
            return Some("A name without slashes, and no dot at its end");
        }
        self.is_taken(&format!("{name}.{ending}")).then_some(TAKEN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(folder: &Path) -> Place<'_> {
        Place {
            folder,
            adopted: None,
        }
    }

    #[test]
    fn a_copy_cannot_take_the_name_of_a_file_that_is_there() {
        let textures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../content/textures");
        let problem = |name| place(&textures).name_problem(name, "png");
        assert_eq!(problem("sprite"), Some(TAKEN));
        assert!(problem(" ").is_some());
        assert!(problem("a/b").is_some());
        assert_eq!(problem("a sprite of my own"), None);
    }

    #[test]
    fn the_repair_counts_on_from_the_number_that_is_there() -> std::io::Result<()> {
        let folder = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&folder)?;
        let free = |name, ending| place(&folder).free_name(name, ending);
        assert_eq!(free("tree_1", "fbx"), "tree_1");
        for file in ["tree.fbx", "tree_1.fbx", "tree_2.fbx.import"] {
            std::fs::write(folder.join(file), "")?;
        }
        assert_eq!(free("tree", "fbx"), "tree_3");
        assert_eq!(free("tree_1", "fbx"), "tree_3");
        assert_eq!(free("tree", "png"), "tree");
        // Without settings beside it, it is only not imported yet.
        let source = folder.join("tree.fbx");
        let here = Place {
            folder: &folder,
            adopted: Some(&source),
        };
        assert!(!here.is_taken("tree.fbx") && here.is_taken("tree_1.fbx"));
        std::fs::write(folder.join("tree.fbx.import"), "")?;
        assert!(here.is_taken("tree.fbx"));
        std::fs::remove_dir_all(folder)
    }
    #[test]
    fn import_preview_stays_until_the_input_changes() {
        use crate::engine::rendering::GpuContext;
        use crusty_gui::{
            context::Context,
            input::{Modifiers, RawInput},
            math::{Rect, Vec2},
            text::TextRenderer,
        };
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut ctx = Context::new();
        let mut text = TextRenderer::new(gpu.device.clone(), [1024, 1024]);
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(root.join("other")).unwrap();
        let mut replace = ReplacePrompt::default();
        let mut preview = |folder: &Path, name: Option<&str>| {
            let screen_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 300.0));
            ctx.begin_frame(RawInput {
                screen_rect,
                pixels_per_point: 1.0,
                time: 0.0,
                predicted_dt: 1.0 / 60.0,
                modifiers: Modifiers::empty(),
                events: vec![],
            });
            let result = ctx.run_root(&mut text, screen_rect, |ui| {
                let row = NameRow {
                    folder,
                    root: &root,
                    replace: &mut replace,
                    source: Path::new("tree.fbx"),
                    adopts: false,
                    label_w: 110.0,
                };
                row.show(ui, &mut name.map(str::to_owned))
            });
            ctx.end_frame();
            result
        };
        let first = preview(&root, None);
        std::fs::write(root.join("tree.fbx"), "").unwrap();
        let same = preview(&root, None);
        let other = preview(&root.join("other"), None);
        let back = preview(&root, None);
        let taken = preview(&root, Some("tree"));
        std::fs::remove_file(root.join("tree.fbx")).unwrap();
        let still = preview(&root, Some("tree"));
        std::thread::sleep(CHECK_AGAIN);
        let gone = preview(&root, Some("tree"));
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(first, Ok("tree.fbx".into()));
        assert_eq!(same, first);
        assert_eq!(other, first);
        assert_eq!(back, Ok("tree_1.fbx".into()));
        assert_eq!(taken, Err(TAKEN));
        assert_eq!(still, taken);
        assert_eq!(gone, first);
    }
}
