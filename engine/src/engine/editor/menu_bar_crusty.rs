//! Menu bar rendered with crusty-gui.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::Elide;
use crusty_gui::widgets::{
    Button, ButtonBar, ComboBox, Label, SectionTitle, SelectableValue, TextEdit,
};

use super::build_dialog::{BuildDialog, BuildProfile, BuildState, BuildTarget};
use super::console::ConsoleLog;
use super::dialogs_crusty::dialog_window;
use super::dock_crusty::CrustyDockLayout;
use super::form_row_crusty::{form_row, form_row_value};
use super::keymap::{Action, Keymap};
use super::layout_menu_crusty::layout_menu;
use super::menu_bar::MenuAction;
use super::recent_scenes::RecentScene;
use super::scene_template::SceneTemplate;
use super::theme::EditorTheme;
use super::EditorTab;

/// What the Edit menu offers now, for whatever owns it: the scene, or a document such as a
/// graph. The host decides, by the same rules as for the command palette.
#[derive(Default)]
pub struct EditMenu {
    /// They name what they undo and redo.
    pub undo_label: String,
    pub redo_label: String,
    pub undo: bool,
    pub redo: bool,
    pub cut: bool,
    pub copy: bool,
    pub paste: bool,
    pub duplicate: bool,
    pub delete: bool,
}

pub struct MenuBarCtx<'a> {
    pub dock_state: &'a mut CrustyDockLayout,
    pub edit: EditMenu,
    pub build_dialog: &'a mut BuildDialog,
    pub console_messages: &'a mut ConsoleLog,
    pub icons: &'a HashMap<String, TextureId>,
    pub theme: &'a EditorTheme,
    /// What is open in front, a scene or another document, for the
    /// "<name> — Crusty Engine" in the middle.
    pub scene_name: &'a str,
    /// For File ▸ Open Recent.
    pub recent_scenes: &'a [RecentScene],
    /// What the Debug menu switches, as it is now.
    pub debug: DebugToggles,
    /// A prefab is in front, and no scene.
    pub in_prefab: bool,
    /// `(tab id, title)` for each live plugin panel (39.8 D6). Listed under
    /// View ▸ Panels after the built-ins, so a plugin's panel is reachable
    /// the same way every other panel is.
    pub plugin_panels: &'a [(String, String)],
    pub keymap: &'a Keymap,
    /// The key that hides and shows the bottom panel, when it has one.
    pub bottom_panel_key: Option<String>,
    /// The key that gives the open document the whole window, and back.
    pub full_size_key: Option<String>,
    /// The document that View ▸ Full Size is for.
    pub focused_document: Option<&'a str>,
}

/// The state of what the Debug menu switches on and off.
#[derive(Clone, Copy, Default)]
pub struct DebugToggles {
    pub collision_grid: bool,
    pub stream_around_camera: bool,
}

/// The name of the program, wherever it is written.
pub const PROGRAM: &str = "Crusty Engine";

pub fn menu_bar_panel(ui: &mut Ui, bar_rect: Rect, ctx: MenuBarCtx) -> MenuAction {
    let icons = ctx.icons;
    // Everything in the bar is under `menu`: `menu/File/Exit`.
    let action = ui.named("menu", |ui| menu_bar_body(ui, bar_rect, ctx));
    about_window(ui, icons);
    action
}

