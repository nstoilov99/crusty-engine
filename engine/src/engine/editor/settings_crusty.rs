//! Editor Preferences and Project Settings: one window with a list of pages at the left, a
//! search over all of them, and what happens to the changes at the bottom.
//!
//! The preferences are of this computer. They are used at once, and saved half a second
//! later to `editor_prefs.ron`. The settings of the project wait for Save or Ctrl+S.

use std::collections::HashMap;
use std::time::Instant;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Button, EmptyState, ScrollArea, SearchField, Window};

use super::asset_browser::AssetBrowserPanel;
use super::dialogs_crusty::confirm_dialog;
use super::editor_prefs::{EditorPrefs, PREFS_FILE};
use super::field_errors::{error_link, FieldError};
use super::input_editors_crusty::input_page_dialogs;
use super::input_errors;
use super::input_labels::active_on;
use super::input_page::InputPage;
use super::keymap::{Action, Keymap};
use super::plugin_manager::{plugin_dialog, PluginManagerModel};
use super::prefs_pages::{self, SHORTCUTS_PAGE};
use super::project_config::{ProjectConfig, PROJECT_FILE};
use super::project_pages;
use super::settings_history::SettingsHistory;
use super::settings_rows::Rows;
use super::shortcuts_page::{self, Rebinding};
use crate::engine::input::action::{InputSource, KeyCode};
use crate::engine::input::enhanced_action::InputActionSet;
use crate::engine::input::input_file::{self, INPUT_FILE_SHOWN};
use crate::engine::input::GamepadState;
use crate::engine::plugins::PluginSettingsEntry;
use crate::engine::utils::window_config::VSyncMode;

/// Of both windows: it fits a screen of 1280 by 720, and the pages Input and Plugins have two
/// columns.
fn window_size(screen: Vec2) -> Vec2 {
    (screen - Vec2::splat(120.0)).min(Vec2::new(1024.0, 780.0))
}
const PAGES_W: f32 = 180.0;
const PAGE_H: f32 = 24.0;
const FOOTER_H: f32 = 42.0;
const PAD: f32 = 8.0;

/// A page of Project Settings that a link opens: its place in `project_pages::PAGES`.
#[derive(Clone, Copy)]
pub enum ProjectPage {
    World = 1,
    Networking = 2,
    Input = 3,
    Plugins = 4,
}

/// All that a page of Editor Preferences changes, for one step of undo.
type Prefs = (EditorPrefs, Keymap, VSyncMode);
/// The same of Project Settings.
type Project = (ProjectConfig, (InputActionSet, super::input_page::Ids));

#[derive(Clone, Copy, PartialEq)]
enum Reset {
    Prefs,
    Shortcuts,
}

/// UI + persistence state for both settings windows. Owned by the app;
/// `flush_prefs` must be called once per frame for the debounced autosave.
pub struct SettingsState {
    pub prefs: EditorPrefs,
    /// Snapshot the app last applied to live editor state (diffed per frame).
    pub prefs_applied: EditorPrefs,
    prefs_dirty_at: Option<Instant>,
    pub prefs_open: bool,
    prefs_search: String,
    from_networking: bool,
    prefs_page: usize,
    prefs_history: SettingsHistory<Prefs>,
    /// The row of the preferences that a button of the search leads to.
    prefs_goes_to: Option<String>,
    /// What the user has to say yes to first.
    asks_to_reset: Option<Reset>,

    pub project: ProjectConfig,
    pub project_saved: ProjectConfig,
    pub project_open: bool,
    project_search: String,
    /// The page of Project Settings that is in view.
    project_page: usize,
    /// The Input page, saved with the others but in its own file.
    pub(super) input: InputPage,
    project_history: SettingsHistory<Project>,
    /// The field that the link of the footer leads to.
    goes_to: Option<&'static str>,
    /// Why the last save of the project did not work.
    save_error: Option<String>,
    to_apply: bool,

    /// Mirror of `WindowConfig.vsync`; the app persists changes + flags restart.
    pub vsync: VSyncMode,
    pub restart_pending: bool,

    /// Plugin Manager page state (39.8 P6).
    pub plugins: super::plugin_manager::PluginManagerState,

    rebinding: Rebinding,
    /// Set when the keymap changed; the app debounces the `keymap.ron` write
    /// exactly as it does `editor_prefs.ron`.
    keymap_dirty_at: Option<Instant>,
}

impl SettingsState {
    fn project_step(&self) -> Project {
        (self.project.clone(), self.input.step())
    }

    /// Open Editor Preferences at the shortcuts. What was searched for before would hide
    /// them.
    pub fn open_shortcuts(&mut self) {
        self.prefs_open = true;
        self.prefs_page = SHORTCUTS_PAGE;
        self.prefs_search.clear();
    }

    /// Open Project Settings at the page it showed last. What was searched
    /// for then would hide it.
    pub fn open_project_window(&mut self) {
        self.project_open = true;
        self.project_search.clear();
    }

    /// Open Project Settings at `page`.
    pub fn open_project(&mut self, page: ProjectPage) {
        self.project_page = page as usize;
        self.open_project_window();
    }

    pub(super) fn shows_input(&self) -> bool {
        self.project_open && self.project_page == ProjectPage::Input as usize
    }

    /// Follow the field even when the unsaved page differs from the game.
    pub fn open_input(&mut self, link: super::input_page::InputLink) {
        self.open_project(ProjectPage::Input);
        self.input.follow(link);
    }

