//! Project Settings ▸ Plugins: which plugins are on, and what each of them does.
//!
//! What is on is in `project.ron`, and used after a restart: a plugin is a part of the
//! program. One that the file names and this build does not have keeps its setting, for
//! another build can have it.
//!
//! The model ([`PluginManagerModel`]) is an owned snapshot built from `PluginSet` +
//! `ProjectConfig`. That keeps every state decision testable without a UI, and sidesteps
//! borrowing the plugin set while the settings window holds its plugin *pages* mutably.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    Button, Checkbox, EmptyState, FormRow, Label, ReadSlot, ScrollArea, SectionTitle,
};

use super::dialogs_crusty::confirm_dialog;
use super::icons::{own_colors, paint_icon};
use super::project_config::ProjectConfig;
use super::settings_crusty::scrolling;
use super::widgets::segmented_control_named;
use crate::engine::plugins::{
    PluginCounts, PluginEntry, PluginKind, PluginOrigin, PluginSet, RegistrationPhase,
};

const LIST_W: f32 = 340.0;
const ROW_H: f32 = 44.0;
const BANNER_H: f32 = 36.0;
const ICON: f32 = 16.0;
/// With fewer plugins than this all of them are in sight, and nobody filters them.
const FILTER_FROM: usize = 10;

// ── Model ────────────────────────────────────────────────────────────────

/// Which rows the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ManagerFilter {
    #[default]
    All,
    Enabled,
    Disabled,
    Problems,
}

impl ManagerFilter {
    const ALL: [ManagerFilter; 4] = [
        ManagerFilter::All,
        ManagerFilter::Enabled,
        ManagerFilter::Disabled,
        ManagerFilter::Problems,
    ];
    fn label(self) -> &'static str {
        match self {
            ManagerFilter::All => "All",
            ManagerFilter::Enabled => "On",
            ManagerFilter::Disabled => "Off",
            ManagerFilter::Problems => "Problems",
        }
    }
}

/// One row's condition. The D8 state contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowState {
    /// Built and running.
    Enabled,
    /// Built, but something collided — a duplicate node id, say.
    EnabledWithWarnings,
    /// Switched off in the manifest, and not running.
    Disabled,
    /// Manifest says on, runtime says off — takes effect on relaunch.
    PendingEnable,
    /// Manifest says off, still running until relaunch.
    PendingDisable,
    /// `build()` (or its commit) failed.
    Failed {
        phase: RegistrationPhase,
        message: String,
    },
    /// A dependency was absent, disabled, or itself failed.
    BlockedMissingDependency { missing: String },
    /// Named in `project.ron` but compiled into no build we have.
    NotInThisBuild,
}

impl RowState {
    /// Does this row belong under the Problems filter?
    pub fn is_problem(&self) -> bool {
        matches!(
            self,
            RowState::EnabledWithWarnings
                | RowState::Failed { .. }
                | RowState::BlockedMissingDependency { .. }
                | RowState::NotInThisBuild
        )
    }

    /// Is it running right now?
    pub fn is_live(&self) -> bool {
        matches!(
            self,
            RowState::Enabled | RowState::EnabledWithWarnings | RowState::PendingDisable
        )
    }

    /// What the manifest currently says (drives the toggle knob).
    pub fn manifest_on(&self) -> bool {
        matches!(
            self,
            RowState::Enabled
                | RowState::EnabledWithWarnings
                | RowState::PendingEnable
                | RowState::Failed { .. }
                | RowState::BlockedMissingDependency { .. }
        )
    }

    /// A blocked or absent plugin cannot be toggled into working.
    pub fn toggle_locked(&self) -> bool {
        matches!(
            self,
            RowState::BlockedMissingDependency { .. } | RowState::NotInThisBuild
        )
    }

    /// Whether there is more to say than on or off, which the box says.
    fn says_more(&self) -> bool {
        !matches!(self, RowState::Enabled | RowState::Disabled)
    }

    pub fn pending(&self) -> bool {
        matches!(self, RowState::PendingEnable | RowState::PendingDisable)
    }
}

/// A manager row: everything the list and the detail pane need.
#[derive(Debug, Clone)]
pub struct PluginRow {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub origin: PluginOrigin,
    pub kind: PluginKind,
    pub module_path: String,
    pub cargo_feature: Option<String>,
    pub depends_on: Vec<String>,
    pub state: RowState,
    pub counts: Option<PluginCounts>,
    pub warnings: Vec<String>,
}

