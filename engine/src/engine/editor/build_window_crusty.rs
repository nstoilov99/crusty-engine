//! The Build Game window: what is built and where it goes, then how far it is and what came of
//! it. The build is [`BuildDialog`]'s, and goes on when the window is closed.

use std::collections::HashMap;
use std::path::Path;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    Button, ButtonBar, FormRow, Label, Note, ProgressBar, ReadSlot, ScrollArea, TextEdit,
};
use game_shared::net::local::{LOCAL_HOST, LOCAL_MODULE};

use super::asset_browser::AssetBrowserPanel;
use super::asset_field_crusty::AssetSlot;
use super::build_dialog::{
    in_plain_words, is_error_line, BuildDialog, BuildProfile, BuildState, BuildTarget,
};
use super::dialogs_crusty::dialog_window;
use super::icons::{own_colors, paint_icon};
use super::path_field::{Browse, PathField};
use super::pick_list::line_text;
use super::settings_crusty::{ProjectPage, SettingsState};
use super::settings_rows::{
    address_problem, below, choice, module_problem, with_https, ADD_HTTPS, GAP,
};
use super::theme::Palette;
use crate::engine::assets::asset_source;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::utils::file_manager::{reveal, REVEAL_LABEL};

const WIDTH: f32 = 520.0;
const LABEL_W: f32 = 110.0;
const ICON: f32 = 16.0;
/// Space for progress and the log once there are messages.
const STATE_H: f32 = 184.0;

/// The start scene and the plugins are of the project, so `project` is where they are changed.
pub fn build_window(
    ui: &mut Ui,
    build: &mut BuildDialog,
    project: &mut SettingsState,
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
) {
    if !build.open {
        return;
    }
    let mut open = true;
    let is_running = build.running().is_some();
    let close_tip = if is_running {
        "Run in Background    Esc"
    } else {
        "Close    Esc"
    };
    dialog_window("Build Game", WIDTH)
        .close_tooltip(close_tip)
        .open(&mut open)
        .show(ui, |ui| {
            let before = built_with(build);
            if is_running {
                let settings = &build.settings;
                let summary = if settings.target == BuildTarget::MpServer {
                    format!("{} · {}", settings.target.label(), settings.module)
                } else {
                    format!(
                        "{} · {} · {}",
                        settings.target.label(),
                        settings.profile.label(),
                        platform()
                    )
                };
                Label::new(summary)
                    .color(ui.style().palette.text_secondary)
                    .show(ui);
            } else {
                what_and_where(ui, build);
                if build.settings.target != BuildTarget::MpServer {
                    from_the_project(ui, build, project, assets, icons);
                }
            }
            if before != built_with(build) {
                build.forget_result();
            }
            ui.add_space(8.0);
            let error = field_error(build, project);
            how_far(ui, build, project, icons, error);
            ui.add_space(12.0);
            footer(ui, build, error);
        });
    build.open &= open;
}

/// What came of a build is only about these.
fn built_with(build: &BuildDialog) -> (BuildTarget, BuildProfile, String) {
    let settings = &build.settings;
    (
        settings.target,
        settings.profile,
        settings.output_dir.clone(),
    )
}

/// What is wrong in a field, which says it itself.
fn field_error(build: &BuildDialog, project: &SettingsState) -> Option<&'static str> {
    let settings = &build.settings;
    let joins = settings.target != BuildTarget::Standalone;
    let server = || {
        let host = address_problem(&settings.server_uri);
        host.or_else(|| module_problem(&settings.module))
    };
    let has_scene = settings.target == BuildTarget::MpServer
        || asset_source::exists(&project.project.default_scene);
    let server = joins.then(server).flatten();
    server.or((!has_scene).then_some(NO_SCENE))
}

const NO_SCENE: &str = "This scene is not there. The game needs one to start with.";

/// What a button of the footer does.
#[derive(Clone, Copy)]
enum Does {
    Close,
    Build,
    Stop,
    Reveal,
    Run,
}

