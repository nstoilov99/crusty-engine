//! The pages of Project Settings. Input is in `input_editors_crusty`, Plugins in
//! `plugin_manager`.

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Rect, Vec2};
use crusty_gui::widgets::{Button, Label};
use schema::Value;

use super::build_dialog::BuildTarget;
use super::input_editors_crusty::draw_input_page;
use super::input_labels::pretty_name;
use super::input_page::InputPage;
use super::plugin_manager::{plugin_manager_page, PluginManagerState};
use super::project_config::{ProjectConfig, SERVER_WORLD_SCENE};
use super::row_layout::{End, END_W};
use super::settings_crusty::{scrolling, ProjectCtx, ProjectPage};
use super::settings_rows::{Rows, Span, FIELD_W, GAP, LABEL_W};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::plugins::PluginSettingsCtx;
use crate::engine::utils::file_manager::{reveal, REVEAL_LABEL};

pub(super) const PAGES: [&str; 5] = ["Project", "World", "Networking", "Input", "Plugins"];

/// What the pages change.
pub(super) struct Parts<'a> {
    pub project: &'a mut ProjectConfig,
    pub saved: &'a ProjectConfig,
    pub input: &'a mut InputPage,
    pub plugins: &'a mut PluginManagerState,
}

pub(super) fn show(ui: &mut Ui, area: Rect, rows: &mut Rows, parts: Parts, ctx: &mut ProjectCtx) {
    rows.page(ProjectPage::Input as usize);
    if rows.is_page_shown() {
        draw_input_page(ui, area, parts.input, ctx.icons);
    }
    rows.page(ProjectPage::Plugins as usize);
    if rows.is_page_shown() {
        plugin_manager_page(
            ui,
            area,
            parts.plugins,
            ctx.plugins,
            parts.project,
            ctx.icons,
        );
    }
    let is_drawn = |page: ProjectPage| rows.selected() == page as usize;
    if !rows.is_searching() && (is_drawn(ProjectPage::Input) || is_drawn(ProjectPage::Plugins)) {
        // The rows still say whether they are changed.
        let nowhere = Rect::from_min_size(area.max, Vec2::ZERO);
        page_rows(ui, nowhere, rows, parts, ctx);
    } else {
        page_rows(ui, area, rows, parts, ctx);
    }
}

fn page_rows(ui: &mut Ui, area: Rect, rows: &mut Rows, parts: Parts, ctx: &mut ProjectCtx) {
    let id = Id::new("project page").with((!rows.is_searching()).then_some(rows.selected()));
    let (c, saved) = (parts.project, parts.saved);
    scrolling(ui, area, id, |ui| {
        rows.page(0);
        project(ui, rows, c, saved, ctx);
        rows.page(ProjectPage::World as usize);
        world(ui, rows, c, saved);
        rows.page(2);
        networking(ui, rows, c, saved);

        rows.page(ProjectPage::Input as usize);
        rows.section("Input");
        let names: Vec<String> = parts.input.edited().actions.keys().cloned().collect();
        for name in &names {
            let words = [pretty_name(name), name.clone()];
            let words = words.each_ref().map(String::as_str);
            if rows.link(ui, words, "Show action") {
                parts.input.select(name);
            }
        }
        rows.page(ProjectPage::Plugins as usize);
        rows.section("Plugins");
        for plugin in &ctx.plugins.rows {
            if rows.link(ui, [&plugin.name, &plugin.description], "Show plugin") {
                parts.plugins.selected = Some(plugin.id.clone());
            }
        }

        for (at, page) in ctx.plugin_pages.iter_mut().enumerate() {
            rows.page(PAGES.len() + at);
            rows.section(&page.title);
            if rows.shows(ui, &[&page.title]) {
                page.page.draw(ui, &mut PluginSettingsCtx { project: c });
            }
        }
    });
}

fn project(
    ui: &mut Ui,
    rows: &mut Rows,
    c: &mut ProjectConfig,
    saved: &ProjectConfig,
    ctx: &mut ProjectCtx,
) {
    rows.section("Project");
    let words = ["Name", "What the game is called"];
    rows.text(ui, words, &mut c.name, &saved.name);
    let words = ["Version", "Of the game, as 0.1.0"];
    rows.text(ui, words, &mut c.version, &saved.version);

    rows.section("Scenes");
    let words = ["Game starts with", "The scene that a player sees first"];
    let scene = &mut c.default_scene;
    scene_row(ui, rows, words, scene, &saved.default_scene, false, ctx);
    let words = [
        "Editor opens with",
        "The scene that is open when the editor starts. None is the one of the game",
    ];
    let scene = &mut c.editor_startup_scene;
    scene_row(
        ui,
        rows,
        words,
        scene,
        &saved.editor_startup_scene,
        true,
        ctx,
    );

    rows.section("Build");
    let words = [
        "Usual target",
        "What Build Game builds if you do not choose another",
    ];
    let targets = [
        BuildTarget::Standalone,
        BuildTarget::MpClient,
        BuildTarget::MpServer,
    ];
    let label = |target: BuildTarget| target.label();
    let target = &mut c.build_target;
    rows.choice(ui, words, target, saved.build_target, &targets, label);
    let words = [
        "Output folder",
        "Where the built game goes, from the folder of the project",
    ];
    rows.text(ui, words, &mut c.build_output_dir, &saved.build_output_dir);
    if let Ok(folder) = std::path::absolute(&c.build_output_dir) {
        rows.note(ui, &folder.display().to_string(), false);
        // Not everybody has built it yet.
        if rows.is_page_shown() && folder.is_dir() {
            ui.horizontal(|ui| {
                ui.add_space(LABEL_W);
                if Button::new(REVEAL_LABEL).show(ui).clicked {
                    reveal(&folder);
                }
            });
        }
    }
}