impl PluginRow {
    /// Whether the built game has it. `None`: it is off, or not here, so that nobody knows.
    fn ships(&self) -> Option<&'static str> {
        match self.kind {
            _ if self.state == RowState::NotInThisBuild => None,
            PluginKind::EditorOnly => Some("No"),
            PluginKind::Runtime if self.state.manifest_on() => Some("Yes"),
            PluginKind::Runtime => Some("No"),
        }
    }
}

/// An owned snapshot of the plugin world, ready to draw or assert on.
#[derive(Debug, Clone, Default)]
pub struct PluginManagerModel {
    pub rows: Vec<PluginRow>,
    /// Per-plugin dependency closure, precomputed at build time.
    ///
    /// Owned rather than looked up live so the page needs no borrow of the
    /// plugin set — the settings window is already holding its plugin *pages*
    /// mutably at that point.
    cascades: std::collections::BTreeMap<String, CascadePrompt>,
}

impl PluginManagerModel {
    /// Build from the live plugin set and the *edited* project config.
    ///
    /// Pending state is exactly the disagreement between those two: the
    /// manifest is what the user has typed, `PluginSet` is what is running.
    pub fn build(set: &PluginSet, project: &ProjectConfig) -> Self {
        let manifest_says = |id: &str| -> bool {
            project
                .plugins
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.enabled)
                .unwrap_or(true) // absent = enabled (batteries included)
        };

        let mut rows: Vec<PluginRow> = Vec::new();

        for manifest in set.manifests() {
            // The game's own module is never listed (D8): no engine presents
            // the project's code as a toggleable plugin.
            if manifest.internal {
                continue;
            }
            let record = set.records().iter().find(|r| r.manifest.id == manifest.id);
            let failure = set.failures().iter().find(|f| f.id == manifest.id);
            let wants_on = manifest_says(&manifest.id);
            let live = record.is_some();

            let state = match (failure, record) {
                (Some(f), _) => match &f.error {
                    crate::engine::plugins::PluginError::MissingDependency { missing, .. } => {
                        RowState::BlockedMissingDependency {
                            missing: missing.clone(),
                        }
                    }
                    crate::engine::plugins::PluginError::DependencyCycle { members } => {
                        RowState::Failed {
                            phase: f.phase,
                            message: format!("dependency cycle: {}", members.join(" -> ")),
                        }
                    }
                    other => RowState::Failed {
                        phase: f.phase,
                        message: other.to_string(),
                    },
                },
                (None, Some(rec)) if !rec.warnings.is_empty() && wants_on => {
                    RowState::EnabledWithWarnings
                }
                (None, Some(_)) if wants_on => RowState::Enabled,
                // Running, but the manifest has since been switched off.
                (None, Some(_)) => RowState::PendingDisable,
                // Not running, but the manifest asks for it.
                (None, None) if wants_on => RowState::PendingEnable,
                (None, None) => RowState::Disabled,
            };
            let _ = live;

            rows.push(PluginRow {
                id: manifest.id.clone(),
                name: manifest.name.clone(),
                version: manifest.version.clone(),
                author: manifest.author.clone(),
                description: manifest.description.clone(),
                origin: manifest.origin,
                kind: manifest.kind,
                module_path: manifest.module_path.clone(),
                cargo_feature: manifest.cargo_feature.clone(),
                depends_on: manifest.depends_on.clone(),
                state,
                counts: record.map(|r| r.counts),
                warnings: record.map(|r| r.warnings.clone()).unwrap_or_default(),
            });
        }

        // Manifest entries naming nothing in this build. Not an error — a
        // project moved between builds must not lose the user's intent.
        for id in set.orphans() {
            rows.push(PluginRow {
                id: id.clone(),
                name: id.clone(),
                version: String::new(),
                author: String::new(),
                description: "This build of the editor does not have it. The project keeps its \
                              setting for one that has it."
                    .to_string(),
                origin: PluginOrigin::Project,
                kind: PluginKind::Runtime,
                module_path: String::new(),
                cargo_feature: None,
                depends_on: Vec::new(),
                state: RowState::NotInThisBuild,
                counts: None,
                warnings: Vec::new(),
            });
        }

