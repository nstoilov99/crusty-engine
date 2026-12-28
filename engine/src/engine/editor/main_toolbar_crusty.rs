//! The strip between the menu bar and the dock: Save and Add on the left, the
//! play controls in the middle, search on the right.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    Button, ComboBox, Popup, ScrollArea, SelectableValue, TextEdit, MENU_ROW_H,
};

use super::asset_browser::{AssetFilter, AssetRegistry};
use super::form_row_crusty::{form_row, form_row_value};
use super::icons::{own_colors, paint_icon};
use super::menu_bar::MenuAction;
use super::new_entity::NewEntity;
use super::play_settings::{NetPlayMode, PlaySettings};
use super::theme::EditorTheme;
use crate::engine::assets::AssetType;
use crate::engine::ecs::resources::PlayMode;

pub const HEIGHT: f32 = 36.0;

const BUTTON_H: f32 = 26.0;
const ICON_BUTTON_W: f32 = 28.0;
const CARET_W: f32 = 20.0;
/// Edge of the search field's icon.
const ICON: f32 = 16.0;
const GAP: f32 = 4.0;
const MARGIN: f32 = 8.0;
const SEARCH_W: f32 = 260.0;
/// Room for "Resume", so that Pause and Stop stay in place.
const PLAY_W: f32 = 92.0;

pub struct MainToolbarCtx<'a> {
    pub play_mode: PlayMode,
    pub icons: &'a HashMap<String, TextureId>,
    pub theme: &'a EditorTheme,
    pub play_settings: &'a mut PlaySettings,
    /// The project's gameplay systems are not running because their plugin
    /// did not build (39.8 D7 cascade). Shows a hint beside the play controls.
    pub gameplay_disabled: bool,
    pub save: SaveTarget<'a>,
    /// The project's assets, for the prefabs of the Add menu.
    pub assets: &'a AssetRegistry,
}

/// What Ctrl+S and the Save button write now.
pub struct SaveTarget<'a> {
    pub name: &'a str,
    pub unsaved: bool,
    /// Why it can not be saved now.
    pub blocked: Option<&'a str>,
}

pub fn main_toolbar(ui: &mut Ui, rect: Rect, ctx: MainToolbarCtx) -> MenuAction {
    let mut action = MenuAction::None;
    let style = ui.style();
    ui.painter().rect_filled(rect, 0.0, style.palette.window);
    ui.painter().line_segment(
        Pos2::new(rect.min.x, rect.max.y),
        rect.max,
        style.metrics.border,
        style.palette.stroke,
    );
    let opts = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let id = Id::new("main_toolbar");
    ui.run_at(rect, Direction::LeftToRight, id, opts, |ui| {
        ui.named("toolbar", |ui| toolbar_body(ui, rect, ctx, &mut action));
    });
    action
}

fn toolbar_body(ui: &mut Ui, bar: Rect, ctx: MainToolbarCtx, action: &mut MenuAction) {
    let top = bar.center().y - BUTTON_H * 0.5;
    let slot = |x: f32, w: f32| Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, BUTTON_H));

    // ── left. Save and Add are as wide as their label.
    let save = save_button(ui, Pos2::new(bar.min.x + MARGIN, top), &ctx, action);
    let add = add_menu(ui, Pos2::new(save.max.x + GAP, top), &ctx, action);

    // ── middle. In a narrow window it gives way to the left group.
    let transport_w = PLAY_W + CARET_W + 2.0 * (GAP + ICON_BUTTON_W);
    let x = (bar.center().x - transport_w * 0.5).max(add.max.x + MARGIN);
    let play = slot(x, PLAY_W);
    let options = slot(play.max.x, CARET_W);
    let pause = slot(options.max.x + GAP, ICON_BUTTON_W);
    let stop = slot(pause.max.x + GAP, ICON_BUTTON_W);
    transport(ui, [play, pause, stop], &ctx, action);
    let MainToolbarCtx {
        play_mode,
        icons,
        theme,
        play_settings,
        gameplay_disabled,
        ..
    } = ctx;
    play_options(ui, options, play_mode, icons, play_settings);

    // ── right
    let left = (bar.max.x - MARGIN - SEARCH_W).max(stop.max.x + MARGIN);
    let search = slot(left, bar.max.x - MARGIN - left);
    if search.width() > ICON_BUTTON_W && search_field(ui, search, icons) {
        *action = MenuAction::OpenCommandPalette;
    }

    // A hint, not a modal, and driven by the *active* runtime plugin set:
    // before a restart, gameplay may still be live even though the manifest
    // already says otherwise.
    let room = search.min.x - stop.max.x - 2.0 * MARGIN;
    if gameplay_disabled && room > ICON_BUTTON_W {
        let size = ui.style().fonts.small;
        let text = "Gameplay disabled by plugin configuration";
        let shown = ui
            .painter()
            .elide(text, size, room, crusty_gui::text::Elide::End);
        ui.painter().text(
            Pos2::new(stop.max.x + MARGIN, bar.center().y - size * 0.625),
            &shown,
            size,
            theme.palette.status.warning,
            None,
        );
    }
}