fn footer(ui: &mut Ui, build: &mut BuildDialog, error: Option<&str>) {
    let publishes = build.settings.target == BuildTarget::MpServer;
    let why = error.map(str::to_string).or_else(|| build.blocked());
    let start = |name: &str| Button::new(name).blocked(why.clone());
    let close = || (Button::new("Close"), Does::Close);
    let (left, right) = match &build.state {
        BuildState::Building | BuildState::Packing => {
            let ends = build.is_stopping().then_some("It ends in a moment");
            let name = if publishes {
                "Stop Publishing"
            } else {
                "Stop Build"
            };
            let stop = Button::new(name).danger_outline().blocked(ends);
            let hide = Button::new("Run in Background")
                .primary()
                .name("Hide")
                .tooltip("The build goes on. The status bar shows it");
            (vec![(stop, Does::Stop)], vec![(hide, Does::Close)])
        }
        BuildState::Success { .. } if publishes => {
            let again = start("Publish Again");
            let close = Button::new("Close").primary();
            (vec![], vec![(again, Does::Build), (close, Does::Close)])
        }
        BuildState::Success { .. } => {
            let run = Button::new("Run Game").primary();
            let run = run.tooltip("Starts the game that was built, in a window of its own");
            let again = (start("Build Again"), Does::Build);
            let right = vec![close(), again, (run, Does::Run)];
            (vec![(Button::new(REVEAL_LABEL), Does::Reveal)], right)
        }
        state => {
            let name = match (state, publishes) {
                (BuildState::Failed { .. }, _) => "Try Again",
                (BuildState::Stopped, true) => "Publish Again",
                (BuildState::Stopped, false) => "Build Again",
                (_, true) => "Publish",
                (_, false) => "Build",
            };
            let build = (start(name).primary(), Does::Build);
            let leave = if matches!(state, BuildState::Idle) {
                (Button::new("Cancel").name("Close"), Does::Close)
            } else {
                close()
            };
            (vec![], vec![leave, build])
        }
    };
    let does: Vec<Does> = left.iter().chain(&right).map(|(_, does)| *does).collect();
    let bar = left
        .into_iter()
        .fold(ButtonBar::new(), |bar, (button, _)| bar.left(button));
    let bar = right
        .into_iter()
        .fold(bar, |bar, (button, _)| bar.right(button));
    let choice = bar.show(ui).map(|at| does[at]);
    if choice.is_none()
        && build.running().is_some()
        && ui.ctx().memory.focused_widget.is_none()
        && ui
            .ctx_mut()
            .input
            .consume_key(crusty_gui::input::Key::Enter)
    {
        build.open = false;
    }
    match choice {
        None => {}
        Some(Does::Close) => build.open = false,
        Some(Does::Build) => build.start_build(),
        Some(Does::Stop) => build.stop_build(),
        Some(Does::Reveal) => {
            if let Ok(folder) = std::path::absolute(&build.settings.output_dir) {
                reveal(&folder);
            }
        }
        Some(Does::Run) => build.run_game(),
    }
}

fn row<'a>(label: &'a str, help: &'a str) -> FormRow<'a> {
    let row = FormRow::new(label).help(help);
    row.label_width(LABEL_W).no_reset()
}

/// Text that does not change here. All of it is in the tooltip if it does not fit.
fn fixed(ui: &mut Ui, text: &str, cut: Elide) {
    ReadSlot::new(text).cut(cut).show(ui);
}

/// A line under the field of the row before.
fn says(ui: &mut Ui, text: &str) {
    ui.add_space(2.0);
    below(ui, LABEL_W, f32::MAX, |ui| Note::new(text).show(ui));
}