        // Engine plugins first, then Project, each alphabetical — the group
        // order the manager renders.
        rows.sort_by(|a, b| {
            let key = |r: &PluginRow| match r.origin {
                PluginOrigin::Engine => 0,
                PluginOrigin::Project => 1,
            };
            key(a).cmp(&key(b)).then(a.name.cmp(&b.name))
        });

        let cascades = rows
            .iter()
            .map(|r| (r.id.clone(), dependents_of(set, &r.id)))
            .collect();

        Self { rows, cascades }
    }

    /// What disabling `id` would take down with it (§5.7).
    pub fn cascade_for(&self, id: &str) -> CascadePrompt {
        self.cascades
            .get(id)
            .cloned()
            .unwrap_or_else(|| CascadePrompt {
                id: id.to_string(),
                name: id.to_string(),
                dependents: Vec::new(),
                hits_internal: false,
                stops: String::new(),
            })
    }

    pub fn count(&self, filter: ManagerFilter) -> usize {
        self.rows.iter().filter(|r| self.passes(r, filter)).count()
    }

    fn passes(&self, row: &PluginRow, filter: ManagerFilter) -> bool {
        match filter {
            ManagerFilter::All => true,
            ManagerFilter::Enabled => row.state.manifest_on() && !row.state.toggle_locked(),
            ManagerFilter::Disabled => !row.state.manifest_on() || row.state.toggle_locked(),
            ManagerFilter::Problems => row.state.is_problem(),
        }
    }

    /// The rows that the filter lets through.
    pub fn visible(&self, filter: ManagerFilter) -> Vec<&PluginRow> {
        let rows = self.rows.iter();
        rows.filter(|row| self.passes(row, filter)).collect()
    }

    pub fn pending_count(&self) -> usize {
        self.rows.iter().filter(|r| r.state.pending()).count()
    }

    pub fn live_count(&self) -> usize {
        self.rows.iter().filter(|r| r.state.is_live()).count()
    }

    pub fn get(&self, id: &str) -> Option<&PluginRow> {
        self.rows.iter().find(|r| r.id == id)
    }
}

/// The warning shown before disabling something other plugins need (§5.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CascadePrompt {
    pub id: String,
    pub name: String,
    /// Manager-visible plugins that would go down with it.
    pub dependents: Vec<String>,
    /// An internal dependent (the project's own module) is in the closure.
    /// It has no row to point at, so it gets named in prose instead.
    pub hits_internal: bool,
    /// What the player notices, as the plugin says it.
    pub stops: String,
}

impl CascadePrompt {
    /// True when something would actually go down with it.
    pub fn is_empty(&self) -> bool {
        self.dependents.is_empty() && !self.hits_internal
    }

    pub fn message(&self) -> String {
        if self.is_empty() {
            return format!("Nothing else needs {}.", self.name);
        }
        let mut lines: Vec<String> = Vec::new();
        if !self.stops.is_empty() {
            lines.push(self.stops.clone());
        }
        if self.hits_internal {
            lines.push("The game's own systems need it, and stop too.".to_string());
        }
        if !self.dependents.is_empty() {
            let names = self.dependents.join(", ");
            lines.push(format!("These need it, and are turned off too: {names}."));
        }
        lines.join("\n\n")
    }
}

/// Who depends on `id`, across the whole compiled-in set (internal included).
pub fn dependents_of(set: &PluginSet, id: &str) -> CascadePrompt {
    let mut dependents = Vec::new();
    let mut hits_internal = false;
    let manifests = set.manifests();
    for m in &manifests {
        if !m.depends_on.iter().any(|d| d == id) {
            continue;
        }
        if m.internal {
            hits_internal = true;
        } else {
            dependents.push(m.name.clone());
        }
    }
    let own = manifests.iter().find(|m| m.id == id);
    let name = own.map_or_else(|| id.to_string(), |m| m.name.clone());
    CascadePrompt {
        stops: own.map_or(String::new(), |m| m.stops.clone()),
        id: id.to_string(),
        name,
        dependents,
        hits_internal,
    }
}

/// Set `id`'s entry in the manifest, materializing it if absent. Orphan
/// entries elsewhere in the list are untouched.
pub fn set_manifest_enabled(project: &mut ProjectConfig, id: &str, enabled: bool) {
    if let Some(entry) = project.plugins.iter_mut().find(|e| e.id == id) {
        entry.enabled = enabled;
    } else {
        project.plugins.push(PluginEntry::new(id, enabled));
    }
}

// ── UI state ─────────────────────────────────────────────────────────────