fn menu_bar_body(ui: &mut Ui, bar_rect: Rect, ctx: MenuBarCtx) -> MenuAction {
    let mut action = MenuAction::None;
    // Historical scale factor; 1.0 under the pure-crusty path (pixel-space
    // rects). Kept so the constants below stay in the same units.
    let s = 1.0_f32;

    // Per-frame build message poll.
    let build_msgs = ctx.build_dialog.poll();
    ctx.console_messages.extend(build_msgs);

    let rect = bar_rect;

    let MenuBarCtx {
        dock_state,
        edit,
        build_dialog,
        icons,
        theme,
        scene_name,
        in_prefab,
        keymap,
        ..
    } = ctx;
    let key = |action| keymap.chord_label(action).unwrap_or_default();

    let strip_bg = ui.style().palette.window;
    ui.painter().rect_filled(rect, 0.0, strip_bg);
    let title = format!("{scene_name} \u{2014} {PROGRAM}");
    let recent_scenes = ctx.recent_scenes;
    let debug = ctx.debug;

    let opts = UiOptions {
        padding: Vec2::new(4.0 * s, 0.0),
        spacing: 0.0,
    };
    ui.run_at(
        rect,
        Direction::LeftToRight,
        Id::new("crusty_menu_bar"),
        opts,
        |ui| {
            // 16px logo mark ahead of the menus.
            if let Some(&tex) = icons.get("logo") {
                let slot = ui.allocate(Vec2::new(24.0, rect.height()));
                let tint = ui.style().palette.text_secondary;
                ui.ctx_mut().paint.push(PaintCmd::Image {
                    rect: Rect::from_center_size(slot.center(), Vec2::splat(16.0)),
                    uv_min: Pos2::new(0.0, 0.0),
                    uv_max: Pos2::new(1.0, 1.0),
                    tint,
                    texture: tex,
                });
            }
            ui.menu_button("File", |ui| {
                if ui.menu_item("New Scene") {
                    action = MenuAction::NewScene(SceneTemplate::Basic);
                }
                if ui.menu_item("New Empty Scene") {
                    action = MenuAction::NewScene(SceneTemplate::Empty);
                }
                if ui.menu_item("Open Scene\u{2026}") {
                    action = MenuAction::OpenScene;
                }
                ui.submenu("Open Recent", |ui| {
                    if recent_scenes.is_empty() {
                        let _ = ui.menu_item_enabled("No scene opened yet", false);
                    }
                    ui.menu_list(recent_scenes, |ui, scene| {
                        // Two folders may each have a scene of one name.
                        ui.name_next(&scene.path);
                        if ui.menu_item(recent_label(scene)) {
                            action = MenuAction::OpenSceneFile(scene.path.clone());
                        }
                    });
                });
                ui.separator();
                let save = match in_prefab {
                    true => "Save Prefab",
                    false => "Save Scene",
                };
                if ui.menu_item_shortcut(save, key(Action::SAVE), true) {
                    action = MenuAction::SaveScene;
                }
                if ui.menu_item_enabled("Save Scene As\u{2026}", !in_prefab) {
                    action = MenuAction::SaveSceneAs;
                }
                if ui.menu_item("Save All") {
                    action = MenuAction::SaveAll;
                }
                ui.separator();
                if ui.menu_item_enabled("Cook Collision", !in_prefab) {
                    action = MenuAction::CookCollision;
                }
                ui.submenu_width("Build Game", 260.0 * s, |ui| {
                    build_game_menu(ui, build_dialog, theme);
                });
                ui.separator();
                if ui.menu_item("Exit") {
                    action = MenuAction::Exit;
                }
            });

            ui.menu_button("Edit", |ui| {
                ui.menu_group_header("History");
                // The labels name the command ("Undo Delete Player").
                ui.name_next("Undo");
                if ui.menu_item_shortcut(edit.undo_label, key(Action::UNDO), edit.undo) {
                    action = MenuAction::Undo;
                }
                ui.name_next("Redo");
                if ui.menu_item_shortcut(edit.redo_label, key(Action::REDO), edit.redo) {
                    action = MenuAction::Redo;
                }

                ui.separator();
                ui.menu_group_header("Edit");
                if ui.menu_item_shortcut("Cut", key(Action::CUT), edit.cut) {
                    action = MenuAction::Cut;
                }
                if ui.menu_item_shortcut("Copy", key(Action::COPY), edit.copy) {
                    action = MenuAction::Copy;
                }
                if ui.menu_item_shortcut("Paste", key(Action::PASTE), edit.paste) {
                    action = MenuAction::Paste;
                }
                if ui.menu_item_shortcut("Duplicate", key(Action::DUPLICATE), edit.duplicate) {
                    action = MenuAction::Duplicate;
                }
                if ui.menu_item_shortcut("Delete", key(Action::DELETE), edit.delete) {
                    action = MenuAction::Delete;
                }

                ui.separator();
                ui.menu_group_header("Configuration");
                if ui.menu_item("Editor Preferences\u{2026}") {
                    action = MenuAction::OpenEditorPreferences;
                }
                // Both rows deep-link into the settings shell rather than
                // opening a second window: the surfaces already exist
                // (Preferences ▸ Keyboard Shortcuts, Project Settings ▸
                // Plugins), and DESIGN-panels lists them as configuration
                // affordances, not as future work.
                if ui.menu_item("Keyboard Shortcuts\u{2026}") {
                    action = MenuAction::OpenKeyboardShortcuts;
                }
                if ui.menu_item("Project Settings\u{2026}") {
                    action = MenuAction::OpenProjectSettings;
                }
                if ui.menu_item("Plugins\u{2026}") {
                    action = MenuAction::OpenPlugins;
                }
            });

            ui.menu_button("View", |ui| {
                ui.menu_group_header("Panels");
                let panels = [
                    (EditorTab::Hierarchy, "Hierarchy"),
                    (EditorTab::Inspector, "Inspector"),
                    (EditorTab::AssetBrowser, "Assets"),
                    (EditorTab::Console, "Console"),
                    (EditorTab::Profiler, "Profiler"),
                    (EditorTab::GraphDetails, "Graph Details"),
                    (EditorTab::GraphVariables, "Graph Variables"),
                    (EditorTab::AnimPreview, "Anim Preview"),
                ];
                for (tab, name) in panels {
                    panel_row(ui, dock_state, tab, name);
                }
                // Plugin-contributed panels (39.8 D6), below the built-ins.
                for (tab_id, title) in ctx.plugin_panels {
                    if let Some(tab) = super::dock_crusty::parse_tab(tab_id) {
                        panel_row(ui, dock_state, tab, title);
                    }
                }

                ui.separator();
                ui.menu_group_header("Window");
                let key = ctx.bottom_panel_key.as_deref();
                let mut shown = dock_state.is_bottom_panel_showing();
                if ui.menu_check("Bottom Panel", key, &mut shown) {
                    dock_state.toggle_bottom_panel();
                }
                let key = ctx.full_size_key.as_deref();
                let mut full = dock_state.is_full_size();
                if ui.menu_check("Full Size", key, &mut full) {
                    dock_state.toggle_full_size(ctx.focused_document);
                }

                ui.separator();
                ui.menu_group_header("Layout");
                if ui.menu_item("Save Layout") {
                    action = MenuAction::SaveLayout;
                }
                if ui.menu_item("Reset Layout") {
                    action = MenuAction::ResetLayout;
                }
                if ui.menu_item("Reset All Layouts") {
                    action = MenuAction::ResetAllLayouts;
                }
            });

            ui.menu_button("Debug", |ui| {
                ui.menu_group_header("Show");
                let mut on = debug.collision_grid;
                if ui.menu_check("Collision Chunk Grid", None, &mut on) {
                    action = MenuAction::ToggleCollisionGridDraw;
                }
                let mut on = debug.stream_around_camera;
                if ui.menu_check("Stream Around Camera", None, &mut on) {
                    action = MenuAction::ToggleStreamAroundCamera;
                }
                ui.separator();
                if ui.menu_item("Rebuild All Shaders") {
                    action = MenuAction::RebuildShaders;
                }
            });

            ui.menu_button("Help", |ui| {
                if ui.menu_item("Start Screen") {
                    action = MenuAction::OpenStartScreen;
                }
                if ui.menu_item_shortcut("Component Help", key(Action::COMPONENT_HELP), true) {
                    action = MenuAction::OpenComponentHelp;
                }
                ui.separator();
                if ui.menu_item(format!("About {PROGRAM}")) {
                    ui.ctx_mut().memory.get_or_default(about_id()).bool_state = true;
                }
            });

            let menus_end = ui.cursor().x;
            let layout = layout_menu(ui, rect, menus_end, dock_state, &mut action);
            window_title(ui, rect, &title, menus_end, layout);
        },
    );

    action
}