fn what_and_where(ui: &mut Ui, build: &mut BuildDialog) {
    let settings = &mut build.settings;
    let text = |ui: &mut Ui, value: &mut String| {
        let width = ui.available_size().x;
        TextEdit::new(value).width(width).show(ui);
    };

    row("Target", "").show(ui, |ui| {
        let named = BuildTarget::ALL.map(|target| {
            let name = match target {
                BuildTarget::Standalone => "Single-player game",
                BuildTarget::MpClient => "Online game",
                _ => target.label(),
            };
            (name, target.label())
        });
        let active = BuildTarget::ALL
            .iter()
            .position(|target| *target == settings.target)
            .unwrap_or_default();
        let rect = ui.allocate(Vec2::new(
            ui.available_size().x,
            ui.style().metrics.control_height,
        ));
        let targets = crusty_gui::widgets::SegmentedControl::named("build target", &named);
        if let Some(at) = targets.show(ui, rect, active) {
            settings.target = BuildTarget::ALL[at];
        }
    });
    says(ui, settings.target.about());

    let target = settings.target;
    if target != BuildTarget::Standalone {
        let help = match target {
            BuildTarget::MpServer => "Where the server is published to",
            _ => "The server that the game joins",
        };
        // A host alone gets its beginning, and stays the host that was typed.
        let complete = with_https(&settings.server_uri);
        let problem = address_problem(&settings.server_uri).map(|why| {
            Note::new(why)
                .blocking(true)
                .button(Some("Use This Computer"))
                .also(complete.as_ref().map(|_| ADD_HTTPS))
        });
        let address = row("Server", help)
            .note(problem)
            .show(ui, |ui| text(ui, &mut settings.server_uri));
        if address.fix {
            settings.server_uri = LOCAL_HOST.to_string();
        }
        if let (true, Some(complete)) = (address.also_fix, complete) {
            settings.server_uri = complete;
        }
        let default = format!("Use {LOCAL_MODULE}");
        let module = row(
            "Server module",
            "The name of the game module to publish or join on this server",
        )
        .name("Module")
        .note(
            module_problem(&settings.module)
                .map(|why| Note::new(why).blocking(true).button(Some(&default))),
        )
        .show(ui, |ui| text(ui, &mut settings.module));
        if module.fix {
            settings.module = LOCAL_MODULE.to_string();
        }
    }
    // The server is published, and is no program in a folder.
    if target == BuildTarget::MpServer {
        return;
    }
    let [release, shipping] = [BuildProfile::Release, BuildProfile::Shipping];
    let help = format!(
        "{}: {}\n{}: {}",
        release.label(),
        release.about(),
        shipping.label(),
        shipping.about()
    );
    row("Profile", &help).show(ui, |ui| {
        let label = |profile: BuildProfile| profile.label();
        let profiles = [release, shipping];
        choice(ui, "build profile", &mut settings.profile, &profiles, label);
    });
    says(ui, settings.profile.about());
    row("Platform", "Builds only for this system").show(ui, |ui| {
        fixed(ui, platform(), Elide::End);
    });
    row(
        "Output folder",
        "Where the game goes, from the folder of the project",
    )
    .show(ui, |ui| {
        PathField::new("build output", &mut settings.output_dir, Browse::Folder)
            .relative_to(Path::new("."))
            .whole_path()
            .show(ui);
    });
}

/// What the project's settings have, and not the build./// What the project's settings have, and not the build.
fn from_the_project(
    ui: &mut Ui,
    build: &mut BuildDialog,
    project: &mut SettingsState,
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
) {
    const NAME: &str = "Start scene";
    let scene = &project.project.default_scene;
    let is_missing = !asset_source::exists(scene);
    let problem = is_missing.then_some(NO_SCENE);
    let mut chosen = None;
    let help = "The game starts with it. This changes Project Settings";
    row(NAME, help)
        .note(problem.map(|why| Note::new(why).blocking(true)))
        .show(ui, |ui| {
            let slot = AssetSlot {
                can_be_none: false,
                is_compact: true,
                in_window: true,
                ..AssetSlot::new(Id::new("scene of the build"), NAME, &[AssetType::Scene])
            };
            chosen = slot.show(ui, scene, assets, icons);
        });
    if let Some(chosen) = chosen {
        project.choose_start_scene(chosen);
    }

    let names = build.settings.exported_plugins.iter();
    let names: Vec<_> = names.map(|plugin| plugin.name.as_str()).collect();
    let names = match names.is_empty() {
        true => "None".to_string(),
        false => names.join(", "),
    };
    row("Plugins", "What goes into the game").show(ui, |ui| {
        let button =
            Button::new("Change\u{2026}").tooltip("Opens Project Settings \u{25b8} Plugins");
        let width = button.desired_size(ui).x;
        let room = ui.available_size().x - width - 6.0;
        ReadSlot::new(&names).cut(Elide::End).width(room).show(ui);
        if button.show(ui).clicked {
            project.open_project(ProjectPage::Plugins);
            build.open = false;
        }
    });
}

fn platform() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "macOS",
        other => other,
    }
}