/// Per-session manager UI state, owned by `SettingsState`.
#[derive(Debug, Default)]
pub struct PluginManagerState {
    pub filter: ManagerFilter,
    pub selected: Option<String>,
    /// Raised when the user clicks Relaunch; the app consumes it.
    pub relaunch_requested: bool,
    /// A disable waiting on cascade confirmation.
    pub pending_cascade: Option<CascadePrompt>,
}

// ── Drawing ──────────────────────────────────────────────────────────────

/// The picture and the colour of a state. The words are in [`state_text`].
fn state_look(state: &RowState, ui: &Ui) -> (Option<&'static str>, Color) {
    let status = super::theme::Palette::invariant_status();
    let dim = ui.style().palette.text_secondary;
    match state {
        RowState::Failed { .. } => (Some("error"), own_colors(false)),
        RowState::BlockedMissingDependency { .. } | RowState::EnabledWithWarnings => {
            (Some("warning"), own_colors(false))
        }
        RowState::PendingEnable | RowState::PendingDisable => (Some("refresh"), status.warning),
        RowState::NotInThisBuild => (Some("info"), dim),
        RowState::Enabled | RowState::Disabled => (None, dim),
    }
}

fn state_text(row: &PluginRow) -> String {
    match &row.state {
        RowState::Failed { phase, .. } => format!("It did not start: {}", phase.label()),
        RowState::BlockedMissingDependency { missing } => {
            format!("It needs {missing}, which is not there")
        }
        RowState::NotInThisBuild => "Not in this build of the editor".into(),
        RowState::EnabledWithWarnings => match row.warnings.len() {
            1 => "On, with a warning".into(),
            count => format!("On, with {count} warnings"),
        },
        RowState::PendingEnable => "On after a restart".into(),
        RowState::PendingDisable => "Off after a restart".into(),
        RowState::Enabled => "On".into(),
        RowState::Disabled => "Off".into(),
    }
}

/// Turning one off that others need asks first. Before the window of the page.
pub(super) fn plugin_dialog(
    ui: &mut Ui,
    state: &mut PluginManagerState,
    project: &mut ProjectConfig,
) {
    let Some(prompt) = &state.pending_cascade else {
        return;
    };
    let title = format!("Turn Off {}?", prompt.name);
    let Some(yes) = confirm_dialog(ui, [&title, &prompt.message(), "Turn Off"]) else {
        return;
    };
    if yes {
        set_manifest_enabled(project, &prompt.id, false);
    }
    state.pending_cascade = None;
}

/// The page in `content`: the plugins at the left, the chosen one at the right.
pub(super) fn plugin_manager_page(
    ui: &mut Ui,
    content: Rect,
    state: &mut PluginManagerState,
    model: &PluginManagerModel,
    project: &mut ProjectConfig,
    icons: &HashMap<String, TextureId>,
) {
    if model.rows.is_empty() {
        let hint = "A plugin is a part of the program: it is here once it is built in.";
        EmptyState::new("No plugins in this build")
            .hint(hint)
            .show(ui, content);
        return;
    }
    let style = ui.style();
    let line = style.metrics.border;
    let height = style.metrics.control_height;
    let mut top = content.min.y;
    // A few are all in sight: a filter for them is only one more thing to read. Those with a
    // problem have their icon in the list.
    if model.rows.len() < FILTER_FROM {
        state.filter = ManagerFilter::All;
    } else {
        let labels: Vec<String> = ManagerFilter::ALL
            .iter()
            .map(|filter| format!("{} {}", filter.label(), model.count(*filter)))
            .collect();
        let named: Vec<(&str, &str)> = ManagerFilter::ALL
            .iter()
            .zip(&labels)
            .map(|(filter, label)| (filter.label(), label.as_str()))
            .collect();
        let at = content.min + Vec2::new(16.0, 8.0);
        let filters = Rect::from_min_size(at, Vec2::new(300.0, height));
        let active = ManagerFilter::ALL
            .iter()
            .position(|filter| *filter == state.filter);
        let picked = ui.named("show", |ui| {
            let active = active.unwrap_or(0);
            segmented_control_named(ui, "plugin_filter", filters, &named, active, true)
        });
        if let Some(at) = picked {
            state.filter = ManagerFilter::ALL[at];
        }
        top = filters.max.y + 8.0;
    }
    if model.pending_count() > 0 {
        let banner = Rect::from_min_size(
            Pos2::new(content.min.x, top),
            Vec2::new(content.width(), BANNER_H),
        );
        restart_banner(ui, banner, state, icons);
        top = banner.max.y;
    }
    let rule = Rect::from_min_size(
        Pos2::new(content.min.x, top),
        Vec2::new(content.width(), line),
    );
    ui.painter().rect_filled(rule, 0.0, style.palette.stroke);
    let split = content.min.x + LIST_W;
    let list = Rect::from_min_max(
        rule.min + Vec2::new(0.0, line),
        Pos2::new(split, content.max.y),
    );
    let detail = Rect::from_min_max(Pos2::new(split + line, list.min.y), content.max);
    let edge = Rect::from_min_size(Pos2::new(split, list.min.y), Vec2::new(line, list.height()));
    ui.painter().rect_filled(edge, 0.0, style.palette.stroke);

    let mut visible = model.visible(state.filter);
    visible.sort_by_key(|row| !model.passes(row, ManagerFilter::Enabled));
    if visible.is_empty() {
        let hint = "Choose All to see the others.";
        let title = format!("No plugins under {}", state.filter.label());
        EmptyState::new(&title).hint(hint).show(ui, list);
    }
    // One is always chosen, so that the right side is never empty.
    let chosen = state.selected.as_deref().and_then(|id| model.get(id));
    let Some(chosen) = chosen.or(visible.first().copied()) else {
        return;
    };
    plugin_list(ui, list, &visible, &chosen.id, state, project, model, icons);
    plugin_detail(ui, detail, chosen, model, icons);
}

