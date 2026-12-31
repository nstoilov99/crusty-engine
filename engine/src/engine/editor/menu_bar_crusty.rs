//! Menu bar rendered with crusty-gui.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::Elide;
use crusty_gui::widgets::{Button, ButtonBar, Label, SectionTitle};

use super::build_dialog::BuildDialog;
use super::console::ConsoleLog;
use super::dialogs_crusty::dialog_window;
use super::dock_crusty::CrustyDockLayout;
use super::keymap::{Action, Keymap};
use super::layout_menu_crusty::layout_menu;
use super::menu_bar::MenuAction;
use super::recent_scenes::RecentScene;
use super::scene_template::SceneTemplate;
use super::EditorTab;

/// What the Edit menu offers now, for whatever owns it: the scene, or a document such as a
/// graph. The host decides, by the same rules as for the command palette.
#[derive(Default)]
pub struct EditMenu {
    /// They name what they undo and redo.
    pub undo_label: String,
    pub redo_label: String,
    /// Why each would do nothing now, which its row says: `None` where it works.
    pub undo: Option<&'static str>,
    pub redo: Option<&'static str>,
    pub cut: Option<&'static str>,
    pub copy: Option<&'static str>,
    pub paste: Option<&'static str>,
    pub duplicate: Option<&'static str>,
    pub delete: Option<&'static str>,
    pub rename: Option<&'static str>,
    /// A scene has the keys: these two are about its entities.
    pub select_all: Option<&'static str>,
    pub find_entity: Option<&'static str>,
}

pub struct MenuBarCtx<'a> {
    pub dock_state: &'a mut CrustyDockLayout,
    pub edit: EditMenu,
    pub build_dialog: &'a mut BuildDialog,
    pub console_messages: &'a mut ConsoleLog,
    pub icons: &'a HashMap<String, TextureId>,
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
    /// What Ctrl+S saves now: "Save Scene", "Save Prefab", or "Save" for
    /// another document in front.
    pub save_name: &'static str,
    /// A graph is in front: View offers its panels.
    pub graph_in_front: bool,
}

/// The state of what the Debug menu switches on and off.
#[derive(Clone, Copy, Default)]
pub struct DebugToggles {
    pub collision_grid: bool,
}

/// The name of the program, wherever it is written.
pub const PROGRAM: &str = "Crusty Engine";

