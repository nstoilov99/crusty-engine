//! The Build Game window: what is built and where it goes, then how far it is and what came of
//! it. The build is [`BuildDialog`]'s, and goes on when the window is closed.

use std::collections::HashMap;

use crusty_gui::context::Ui;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::widgets::{
    show_tooltip_for, Button, ButtonBar, FormRow, Label, ProgressBar, ScrollArea, TextEdit,
};

use super::build_dialog::{BuildDialog, BuildProfile, BuildState, BuildTarget};
use super::dialogs_crusty::dialog_window;
use super::icons::paint_icon;
use super::settings_rows::{choice, GAP};
use super::theme::Palette;
use crate::engine::utils::file_manager::{reveal, REVEAL_LABEL};

const WIDTH: f32 = 520.0;
const LABEL_W: f32 = 110.0;
const LOG_H: f32 = 132.0;
const ICON: f32 = 16.0;

pub fn build_window(ui: &mut Ui, build: &mut BuildDialog, icons: &HashMap<String, TextureId>) {
    if !build.open {
        return;
    }
    let mut open = true;
    dialog_window("Build Game", WIDTH)
        .open(&mut open)
        .show(ui, |ui| {
            let is_running = build.running().is_some();
            what_and_where(ui, build, is_running);
            ui.add_space(8.0);
            how_far(ui, build, icons);
            ui.add_space(12.0);

            let publishes = build.settings.target == BuildTarget::MpServer;
            let does = match (&build.state, publishes) {
                (BuildState::Failed { .. }, _) => "Try Again",
                (BuildState::Success { .. }, true) => "Publish Again",
                (BuildState::Success { .. }, false) => "Build Again",
                (_, true) => "Publish",
                (_, false) => "Build",
            };
            let can_start = !is_running && build.blocked().is_none();
            let close = if is_running { "Hide" } else { "Close" };
            let bar = ButtonBar::new()
                .right(Button::new(close))
                .right(Button::new(does).primary().enabled(can_start));
            match bar.show(ui) {
                Some(0) => build.open = false,
                Some(_) => build.start_build(),
                None => {}
            }
        });
    build.open &= open;
}

fn row(label: &'static str, help: &'static str) -> FormRow<'static> {
    let row = FormRow::new(label).help(help);
    row.label_width(LABEL_W).no_reset()
}

/// Text that does not change here. All of it is in the tooltip if it does not fit.
fn fixed(ui: &mut Ui, text: &str, cut: Elide) {
    let room = ui.available_size().x;
    let font = ui.style().fonts.body;
    let shown = ui.painter().elide(text, font, room, cut);
    let is_cut = shown != text;
    let label = Label::new(shown).wrap(false).show(ui);
    if is_cut && label.hovered {
        show_tooltip_for(ui, label.rect, text);
    }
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

    let help = "What to make: a game for one player, one that joins a server, or the server";
    row("Target", help).show(ui, |ui| match is_running {
        true => fixed(ui, settings.target.label(), Elide::End),
        false => {
            let targets = [
                BuildTarget::Standalone,
                BuildTarget::MpClient,
                BuildTarget::MpServer,
            ];
            let label = |target: BuildTarget| target.label();
            choice(ui, "build target", &mut settings.target, &targets, label);
        }
    });
    ui.add_space(GAP);

    let target = settings.target;
    // The server is published, and is no program in a folder.
    if target != BuildTarget::MpServer {
        row(
            "Platform",
            "A game is built for the system that the editor runs on",
        )
        .show(ui, |ui| {
            fixed(ui, platform(), Elide::End);
        });
        ui.add_space(GAP);
        let help = "Release is quicker to build. Shipping is smaller and faster, for players";
        row("Profile", help).show(ui, |ui| match is_running {
            true => fixed(ui, settings.profile.label(), Elide::End),
            false => {
                let profiles = [BuildProfile::Release, BuildProfile::Shipping];
                let label = |profile: BuildProfile| profile.label();
                choice(ui, "build profile", &mut settings.profile, &profiles, label);
            }
        });
        ui.add_space(GAP);
        let help = "The scene that the game starts with. Project Settings has it";
        row("Start scene", help).show(ui, |ui| fixed(ui, &settings.scene, Elide::Start));
        ui.add_space(GAP);
    }
    if target != BuildTarget::Standalone {
        let help = match target {
            BuildTarget::MpServer => "Where the server is published to",
            _ => "The server that the game joins",
        };
        row("Server", help).show(ui, |ui| text(ui, &mut settings.server_uri));
        ui.add_space(GAP);
        row("Module", "The name of the module on that server")
            .show(ui, |ui| text(ui, &mut settings.module));
        ui.add_space(GAP);
    }
    if target != BuildTarget::MpServer {
        row(
            "Output folder",
            "Where the game goes, from the folder of the project",
        )
        .show(ui, |ui| text(ui, &mut settings.output_dir));
        if let Ok(folder) = std::path::absolute(&settings.output_dir) {
            let dim = ui.style().palette.text_secondary;
            under(ui, &folder.display().to_string(), dim);
        }
        ui.add_space(GAP);
        let names = settings.exported_plugins.iter();
        let names: Vec<_> = names.map(|plugin| plugin.name.as_str()).collect();
        let names = match names.is_empty() {
            true => "None".to_string(),
            false => names.join(", "),
        };
        row(
            "Plugins",
            "What goes into the game. Project Settings has the list",
        )
        .show(ui, |ui| fixed(ui, &names, Elide::End));
    }
}

fn platform() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "macOS",
        other => other,
    }
}

/// Text under a field, as wide as it.
fn under(ui: &mut Ui, text: &str, color: Color) {
    let start = ui.cursor();
    let width = ui.available_size().x - LABEL_W;
    let font = ui.style().fonts.body;
    let size = ui.painter().measure_text(text, font, Some(width));
    let at = Pos2::new(start.x + LABEL_W, start.y);
    ui.painter().text(at, text, font, color, Some(width));
    ui.allocate(Vec2::new(LABEL_W + width, size.y));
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

fn how_far(ui: &mut Ui, build: &BuildDialog, icons: &HashMap<String, TextureId>) {
    let status = Palette::invariant_status();
    let icon = |name: &str| icons.get(name).copied();
    // What stands in the way comes first: the last result does not matter then.
    if build.running().is_none() {
        if let Some(why) = build.blocked() {
            state_line(ui, icon("warning"), status.warning, &why);
            return;
        }
    }
    match &build.state {
        BuildState::Idle => {
            let dim = ui.style().palette.text_secondary;
            let text = "The first build takes some minutes. The editor can be used meanwhile.";
            Label::new(text).color(dim).show(ui);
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
        for line in lines {
            let line = Label::new(line).size(small).color(dim);
            line.mono().show(ui);
        }
    });
}