fn restart_banner(
    ui: &mut Ui,
    banner: Rect,
    state: &mut PluginManagerState,
    icons: &HashMap<String, TextureId>,
) {
    let style = ui.style();
    ui.painter()
        .rect_filled(banner, 0.0, style.palette.elevated);
    let middle = banner.center().y;
    let warning = super::theme::Palette::invariant_status().warning;
    if let Some(icon) = icons.get("refresh") {
        let center = Pos2::new(banner.min.x + 24.0, middle);
        paint_icon(ui, *icon, center, ICON, warning);
    }
    let at = Pos2::new(banner.min.x + 40.0, middle);
    let text = "Your changes are used after a restart of the editor.";
    line_at(ui, at, text, style.palette.text, banner.width() - 200.0);
    let size = Vec2::new(130.0, style.metrics.control_height);
    let at = Pos2::new(banner.max.x - 16.0 - size.x, middle - size.y * 0.5);
    ui.name_next("relaunch");
    let button = Button::new("Restart Now").tooltip("Open scenes have to be saved before");
    if button.at(Rect::from_min_size(at, size)).show(ui).clicked {
        state.relaunch_requested = true;
    }
}

/// A line of text whose middle is at the height of `at`, cut at `room`.
fn line_at(ui: &mut Ui, at: Pos2, text: &str, color: Color, room: f32) {
    let font = ui.style().fonts.body;
    let shown = ui.painter().elide(text, font, room, Elide::End);
    let size = ui.painter().measure_text(&shown, font, None);
    let at = Pos2::new(at.x, at.y - size.y * 0.5);
    ui.painter().text(at, &shown, font, color, None);
}

#[allow(clippy::too_many_arguments)]
fn plugin_list(
    ui: &mut Ui,
    list: Rect,
    visible: &[&PluginRow],
    chosen: &str,
    state: &mut PluginManagerState,
    project: &mut ProjectConfig,
    model: &PluginManagerModel,
    icons: &HashMap<String, TextureId>,
) {
    let options = UiOptions {
        padding: Vec2::new(16.0, 8.0),
        spacing: 0.0,
    };
    let id = Id::new("plugin list");
    ui.run_at(list, Direction::TopDown, id, options, |ui| {
        super::settings_crusty::page_title(ui, "Plugins");
        let height = ui.available_size().y;
        ScrollArea::new(height)
            .auto_shrink(false)
            .inset(0.0)
            .spacing(0.0)
            .show(ui, |ui| {
                let enabled = visible
                    .iter()
                    .take_while(|row| model.passes(row, ManagerFilter::Enabled))
                    .count();
                for (at, row) in visible.iter().enumerate() {
                    if at == 0 || at == enabled {
                        let title = if at < enabled {
                            format!("Turned on · {enabled}")
                        } else {
                            format!("Available · {}", visible.len() - enabled)
                        };
                        let title = SectionTitle::new(&title);
                        if at == 0 { title.first() } else { title }.show(ui);
                    }
                    let is_chosen = row.id == chosen;
                    let Some(is_on) = plugin_row(ui, row, is_chosen, state, icons) else {
                        continue;
                    };
                    state.selected = Some(row.id.clone());
                    let prompt = model.cascade_for(&row.id);
                    if is_on || prompt.is_empty() {
                        set_manifest_enabled(project, &row.id, is_on);
                    } else {
                        state.pending_cascade = Some(prompt);
                    }
                }
            });
    });
}

