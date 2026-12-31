//! The Build Game window: what is built and where it goes, then how far it is and what came of
//! it. The build is [`BuildDialog`]'s, and goes on when the window is closed.

use std::collections::HashMap;
use std::path::Path;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::widgets::{
    Button, ButtonBar, FormRow, Label, Note, ProgressBar, ReadSlot, ScrollArea, TextEdit,
};
use game_shared::net::local::{LOCAL_HOST, LOCAL_MODULE};

use super::asset_browser::AssetBrowserPanel;
use super::asset_field_crusty::AssetSlot;
use super::build_dialog::{BuildDialog, BuildProfile, BuildState, BuildTarget};
use super::dialogs_crusty::dialog_window;
use super::icons::paint_icon;
use super::path_field::{Browse, PathField};
use super::settings_crusty::{ProjectPage, SettingsState};
use super::settings_rows::{address_problem, below, choice, module_problem, GAP};
use super::theme::Palette;
use crate::engine::assets::asset_source;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::utils::file_manager::{reveal, REVEAL_LABEL};

const WIDTH: f32 = 540.0;
const LABEL_W: f32 = 110.0;
const LOG_H: f32 = 120.0;
const ICON: f32 = 16.0;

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
    dialog_window("Build Game", WIDTH)
        .open(&mut open)
        .show(ui, |ui| {
            let is_running = build.running().is_some();
            let before = (build.settings.target, build.settings.profile);
            what_and_where(ui, build, is_running);
            if build.settings.target != BuildTarget::MpServer {
                from_the_project(ui, build, project, assets, icons, is_running);
            }
            if before != (build.settings.target, build.settings.profile) {
                build.forget_result();
            }
            ui.add_space(8.0);
            how_far(ui, build, project, icons);
            ui.add_space(12.0);

            let publishes = build.settings.target == BuildTarget::MpServer;
            let does = match (&build.state, publishes) {
                (BuildState::Failed { .. }, _) => "Try Again",
                (BuildState::Success { .. }, true) => "Publish Again",
                (BuildState::Success { .. }, false) => "Build Again",
                (_, true) => "Publish",
                (_, false) => "Build",
            };
            let why = match is_running {
                true => Some("A build is going on".to_string()),
                false => build.blocked(),
            };
            let close = if is_running { "Hide" } else { "Close" };
            let bar = ButtonBar::new()
                .right(Button::new(close))
                .right(Button::new(does).primary().blocked(why));
            match bar.show(ui) {
                Some(0) => build.open = false,
                Some(_) => build.start_build(),
                None => {}
            }
        });
    build.open &= open;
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

fn what_and_where(ui: &mut Ui, build: &mut BuildDialog, is_running: bool) {
    let settings = &mut build.settings;
    let text = |ui: &mut Ui, value: &mut String| match is_running {
        true => fixed(ui, value, Elide::End),
        false => {
            let width = ui.available_size().x;
            TextEdit::new(value).width(width).show(ui);
        }
    };

    row("Target", "").show(ui, |ui| match is_running {
        true => fixed(ui, settings.target.label(), Elide::End),
        false => {
            let targets = BuildTarget::ALL;
            let target = &mut settings.target;
            choice(ui, "build target", target, &targets, BuildTarget::label);
        }
    });
    // Nobody chooses while it runs, and the log needs the room.
    let about = |ui: &mut Ui, text: &str| match is_running {
        true => ui.add_space(GAP),
        false => says(ui, text),
    };
    about(ui, settings.target.about());

    let target = settings.target;
    if target != BuildTarget::Standalone {
        let help = match target {
            BuildTarget::MpServer => "Where the server is published to",
            _ => "The server that the game joins",
        };
        let address = row("Server", help)
            .warning(address_problem(&settings.server_uri))
            .fix(Some("Use This Computer"))
            .show(ui, |ui| text(ui, &mut settings.server_uri));
        if address.fix {
            settings.server_uri = LOCAL_HOST.to_string();
        }
        ui.add_space(GAP);
        let default = format!("Use {LOCAL_MODULE}");
        let module = row("Module", "What the game is called on that server")
            .warning(module_problem(&settings.module))
            .fix(Some(&default))
            .show(ui, |ui| text(ui, &mut settings.module));
        if module.fix {
            settings.module = LOCAL_MODULE.to_string();
        }
        ui.add_space(GAP);
    }
    // The server is published, and is no program in a folder.
    if target == BuildTarget::MpServer {
        return;
    }
    row("Profile", "").show(ui, |ui| match is_running {
        true => fixed(ui, settings.profile.label(), Elide::End),
        false => {
            let profiles = [BuildProfile::Release, BuildProfile::Shipping];
            let label = |profile: BuildProfile| profile.label();
            choice(ui, "build profile", &mut settings.profile, &profiles, label);
        }
    });
    about(ui, settings.profile.about());
    row("Platform", "").show(ui, |ui| {
        fixed(ui, platform(), Elide::End);
    });
    about(
        ui,
        "The system that the editor runs on. To build for another one, run it there.",
    );
    row(
        "Output folder",
        "Where the game goes, from the folder of the project",
    )
    .show(ui, |ui| match is_running {
        true => fixed(ui, &settings.output_dir, Elide::Start),
        false => {
            PathField::new("build output", &mut settings.output_dir, Browse::Folder)
                .relative_to(Path::new("."))
                .show(ui);
        }
    });
    if let Ok(folder) = std::path::absolute(&settings.output_dir) {
        says(ui, &folder.display().to_string());
    }
}