    /// `input` is what was read of the project's input actions.
    pub fn new(
        prefs: EditorPrefs,
        project: ProjectConfig,
        input: Result<InputActionSet, String>,
        vsync: VSyncMode,
    ) -> Self {
        Self {
            input: InputPage::new(input),
            goes_to: None,
            save_error: None,
            to_apply: false,
            prefs_applied: prefs.clone(),
            prefs,
            prefs_dirty_at: None,
            prefs_open: false,
            prefs_search: String::new(),
            from_networking: false,
            prefs_page: 0,
            prefs_history: SettingsHistory::default(),
            prefs_goes_to: None,
            asks_to_reset: None,
            rebinding: Rebinding::default(),
            keymap_dirty_at: None,
            project_saved: project.clone(),
            project,
            project_open: false,
            project_search: String::new(),
            project_page: 0,
            project_history: SettingsHistory::default(),
            vsync,
            restart_pending: false,
            plugins: super::plugin_manager::PluginManagerState::default(),
        }
    }

    /// The scene that the game starts with, chosen outside of the window: one step of its undo.
    pub fn choose_start_scene(&mut self, scene: String) {
        let before = self.project_step();
        self.project_history.begin(&before);
        self.project.default_scene = scene;
        let after = self.project_step();
        self.project_history.follow(&after, false);
    }

    /// True once after a save: the open scenes do not have the saved values
    /// yet.
    pub fn take_project_saved(&mut self) -> bool {
        std::mem::take(&mut self.to_apply)
    }

    pub fn saved_input(&self) -> &InputActionSet {
        self.input.saved()
    }

    /// The file of the input actions has changed, and `file` is what was read of it. True
    /// if there are edits that stay.
    pub fn input_file_changed(&mut self, file: Result<InputActionSet, String>) -> bool {
        let before = self.input.saved().clone();
        self.input.file_changed(file);
        let changed = *self.input.saved() != before;
        self.to_apply |= changed;
        changed && self.input.changed_outside()
    }

    /// Why the file of the input actions cannot be read, if it is there.
    pub fn broken_input(&self) -> Option<&str> {
        self.input.broken()
    }

    /// True while a binding of the Input page waits for its input.
    pub fn is_listening(&self) -> bool {
        self.input.listening.is_some()
    }

    /// The input it waits for. False if it does not wait, or no longer.
    pub fn hear(&mut self, source: InputSource) -> bool {
        self.input.hear(source)
    }

    /// Whether a binding of the Input page takes this change of a key, which then does
    /// nothing else. `None` is a key that no action can have.
    pub fn hear_key(&mut self, key: Option<KeyCode>, pressed: bool, repeat: bool) -> bool {
        self.input.hear_key(key, pressed, repeat)
    }

    /// The window does not report the gamepad, so this has it as it is now.
    pub fn hear_gamepad(&mut self, gamepad: &GamepadState) {
        if let Some(listening) = &mut self.input.listening {
            listening.hear_gamepad(active_on(gamepad));
        }
    }

    pub fn project_dirty(&self) -> bool {
        self.unsaved_files().next().is_some()
    }

    pub fn unsaved_files(&self) -> impl Iterator<Item = &'static str> {
        [
            self.is_project_file_dirty().then_some(PROJECT_FILE),
            self.is_input_file_dirty().then_some(INPUT_FILE_SHOWN),
        ]
        .into_iter()
        .flatten()
    }

    pub fn is_project_file_dirty(&self) -> bool {
        self.project != self.project_saved
    }

    pub fn is_input_file_dirty(&self) -> bool {
        self.input.dirty()
    }

    /// What a save of `project.ron` would write.
    pub fn project_text(&self) -> ron::Result<String> {
        self.project.text()
    }

    /// The edits of the input actions, for [`restore_input`](Self::restore_input).
    pub fn input_text(&self) -> ron::Result<String> {
        input_file::text_of(&self.input.copy())
    }

    /// Takes over a copy of the project's settings, as an edit that is not saved.
    pub fn restore_project(&mut self, text: &str) -> Result<(), String> {
        self.project = ron::from_str(text).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The same with one of the input actions.
    pub fn restore_input(&mut self, text: &str) -> Result<(), String> {
        let set = content_format::read(text.as_bytes()).map_err(|e| e.to_string())?;
        self.input.restore_copy(set);
        Ok(())
    }

    pub fn prefs_saving(&self) -> bool {
        self.prefs_dirty_at.is_some()
    }

    /// Restart the autosave debounce; called by the app when it detects a
    /// prefs change (window edits and menu play-settings edits alike).
    pub fn mark_prefs_dirty(&mut self) {
        self.prefs_dirty_at = Some(crate::engine::utils::clock::now());
    }

    /// True while a row of Keyboard Shortcuts waits for its new key, which
    /// must not also do what it is bound to now.
    pub fn is_capturing_shortcut(&self) -> bool {
        self.rebinding.waiting.is_some()
    }

    /// Restart the `keymap.ron` autosave debounce.
    pub fn mark_keymap_dirty(&mut self) {
        self.keymap_dirty_at = Some(crate::engine::utils::clock::now());
    }

    /// Debounced autosave of `keymap.ron`, on the same 500ms as prefs — a
    /// rebind is an edit like any other, with no OK button to press.
    pub fn flush_keymap(&mut self, keymap: &Keymap) {
        if let Some(t) = self.keymap_dirty_at {
            if crate::engine::utils::clock::elapsed(t).as_millis() >= 500 {
                let _ = keymap.save();
                self.keymap_dirty_at = None;
            }
        }
    }

    /// Debounced autosave of `editor_prefs.ron` (~500ms after the last edit).
    /// Also forgets why a save of the project did not work, once nothing of
    /// it is unsaved.
    pub fn flush_prefs(&mut self) {
        if self.save_error.is_some() && !self.project_dirty() {
            self.save_error = None;
        }
        if let Some(t) = self.prefs_dirty_at {
            if crate::engine::utils::clock::elapsed(t).as_millis() >= 500 {
                self.save_prefs();
            }
        }
    }

    /// Write the preferences if they changed since they were last written.
    /// For the autosave, and for the exit, which does not wait for it.
    pub fn save_prefs(&mut self) {
        if self.prefs_dirty_at.take().is_some() {
            let _ = self.prefs.save();
        }
    }

    /// Save the pages of Project Settings that changed: `project.ron` (+
    /// exported net_config passthrough) and the input actions; Ctrl+S path. Nothing is saved
    /// while a value in it breaks something: the footer of the window has a link to that one.
    pub fn save_project(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        self.save_files(true, true)
    }

    /// The exit dialog can save one file while discarding changes to the other.
    pub fn save_files(
        &mut self,
        project: bool,
        input: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let errors = self.project_errors();
        let mut errors = errors.iter().filter(|error| self.is_unsaved(error));
        if let Some(error) = errors.find(|error| match is_of_input(error) {
            true => input,
            false => project,
        }) {
            return Err(format!("{} first", error.link(&project_pages::PAGES)).into());
        }
        let result = self.write_project(project, input);
        self.save_error = result.as_ref().err().map(ToString::to_string);
        result
    }

    /// Whether the file with the error is one that a save writes. In another one it stops
    /// nothing.
    fn is_unsaved(&self, error: &FieldError) -> bool {
        match is_of_input(error) {
            true => self.is_input_file_dirty(),
            false => self.is_project_file_dirty(),
        }
    }

    /// What cannot be saved, on all pages.
    fn project_errors(&self) -> Vec<FieldError> {
        let mut all = project_pages::errors(&self.project);
        // What cannot be read cannot be repaired here.
        if self.input.broken().is_none() {
            let input = input_errors::errors(self.input.edited());
            all.extend(input.iter().map(input_errors::InputError::as_field));
        }
        all.sort_by_key(|error| error.page);
        all
    }

    /// Opens Project Settings at the first field that cannot be saved, or else where it was:
    /// the footer says then why the last save did not work.
    pub fn open_at_error(&mut self, ui: &mut Ui) {
        self.open_at(ui, 0);
    }

    /// The same for the error at this place among all of them, if it is there.
    fn open_at(&mut self, ui: &mut Ui, nth: usize) {
        self.open_project_window();
        let errors = self.project_errors();
        let Some(error) = errors.get(nth) else {
            return;
        };
        self.project_page = error.page;
        // The Input page counts its own.
        let before = errors[..nth].iter().filter(|it| it.page == error.page);
        match error.page == ProjectPage::Input as usize {
            true => self.input.go_to_error(ui, before.count()),
            false => self.goes_to = Some(error.field),
        }
    }

    fn write_project(
        &mut self,
        project: bool,
        input: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        if input && self.input.dirty() {
            // Also when it is refused: it has read what the file says now.
            self.to_apply = true;
            self.input.save()?;
        }
        if project && self.is_project_file_dirty() {
            let saved = self.project.save();
            saved.map_err(|error| format!("{PROJECT_FILE}: {error}"))?;
            self.project_saved = self.project.clone();
            self.to_apply = true;
        }
        Ok(())
    }
}