/// An icon that says how it is, and the words for it.
fn state_line(ui: &mut Ui, icon: Option<TextureId>, color: Color, text: &str) {
    let start = ui.cursor();
    let left = if icon.is_some() { ICON + 6.0 } else { 0.0 };
    let width = ui.available_size().x - left;
    let font = ui.style().fonts.body;
    let words = ui.style().palette.text;
    let size = ui.painter().measure_text(text, font, Some(width));
    let height = size.y.max(ICON);
    if let Some(icon) = icon {
        let middle = Pos2::new(start.x + ICON / 2.0, start.y + ICON / 2.0);
        paint_icon(ui, icon, middle, ICON, color);
    }
    let at = Pos2::new(start.x + left, start.y);
    ui.painter().text(at, text, font, words, Some(width));
    ui.allocate(Vec2::new(left + width, height));
}

fn how_far(
    ui: &mut Ui,
    build: &mut BuildDialog,
    project: &mut SettingsState,
    icons: &HashMap<String, TextureId>,
    error: Option<&str>,
) {
    let status = Palette::invariant_status();
    let icon = |name: &str| icons.get(name).copied();
    let top = ui.cursor().y;
    // What stands in the way comes first, if no field says it.
    let blocked = build.blocked().filter(|_| error.is_none());
    let blocked = blocked.filter(|_| build.running().is_none());
    if let Some(why) = &blocked {
        let save = build.waits_for_save().then_some("Save Project Settings");
        if Note::new(why).warning().button(save).show(ui) {
            // If it could not, the settings window shows the field that is wrong.
            if project.save_project().is_err() {
                project.open_at_error(ui);
            }
        }
    }
    // The first line says how it is, the second one more about it.
    let dim = ui.style().palette.text_secondary;
    match &build.state {
        BuildState::Idle if blocked.is_some() => {}
        BuildState::Idle => {
            let text = "The first build takes some minutes. You can go on working meanwhile.";
            Note::new(text).show(ui);
        }
        BuildState::Building | BuildState::Packing => {
            let width = ui.available_size().x;
            let progress = match (build.settings.target, &build.state) {
                _ if build.is_stopping() => build.running().unwrap_or_default(),
                (BuildTarget::MpServer, _) => build.running().unwrap_or_default(),
                (_, BuildState::Packing) => "Step 2 of 2 · Packing".into(),
                _ => "Step 1 of 2 · Compiling".into(),
            };
            Label::new(progress).show(ui);
            ui.add_space(GAP);
            ProgressBar::new(0.0).indeterminate().width(width).show(ui);
        }
        BuildState::Success { binary_size } => {
            let megabytes = *binary_size as f64 / (1024.0 * 1024.0);
            let done = match build.settings.target {
                BuildTarget::MpServer => "The server is published",
                _ => "The game is ready",
            };
            let text = format!("{done} \u{b7} {megabytes:.1} MB");
            state_line(ui, icon("success"), status.success, &text);
        }
        BuildState::Failed { .. } => {
            let plain = in_plain_words(build.recent_lines())
                .unwrap_or("The build failed. Check the log for details.");
            state_line(ui, icon("error"), own_colors(false), plain);
        }
        BuildState::Stopped => {
            let text = match build.settings.target {
                BuildTarget::MpServer => "You stopped it. Players may still join the old server.",
                _ => "You stopped the build. The output folder has what it had before.",
            };
            state_line(ui, icon("info"), dim, text);
        }
    }
    // The log has what is left, so that it ends at the same height whatever was said.
    let used = ui.cursor().y - top;
    log(ui, build, STATE_H - used);
}

