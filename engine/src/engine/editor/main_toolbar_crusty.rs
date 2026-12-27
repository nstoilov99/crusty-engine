//! The strip between the menu bar and the dock: Save and Add on the left, the
//! play controls in the middle, search on the right.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, ComboBox, Popup, SelectableValue, TextEdit};

use super::asset_browser::{AssetFilter, AssetRegistry};
use super::icons::{own_colors, paint_icon};
use super::menu_bar::MenuAction;
use super::menu_bar_crusty::{build_row, build_row_value};
use super::new_entity::NewEntity;
use super::play_settings::{NetPlayMode, PlaySettings};
use super::theme::EditorTheme;
use crate::engine::assets::AssetType;
use crate::engine::ecs::resources::PlayMode;

pub const HEIGHT: f32 = 36.0;

const BUTTON_H: f32 = 26.0;
const ICON_BUTTON_W: f32 = 28.0;
const CARET_W: f32 = 20.0;
const PAD: f32 = 10.0;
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

    // ── left
    let save = slot(bar.min.x + MARGIN, labelled_width(ui, "Save"));
    save_button(ui, save, &ctx, action);
    let add = slot(save.max.x + GAP, labelled_width(ui, "Add") + PAD);
    add_menu(ui, add, &ctx, action);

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

fn save_button(ui: &mut Ui, rect: Rect, ctx: &MainToolbarCtx, action: &mut MenuAction) {
    let save = &ctx.save;
    let tooltip = match save.blocked {
        Some(reason) => format!("Save {}: {reason}", save.name),
        None => format!("Save {} (Ctrl+S)", save.name),
    };
    let button = ToolbarButton {
        icon: if save.unsaved { "save-changes" } else { "save" },
        label: "Save",
        tooltip: &tooltip,
        enabled: save.blocked.is_none(),
        ..ToolbarButton::NEW
    };
    if button.show(ui, "save", rect, ctx.icons) {
        *action = MenuAction::Save;
    }
}

fn add_menu(ui: &mut Ui, rect: Rect, ctx: &MainToolbarCtx, action: &mut MenuAction) {
    let editing = ctx.play_mode == PlayMode::Edit;
    let popup = ui.alloc_id("add_popup");
    let button = ToolbarButton {
        icon: "add",
        label: "Add",
        tooltip: if editing {
            "Add an entity to the scene"
        } else {
            "Add: stop play mode first"
        },
        enabled: editing,
        caret: true,
        lit: Popup::is_open(ui, popup),
        ..ToolbarButton::NEW
    };
    if button.show(ui, "add", rect, ctx.icons) {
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
                for prefab in prefabs {
                    let path = prefab.path.to_string_lossy().replace('\\', "/");
                    // Two folders may each have a prefab of one name.
                    ui.name_next(&path);
                    if ui.menu_item_enabled(&prefab.display_name, editing) {
                        *action = MenuAction::AddEntity(NewEntity::Prefab(path));
                    }
                }
            });
        });
    });
}