/// What is open, in the middle of the bar. It gives way to the menus at its
/// left and to the layout's button at its right: `layout_left` is where that
/// begins.
fn window_title(ui: &mut Ui, bar: Rect, title: &str, menus_end: f32, layout_left: f32) {
    const GAP: f32 = 16.0;
    let style = ui.style();
    let size = style.fonts.body;
    let room = layout_left - menus_end - 2.0 * GAP;
    if room < 60.0 {
        return;
    }
    let shown = ui.painter().elide(title, size, room, Elide::End);
    let width = ui.painter().measure_text(&shown, size, None).x;
    // In the middle of the window while there is room for that.
    let x = (bar.center().x - width * 0.5)
        .min(layout_left - GAP - width)
        .max(menus_end + GAP);
    let at = Pos2::new(x.round(), bar.center().y - size * 1.25 * 0.5);
    let color = style.palette.text_secondary;
    ui.painter().text(at, &shown, size, color, None);
    let rect = Rect::from_min_size(at, Vec2::new(width, size * 1.25));
    ui.name_next("title");
    let id = ui.alloc_id("window_title");
    ui.record(id, crusty_gui::ui_tree::WidgetKind::Label, title, rect);
}

/// A panel in View: ticked while it is open, and a click opens or closes it.
fn panel_row(ui: &mut Ui, dock: &mut CrustyDockLayout, tab: EditorTab, name: &str) {
    let mut open = dock.is_tab_open(&tab);
    if !ui.menu_check(name, None, &mut open) {
        return;
    }
    match open {
        true => dock.open_tab(tab),
        false => {
            dock.remove_tab(&tab);
        }
    }
}