/// The log appears with its first line.
fn log(ui: &mut Ui, build: &mut BuildDialog, room: f32) {
    const LINE: f32 = 18.0;
    if build.recent_lines().is_empty() && !matches!(build.state, BuildState::Failed { .. }) {
        return;
    }
    ui.add_space(8.0);
    let style = ui.style();
    let width = ui.available_size().x;
    let height = style.metrics.control_height;
    let head = ui.allocate(Vec2::new(width, height));
    let copy = Button::new("Copy Log").tooltip("Copy the log shown here");
    let copy_w = copy.desired_size(ui).x;
    let at = Pos2::new(head.max.x - copy_w, head.min.y);
    let fold = Rect::from_min_max(head.min, Pos2::new(at.x - GAP, head.max.y));
    let id = ui.alloc_id("log heading");
    ui.name_next(if build.show_log {
        "Hide Log"
    } else {
        "Show Log"
    });
    let (response, focused) = ui.interact_focusable(id, fold);
    build.show_log ^= response.clicked;
    if let Some(node) = ui.record(id, WidgetKind::Header, "Log", fold) {
        node.checked = Some(build.show_log);
    }
    if focused {
        ui.painter().focus_ring(fold, style.rounding.widget, &style);
    }
    super::property_panel::chevron(
        ui,
        Pos2::new(fold.min.x + 6.0, fold.center().y),
        build.show_log,
        response.hovered,
    );
    line_text(
        ui,
        fold.min.x + 16.0,
        fold,
        fold.width() - 16.0,
        "Log",
        style.palette.text,
    );
    let lines = match &build.state {
        BuildState::Failed { error } if build.recent_lines().is_empty() => {
            std::slice::from_ref(error)
        }
        _ => build.recent_lines(),
    };
    let at = Rect::from_min_size(at, Vec2::new(copy_w, height));
    if copy.at(at).show(ui).clicked {
        crusty_gui::clipboard::set_text(lines.join("\n"));
    }
    if !build.show_log {
        return;
    }
    ui.add_space(GAP);
    let count = ((room - 24.0 - height - 2.0 * GAP - style.spacing.item) / LINE)
        .floor()
        .max(if build.running().is_some() { 8.0 } else { 5.0 });
    let log_h = count * LINE;
    let slot = Rect::from_min_size(ui.cursor(), Vec2::new(width, log_h + 16.0));
    ui.painter()
        .rect_filled(slot, style.rounding.widget, style.read_ground());
    let is_running = build.running().is_some();
    let goes_to = lines
        .iter()
        .position(|line| is_error_line(line))
        .filter(|_| !is_running);
    let shown = Id::new("log of a build that failed");
    let was_shown = ui.ctx().memory.data_get(shown).copied();
    let is_new = was_shown != Some(goes_to);
    ui.ctx_mut().memory.data_insert(shown, goes_to);
    ui.add_space(8.0);
    ScrollArea::new(log_h)
        // The first scroll to an error needs the same wrap width as the next frame.
        .keep_gutter()
        .auto_shrink(false)
        .inset(8.0)
        .rows(LINE)
        .spacing(0.0)
        .stick_to_bottom(is_running)
        .show(ui, |ui| {
            let font = style.fonts.body;
            let family = FontFamily::Mono;
            let glyph = ui.painter().measure_text_family("M", font, None, family);
            let width = ui.available_size().x;
            let columns = ((width - 20.0) / glyph.x).floor().max(1.0) as usize;
            for (at, line) in lines.iter().enumerate() {
                let error = is_error_line(line) || build.recent_lines().is_empty();
                let color = style.palette.text;
                let mut rest = line.as_str();
                let start = ui.cursor();
                let mut first = true;
                loop {
                    let (text, tail) = log_row(rest, columns);
                    let row = ui.allocate(Vec2::new(width, LINE));
                    if error && first {
                        super::field_errors::error_icon(ui, row.min.x, row.center().y);
                    }
                    let pos = Pos2::new(row.min.x + 20.0, row.center().y - glyph.y * 0.5);
                    ui.painter()
                        .text_family(pos, text, font, color, None, family);
                    if tail.is_empty() {
                        if is_new && goes_to == Some(at) {
                            // Include the end of a wrapped error.
                            ui.scroll_to(Rect::from_min_max(start, row.max));
                        }
                        break;
                    }
                    rest = tail;
                    first = false;
                }
            }
        });
    ui.add_space(8.0);
}

/// Prefer a word boundary. Paths and other long words can fill a row by themselves.
fn log_row(line: &str, columns: usize) -> (&str, &str) {
    let Some((end, next)) = line.char_indices().nth(columns.max(1)) else {
        return (line, "");
    };
    let head = &line[..end];
    if !next.is_whitespace() {
        if let Some(space) = head.rfind(' ') {
            if !head[..space].trim().is_empty() {
                return line.split_at(space + 1);
            }
        }
    }
    line.split_at(end)
}

#[cfg(test)]
mod tests {
    use super::log_row;

    #[test]
    fn log_rows_keep_whole_words_and_split_long_paths_at_character_boundaries() {
        assert_eq!(log_row("left on device", 12), ("left on ", "device"));
        assert_eq!(log_row("   module", 6), ("   mod", "ule"));
        assert_eq!(log_row("scène/abc", 5), ("scène", "/abc"));
        assert_eq!(log_row("", 5), ("", ""));
    }
}