pub fn menu_bar_panel(ui: &mut Ui, bar_rect: Rect, ctx: MenuBarCtx) -> MenuAction {
    let icons = ctx.icons;
    // Everything in the bar is under `menu`: `menu/File/Exit`.
    // One stop for Tab: Left and Right go through the menus.
    let action = ui.named("menu", |ui| {
        ui.tab_group("menu bar", |ui| menu_bar_body(ui, bar_rect, ctx))
    });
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
                // It says which of the two it makes; scripts know it as before.
                ui.name_next("New Scene");
                if ui.menu_item_shortcut("New Basic Scene", key(Action::NEW_SCENE), true) {
                    action = MenuAction::NewScene(SceneTemplate::Basic);
                }
                if ui.menu_item("New Empty Scene") {
                    action = MenuAction::NewScene(SceneTemplate::Empty);
                }
                if ui.menu_item_shortcut("Open Scene\u{2026}", key(Action::OPEN_SCENE), true) {
                    action = MenuAction::OpenScene;
                }
                ui.submenu("Open Recent", |ui| {
                    if recent_scenes.is_empty() {
                        let _ = ui.menu_item_enabled("No recent scenes", false);
                    }
                    ui.menu_list(recent_scenes, |ui, scene| {
                        // Two folders may each have a scene of one name: the
                        // file is beside it, quiet, where the keys of other rows are.
                        ui.name_next(&scene.path);
                        let (name, file) = recent_row(scene);
                        if ui.menu_item_shortcut(name, file, true) {
                            action = MenuAction::OpenSceneFile(scene.path.clone());
                        }
                    });
                    if !recent_scenes.is_empty() {
                        ui.separator();
                        if ui.menu_item("Clear Recent") {
                            action = MenuAction::ClearRecentScenes;
                        }
                    }
                });
                ui.separator();
                // What the key saves: the document in front, else the scene.
                if ui.menu_item_shortcut(ctx.save_name, key(Action::SAVE), true) {
                    action = MenuAction::Save;
                }
                let save_as = key(Action::SAVE_SCENE_AS);
                let not_prefab = in_prefab.then_some("Not for a prefab");
                if ui.menu_item_blocked("Save Scene As\u{2026}", Some(&save_as), not_prefab) {
                    action = MenuAction::SaveSceneAs;
                }
                if ui.menu_item("Save All") {
                    action = MenuAction::SaveAll;
                }
                ui.separator();
                if ui.menu_item_blocked("Cook Collision", None, not_prefab) {
                    action = MenuAction::CookCollision;
                }
                ui.separator();
                if ui.menu_item("Build Game\u{2026}") {
                    build_dialog.open = true;
                }
                ui.separator();
                // New, open and recent in one window: it belongs with them.
                if ui.menu_item("Start Screen") {
                    action = MenuAction::OpenStartScreen;
                }
                if ui.menu_item("Exit") {
                    action = MenuAction::Exit;
                }
            });

            ui.menu_button("Edit", |ui| {
                // The labels name the command ("Undo Delete Player").
                ui.name_next("Undo");
                if ui.menu_item_blocked(edit.undo_label, Some(&key(Action::UNDO)), edit.undo) {
                    action = MenuAction::Undo;
                }
                ui.name_next("Redo");
                if ui.menu_item_blocked(edit.redo_label, Some(&key(Action::REDO)), edit.redo) {
                    action = MenuAction::Redo;
                }

                ui.separator();
                if ui.menu_item_blocked("Cut", Some(&key(Action::CUT)), edit.cut) {
                    action = MenuAction::Cut;
                }
                if ui.menu_item_blocked("Copy", Some(&key(Action::COPY)), edit.copy) {
                    action = MenuAction::Copy;
                }
                if ui.menu_item_blocked("Paste", Some(&key(Action::PASTE)), edit.paste) {
                    action = MenuAction::Paste;
                }
                let duplicate = key(Action::DUPLICATE);
                if ui.menu_item_blocked("Duplicate", Some(&duplicate), edit.duplicate) {
                    action = MenuAction::Duplicate;
                }
                let rename = key(Action::RENAME_OBJECT);
                if ui.menu_item_blocked("Rename", Some(&rename), edit.rename) {
                    action = MenuAction::Rename;
                }
                // What destroys is the last of its block, after a line.
                ui.separator();
                if ui.menu_item_blocked("Delete", Some(&key(Action::DELETE)), edit.delete) {
                    action = MenuAction::Delete;
                }

                ui.separator();
                let select_all = key(Action::SELECT_ALL);
                if ui.menu_item_blocked("Select All", Some(&select_all), edit.select_all) {
                    action = MenuAction::SelectAll;
                }
                if ui.menu_item_blocked("Find Entity\u{2026}", None, edit.find_entity) {
                    action = MenuAction::FindEntity;
                }

                ui.separator();
                let preferences = key(Action::PREFERENCES);
                if ui.menu_item_shortcut("Editor Preferences\u{2026}", preferences, true) {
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
                let panels = [
                    (EditorTab::Hierarchy, "Hierarchy"),
                    (EditorTab::Inspector, "Inspector"),
                    (EditorTab::AssetBrowser, "Assets"),
                    (EditorTab::Console, "Console"),
                    (EditorTab::Profiler, "Profiler"),
                ];
                for (tab, name) in panels {
                    panel_row(ui, dock_state, tab, name);
                }
                // Those of a graph, while one is in front or they are open.
                let of_graph = [
                    (EditorTab::GraphDetails, "Graph Details"),
                    (EditorTab::GraphVariables, "Graph Variables"),
                    (EditorTab::AnimPreview, "Anim Preview"),
                ];
                for (tab, name) in of_graph {
                    if ctx.graph_in_front || dock_state.is_tab_open(&tab) {
                        panel_row(ui, dock_state, tab, name);
                    }
                }
                // Plugin-contributed panels (39.8 D6), below the built-ins.
                for (tab_id, title) in ctx.plugin_panels {
                    if let Some(tab) = super::dock_crusty::parse_tab(tab_id) {
                        panel_row(ui, dock_state, tab, title);
                    }
                }

                ui.separator();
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

                // The same three, in the same words, as in the layout's menu.
                ui.separator();
                if ui.menu_item("Save Layout As\u{2026}") {
                    action = MenuAction::SaveLayoutAs;
                }
                if ui.menu_item("Reset This Layout") {
                    action = MenuAction::ResetLayout;
                }
                if ui.menu_item("Reset All Layouts") {
                    action = MenuAction::ResetAllLayouts;
                }
            });

            ui.menu_button("Debug", |ui| {
                let mut on = debug.collision_grid;
                if ui.menu_check("Collision Chunk Grid", None, &mut on) {
                    action = MenuAction::ToggleCollisionGridDraw;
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
                if ui.menu_item("Keyboard Shortcuts\u{2026}") {
                    action = MenuAction::OpenKeyboardShortcuts;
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

/// The row of a scene in Open Recent: its name, and beside it its file. One
/// from before names were kept has the file alone.
fn recent_row(scene: &RecentScene) -> (&str, &str) {
    match scene.name.is_empty() {
        true => (&scene.path, ""),
        false => (&scene.name, &scene.path),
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
