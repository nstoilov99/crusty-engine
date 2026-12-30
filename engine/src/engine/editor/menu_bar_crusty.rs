//! Menu bar rendered with crusty-gui.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::FontFamily;
use crusty_gui::widgets::{Button, ComboBox, Label, SelectableValue, TextEdit};

use super::build_dialog::{BuildDialog, BuildProfile, BuildState, BuildTarget};
use super::console::ConsoleLog;
use super::dock_crusty::CrustyDockLayout;
use super::form_row_crusty::{form_row, form_row_value};
use super::keymap::{Action, Keymap};
use super::layout_menu_crusty::layout_menu;
use super::menu_bar::MenuAction;
use super::scene_template::SceneTemplate;
use super::theme::EditorTheme;
use super::{CommandHistory, EditorTab};
use crate::engine::ecs::resources::PlayMode;

/// Overrides the Edit menu's history + clipboard state when a document editor
/// (e.g. a graph tab) owns the active edit target instead of the scene
/// (Task 40 P5). When `Some`, Undo/Redo labels and the Cut/Copy/Paste/Delete
/// enablement read from here; the actions still flow through `MenuAction` and
/// are routed to the focused editor by the host.
#[derive(Clone)]
pub struct EditMenuOverride {
    pub undo_label: String,
    pub can_undo: bool,
    pub redo_label: String,
    pub can_redo: bool,
    /// Node selection — gates Cut/Copy/Duplicate (clipboard is node-only).
    pub has_selection: bool,
    /// Anything deletable is selected (nodes *or* a comment/group) — gates
    /// Delete, which handles annotations too.
    pub has_deletable: bool,
    pub has_clipboard: bool,
}

pub struct MenuBarCtx<'a> {
    pub dock_state: &'a mut CrustyDockLayout,
    pub command_history: &'a CommandHistory,
    /// Active document-editor edit target (graph tab), when one has focus.
    pub edit_override: Option<EditMenuOverride>,
    pub play_mode: PlayMode,
    pub build_dialog: &'a mut BuildDialog,
    pub console_messages: &'a mut ConsoleLog,
    pub icons: &'a HashMap<String, TextureId>,
    pub theme: &'a EditorTheme,
    pub has_selection: bool,
    pub has_clipboard: bool,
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
        command_history,
        edit_override,
        play_mode,
        build_dialog,
        icons,
        theme,
        has_selection,
        has_clipboard,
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
                ui.submenu_width("Build Game", 260.0 * s, |ui| {
                    build_game_menu(ui, build_dialog, theme);
                });
                ui.separator();
                if ui.menu_item("Exit") {
                    action = MenuAction::Exit;
                }
            });

            let is_edit_mode = play_mode == PlayMode::Edit;
            ui.menu_button_width("Edit", 250.0, |ui| {
                // A focused document editor (graph tab) supplies its own
                // history + clipboard state; otherwise use the scene's.
                let (undo_desc, can_undo, redo_desc, can_redo, sel, del, clip) =
                    match &edit_override {
                        Some(o) => (
                            Some(o.undo_label.clone()),
                            o.can_undo,
                            Some(o.redo_label.clone()),
                            o.can_redo,
                            o.has_selection,
                            o.has_deletable,
                            o.has_clipboard,
                        ),
                        None => (
                            command_history
                                .undo_description()
                                .map(|d| format!("Undo {d}")),
                            is_edit_mode && command_history.can_undo(),
                            command_history
                                .redo_description()
                                .map(|d| format!("Redo {d}")),
                            is_edit_mode && command_history.can_redo(),
                            is_edit_mode && has_selection,
                            is_edit_mode && has_selection,
                            is_edit_mode && has_clipboard,
                        ),
                    };
                ui.menu_group_header("History");
                // The labels name the command ("Undo Delete Player").
                let undo_label = undo_desc.unwrap_or_else(|| "Undo".to_string());
                ui.name_next("Undo");
                if ui.menu_item_shortcut(undo_label, key(Action::UNDO), can_undo) {
                    action = MenuAction::Undo;
                }
                let redo_label = redo_desc.unwrap_or_else(|| "Redo".to_string());
                ui.name_next("Redo");
                if ui.menu_item_shortcut(redo_label, key(Action::REDO), can_redo) {
                    action = MenuAction::Redo;
                }
                // Ships disabled until the undo-history browser lands (post-M10).
                let _ = ui.menu_item_enabled("Undo History\u{2026}", false);

                ui.separator();
                ui.menu_group_header("Edit");
                if ui.menu_item_shortcut("Cut", key(Action::CUT), sel) {
                    action = MenuAction::Cut;
                }
                if ui.menu_item_shortcut("Copy", key(Action::COPY), sel) {
                    action = MenuAction::Copy;
                }
                if ui.menu_item_shortcut("Paste", key(Action::PASTE), clip) {
                    action = MenuAction::Paste;
                }
                if ui.menu_item_shortcut("Duplicate", key(Action::DUPLICATE), sel) {
                    action = MenuAction::Duplicate;
                }
                if ui.menu_item_shortcut("Delete", key(Action::DELETE), del) {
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
                #[cfg(feature = "editor-debug")]
                {
                    ui.separator();
                    if ui.menu_item("Widget Showcase") {
                        action = MenuAction::ToggleShowcase;
                    }
                }
            });

            ui.menu_button("Help", |ui| {
                if ui.menu_item("Start Screen") {
                    action = MenuAction::OpenStartScreen;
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

/// Body of the `File > Build Game` flyout: settings while idle, progress /
/// result while building. While a build runs the settings render read-only.
fn build_game_menu(ui: &mut Ui, build_dialog: &mut BuildDialog, theme: &EditorTheme) {
    let is_building = matches!(
        build_dialog.state,
        BuildState::Building | BuildState::Packing
    );

    form_row(ui, "Platform:", |ui, _| {
        form_row_value(ui, std::env::consts::OS);
    });

    let target = &mut build_dialog.settings.target;
    form_row(ui, "Target:", |ui, w| {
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
        form_row(ui, "Profile:", |ui, w| {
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
        form_row(ui, "Output:", |ui, w| {
            if is_building {
                form_row_value(ui, output_dir);
            } else {
                TextEdit::new(output_dir).width(w).show(ui);
            }
        });
    }

    if target != BuildTarget::Standalone {
        let server_uri = &mut build_dialog.settings.server_uri;
        form_row(ui, "Server:", |ui, w| {
            if is_building {
                form_row_value(ui, server_uri);
            } else {
                TextEdit::new(server_uri).width(w).show(ui);
            }
        });

        let module = &mut build_dialog.settings.module;
        form_row(ui, "Module:", |ui, w| {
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
