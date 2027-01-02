//! The pages of Project Settings. Input is in `input_editors_crusty`, Plugins in
//! `plugin_manager`.

use std::path::Path;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Rect, Vec2};
use crusty_gui::widgets::{Button, ReadSlot};
use game_shared::net::local::LOCAL_HOST;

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
use super::settings_rows::{
    address_problem, module_problem, with_https, Rows, Span, ADD_HTTPS, LABEL_W,
};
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

pub(super) fn show(
    ui: &mut Ui,
    area: Rect,
    rows: &mut Rows,
    mut parts: Parts,
    ctx: &mut ProjectCtx,
) {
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
        all_rows(ui, rows, &mut parts, ctx);
    } else {
        page_rows(ui, area, rows, parts, ctx);
    }
}

fn page_rows(ui: &mut Ui, area: Rect, rows: &mut Rows, mut parts: Parts, ctx: &mut ProjectCtx) {
    let id = Id::new("project page").with((!rows.is_searching()).then_some(rows.selected()));
    scrolling(ui, area, id, |ui| {
        if !rows.is_searching() {
            super::settings_crusty::page_title(ui, rows.pages()[rows.selected()]);
        }
        // A search names them twice: first those that are called so draw.
        for pass in 0..rows.passes() {
            if pass > 0 {
                rows.next_pass();
            }
            all_rows(ui, rows, &mut parts, ctx);
        }
    });
}

fn all_rows(ui: &mut Ui, rows: &mut Rows, parts: &mut Parts, ctx: &mut ProjectCtx) {
    let (c, saved) = (&mut *parts.project, parts.saved);
    let (input, plugins) = (&mut *parts.input, &mut *parts.plugins);
    rows.page(0);
    project(ui, rows, c, saved, ctx);
    rows.page(ProjectPage::World as usize);
    world(ui, rows, c, saved);
    rows.page(ProjectPage::Networking as usize);
    networking(ui, rows, c, saved);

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
        if rows.is_searching() {
            rows.section(&page.title);
        }
        if rows.shows(ui, &page.title, &[]) {
            page.page.draw(ui, &mut PluginSettingsCtx { project: c });
        }
    }
}

const NAME: &str = "Name";
const VERSION: &str = "Version";
const FIRST_SCENE: &str = "Start scene";
const UNLOAD_RADIUS: &str = "Collision unload radius";
const ADDRESS: &str = "Server address";
const MODULE: &str = "Module name";

/// In cells, as the next two.
const LOAD_MOST: i32 = 8;
const UNLOAD_MOST: i32 = 10;