/// Returns the rect it took.
fn save_button(ui: &mut Ui, min: Pos2, ctx: &MainToolbarCtx, action: &mut MenuAction) -> Rect {
    let save = &ctx.save;
    let tooltip = match save.blocked {
        Some(reason) => format!("Save {}: {reason}", save.name),
        None => format!("Save {} (Ctrl+S)", save.name),
    };
    let icon = if save.unsaved { "save-changes" } else { "save" };
    let button = toolbar_button(ctx.icons.get(icon), "Save")
        .ghost()
        .enabled(save.blocked.is_none())
        .tooltip(tooltip);
    let rect = fit(ui, &button, min);
    ui.name_next("save");
    if button.at(rect).show(ui).clicked {
        *action = MenuAction::Save;
    }
    rect
}

/// Returns the rect its button took.
fn add_menu(ui: &mut Ui, min: Pos2, ctx: &MainToolbarCtx, action: &mut MenuAction) -> Rect {
    let editing = ctx.play_mode == PlayMode::Edit;
    let popup = ui.alloc_id("add_popup");
    let button = toolbar_button(ctx.icons.get("add"), "Add")
        .ghost()
        .caret()
        .enabled(editing)
        .tooltip(if editing {
            "Add an entity to the scene"
        } else {
            "Add: stop play mode first"
        });
    let rect = fit(ui, &button, min);
    ui.name_next("add");
    if button.at(rect).show(ui).clicked {
        Popup::toggle(ui, popup);
    }
    ui.named("add", |ui| {
        Popup::new(popup, rect, 200.0).show(ui, |ui| {
            for entity in NewEntity::BUILT_IN {
                if ui.menu_item_enabled(entity.label(), editing) {
                    *action = MenuAction::AddEntity(entity);
                }
            }
            ui.separator();
            ui.submenu("Prefab", |ui| {
                let filter = AssetFilter {
                    asset_types: Some(vec![AssetType::Prefab]),
                    sort_ascending: true,
                    ..Default::default()
                };
                let prefabs = ctx.assets.query(&filter);
                if prefabs.is_empty() {
                    let _ = ui.menu_item_enabled("No prefabs in this project", false);
                }
                // More rows than fit under the flyout's top edge scroll.
                let room = ui.ctx().screen_rect().max.y - ui.cursor().y - 2.0 * MARGIN;
                let rows = prefabs.len() as f32 * (MENU_ROW_H + 2.0);
                let mut list = |ui: &mut Ui| {
                    for prefab in &prefabs {
                        let path = prefab.path.to_string_lossy().replace('\\', "/");
                        // Two folders may each have a prefab of one name.
                        ui.name_next(&path);
                        if ui.menu_item_enabled(&prefab.display_name, editing) {
                            *action = MenuAction::AddEntity(NewEntity::Prefab(path));
                        }
                    }
                };
                if rows > room {
                    ScrollArea::new(room.max(MENU_ROW_H))
                        .auto_shrink(false)
                        .inset(0.0)
                        .spacing(2.0)
                        .show(ui, list);
                } else {
                    list(ui);
                }
            });
        });
    });
    rect
}

fn transport(ui: &mut Ui, slots: [Rect; 3], ctx: &MainToolbarCtx, action: &mut MenuAction) {
    let [play, pause, stop] = slots;
    let mode = ctx.play_mode;
    let mut show = |ui: &mut Ui, name: &str, button: Button, enabled: bool, does: MenuAction| {
        ui.name_next(name);
        if button.enabled(enabled).show(ui).clicked {
            *action = does;
        }
    };

    let (label, tooltip, does) = match mode {
        PlayMode::Edit => ("Play", "Play (F5)", MenuAction::Play),
        PlayMode::Playing => ("Play", "Already playing", MenuAction::None),
        PlayMode::Paused => ("Resume", "Resume (F6)", MenuAction::Resume),
    };
    let enabled = mode != PlayMode::Playing;
    let mut button = toolbar_button(ctx.icons.get("play"), label)
        .at(play)
        .primary()
        .tooltip(tooltip);
    // Enabled, the icon takes the label's colour on the accent fill, which is
    // what Button does by default. Disabled, it goes grey like Pause and Stop.
    if !enabled {
        button = button.icon_tint(own_colors(true));
    }
    show(ui, "play", button, enabled, does);

    let enabled = mode == PlayMode::Playing;
    let button = toolbar_button(ctx.icons.get("pause"), "")
        .at(pause)
        .ghost()
        .icon_tint(own_colors(!enabled))
        .tooltip(match mode {
            PlayMode::Edit => "Pause (F6): not playing",
            PlayMode::Playing => "Pause (F6)",
            PlayMode::Paused => "Already paused",
        });
    show(ui, "pause", button, enabled, MenuAction::Pause);

    let enabled = mode != PlayMode::Edit;
    let button = toolbar_button(ctx.icons.get("stop"), "")
        .at(stop)
        .ghost()
        .icon_tint(own_colors(!enabled))
        .tooltip(match mode {
            PlayMode::Edit => "Stop (F5): not playing",
            PlayMode::Playing | PlayMode::Paused => "Stop (F5)",
        });
    show(ui, "stop", button, enabled, MenuAction::Stop);
}