/// The parts of a settings window, with their backgrounds.
struct Shell {
    pages: Rect,
    content: Rect,
    footer: Rect,
}

fn shell(ui: &mut Ui, pages_width: f32) -> Shell {
    let style = ui.style();
    let (palette, pad) = (style.palette, style.spacing.padding);
    let inner = ui.available();
    let all = Rect::from_min_max(inner.min - Vec2::splat(pad), inner.max + Vec2::splat(pad));
    let bottom = all.max.y - FOOTER_H;
    let side = all.min.x + pages_width;
    let pages = Rect::from_min_max(all.min, Pos2::new(side, bottom));
    let footer = Rect::from_min_max(Pos2::new(all.min.x, bottom), all.max);
    let line = style.metrics.border;
    ui.painter().rect_filled(pages, 0.0, palette.window);
    ui.painter().rect_filled(footer, 0.0, palette.window);
    let right = Rect::from_min_size(Pos2::new(side, all.min.y), Vec2::new(line, pages.height()));
    ui.painter().rect_filled(right, 0.0, palette.stroke);
    let top = Rect::from_min_size(footer.min, Vec2::new(footer.width(), line));
    ui.painter().rect_filled(top, 0.0, palette.stroke);
    Shell {
        pages,
        content: Rect::from_min_max(
            Pos2::new(side + line, all.min.y),
            Pos2::new(all.max.x, bottom - PAD),
        ),
        footer,
    }
}

fn search_field(ui: &mut Ui, pages: Rect, search: &mut String, hint: &str) {
    let at = pages.min + Vec2::splat(PAD);
    let size = Vec2::new(pages.width() - PAD * 2.0, 24.0);
    let place = Rect::from_min_size(at, size);
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    ui.run_at(
        place,
        Direction::TopDown,
        Id::new("search"),
        options,
        |ui| {
            SearchField::new(search, hint).show(ui);
        },
    );
}

