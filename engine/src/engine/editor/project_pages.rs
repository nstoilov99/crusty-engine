//! The pages of Project Settings. Input is in `input_editors_crusty`, Plugins in
//! `plugin_manager`.

use std::path::Path;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Rect, Vec2};
use crusty_gui::widgets::Button;

use super::asset_field_crusty::AssetSlot;
use super::build_dialog::BuildTarget;
use super::field_errors::FieldError;
use super::input_editors_crusty::draw_input_page;
use super::input_labels::pretty_name;
use super::input_page::InputPage;
use super::path_field::{Browse, PathField};
use super::plugin_manager::{plugin_manager_page, PluginManagerState};
use super::project_config::{ProjectConfig, SERVER_WORLD_SCENE};
use super::settings_crusty::{scrolling, ProjectCtx, ProjectPage};
use super::settings_rows::{address_problem, module_problem, Rows, Span, LABEL_W};
use crate::engine::assets::asset_source;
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
        for round in rows.rounds() {
            rows.begin(*round);
            all_rows(ui, rows, c, saved, parts.input, parts.plugins, ctx);
        }
    });
}

fn all_rows(
    ui: &mut Ui,
    rows: &mut Rows,
    c: &mut ProjectConfig,
    saved: &ProjectConfig,
    input: &mut InputPage,
    plugins: &mut PluginManagerState,
    ctx: &mut ProjectCtx,
) {
    rows.page(0);
    project(ui, rows, c, saved, ctx);
    rows.page(ProjectPage::World as usize);
    world(ui, rows, c, saved);
    rows.page(ProjectPage::Networking as usize);
    networking(ui, rows, c, saved, ctx);

    rows.page(ProjectPage::Input as usize);
    rows.section("Input");
    let names: Vec<String> = input.edited().actions.keys().cloned().collect();
    for name in &names {
        let words = [pretty_name(name), name.clone()];
        let words = words.each_ref().map(String::as_str);
        if rows.link(ui, words, "Show Action") {
            input.select(name);
        }
    }
    rows.page(ProjectPage::Plugins as usize);
    rows.section("Plugins");
    for plugin in &ctx.plugins.rows {
        if rows.link(ui, [&plugin.name, &plugin.description], "Show Plugin") {
            plugins.selected = Some(plugin.id.clone());
        }
    }

    for (at, page) in ctx.plugin_pages.iter_mut().enumerate() {
        rows.page(PAGES.len() + at);
        rows.section(&page.title);
        if rows.shows(ui, &page.title, &[]) {
            page.page.draw(ui, &mut PluginSettingsCtx { project: c });
        }
    }
}

const NAME: &str = "Name";
const VERSION: &str = "Version";
const FIRST_SCENE: &str = "Game starts with";
const UNLOAD_RADIUS: &str = "Collision unload radius";
const ADDRESS: &str = "Server address";
const MODULE: &str = "Module name";

/// What breaks the game or its server, in the order of the pages. A field is named by the
/// label of its row.
pub(super) fn errors(c: &ProjectConfig) -> Vec<FieldError> {
    // The rows of Project are on the first page.
    let project = 0;
    let (world, networking) = (
        ProjectPage::World as usize,
        ProjectPage::Networking as usize,
    );
    let error = FieldError::when;
    // With the same number, a player who walks along an edge loads a cell again and again.
    let radius = format!(
        "Has to be more than the load radius ({}), or cells load and unload again and again.",
        c.stream_r_load
    );
    let host = address_problem(&c.net_host);
    let module = module_problem(&c.net_module);
    let no_scene = "This scene is not there, and the game cannot start. Choose another one.";
    let all = [
        error(
            c.name.trim().is_empty(),
            project,
            NAME,
            "The game needs a name.",
        ),
        error(
            c.version.trim().is_empty(),
            project,
            VERSION,
            "The game needs a version, as 1.0.2.",
        ),
        error(
            !asset_source::exists(&c.default_scene),
            project,
            FIRST_SCENE,
            no_scene,
        ),
        error(
            c.stream_r_unload <= c.stream_r_load,
            world,
            UNLOAD_RADIUS,
            &radius,
        ),
        error(
            host.is_some(),
            networking,
            ADDRESS,
            host.unwrap_or_default(),
        ),
        error(
            module.is_some(),
            networking,
            MODULE,
            module.unwrap_or_default(),
        ),
    ];
    all.into_iter().flatten().collect()
}