/// The caret beside Play and its popup, the net-play settings (M9.6). They can
/// be changed in edit mode only; while playing the values are read-only.
fn play_options(
    ui: &mut Ui,
    rect: Rect,
    play_mode: PlayMode,
    icons: &HashMap<String, TextureId>,
    settings: &mut PlaySettings,
) {
    let popup = ui.alloc_id("play_settings_popup");
    ui.name_next("play settings");
    let button = toolbar_button(icons.get("caret-down"), "")
        .at(rect)
        .ghost()
        .tooltip("Play settings");
    if button.show(ui).clicked {
        Popup::toggle(ui, popup);
    }

    let locked = play_mode != PlayMode::Edit;
    // The popup's rows are under the button that opens it.
    ui.named("play settings", |ui| {
        Popup::new(popup, rect, 240.0).show(ui, |ui| {
            form_row(ui, "Mode:", |ui, w| {
                if locked {
                    form_row_value(ui, settings.mode.label());
                    return;
                }
                ComboBox::new("play_mode_combo")
                    .selected_text(settings.mode.label())
                    .width(w)
                    .show_ui(ui, |ui| {
                        for m in [
                            NetPlayMode::Standalone,
                            NetPlayMode::Client,
                            NetPlayMode::ListenServer,
                        ] {
                            SelectableValue::new(&mut settings.mode, m, m.label()).show(ui);
                        }
                    });
            });
            if settings.mode == NetPlayMode::Standalone {
                return;
            }
            for (label, value) in [
                ("Host:", &mut settings.host),
                ("Module:", &mut settings.module),
            ] {
                form_row(ui, label, |ui, w| {
                    if locked {
                        form_row_value(ui, value);
                    } else {
                        TextEdit::new(value).width(w).show(ui);
                    }
                });
            }
            form_row(ui, "Players:", |ui, w| {
                let count = &mut settings.player_count;
                if locked {
                    form_row_value(ui, &count.to_string());
                    return;
                }
                ComboBox::new("play_players_combo")
                    .selected_text(count.to_string())
                    .width(w)
                    .show_ui(ui, |ui| {
                        for n in 1..=4u8 {
                            SelectableValue::new(count, n, n.to_string()).show(ui);
                        }
                    });
            });
        });
    });
}

/// Looks like a text field and opens the command palette, which has the real
/// one. Returns whether it was clicked.
fn search_field(ui: &mut Ui, rect: Rect, icons: &HashMap<String, TextureId>) -> bool {
    let style = ui.style();
    let id = ui.alloc_id("search");
    ui.name_next("search");
    let resp = ui.interact(id, rect);
    ui.record(id, WidgetKind::Button, "Search commands", rect);

    let border = if resp.hovered {
        style.palette.stroke_strong
    } else {
        style.palette.stroke
    };
    ui.painter()
        .rect_filled(rect, style.rounding.widget, style.palette.input);
    ui.painter()
        .rect_stroke(rect, style.rounding.widget, style.metrics.border, border);

    let dim = style.palette.text_secondary;
    let mid = rect.center().y;
    if let Some(&icon) = icons.get("search") {
        let center = Pos2::new(rect.min.x + MARGIN + ICON * 0.5, mid);
        paint_icon(ui, icon, center, ICON, dim);
    }
    let text_x = rect.min.x + MARGIN + ICON + 6.0;
    let (label, keys) = ("Search commands", "Ctrl+Shift+P");
    let (body, small) = (style.fonts.body, style.fonts.small);
    let label_w = ui.painter().measure_text(label, body, None).x;
    let keys_w = ui
        .painter()
        .measure_text_family(keys, small, None, FontFamily::Mono)
        .x;
    let keys_x = rect.max.x - MARGIN - keys_w;
    if text_x + label_w <= rect.max.x - MARGIN {
        let pos = Pos2::new(text_x, mid - body * 0.625);
        ui.painter().text(pos, label, body, dim, None);
    }
    if text_x + label_w + MARGIN <= keys_x {
        let pos = Pos2::new(keys_x, mid - small * 0.625);
        ui.painter()
            .text_family(pos, keys, small, dim, None, FontFamily::Mono);
    }
    resp.clicked
}

/// A button of the strip. It leaves the keyboard alone: after a click on Save,
/// Ctrl+Z must still undo.
fn toolbar_button(icon: Option<&TextureId>, label: &str) -> Button {
    Button::new(label).icon(icon.copied()).takes_focus(false)
}

/// The rect for `button` at `min`: as wide as the button wants, as high as
/// the strip's row.
fn fit(ui: &mut Ui, button: &Button, min: Pos2) -> Rect {
    Rect::from_min_size(min, Vec2::new(button.desired_size(ui).x, BUTTON_H))
}