/// The list of the pages. After the page itself, whose rows say what the search found, what
/// is wrong and what is changed. `changed` is what a dot at a page means: `not saved yet`.
fn page_list(ui: &mut Ui, area: Rect, rows: &Rows, project: bool) -> Option<usize> {
    let style = ui.style();
    let palette = style.palette;
    let mut chosen = None;
    let (changed, dot_color) = if project {
        ("not saved yet", palette.accent_active)
    } else {
        ("not the default", palette.text_secondary)
    };
    for (at, name) in rows.pages().iter().enumerate() {
        let top = area.min.y + PAD * 2.0 + 24.0 + at as f32 * PAGE_H;
        let row = Rect::from_min_size(
            Pos2::new(area.min.x + 4.0, top),
            Vec2::new(area.width() - 8.0, PAGE_H),
        );
        let id = Id::new("settings page").with(*name);
        let is_current = rows.selected() == at && !rows.is_searching();
        let resp = ui.named("categories", |ui| {
            if *name == prefs_pages::SHORTCUTS {
                ui.name_next("Keyboard Shortcuts");
            }
            let resp = ui.interact(id, row);
            if let Some(node) = ui.record(id, WidgetKind::Selectable, name, row) {
                node.checked = Some(is_current);
            }
            resp
        });
        if resp.clicked {
            chosen = Some(at);
        }
        let round = style.rounding.widget;
        if is_current {
            ui.painter().selected_row(row, round, &style);
        } else if resp.hovered {
            ui.painter().hovered_row(row, round, &style);
        }
        let found = rows.found[at];
        let color = match () {
            _ if is_current => palette.selection_text,
            _ if rows.is_searching() && found > 0 => palette.text,
            _ if rows.is_searching() => palette.text_secondary.with_alpha(0.75),
            _ => palette.text_secondary,
        };
        let line = style.fonts.body;
        let text = |ui: &mut Ui, x: f32, text: &str, color: Color| {
            let size = ui.painter().measure_text(text, line, None);
            let at = Pos2::new(x, row.center().y - size.y * 0.5);
            ui.painter().text(at, text, line, color, None);
        };
        text(ui, row.min.x + 8.0, name, color);
        if rows.is_searching() {
            let found = found.to_string();
            let width = ui.painter().measure_text(&found, line, None).x;
            text(ui, row.max.x - 8.0 - width, &found, color);
        } else if let Some(why) = rows.problem_of(at) {
            let center = Pos2::new(row.max.x - 14.0, row.center().y);

            let icons = ui.ctx().icons;
            let icon = match rows.blocked(at) {
                true => icons.error,
                false => icons.warning,
            };
            if let Some(icon) = icon {
                let place = ui.ctx().snap_square(center, 14.0);
                ui.painter().image(place, icon, Color::WHITE);
            }
            if resp.hovered {
                show_tooltip_for(ui, row, why);
            }
        } else if rows.changed[at] > 0 {
            let dot = Pos2::new(row.max.x - 14.0, row.center().y);
            ui.painter().circle_filled(dot, 3.0, dot_color);

            if resp.hovered {
                let tip = if project {
                    let file = if at == ProjectPage::Input as usize {
                        INPUT_FILE_SHOWN
                    } else {
                        PROJECT_FILE
                    };
                    match rows.problem_of(at) {
                        Some(why) => format!("{file} is {changed}\n{why}"),
                        None => format!("{file} is {changed}"),
                    }
                } else {
                    match rows.changed[at] {
                        1 => format!("1 setting is {changed}"),
                        count => format!("{count} settings are {changed}"),
                    }
                };
                show_tooltip_for(ui, row, &tip);
            }
        }
    }
    chosen
}

/// The rows, which scroll if there are more than fit.
pub(super) fn scrolling<R>(ui: &mut Ui, area: Rect, id: Id, body: impl FnOnce(&mut Ui) -> R) -> R {
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let (body, _) = ui.run_at(area, Direction::TopDown, id, options, |ui| {
        let scroll = ScrollArea::new(area.height())
            .auto_shrink(false)
            .keep_gutter();
        scroll.inset(0.0).spacing(0.0).show(ui, |ui| {
            let mut column = ui.available();
            column.max.x = column.max.x.min(column.min.x + 760.0);
            let options = UiOptions {
                padding: Vec2::new(16.0, PAD),
                spacing: 0.0,
            };
            let (result, used) =
                ui.run_at(column, Direction::TopDown, id.with("rows"), options, body);
            ui.allocate(Vec2::new(column.width(), used.height() + PAD * 2.0));
            result
        })
    });
    body
}

pub(super) const PAGE_TITLE: f32 = 15.0;

pub(super) fn page_title(ui: &mut Ui, title: &str) {
    let style = ui.style();
    let row = ui.allocate(Vec2::new(
        ui.available_size().x,
        style.metrics.control_height,
    ));
    let family = FontFamily::Medium;
    let mut painter = ui.painter();
    let shown = painter.elide_family(title, PAGE_TITLE, row.width(), Elide::End, family);
    let size = painter.measure_text_family(&shown, PAGE_TITLE, None, family);
    painter.text_family(
        Pos2::new(row.min.x, row.center().y - size.y * 0.5),
        &shown,
        PAGE_TITLE,
        style.palette.text,
        None,
        family,
    );
    if shown != title && ui.contains_pointer(row) {
        show_tooltip_for(ui, row, title);
    }
    ui.add_space(6.0);
}

fn nothing_found(ui: &mut Ui, area: Rect, search: &mut String) {
    let empty = EmptyState::nothing_matches(search);
    let empty = empty.hint("Try another word, or look at the pages.");
    if empty.show(ui, area) {
        search.clear();
    }
}

/// A text of the footer. The tooltip has all of it if it does not fit.
fn footer_text(ui: &mut Ui, footer: Rect, [left, right]: [f32; 2], text: &str, color: Color) {
    let font = ui.style().fonts.body;
    let shown = ui.painter().elide(text, font, right - left, Elide::End);
    let size = ui.painter().measure_text(&shown, font, None);
    let at = Pos2::new(left, footer.center().y - size.y * 0.5);
    ui.painter().text(at, &shown, font, color, None);
    let area = Rect::from_min_size(at, size);
    if shown != text && ui.contains_pointer(area) {
        show_tooltip_for(ui, area, text);
    }
}

/// The file that the window writes, at the left of its footer: whose settings these are.
/// Returns where the text after it begins.
fn footer_file(ui: &mut Ui, footer: Rect, left: f32, file: &str) -> f32 {
    let style = ui.style();
    let (font, mono) = (style.fonts.small, FontFamily::Mono);
    let mut painter = ui.painter();
    let size = painter.measure_text_family(file, font, None, mono);
    let at = Pos2::new(left, footer.center().y - size.y * 0.5);
    let color = style.palette.text_secondary;
    painter.text_family(at, file, font, color, None, mono);
    let id = ui.alloc_id("file of the settings");
    ui.name_next("file");
    ui.record(id, WidgetKind::Label, file, Rect::from_min_size(at, size));
    left + size.x + 12.0
}