fn transport(ui: &mut Ui, slots: [Rect; 3], ctx: &MainToolbarCtx, action: &mut MenuAction) {
    let (play, pause, stop) = match ctx.play_mode {
        PlayMode::Edit => (
            ("Play", "Play (F5)", MenuAction::Play),
            ("Pause (F6): not playing", MenuAction::None),
            ("Stop (F5): not playing", MenuAction::None),
        ),
        PlayMode::Playing => (
            ("Play", "Already playing", MenuAction::None),
            ("Pause (F6)", MenuAction::Pause),
            ("Stop (F5)", MenuAction::Stop),
        ),
        PlayMode::Paused => (
            ("Resume", "Resume (F6)", MenuAction::Resume),
            ("Already paused", MenuAction::None),
            ("Stop (F5)", MenuAction::Stop),
        ),
    };
    let buttons = [
        ("play", "play", play),
        ("pause", "pause", ("", pause.0, pause.1)),
        ("stop", "stop", ("", stop.0, stop.1)),
    ];
    for ((name, icon, (label, tooltip, does)), rect) in buttons.into_iter().zip(slots) {
        let button = ToolbarButton {
            icon,
            label,
            tooltip,
            enabled: does != MenuAction::None,
            primary: name == "play",
            own_colors: true,
            ..ToolbarButton::NEW
        };
        if button.show(ui, name, rect, ctx.icons) {
            *action = does;
        }
    }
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
    let button = ToolbarButton {
        icon: "caret-down",
        tooltip: "Play settings",
        lit: Popup::is_open(ui, popup),
        ..ToolbarButton::NEW
    };
    if button.show(ui, "play settings", rect, icons) {
        Popup::toggle(ui, popup);
    }

    let locked = play_mode != PlayMode::Edit;
    // The popup's rows are under the button that opens it.
    ui.named("play settings", |ui| {
        Popup::new(popup, rect, 240.0).show(ui, |ui| {
            build_row(ui, "Mode:", |ui, w| {
                if locked {
                    build_row_value(ui, settings.mode.label());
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
                build_row(ui, label, |ui, w| {
                    if locked {
                        build_row_value(ui, value);
                    } else {
                        TextEdit::new(value).width(w).show(ui);
                    }
                });
            }
            build_row(ui, "Players:", |ui, w| {
                let count = &mut settings.player_count;
                if locked {
                    build_row_value(ui, &count.to_string());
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

/// Width of a button with an icon and `label`.
fn labelled_width(ui: &mut Ui, label: &str) -> f32 {
    let size = ui.style().fonts.body;
    PAD * 2.0 + ICON + 6.0 + ui.painter().measure_text(label, size, None).x
}

struct ToolbarButton<'a> {
    icon: &'a str,
    /// Empty for an icon alone.
    label: &'a str,
    tooltip: &'a str,
    enabled: bool,
    /// The one button of the strip with the accent fill.
    primary: bool,
    /// The icon keeps its colours instead of taking the text's.
    own_colors: bool,
    /// It opens a menu.
    caret: bool,
    /// Its menu is open.
    lit: bool,
}

impl ToolbarButton<'static> {
    const NEW: Self = Self {
        icon: "",
        label: "",
        tooltip: "",
        enabled: true,
        primary: false,
        own_colors: false,
        caret: false,
        lit: false,
    };
}

impl ToolbarButton<'_> {
    /// Draw it as the widget `name`. Returns whether it was clicked.
    fn show(
        &self,
        ui: &mut Ui,
        name: &str,
        rect: Rect,
        icons: &HashMap<String, TextureId>,
    ) -> bool {
        let style = ui.style();
        let palette = &style.palette;
        // By name: the label and the tooltip change with the mode.
        let id = ui.alloc_id(("toolbar_button", name));
        ui.name_next(name);
        let resp = ui.interact(id, rect);
        if let Some(node) = ui.record(id, WidgetKind::Button, self.label, rect) {
            node.text = self.tooltip.to_string();
            node.enabled = self.enabled;
        }

        let hovered = resp.hovered && self.enabled;
        let filled = self.primary && self.enabled;
        let fill = match (filled, hovered || self.lit) {
            (true, _) => Some(palette.accent_active),
            (false, true) => Some(palette.hover),
            (false, false) => self.primary.then_some(palette.header),
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, style.rounding.widget, fill);
        }
        if filled && hovered {
            ui.painter().rect_stroke(
                rect,
                style.rounding.widget,
                style.metrics.border,
                palette.text,
            );
        }

        let text = match (self.enabled, filled) {
            (false, _) => palette.text_disabled,
            (true, true) => palette.accent_text,
            (true, false) => palette.text,
        };
        let tint = if self.own_colors && !filled {
            own_colors(!self.enabled)
        } else {
            text
        };
        self.paint(ui, rect, icons, text, tint);
        if resp.hovered {
            show_tooltip_for(ui, rect, self.tooltip);
        }
        resp.clicked && self.enabled
    }

    fn paint(
        &self,
        ui: &mut Ui,
        rect: Rect,
        icons: &HashMap<String, TextureId>,
        text: Color,
        tint: Color,
    ) {
        let mid = rect.center();
        let icon = icons.get(self.icon).copied();
        if self.label.is_empty() {
            if let Some(icon) = icon {
                paint_icon(ui, icon, mid, ICON, tint);
            }
            return;
        }
        let size = ui.style().fonts.body;
        let label_w = ui.painter().measure_text(self.label, size, None).x;
        let caret_w = if self.caret { PAD } else { 0.0 };
        let x = mid.x - (ICON + 6.0 + label_w + caret_w) * 0.5;
        if let Some(icon) = icon {
            paint_icon(ui, icon, Pos2::new(x + ICON * 0.5, mid.y), ICON, tint);
        }
        let label_x = x + ICON + 6.0;
        let pos = Pos2::new(label_x, mid.y - size * 0.625);
        ui.painter().text(pos, self.label, size, text, None);
        if self.caret {
            let c = Pos2::new(label_x + label_w + caret_w - 1.0, mid.y);
            ui.painter().triangle(
                Pos2::new(c.x - 3.0, c.y - 1.5),
                Pos2::new(c.x + 3.0, c.y - 1.5),
                Pos2::new(c.x, c.y + 1.5),
                text,
            );
        }
    }
}