/// A scene is picked from those that are there.
fn scene_row(
    ui: &mut Ui,
    rows: &mut Rows,
    words: [&str; 2],
    scene: &mut String,
    saved: &str,
    can_be_none: bool,
    ctx: &mut ProjectCtx,
) {
    let at = rows.current();
    rows.changed[at] |= *scene != saved;
    if !rows.shows(ui, &words) {
        return;
    }
    // The field has narrower labels than the rows here: it begins further right, and its
    // label further left.
    const ITS_LABEL_W: f32 = 150.0;
    let start = ui.cursor();
    let width = ITS_LABEL_W + FIELD_W + END_W;
    let place = Rect::from_min_size(
        start + Vec2::new(LABEL_W - ITS_LABEL_W, 0.0),
        Vec2::new(width, 0.0),
    );
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let was = Value::Text(saved.to_string());
    let id = Id::new("scene").with(words[0]);
    let ((goes_back, chosen), used) = ui.run_at(place, Direction::TopDown, id, options, |ui| {
        let field = super::asset_field_crusty::AssetField {
            id,
            label: words[0],
            help: words[1],
            indent: ITS_LABEL_W - LABEL_W,
            types: &[AssetType::Scene],
            can_be_none,
            mixed: false,
            is_own: *scene != saved,
            end: (*scene != saved).then_some(End::Reset(&was)),
        };
        field.show(ui, scene, ctx.assets, ctx.icons)
    });
    ui.allocate(Vec2::new(LABEL_W + FIELD_W + END_W, used.height()));
    ui.add_space(GAP);
    if goes_back {
        *scene = saved.to_string();
    } else if let Some(chosen) = chosen {
        *scene = chosen;
    }
}

fn world(ui: &mut Ui, rows: &mut Rows, c: &mut ProjectConfig, saved: &ProjectConfig) {
    rows.section("Physics");
    let words = ["Gravity", "Along Z, which is up: less than 0 pulls down"];
    let span = Span {
        range: -50.0..=50.0,
        unit: "m/s\u{b2}",
        decimals: 2,
    };
    rows.number(ui, words, &mut c.gravity_z, saved.gravity_z, span);
    if c.gravity_z > 0.0 {
        rows.note(ui, "Things fall up.", true);
    }
    let words = [
        "Physics rate",
        "So often in a second things move and collide. More is exact, and costs more",
    ];
    let span = Span {
        range: 10.0..=240.0,
        unit: "Hz",
        decimals: 0,
    };
    let rate = &mut c.fixed_timestep_hz;
    rows.number(ui, words, rate, saved.fixed_timestep_hz, span);

    rows.section("Streaming");
    let words = [
        "Load radius",
        "The cells of a large world this close to the player are loaded",
    ];
    let radius = &mut c.stream_r_load;
    rows.count(ui, words, radius, saved.stream_r_load, 0..=8, "cells");
    let words = [
        "Unload radius",
        "The cells farther away than this are taken out of memory",
    ];
    let radius = &mut c.stream_r_unload;
    rows.count(ui, words, radius, saved.stream_r_unload, 0..=10, "cells");
    if c.stream_r_unload < c.stream_r_load {
        let why = "Smaller than the load radius: cells would be loaded and thrown away again \
                   and again.";
        rows.note(ui, why, true);
    }
    let words = [
        "Time for each frame",
        "So much of a frame goes to cells that arrive. More is sooner, and can stutter",
    ];
    let span = Span {
        range: 0.1..=8.0,
        unit: "ms",
        decimals: 1,
    };
    let time = &mut c.stream_budget_ms;
    rows.number(ui, words, time, saved.stream_budget_ms, span);
    let words = ["Load at once", "So many cells are read at the same time"];
    let cells = &mut c.stream_max_in_flight;
    rows.count(ui, words, cells, saved.stream_max_in_flight, 1..=8, "cells");
}

fn networking(ui: &mut Ui, rows: &mut Rows, c: &mut ProjectConfig, saved: &ProjectConfig) {
    rows.section("Networking");
    let words = [
        "Server address",
        "Where the game that players get finds the server",
    ];
    rows.text(ui, words, &mut c.net_host, &saved.net_host);
    let words = ["Module name", "Of the server's program in SpacetimeDB"];
    rows.text(ui, words, &mut c.net_module, &saved.net_module);
    let words = [
        "Connect at the start",
        "The game joins the server without a question",
    ];
    let connects = &mut c.net_auto_connect;
    rows.check(ui, words, connects, saved.net_auto_connect);
    let words = [
        "World of the server",
        "It is built into the server's program: publish that again to change it",
    ];
    rows.row(ui, words, false, String::new, |ui| {
        let dim = ui.style().palette.text_secondary;
        Label::new(SERVER_WORLD_SCENE)
            .color(dim)
            .wrap(false)
            .show(ui);
    });
    if rows.is_page_shown() {
        let other = "The Play button uses Editor Preferences \u{25b8} Play.";
        rows.note(ui, other, false);
    }
}