/// The list has room for this much. The rest is at the right.
fn first_sentence(text: &str) -> &str {
    text.split_inclusive(". ").next().unwrap_or(text).trim_end()
}

/// Returns whether the user wants it on now, or off.
fn plugin_row(
    ui: &mut Ui,
    row: &PluginRow,
    is_chosen: bool,
    state: &mut PluginManagerState,
    icons: &HashMap<String, TextureId>,
) -> Option<bool> {
    let style = ui.style();
    let palette = style.palette;
    let rect = ui.allocate(Vec2::new(ui.available_size().x, ROW_H));
    // A script finds a plugin by its id: `plugins/physics_rapier`, and in it `enabled`.
    let id = Id::new("plugin_row").with(&row.id);
    let resp = ui.named("plugins", |ui| {
        ui.name_next(&row.id);
        let resp = ui.interact(id, rect);
        if let Some(node) = ui.record(id, WidgetKind::Selectable, &row.id, rect) {
            node.checked = Some(is_chosen);
        }
        resp
    });
    let round = style.rounding.widget;
    if is_chosen {
        ui.painter().selected_row(rect, round, &style);
    } else if resp.hovered {
        ui.painter().hovered_row(rect, round, &style);
    }
    if resp.clicked {
        state.selected = Some(row.id.clone());
    }

    let is_locked = row.state.toggle_locked();
    let was_on = row.state.manifest_on() && !is_locked;
    let mut is_on = was_on;
    let size = Vec2::splat(style.metrics.control_height);
    let at = Pos2::new(rect.min.x + 6.0, rect.center().y - size.y * 0.5);
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let place = Rect::from_min_size(at, size);
    ui.run_at(
        place,
        Direction::LeftToRight,
        id.with("on"),
        options,
        |ui| {
            ui.named_in(&["plugins", &row.id], |ui| {
                ui.name_next("enabled");
                Checkbox::new(&mut is_on, "").enabled(!is_locked).show(ui);
            });
        },
    );

    let (icon, color) = state_look(&row.state, ui);
    let says_more = row.state.says_more();
    let left = rect.min.x + 34.0;
    let mut right = rect.max.x - 8.0;
    if let Some(icon) = icon.filter(|_| says_more).and_then(|icon| icons.get(icon)) {
        let center = Pos2::new(right - ICON * 0.5, rect.min.y + 13.0);
        paint_icon(ui, *icon, center, ICON, color);
        right -= ICON + 6.0;
    }
    let name = match (is_chosen, was_on) {
        (true, _) => palette.selection_text,
        (_, true) => palette.text,
        _ => palette.text_secondary,
    };
    let at = Pos2::new(left, rect.min.y + 13.0);
    let family = FontFamily::Medium;
    let font = style.fonts.body;
    let mut painter = ui.painter();
    let shown = painter.elide_family(&row.name, font, right - left, Elide::End, family);
    let size = painter.measure_text_family(&shown, font, None, family);
    painter.text_family(
        at - Vec2::new(0.0, size.y * 0.5),
        &shown,
        font,
        name,
        None,
        family,
    );
    let (text, color) = match says_more {
        true => (state_text(row), color),
        false => (
            first_sentence(&row.description).to_string(),
            palette.text_secondary,
        ),
    };
    let at = Pos2::new(left, rect.min.y + 30.0);
    line_at(ui, at, &text, color, rect.max.x - 8.0 - left);
    (is_on != was_on).then_some(is_on)
}