/// With the load radius itself, a player who walks along an edge loads a cell again and again.
fn least_unload_radius(c: &ProjectConfig) -> i32 {
    c.stream_r_load.min(LOAD_MOST) + 1
}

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
    let radius = format!("Has to be more than {} cells.", c.stream_r_load);
    let host = address_problem(&c.net_host);
    let module = module_problem(&c.net_module);
    let no_scene = "Choose an existing scene to start the game.";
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
            "Enter a version such as 1.0.2.",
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
    rows.section("Identity");
    let words = [NAME, "What the game is called"];
    rows.text(ui, words, &mut c.name, &saved.name);
    let words = [VERSION, "Raise this for every release"];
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
        "The scene that is open when the editor starts. Leave this empty to use the start scene.",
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
                .width(super::settings_rows::CHOICE_W)
                .whole_path()
                .show(ui);
            now != saved
        },
    );
    if back {
        now.clone_from(saved);
    }
    // Not everybody has built it yet.
    let folder = std::path::absolute(&c.build_output_dir).ok();
    if let Some(folder) = folder.filter(|folder| rows.is_page_shown() && folder.is_dir()) {
        ui.horizontal(|ui| {
            ui.add_space(LABEL_W);
            if Button::new(REVEAL_LABEL).show(ui).clicked {
                reveal(&folder);
            }
        });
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
    let was = || saved.to_string();
    let back = rows.row(ui, words, *scene != saved, was, |ui| {
        let slot = AssetSlot {
            can_be_none,
            empty_label: if can_be_none { "Start scene" } else { "None" },
            // A scene has no picture of its own.
            is_compact: true,
            in_window: true,
            ..AssetSlot::new(
                Id::new("scene").with(words[0]),
                words[0],
                &[AssetType::Scene],
            )
        };
        let place = ui.allocate(Vec2::new(
            super::settings_rows::CHOICE_W.min(ui.available_size().x),
            ui.style().metrics.control_height,
        ));
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let mut chosen = ui
            .run_at(
                place,
                Direction::LeftToRight,
                Id::new(words[0]),
                options,
                |ui| slot.show(ui, scene, ctx.assets, ctx.icons),
            )
            .0;
        ui.mark_row_field(place);
        if let Some(new) = chosen.take() {
            *scene = new;
        }
        *scene != saved
    });
    if back {
        *scene = saved.to_string();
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
    rows.count(
        ui,
        words,
        radius,
        saved.stream_r_load,
        0..=LOAD_MOST,
        "cells",
    );
    let words = [
        UNLOAD_RADIUS,
        "The cells farther away than this are taken out of memory",
    ];
    let least = least_unload_radius(c);
    rows.solved_by(format!("Use {least}"));
    let radius = &mut c.stream_r_unload;
    let range = least..=UNLOAD_MOST;
    rows.count(ui, words, radius, saved.stream_r_unload, range, "cells");
    if rows.is_fixed() {
        c.stream_r_unload = least;
    }
    if c.stream_r_unload <= c.stream_r_load {
        rows.note(ui, "Unload must be farther than load");
    } else {
        let cell = game_shared::world_grid::CHUNK_SIZE;
        rows.note(
            ui,
            &format!(
                "Loads within {} m, unloads beyond {} m",
                c.stream_r_load as f32 * cell,
                c.stream_r_unload as f32 * cell
            ),
        );
    }
    let words = [
        "Loading time per frame",
        "Time per frame for loading. Higher loads faster but may stutter",
    ];
    let span = Span {
        range: 0.1..=8.0,
        unit: "ms",
        decimals: 1,
    };
    let time = &mut c.stream_budget_ms;
    rows.number(ui, words, time, saved.stream_budget_ms, span);
    let words = [
        "Cells loaded in parallel",
        "So many cells are read from disk at the same time",
    ];
    let cells = &mut c.stream_max_in_flight;
    rows.count(ui, words, cells, saved.stream_max_in_flight, 1..=64, "");
    rows.note(ui, "Loading more cells at once uses more memory.");
}

fn networking(ui: &mut Ui, rows: &mut Rows, c: &mut ProjectConfig, saved: &ProjectConfig) {
    rows.section("Server");
    let words = [ADDRESS, "Where the game that players get finds the server"];
    let with_https = with_https(&c.net_host);
    rows.solved_by("Use This Computer".to_string());
    rows.also_solved_by(with_https.as_ref().map(|_| ADD_HTTPS));
    rows.text(ui, words, &mut c.net_host, &saved.net_host);
    if rows.is_fixed() {
        c.net_host = LOCAL_HOST.into();
    } else if let Some(host) = with_https.filter(|_| rows.is_also_fixed()) {
        c.net_host = host;
    }
    let words = [
        MODULE,
        "The name that the game has on the server. One server can run several games",
    ];
    rows.text(ui, words, &mut c.net_module, &saved.net_module);
    let words = [
        "Online game",
        "Auto-connect when starting the exported online game",
    ];
    let connects = &mut c.net_auto_connect;
    let default = saved.net_auto_connect;
    let reset = rows.row(
        ui,
        words,
        *connects != default,
        || if default { "on".into() } else { "off".into() },
        |ui| {
            // The checkbox is still the field itself in replays.
            ui.name_next("");
            crusty_gui::widgets::Checkbox::new(connects, "Connect to this server at the start")
                .show(ui);
            *connects != default
        },
    );
    if reset {
        *connects = default;
    }
    let words = [
        "Server world",
        "The scene that the server runs. It is a part of the server's program",
    ];
    // To read: it is no field that waits for a click.
    rows.row(ui, words, false, String::new, |ui| {
        let scene = Path::new(SERVER_WORLD_SCENE).file_stem();
        let scene = scene.map(|it| it.to_string_lossy()).unwrap_or_default();
        ReadSlot::new(&scene)
            .width(super::settings_rows::LIST_W)
            .why("Built into the server: only a programmer can change it")
            .show(ui);
        false
    });
    rows.note(ui, "The server module sets this world.");
    if rows.is_searching() {
        rows.section("Networking");
    }
    let mut opens = false;
    rows.row(
        ui,
        [
            "Play in editor",
            "Choose how the Play button starts the game on this computer",
        ],
        false,
        String::new,
        |ui| {
            ui.name_next("Play Settings…");
            opens = Button::new("Open Play Preferences…").show(ui).clicked;
            false
        },
    );
    rows.opens_other |= opens;
}