/// What the project's settings have, and not the build.
fn from_the_project(
    ui: &mut Ui,
    build: &mut BuildDialog,
    project: &mut SettingsState,
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    is_running: bool,
) {
    const NAME: &str = "Start scene";
    let scene = &mut project.project.default_scene;
    let is_missing = !asset_source::exists(scene);
    let problem =
        is_missing.then_some("This scene is not there. The game needs one to start with.");
    let mut chosen = None;
    let help = "The game starts with it. This changes Project Settings";
    row(NAME, help).warning(problem).show(ui, |ui| {
        let slot = AssetSlot {
            can_be_none: false,
            is_compact: true,
            in_window: true,
            is_read_only: is_running,
            ..AssetSlot::new(Id::new("scene of the build"), NAME, &[AssetType::Scene])
        };
        chosen = slot.show(ui, scene, assets, icons);
    });
    if let Some(chosen) = chosen {
        *scene = chosen;
    }
    ui.add_space(GAP);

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
    build: &BuildDialog,
    project: &mut SettingsState,
    icons: &HashMap<String, TextureId>,
) {
    let status = Palette::invariant_status();
    let icon = |name: &str| icons.get(name).copied();
    // What stands in the way comes first.
    if let (None, Some(why)) = (build.running(), build.blocked()) {
        let save = build.waits_for_save().then_some("Save Project Settings");
        if Note::new(&why).warning().button(save).show(ui) {
            // The settings window says why it could not, and so does the console.
            let _ = project.save_project();
        }
        if build.state == BuildState::Idle {
            return;
        }
        ui.add_space(8.0);
    }
    match &build.state {
        BuildState::Idle => {
            let text = "The first build takes some minutes. You can go on working meanwhile.";
            Note::new(text).show(ui);
        }
        BuildState::Building | BuildState::Packing => {
            let width = ui.available_size().x;
            Label::new(build.running().unwrap_or_default()).show(ui);
            ui.add_space(GAP);
            ProgressBar::new(0.0).indeterminate().width(width).show(ui);
            log(ui, build);
        }
        BuildState::Success { binary_size } => {
            let megabytes = *binary_size as f64 / (1024.0 * 1024.0);
            let done = match build.settings.target {
                BuildTarget::MpServer => "The server is published",
                _ => "The game is ready",
            };
            let text = format!("{done} \u{b7} {megabytes:.1} MB");
            state_line(ui, icon("success"), status.success, &text);
            let folder = std::path::absolute(&build.settings.output_dir);
            if let (true, Ok(folder)) = (build.settings.target != BuildTarget::MpServer, folder) {
                ui.add_space(6.0);
                if Button::new(REVEAL_LABEL).show(ui).clicked {
                    reveal(&folder);
                }
            }
        }
        BuildState::Failed { error } => {
            state_line(ui, icon("error"), status.error, error);
            log(ui, build);
        }
    }
}

/// The last lines of what the build says.
fn log(ui: &mut Ui, build: &BuildDialog) {
    let lines = build.recent_lines();
    // One line is only what the state says already.
    if lines.len() < 2 {
        return;
    }
    ui.add_space(8.0);
    let style = ui.style();
    let slot = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, LOG_H));
    let fill = style.palette.input;
    let (dim, small) = (style.palette.text_secondary, style.fonts.small);
    ui.painter().rect_filled(slot, 4.0, fill);
    let area = ScrollArea::new(LOG_H).auto_shrink(false);
    area.inset(8.0).stick_to_bottom(true).show(ui, |ui| {
        ui.add_space(6.0);
        for line in lines {
            let line = Label::new(line).size(small).color(dim);
            line.mono().show(ui);
        }
        ui.add_space(6.0);
    });
}