fn plugin_detail(
    ui: &mut Ui,
    detail: Rect,
    row: &PluginRow,
    model: &PluginManagerModel,
    icons: &HashMap<String, TextureId>,
) {
    let id = Id::new("plugin detail").with(&row.id);
    scrolling(ui, detail, id, |ui| {
        let style = ui.style();
        let palette = style.palette;
        let status = super::theme::Palette::invariant_status();
        let made_by = [
            (!row.version.is_empty()).then(|| format!("Version {}", row.version)),
            (!row.author.is_empty()).then(|| format!("by {}", row.author)),
        ];
        let made_by: Vec<String> = made_by.into_iter().flatten().collect();
        let made_by = made_by.join(" ");
        super::settings_crusty::page_title(ui, &row.name);
        Label::new(made_by).color(palette.text_secondary).show(ui);

        if row.state.says_more() {
            let (icon, color) = state_look(&row.state, ui);
            let line = ui.allocate(Vec2::new(
                ui.available_size().x,
                style.metrics.control_height,
            ));
            let mut at = Pos2::new(line.min.x, line.center().y);
            if let Some(icon) = icon.and_then(|icon| icons.get(icon)) {
                let center = Pos2::new(at.x + ICON * 0.5, at.y);
                paint_icon(ui, *icon, center, ICON, color);
                at.x += ICON + 6.0;
            }
            line_at(ui, at, &state_text(row), palette.text, line.max.x - at.x);
        }
        ui.add_space(4.0);
        let dim = palette.text_secondary;
        let first = first_sentence(&row.description);
        let description = if row.state.says_more() {
            &row.description
        } else {
            row.description[first.len()..].trim_start()
        };
        if !description.is_empty() {
            Label::new(description).color(dim).show(ui);
        }

        if let RowState::Failed { message, .. } = &row.state {
            SectionTitle::new("What went wrong").show(ui);
            Label::new(message).color(status.error).show(ui);
        }
        if !row.warnings.is_empty() {
            SectionTitle::new("Warnings").show(ui);
            for warning in &row.warnings {
                Label::new(warning).color(status.warning).show(ui);
                ui.add_space(4.0);
            }
        }

        if let Some(ships) = row.ships() {
            ui.add_space(8.0);
            fact(ui, "In the built game", ships, palette.text);
        }
        if !row.depends_on.is_empty() {
            ui.add_space(8.0);
        }
        for (at, needed) in row.depends_on.iter().enumerate() {
            let label = if at == 0 { "Needs" } else { "" };
            let other = model.get(needed);
            let name = other.map_or(needed, |other| &other.name);
            match other {
                Some(other) if other.state.is_live() => fact(ui, label, name, palette.text),
                Some(_) => fact(ui, label, &format!("{name}, which is off"), status.warning),
                None => fact(ui, label, &format!("{name}, not there"), status.warning),
            }
        }
        ui.add_space(8.0);

        let title = "Technical details";
        if super::settings_rows::group_is_open(ui, id.with("details"), title, title, false) {
            ui.add_space(4.0);
            let none = "Always built in".to_string();
            let feature = row.cargo_feature.as_ref().unwrap_or(&none);
            let adds = match row.counts {
                Some(counts) => registered_summary(&counts),
                None => "Known once it is on".to_string(),
            };
            for (label, value) in [
                ("Adds", &adds),
                ("Id", &row.id),
                ("Module", &row.module_path),
                ("Cargo feature", feature),
            ] {
                if !value.is_empty() {
                    fact(ui, label, value, palette.text);
                }
            }
        }
    });
}

fn fact(ui: &mut Ui, label: &str, value: &str, color: Color) {
    let row = FormRow::new(label).label_width(120.0).no_reset();
    row.show(ui, |ui| {
        ReadSlot::new(value)
            .width(super::settings_rows::LIST_W)
            .color(color)
            .cut(Elide::End)
            .show(ui);
    });
    ui.add_space(4.0);
}

fn registered_summary(c: &PluginCounts) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut push = |n: usize, one: &str, many: &str| {
        if n > 0 {
            parts.push(format!("{n} {}", if n == 1 { one } else { many }));
        }
    };
    push(c.systems, "system", "systems");
    push(c.resources, "resource", "resources");
    push(c.node_types, "node type", "node types");
    push(c.domain_pins, "domain pin", "domain pins");
    push(c.migrations, "migration", "migrations");
    push(c.panels, "panel", "panels");
    push(c.settings_pages, "settings page", "settings pages");
    push(c.world_loaded_callbacks, "content hook", "content hooks");
    push(c.debug_draw_hooks, "debug overlay", "debug overlays");
    if parts.is_empty() {
        "Nothing".to_string()
    } else {
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests;
