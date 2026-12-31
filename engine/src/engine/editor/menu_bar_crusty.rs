//! Menu bar rendered with crusty-gui.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::FontFamily;
use crusty_gui::widgets::Label;

use super::build_dialog::BuildDialog;
use super::console::ConsoleLog;
use super::dock_crusty::CrustyDockLayout;
use super::keymap::{Action, Keymap};
use super::layout_menu_crusty::layout_menu;
use super::menu_bar::MenuAction;
use super::scene_template::SceneTemplate;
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
    /// Active scene name for the centered "<scene> — Crusty" identity.
    pub scene_name: &'a str,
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

pub fn menu_bar_panel(ui: &mut Ui, bar_rect: Rect, ctx: MenuBarCtx) -> MenuAction {
    // Everything in the bar is under `menu`: `menu/File/Exit`.
    ui.named("menu", |ui| menu_bar_body(ui, bar_rect, ctx))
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

    // Opaque strip + centered "<scene> — Crusty" identity (mono, tertiary),
    // per the mockup menu-bar row.
    let strip_bg = ui.style().palette.window;
    ui.painter().rect_filled(rect, 0.0, strip_bg);
    {
        let text = format!("{scene_name} \u{2014} Crusty");
        let size = 11.0;
        let tw = ui
            .painter()
            .measure_text_family(&text, size, None, FontFamily::Mono)
            .x;
        let color = ui.style().palette.text_disabled;
        ui.painter().text_family(
            Pos2::new(
                rect.center().x - tw * 0.5,
                rect.center().y - size * 1.25 * 0.5,
            ),
            &text,
            size,
            color,
            None,
            FontFamily::Mono,
        );
    }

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
                ui.separator();
                let save = match in_prefab {
                    true => "Save Prefab",
                    false => "Save Scene",
                };
                if ui.menu_item_shortcut(save, key(Action::SAVE), true) {
                    action = MenuAction::SaveScene;
                }
                if ui.menu_item("Save All") {
                    action = MenuAction::SaveAll;
                }
                if ui.menu_item_enabled("Cook Collision", !in_prefab) {
                    action = MenuAction::CookCollision;
                }
                ui.separator();
                if ui.menu_item("Build Game\u{2026}") {
                    build_dialog.open = true;
                }
                ui.separator();
                if ui.menu_item("Exit") {
                    action = MenuAction::Exit;
                }
            });

            ui.menu_button_width("Edit", 250.0, |ui| {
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
                // Ships disabled until the undo-history browser lands (post-M10).
                let _ = ui.menu_item_enabled("Undo History\u{2026}", false);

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
                Label::new("Panels").show(ui);
                ui.separator();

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
                for (tab, name) in &panels {
                    if ui.menu_item(format!(" {}", name)) {
                        dock_state.open_tab(tab.clone());
                    }
                }

                let key = ctx.bottom_panel_key.as_deref().unwrap_or_default();
                let row = match dock_state.is_bottom_panel_showing() {
                    true => " Hide Bottom Panel",
                    false => " Show Bottom Panel",
                };
                if ui.menu_item_shortcut(row, key, true) {
                    dock_state.toggle_bottom_panel();
                }
                let key = ctx.full_size_key.as_deref().unwrap_or_default();
                let row = match dock_state.is_full_size() {
                    true => " Leave Full Size",
                    false => " Full Size",
                };
                if ui.menu_item_shortcut(row, key, true) {
                    dock_state.toggle_full_size(ctx.focused_document);
                }

                // Plugin-contributed panels (39.8 D6), below the built-ins.
                if !ctx.plugin_panels.is_empty() {
                    ui.separator();
                    for (tab_id, title) in ctx.plugin_panels {
                        let Some(tab) = super::dock_crusty::parse_tab(tab_id) else {
                            continue;
                        };
                        if ui.menu_item(format!(" {}", title)) {
                            dock_state.open_tab(tab);
                        }
                    }
                }

                ui.separator();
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
                if ui.menu_item("Rebuild All Shaders") {
                    action = MenuAction::RebuildShaders;
                }
                ui.separator();
                if ui.menu_item("Collision Chunk Grid") {
                    action = MenuAction::ToggleCollisionGridDraw;
                }
                if ui.menu_item("Stream Around Camera") {
                    action = MenuAction::ToggleStreamAroundCamera;
                }
            });

            ui.menu_button("Help", |ui| {
                if ui.menu_item("Start Screen") {
                    action = MenuAction::OpenStartScreen;
                }
                if ui.menu_item_shortcut("Component Help", key(Action::COMPONENT_HELP), true) {
                    action = MenuAction::OpenComponentHelp;
                }
                let _ = ui.menu_item("About");
                ui.separator();
                let dim = ui.style().palette.text_secondary;
                Label::new("Rust Game Engine").color(dim).show(ui);
            });

            let menus_end = ui.cursor().x;
            layout_menu(ui, rect, menus_end, dock_state, &mut action);
        },
    );

    action
}