fn project(
    ui: &mut Ui,
    rows: &mut Rows,
    c: &mut ProjectConfig,
    saved: &ProjectConfig,
    ctx: &mut ProjectCtx,
) {
    rows.section("Project");
    let words = [NAME, "What the game is called"];
    rows.text(ui, words, &mut c.name, &saved.name);
    let words = [
        VERSION,
        "Which state of the game this is. Raise it for each one that you give away",
    ];
    let usual = "0.1.0";
    rows.solved_by(format!("Use {usual}"));
    rows.text(ui, words, &mut c.version, &saved.version);
    if rows.is_fixed() {
        c.version = usual.into();
    }

    rows.section("Scenes");
    let words = [FIRST_SCENE, "The scene that a player sees first"];
    let scene = &mut c.default_scene;
    scene_row(ui, rows, words, scene, &saved.default_scene, false, ctx);
    let words = [
        "Editor opens with",
        "The scene that is open when the editor starts. None is the one of the game",
    ];
    let scene = &mut c.editor_startup_scene;
    let was = &saved.editor_startup_scene;
    let is_there = scene.is_empty() || asset_source::exists(scene);
    let why = "This scene is not there. The editor opens the one of the game.";
    rows.problem((!is_there).then_some(why), None);
    scene_row(ui, rows, words, scene, was, true, ctx);

    rows.section("Build");
    let words = [
        "Default build target",
        "What File \u{25b8} Build Game makes, if you do not choose another there",
    ];
    let target = &mut c.build_target;
    let targets = BuildTarget::ALL;
    let usual = saved.build_target;
    rows.choice(ui, words, target, usual, &targets, BuildTarget::label);
    let words = [
        "Output folder",
        "Where the built game goes, from the folder of the project",
    ];
    let now = &mut c.build_output_dir;
    let saved = &saved.build_output_dir;
    let is_changed = now != saved;
    let back = rows.row(
        ui,
        words,
        is_changed,
        || saved.clone(),
        |ui| {
            PathField::new("project output", now, Browse::Folder)
                .relative_to(Path::new("."))
                .show(ui);
        },
    );
    if back {
        now.clone_from(saved);
    }
    if let Ok(folder) = std::path::absolute(&c.build_output_dir) {
        rows.note(ui, &folder.display().to_string());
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
    let mut chosen = None;
    let was = || saved.to_string();
    let back = rows.row(ui, words, *scene != saved, was, |ui| {
        let slot = AssetSlot {
            can_be_none,
            // A scene has no picture of its own.
            is_compact: true,
            in_window: true,
            ..AssetSlot::new(
                Id::new("scene").with(words[0]),
                words[0],
                &[AssetType::Scene],
            )
        };
        chosen = slot.show(ui, scene, ctx.assets, ctx.icons);
    });
    if back {
        *scene = saved.to_string();
    } else if let Some(chosen) = chosen {
        *scene = chosen;
    }
}

fn world(ui: &mut Ui, rows: &mut Rows, c: &mut ProjectConfig, saved: &ProjectConfig) {
    rows.section("Physics");
    let words = [
        "Gravity",
        "How fast things fall. Less than 0 is down. The Earth has -9.81",
    ];
    let span = Span {
        range: -50.0..=50.0,
        unit: "m/s\u{b2}",
        decimals: 2,
    };
    let falls_up = c.gravity_z > 0.0;
    let fix = Some("Make It Fall Down".to_string());
    rows.problem(falls_up.then_some("Things fall up."), fix);
    rows.number(ui, words, &mut c.gravity_z, saved.gravity_z, span);
    if rows.is_fixed() {
        c.gravity_z = -c.gravity_z;
    }
    let words = [
        "Physics rate",
        "So often in a second things move and collide. More is more exact and takes more time",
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
        "Collision load radius",
        "The collision of a large world is cut into square cells. Those this close to the player are loaded",
    ];
    let radius = &mut c.stream_r_load;
    rows.count(ui, words, radius, saved.stream_r_load, 0..=8, "cells");
    rows.note(
        ui,
        "The collision of a large world is cut into cells. These are the ones around the player.",
    );
    let words = [
        UNLOAD_RADIUS,
        "The cells farther away than this are taken out of memory",
    ];
    let least = c.stream_r_load + 1;
    rows.solved_by(format!("Use {least}"));
    let radius = &mut c.stream_r_unload;
    rows.count(ui, words, radius, saved.stream_r_unload, 0..=10, "cells");
    if rows.is_fixed() {
        c.stream_r_unload = least;
    }
    let words = [
        "Streaming budget",
        "So much of each frame goes to cells that arrive. More loads faster, and can stutter",
    ];
    let span = Span {
        range: 0.1..=8.0,
        unit: "ms",
        decimals: 1,
    };
    let time = &mut c.stream_budget_ms;
    rows.number(ui, words, time, saved.stream_budget_ms, span);
    rows.note(
        ui,
        "Of each frame. More loads the world faster, and can stutter.",
    );
    let words = [
        "Cells loaded in parallel",
        "So many cells are read from disk at the same time",
    ];
    let cells = &mut c.stream_max_in_flight;
    rows.count(
        ui,
        words,
        cells,
        saved.stream_max_in_flight,
        1..=64,
        "cells",
    );
}

fn networking(
    ui: &mut Ui,
    rows: &mut Rows,
    c: &mut ProjectConfig,
    saved: &ProjectConfig,
    ctx: &mut ProjectCtx,
) {
    rows.section("Networking");
    let words = [ADDRESS, "Where the game that players get finds the server"];
    rows.text(ui, words, &mut c.net_host, &saved.net_host);
    let words = [
        MODULE,
        "What the program of the server is called. One server can run several games",
    ];
    rows.text(ui, words, &mut c.net_module, &saved.net_module);
    rows.note(ui, "The name that the game has on that server.");
    let words = [
        "Connect at the start",
        "The game joins the server by itself, without a question",
    ];
    let connects = &mut c.net_auto_connect;
    rows.check(ui, words, connects, saved.net_auto_connect);
    let words = [
        "Server world",
        "The scene that the server runs. It is a part of the server's program",
    ];
    rows.row(ui, words, false, String::new, |ui| {
        let slot = AssetSlot {
            is_compact: true,
            is_read_only: true,
            ..AssetSlot::new(Id::new("server world"), words[0], &[AssetType::Scene])
        };
        slot.show(ui, SERVER_WORLD_SCENE, ctx.assets, ctx.icons);
    });
    rows.note(
        ui,
        "Built into the server: only a programmer can change it.",
    );
    let other = "The Play button has settings of its own.";
    rows.note_of_other(ui, other, "Editor Preferences");
}