/// The buttons of the footer: Undo and Redo at its left end, the others from the right to the
/// left. The text of the footer goes from `left` to `right`.
struct Footer {
    area: Rect,
    left: f32,
    right: f32,
}

impl Footer {
    fn new(area: Rect) -> Self {
        Self {
            area,
            left: area.min.x + PAD,
            right: area.max.x - PAD,
        }
    }

    fn show(&mut self, ui: &mut Ui, button: Button, name: &str, least: f32) -> bool {
        let height = ui.style().metrics.control_height + 2.0;
        let width = button.desired_size(ui).x.max(least).ceil();
        let at = Pos2::new(self.right - width, self.area.center().y - height * 0.5);
        self.right = at.x - PAD;
        ui.name_next(name);
        let place = Rect::from_min_size(at, Vec2::new(width, height));
        button.at(place).show(ui).clicked
    }

    /// Returns whether a step back is wanted, or one forth.
    fn undo_redo(
        &mut self,
        ui: &mut Ui,
        icons: &HashMap<String, TextureId>,
        keymap: &Keymap,
        [undo, redo]: [bool; 2],
    ) -> Option<bool> {
        let mut wanted = None;
        let both = [
            ("Undo", "undo", Action::UNDO, undo, true),
            ("Redo", "redo", Action::REDO, redo, false),
        ];
        let size = Vec2::splat(ui.style().metrics.control_height + 2.0);
        for (name, icon, action, enabled, is_back) in both {
            let keys = keymap.chord_label(action);
            let text = format!("{name} the last change here");
            let tip = keys.map_or(text.clone(), |keys| format!("{text} ({keys})"));
            let nothing = format!("Nothing to {} here", name.to_lowercase());
            let button = Button::new("").icon(icons.get(icon).copied()).ghost();
            let button = button.tooltip(tip).blocked((!enabled).then_some(nothing));
            let at = Pos2::new(self.left, self.area.center().y - size.y * 0.5);
            ui.name_next(name);
            let button = button.takes_focus(false).at(Rect::from_min_size(at, size));
            if button.show(ui).clicked {
                wanted = Some(is_back);
            }
            self.left += size.x + 2.0;
        }
        self.left += PAD;
        wanted
    }
}

/// The key for it, if no field has the keys.
fn undo_key(ui: &mut Ui, keymap: &Keymap) -> Option<bool> {
    if ui.ctx().text_has_keys() {
        return None;
    }
    let input = &mut ui.ctx_mut().input;
    if keymap.take_press(input, Action::UNDO) {
        return Some(true);
    }
    keymap.take_press(input, Action::REDO).then_some(false)
}

/// Whether the user is in the middle of a change.
fn is_changing(ui: &Ui) -> bool {
    ui.ctx().memory.active_widget.is_some() || ui.ctx().text_focused()
}

/// Of both windows with settings.
fn window<'a>(window: Window<'a>, open: &'a mut bool, ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    window
        .modal(true)
        .resizable(false)
        .collapsible(false)
        .anchor_center(true)
        .default_size(window_size(ui.ctx().screen_rect().size()))
        .open(open)
        .show(ui, body);
}

// ── Editor Preferences ───────────────────────────────────────────────────

pub fn editor_prefs_window(
    ui: &mut Ui,
    state: &mut SettingsState,
    keymap: &mut Keymap,
    icons: &HashMap<String, TextureId>,
) {
    if !state.prefs_open {
        // Closed with the mouse while a row waited for its key.
        state.rebinding = Rebinding::default();
        state.asks_to_reset = None;
        return;
    }
    let before = keymap.clone();
    let now = (state.prefs.clone(), before.clone(), state.vsync);
    state.prefs_history.begin(&now);
    shortcuts_page::hear(ui, keymap, &mut state.rebinding);
    let mut step = None;
    if let Some(reset) = state.asks_to_reset {
        ask_to_reset(ui, state, keymap, reset);
    } else if state.rebinding.waiting.is_none() {
        step = undo_key(ui, keymap);
    }

    let mut open = true;
    let mut opens_project = false;
    let shown = Window::new("Editor Preferences").scope("This computer");
    window(shown, &mut open, ui, |ui| {
        // Leave room for “Search shortcuts and keys” on every page.
        let shell = shell(ui, 200.0);
        let hint = if state.prefs_page == SHORTCUTS_PAGE {
            "Search shortcuts and keys"
        } else {
            "Search settings"
        };
        search_field(ui, shell.pages, &mut state.prefs_search, hint);
        let search = state.prefs_search.clone();
        let selected = state.prefs_page;
        let mut rows = Rows::new(&search, &prefs_pages::PAGES, selected, "the default")
            .errors(Vec::new(), state.prefs_goes_to.take());
        let id = Id::new("prefs page").with((!rows.is_searching()).then_some(selected));
        let mut content = shell.content;
        if state.from_networking {
            let back = Button::new("Back to Networking").icon(icons.get("arrow-left").copied());
            let size = back.desired_size(ui);
            let at = Pos2::new(content.max.x - 16.0 - size.x, content.min.y + PAD);
            opens_project = back.at(Rect::from_min_size(at, size)).show(ui).clicked;
            let title = Rect::from_min_max(
                content.min + Vec2::new(16.0, PAD),
                Pos2::new(at.x - PAD, content.max.y),
            );
            if !rows.is_searching() {
                ui.run_at(
                    title,
                    Direction::TopDown,
                    id.with("title"),
                    UiOptions {
                        padding: Vec2::ZERO,
                        spacing: 0.0,
                    },
                    |ui| page_title(ui, rows.pages()[selected]),
                );
            }
            content.min.y += size.y + PAD;
        }
        let mut wants_reset = false;
        scrolling(ui, content, id, |ui| {
            if !state.from_networking && !rows.is_searching() {
                page_title(ui, rows.pages()[selected]);
            }
            // A search names them twice: first those that are called so draw.
            for pass in 0..rows.passes() {
                if pass > 0 {
                    rows.next_pass();
                }
                let (prefs, vsync) = (&mut state.prefs, &mut state.vsync);
                prefs_pages::show(ui, &mut rows, prefs, vsync, state.restart_pending);
                rows.page(SHORTCUTS_PAGE);
                let rebinding = &mut state.rebinding;
                wants_reset |= shortcuts_page::show(ui, &mut rows, keymap, rebinding);
            }
        });
        opens_project |= rows.opens_other;
        if wants_reset {
            state.asks_to_reset = Some(Reset::Shortcuts);
        }
        if rows.found_nothing() {
            nothing_found(ui, shell.content, &mut state.prefs_search);
        }
        let opened = rows.opened.take();
        state.prefs_goes_to = rows.leads_to.take().map(str::to_string);
        let page = ui.rows_of_panel(shell.pages, |ui| page_list(ui, shell.pages, &rows, false));
        if let Some(page) = opened.or(page) {
            state.prefs_page = page;
            state.prefs_search.clear();
        }
        step = step.or(prefs_footer(
            ui,
            shell.footer,
            state,
            keymap,
            icons,
            rows.invalid_entry,
        ));
    });
    state.prefs_open = open && !opens_project;
    if !state.prefs_open {
        state.from_networking = false;
    }
    if opens_project {
        state.open_project(ProjectPage::Networking);
        state.goes_to = Some("Play in editor");
    }

    let now = (state.prefs.clone(), keymap.clone(), state.vsync);
    let goes_on = open && step.is_none() && is_changing(ui);
    state.prefs_history.follow(&now, goes_on);
    if let Some((prefs, keys, vsync)) = step.and_then(|back| state.prefs_history.step(back)) {
        (state.prefs, *keymap, state.vsync) = (prefs, keys, vsync);
    }
    if *keymap != before {
        state.mark_keymap_dirty();
    }
}