/// The row of a scene in Open Recent: its name, and its file when the name
/// does not say it.
fn recent_label(scene: &RecentScene) -> String {
    match scene.name.is_empty() {
        true => scene.path.clone(),
        false => format!("{}  \u{2013}  {}", scene.name, scene.path),
    }
}

fn about_id() -> Id {
    Id::new("about_window")
}

/// Help ▸ About: what this program is, its version and the licences of what
/// comes with it.
fn about_window(ui: &mut Ui, icons: &HashMap<String, TextureId>) {
    if !ui
        .ctx()
        .memory
        .get(about_id())
        .is_some_and(|m| m.bool_state)
    {
        return;
    }
    let mut open = true;
    let mut close = ui.ctx().input.key_pressed(Key::Escape);
    let window = dialog_window(&format!("About {PROGRAM}"), 380.0).open(&mut open);
    window.show(ui, |ui| {
        ui.horizontal(|ui| {
            if let Some(&logo) = icons.get("logo") {
                let slot = ui.allocate(Vec2::splat(40.0));
                let tint = ui.style().palette.text;
                let rect = Rect::from_center_size(slot.center(), Vec2::splat(32.0));
                ui.painter().image(rect, logo, tint);
                ui.add_space(8.0);
            }
            ui.vertical(|ui| {
                let style = ui.style();
                Label::new(PROGRAM).size(style.fonts.title).show(ui);
                let version = format!("Version {}", env!("CARGO_PKG_VERSION"));
                ui.name_next("version");
                Label::new(version)
                    .color(style.palette.text_secondary)
                    .show(ui);
            });
        });
        SectionTitle::new("Licences").show(ui);
        for line in LICENCES {
            Label::new(line).wrap(true).show(ui);
        }
        ui.add_space(12.0);
        let bar = ButtonBar::new().right(Button::new("Close").primary());
        close |= bar.show(ui).is_some();
    });
    if close || !open {
        ui.ctx_mut().memory.get_or_default(about_id()).bool_state = false;
    }
}