fn ask_to_reset(ui: &mut Ui, state: &mut SettingsState, keymap: &mut Keymap, reset: Reset) {
    let (title, message, does) = match reset {
        Reset::Prefs => (
            "Reset Preferences?",
            "All preferences go back to how they were when you first started the editor. Your \
             keyboard shortcuts will stay unchanged.",
            "Reset Preferences",
        ),
        Reset::Shortcuts => (
            "Reset Shortcuts?",
            "All the shortcuts that you changed go back to the usual ones.",
            "Reset Shortcuts",
        ),
    };
    let Some(yes) = confirm_dialog(ui, [title, message, does]) else {
        return;
    };
    state.asks_to_reset = None;
    match reset {
        _ if !yes => {}
        Reset::Prefs => {
            state.prefs.reset();
            state.vsync = VSyncMode::default();
        }
        Reset::Shortcuts => *keymap = Keymap::from_preset(keymap.preset),
    }
}

fn prefs_footer(
    ui: &mut Ui,
    footer: Rect,
    state: &mut SettingsState,
    keymap: &Keymap,
    icons: &HashMap<String, TextureId>,
    invalid: Option<String>,
) -> Option<bool> {
    let mut buttons = Footer::new(footer);
    let can = [
        state.prefs_history.can_undo(),
        state.prefs_history.can_redo(),
    ];
    let step = buttons.undo_redo(ui, icons, keymap, can);
    let reset = Button::new("Reset Preferences…").name("Reset all preferences…");
    let size = reset.desired_size(ui);
    let at = Pos2::new(buttons.left, footer.center().y - size.y * 0.5);
    if reset.at(Rect::from_min_size(at, size)).show(ui).clicked {
        state.asks_to_reset = Some(Reset::Prefs);
    }
    buttons.left = footer_file(ui, footer, buttons.left + size.x + PAD, PREFS_FILE);
    let color = ui.style().palette.text_secondary;
    let text = invalid.as_deref().map_or_else(
        || "Changes are saved at once".to_string(),
        |label| format!("{label} is not saved"),
    );
    let font = ui.style().fonts.body;
    let width = ui.painter().measure_text(&text, font, None).x.ceil();
    if let Some(label) = invalid {
        let warning = Button::new(&text).ghost().takes_focus(false);
        let size = warning.desired_size(ui);
        let place = Rect::from_min_size(
            Pos2::new(buttons.left, footer.center().y - size.y * 0.5),
            size,
        );
        ui.name_next("fix");
        if warning.at(place).show(ui).clicked {
            state.prefs_goes_to = Some(label);
        }
    } else {
        let left = buttons.left.max(buttons.right - width - PAD);
        footer_text(ui, footer, [left, buttons.right], &text, color);
    }
    step
}

// ── Project Settings ─────────────────────────────────────────────────────

/// What Project Settings shows of the rest of the editor.
pub struct ProjectCtx<'a> {
    /// Of the plugins that are on. Each has a page of its own after the others.
    pub plugin_pages: &'a mut [PluginSettingsEntry],
    pub plugins: &'a PluginManagerModel,
    pub keymap: &'a Keymap,
    pub assets: &'a mut AssetBrowserPanel,
    pub icons: &'a HashMap<String, TextureId>,
}

pub fn project_settings_window(ui: &mut Ui, state: &mut SettingsState, mut ctx: ProjectCtx) {
    if !state.project_open {
        return;
    }
    let now = state.project_step();
    state.project_history.begin(&now);
    let mut step = None;
    state.input.renamed_to = state
        .project_history
        .previous()
        .filter(|(project, ..)| *project == state.project)
        .and_then(|(_, (input, _))| state.input.missing_after_rename(input));
    if state.input.naming.is_some() || state.input.deleting.is_some() {
        input_page_dialogs(ui, &mut state.input, ctx.icons);
    } else if state.plugins.pending_cascade.is_some() {
        plugin_dialog(ui, &mut state.plugins, &mut state.project);
    } else if !state.is_listening() {
        step = undo_key(ui, ctx.keymap);
    }

    let mut open = true;
    let mut opens_prefs = false;
    let shown = Window::new("Project Settings");
    window(shown, &mut open, ui, |ui| {
        let shell = shell(ui, PAGES_W);
        search_field(
            ui,
            shell.pages,
            &mut state.project_search,
            "Search settings",
        );
        let titles: Vec<String> = ctx.plugin_pages.iter().map(|it| it.title.clone()).collect();
        let pages = project_pages::PAGES.iter().copied();
        let pages: Vec<&str> = pages.chain(titles.iter().map(String::as_str)).collect();
        // The plugin of the page can be off now.
        let selected = state.project_page.min(pages.len() - 1);
        let search = state.project_search.clone();
        let mut errors = state.project_errors();
        let mut rows = Rows::new(&search, &pages, selected, "the saved value")
            .errors(errors.clone(), state.goes_to.take().map(str::to_string));
        project_pages::show(ui, shell.content, &mut rows, state_parts(state), &mut ctx);
        if std::mem::take(&mut state.input.undo_rename) {
            step = Some(true);
        }
        if rows.found_nothing() {
            nothing_found(ui, shell.content, &mut state.project_search);
        }
        if state.project != now.0 || *state.input.edited() != now.1 .0 {
            errors = state.project_errors();
        }
        step = step.or(project_footer(ui, shell.footer, state, &ctx, &errors));
        if !state.is_project_file_dirty() {
            rows.changed.fill(0);
        }
        rows.changed[ProjectPage::Input as usize] = usize::from(state.input.dirty());
        let plugins_changed = state.project.plugins != state.project_saved.plugins;
        rows.changed[ProjectPage::Plugins as usize] = usize::from(plugins_changed);
        let opened = rows.opened.take();
        rows = rows.errors(errors, None);
        let page = ui.rows_of_panel(shell.pages, |ui| page_list(ui, shell.pages, &rows, true));
        if let Some(page) = opened.or(page) {
            state.project_page = page;
            state.project_search.clear();
        }
        opens_prefs = rows.opens_other;
    });
    if state.input.repair.is_some() {
        open = false;
    }
    if let Some(file) = state.input.open_file.take() {
        if let Some(asset) = ctx.assets.registry.get_by_path(std::path::Path::new(&file)) {
            let id = asset.id;
            ctx.assets
                .events
                .push(super::asset_browser::AssetBrowserEvent::AssetOpened { id });
            open = false;
        }
    }
    if opens_prefs {
        open = false;
        state.prefs_open = true;
        state.prefs_page = 0;
        state.prefs_goes_to = Some("Play as".into());
        state.from_networking = true;
        state.prefs_search.clear();
    }
    state.project_open = open;
    if !open
        || state.project_page != ProjectPage::Input as usize
        || !state.project_search.is_empty()
    {
        state.input.naming = None;
        state.input.deleting = None;
        state.input.stop_listening();
    }

    let now = state.project_step();
    // A binding that waits is not there yet.
    let goes_on = open && step.is_none() && (is_changing(ui) || state.is_listening());
    state.project_history.follow(&now, goes_on);
    if let Some((project, input)) = step.and_then(|back| state.project_history.step(back)) {
        state.project = project;
        state.input.restore(input);
    }
}

fn state_parts(state: &mut SettingsState) -> project_pages::Parts<'_> {
    project_pages::Parts {
        project: &mut state.project,
        saved: &state.project_saved,
        input: &mut state.input,
        plugins: &mut state.plugins,
    }
}

fn is_of_input(error: &FieldError) -> bool {
    error.page == ProjectPage::Input as usize
}