/// What the editor comes with, and under which terms.
const LICENCES: [&str; 3] = [
    "IBM Plex Sans and JetBrains Mono, the fonts of the editor: SIL Open Font License 1.1.",
    "Vulkano, Rapier, hecs, cosmic-text and the other Rust libraries: MIT or Apache 2.0.",
    "The full texts are in the folder of each library.",
];

/// Body of the `File > Build Game` flyout: settings while idle, progress /
/// result while building. While a build runs the settings render read-only.
fn build_game_menu(ui: &mut Ui, build_dialog: &mut BuildDialog, theme: &EditorTheme) {
    let is_building = matches!(
        build_dialog.state,
        BuildState::Building | BuildState::Packing
    );

    form_row(ui, "Platform", |ui, _| {
        form_row_value(ui, std::env::consts::OS);
    });

    let target = &mut build_dialog.settings.target;
    form_row(ui, "Target", |ui, w| {
        if is_building {
            form_row_value(ui, target.label());
        } else {
            ComboBox::new("build_target_menu")
                .selected_text(target.label())
                .width(w)
                .show_ui(ui, |ui| {
                    for t in [
                        BuildTarget::Standalone,
                        BuildTarget::MpClient,
                        BuildTarget::MpServer,
                    ] {
                        SelectableValue::new(target, t, t.label()).show(ui);
                    }
                });
        }
    });
    let target = build_dialog.settings.target;

    // MP Server publishes the WASM module — no exe profile or output dir.
    if target != BuildTarget::MpServer {
        let profile = &mut build_dialog.settings.profile;
        form_row(ui, "Profile", |ui, w| {
            if is_building {
                form_row_value(ui, profile.label());
            } else {
                ComboBox::new("build_profile_menu")
                    .selected_text(profile.label())
                    .width(w)
                    .show_ui(ui, |ui| {
                        SelectableValue::new(profile, BuildProfile::Release, "Release").show(ui);
                        SelectableValue::new(profile, BuildProfile::Shipping, "Shipping").show(ui);
                    });
            }
        });

        let output_dir = &mut build_dialog.settings.output_dir;
        form_row(ui, "Output", |ui, w| {
            if is_building {
                form_row_value(ui, output_dir);
            } else {
                TextEdit::new(output_dir).width(w).show(ui);
            }
        });
    }

    if target != BuildTarget::Standalone {
        let server_uri = &mut build_dialog.settings.server_uri;
        form_row(ui, "Server", |ui, w| {
            if is_building {
                form_row_value(ui, server_uri);
            } else {
                TextEdit::new(server_uri).width(w).show(ui);
            }
        });

        let module = &mut build_dialog.settings.module;
        form_row(ui, "Module", |ui, w| {
            if is_building {
                form_row_value(ui, module);
            } else {
                TextEdit::new(module).width(w).show(ui);
            }
        });
    }

    ui.separator();

    match &build_dialog.state {
        BuildState::Idle => {
            let label = if target == BuildTarget::MpServer {
                "Publish"
            } else {
                "Build"
            };
            if Button::new(label).show(ui).clicked {
                build_dialog.start_build();
            }
        }
        BuildState::Building | BuildState::Packing => {
            Label::new(build_dialog.running().unwrap_or_default()).show(ui);
            Label::new("See Console for details.").show(ui);
        }
        BuildState::Success { binary_size } => {
            Label::new(format!(
                "Done! {:.1} MB",
                *binary_size as f64 / (1024.0 * 1024.0)
            ))
            .color(theme.palette.status.success)
            .show(ui);
            if Button::new("Build Again").show(ui).clicked {
                build_dialog.start_build();
            }
        }
        BuildState::Failed { error } => {
            Label::new(format!("Failed: {}", error))
                .color(theme.palette.status.error)
                .show(ui);
            if Button::new("Retry").show(ui).clicked {
                build_dialog.start_build();
            }
        }
    }
}