fn project_footer(
    ui: &mut Ui,
    footer: Rect,
    state: &mut SettingsState,
    ctx: &ProjectCtx,
    errors: &[FieldError],
) -> Option<bool> {
    let dirty = state.project_dirty();
    let mut buttons = Footer::new(footer);
    let can = [
        state.project_history.can_undo(),
        state.project_history.can_redo(),
    ];
    let step = buttons.undo_redo(ui, ctx.icons, ctx.keymap, can);
    let files: Vec<_> = state.unsaved_files().collect();
    let many = files.len() > 1;
    let pages = files.join(", ");
    let nothing = (!dirty).then_some("Nothing to save");
    let wrong = match errors.iter().filter(|it| state.is_unsaved(it)).count() {
        0 => None,
        1 => Some("Fix 1 value first".to_owned()),
        n => Some(format!("Fix {n} values first")),
    };
    let keys = ctx.keymap.chord_label(Action::SAVE);
    let keys = keys.map_or(String::new(), |keys| format!(" ({keys})"));
    let save = Button::new("Save").primary();
    let save = save
        .tab_stop()
        .tooltip(format!("Save {pages}{keys}"))
        .blocked(wrong.as_deref().or(nothing));
    if buttons.show(ui, save, "Save", 84.0) {
        let _ = state.save_project();
    }
    let revert = Button::new(if many { "Revert All" } else { "Revert" })
        .tab_stop()
        .tooltip(format!("Revert {pages} to the saved settings"));
    let revert = revert.blocked((!dirty).then_some("Nothing to revert"));
    if buttons.show(ui, revert, "Revert", 84.0) {
        // The button can still be active while it ends a text edit.
        let now = state.project_step();
        state.project_history.follow(&now, false);
        state.project = state.project_saved.clone();
        state.input.revert();
        let reverted = state.project_step();
        state.project_history.follow(&reverted, false);
    }

    if state.input.renaming() {
        footer_text(
            ui,
            footer,
            [buttons.left, buttons.right],
            "Finish renaming or cancel",
            ui.style().palette.text_secondary,
        );
        return step;
    }
    if !errors.is_empty() {
        let room = Rect::from_min_max(
            Pos2::new(buttons.left, footer.min.y),
            Pos2::new(buttons.right, footer.max.y),
        );
        let clicked = error_link(ui, room, errors, &project_pages::PAGES);
        let clicked = clicked.and_then(|it| errors.iter().position(|error| error == it));
        if let Some(nth) = clicked {
            state.open_at(ui, nth);
        }
        return step;
    }
    let files: Vec<_> = state.unsaved_files().collect();
    let palette = ui.style().palette;
    let (text, color) = match &state.save_error {
        Some(error) => {
            buttons.left += super::field_errors::error_icon(ui, buttons.left, footer.center().y);
            (format!("Not saved: {error}"), palette.text)
        }
        None if state.input.dirty() => {
            let message = if state.is_project_file_dirty() {
                "Project and Input unsaved"
            } else {
                "Input unsaved"
            };
            (message.to_owned(), palette.text)
        }
        None if !files.is_empty() => (String::new(), palette.text),
        None => ("Saved".to_string(), palette.text_secondary),
    };
    let files = match (files.is_empty(), state.project_page) {
        (false, _) => files.join(", "),
        (true, page) if page == ProjectPage::Input as usize => INPUT_FILE_SHOWN.into(),
        (true, _) => PROJECT_FILE.into(),
    };
    // Why a save did not work has all the room.
    if state.save_error.is_none() {
        buttons.left = footer_file(ui, footer, buttons.left, &files);
    }
    let room = [buttons.left, buttons.right];
    footer_text(ui, footer, room, &text, color);
    step
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_leave_room_around_the_window() {
        assert_eq!(
            window_size(Vec2::new(1280.0, 720.0)),
            Vec2::new(1024.0, 600.0)
        );
        assert_eq!(
            window_size(Vec2::new(1920.0, 1080.0)),
            Vec2::new(1024.0, 780.0)
        );
    }

    /// A search left from before would hide the page it opens at.
    #[test]
    fn opening_a_page_clears_the_search() {
        let mut state = SettingsState::new(
            EditorPrefs::default(),
            ProjectConfig::default(),
            Ok(InputActionSet::new()),
            VSyncMode::default(),
        );
        state.project_search = "Name".into();
        state.open_project(ProjectPage::World);
        assert!(state.project_open && state.project_search.is_empty());
        assert_eq!(state.project_page, ProjectPage::World as usize);

        state.project_search = "Name".into();
        state.open_project_window();
        assert!(state.project_search.is_empty());
        let page = state.project_page;
        assert_eq!(page, ProjectPage::World as usize, "the page it showed last");
    }

    #[test]
    fn a_start_scene_from_the_build_window_is_one_more_step_back() {
        let mut state = SettingsState::new(
            EditorPrefs::default(),
            ProjectConfig::default(),
            Ok(InputActionSet::new()),
            VSyncMode::default(),
        );
        let first = state.project_step();
        // As the window does in a frame with a change, before it closes.
        state.project_history.begin(&first);
        state.project.editor_startup_scene = "scenes/edit.scene".into();
        let second = state.project_step();
        state.project_history.follow(&second, false);

        state.choose_start_scene("scenes/other.scene".into());
        assert_eq!(state.project.default_scene, "scenes/other.scene");
        // It opens again.
        state.project_history.begin(&state.project_step());
        assert!(state.project_history.step(true) == Some(second));
        assert!(state.project_history.step(true) == Some(first));
    }

    /// Nothing of the project is written then: also not `project.ron`, which has no error.
    #[test]
    fn an_error_of_the_input_page_blocks_the_save() {
        use crate::engine::input::enhanced_action::InputActionDefinition;
        use crate::engine::input::trigger::InputTrigger;
        use crate::engine::input::value::InputValueType;

        crate::engine::assets::asset_source::init_filesystem_if_unset("content".into());
        let trigger = InputTrigger::ChordAction {
            action_name: String::new(),
        };
        let dive = InputActionDefinition::new(InputValueType::Digital).with_trigger(trigger);
        let mut state = SettingsState::new(
            EditorPrefs::default(),
            ProjectConfig::default(),
            Ok(InputActionSet::new()),
            VSyncMode::default(),
        );
        state.input.edited_mut().add_action("dive", dive);
        assert_eq!(
            state
                .project_errors()
                .iter()
                .filter(|it| is_of_input(it))
                .count(),
            1
        );
        assert!(state.save_project().is_err() && state.is_input_file_dirty());
    }

    #[test]
    fn only_an_error_in_a_file_that_is_written_stops_the_save() {
        let config = ProjectConfig {
            default_scene: "scenes/gone.scene".into(),
            ..Default::default()
        };
        let mut state = SettingsState::new(
            EditorPrefs::default(),
            config,
            Ok(InputActionSet::new()),
            VSyncMode::default(),
        );
        let errors = state.project_errors();
        assert!(!errors.is_empty() && !errors.iter().any(|it| state.is_unsaved(it)));
        assert!(state.save_project().is_ok());
        state.project.default_scene = "scenes/gone_too.scene".into();
        assert!(state.save_project().is_err());
    }

    #[test]
    fn links_lead_to_their_pages() {
        let page = |page: ProjectPage| project_pages::PAGES[page as usize];
        assert_eq!(page(ProjectPage::World), "World");
        assert_eq!(page(ProjectPage::Networking), "Networking");
        assert_eq!(page(ProjectPage::Input), "Input");
        assert_eq!(page(ProjectPage::Plugins), "Plugins");
    }
}
