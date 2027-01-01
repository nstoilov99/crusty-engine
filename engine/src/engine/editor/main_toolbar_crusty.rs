//! What stands beside the menus in the top row: the play controls in the middle
//! of the window, the search before the layout's button.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{Button, Label, Popup, ReadSlot, TextEdit};

use super::form_row_crusty::form_row;
use super::icons::{own_colors, paint_icon};
use super::menu_bar::MenuAction;
use super::play_mode::PlayView;
use super::play_settings::{NetPlayMode, PlaySettings};
use super::theme::EditorTheme;
use super::widgets::{bar_button, SegmentedControl};
use crate::engine::ecs::resources::PlayMode;

const BUTTON_H: f32 = 26.0;
const ICON_BUTTON_W: f32 = 28.0;
/// The arrow of the play settings: as wide as it is high, to be hit.
const CARET_W: f32 = 26.0;
/// Edge of the search field's icon.
const ICON: f32 = 16.0;
const MARGIN: f32 = 8.0;
const SEARCH_W: f32 = 310.0;
/// A search narrower than this is only its icon.
const SEARCH_MIN_W: f32 = 80.0;
/// A play control: an icon alone, so wider than high to be easy to hit.
const PLAY_W: f32 = 32.0;
/// The popup of the play settings: with the fields of a server, and with the
/// three ways to play alone.
const PLAY_SETTINGS_W: f32 = 260.0;
const PLAY_MODES_W: f32 = 190.0;
/// The four numbers of Players, beside each other.
const PLAYERS_W: f32 = 120.0;

pub struct MainToolbarCtx<'a> {
    pub play: PlayView,
    /// A prefab is open, which cannot be played.
    pub in_prefab: bool,
    pub icons: &'a HashMap<String, TextureId>,
    pub theme: &'a EditorTheme,
    pub play_settings: &'a mut PlaySettings,
    /// The project's gameplay systems are not running because their plugin
    /// did not build (39.8 D7 cascade). Shows a hint beside the play controls.
    pub gameplay_disabled: bool,
    /// A scene or a prefab is in front, and no other document.
    pub scene_in_front: bool,
    /// The scene that Play starts.
    pub scene_name: &'a str,
}

/// `rect` is what the menus and the layout's button leave of the top row.
pub fn main_toolbar(ui: &mut Ui, rect: Rect, ctx: MainToolbarCtx) -> MenuAction {
    let mut action = MenuAction::None;
    let opts = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let id = Id::new("main_toolbar");
    ui.run_at(rect, Direction::LeftToRight, id, opts, |ui| {
        ui.named("toolbar", |ui| {
            ui.tab_group("toolbar", |ui| toolbar_body(ui, rect, ctx, &mut action))
        });
    });
    action
}

fn toolbar_body(ui: &mut Ui, bar: Rect, ctx: MainToolbarCtx, action: &mut MenuAction) {
    let top = bar.center().y - BUTTON_H * 0.5;
    let slot = |x: f32, w: f32| Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, BUTTON_H));

    // ── the middle of the window, for as long as the menus leave that free
    let widths = [PLAY_W, PLAY_W, PLAY_W, PLAY_W, CARET_W];
    let transport_w = widths.iter().sum::<f32>();
    let middle = ui.ctx().screen_rect().center().x;
    let [x, search] = places(bar, middle, transport_w);
    let controls = slot(x[0], transport_w);
    let mut x = controls.min.x;
    let [play, pause, stop, eject, options] = widths.map(|w| {
        x += w;
        slot(x - w, w)
    });
    let lit = play_group(ui, &[play, pause, stop, eject, options], ctx.play);
    transport(ui, [play, pause, stop, eject], &ctx, action);
    // After the buttons: the fill of one under the pointer does not take the mark away.
    if let Some(lit) = lit {
        let style = ui.style();
        ui.painter().selection_line(lit, &style);
    }
    let MainToolbarCtx {
        play,
        icons,
        theme,
        play_settings,
        gameplay_disabled,
        ..
    } = ctx;
    play_options(ui, options, play.mode, icons, play_settings);

    // ── right
    let search = slot(search[0], search[1] - search[0]);
    if search.width() >= ICON_BUTTON_W && search_field(ui, search, icons) {
        *action = MenuAction::OpenCommandPalette;
    }

    // A hint, not a modal, and driven by the *active* runtime plugin set:
    // before a restart, gameplay may still be live even though the manifest
    // already says otherwise.
    let room = controls.min.x - bar.min.x - 2.0 * MARGIN;
    if gameplay_disabled && room > ICON_BUTTON_W {
        let size = ui.style().fonts.small;
        let text = "Gameplay disabled by plugin configuration";
        let shown = ui.painter().elide(text, size, room, Elide::End);
        let width = ui.painter().measure_text(&shown, size, None).x;
        ui.painter().text(
            Pos2::new(
                (controls.min.x - MARGIN - width).round(),
                bar.center().y - size * 0.625,
            ),
            &shown,
            size,
            theme.palette.status.warning,
            None,
        );
    }
}

/// Where the play controls and the search begin and end in `bar`. The controls are around
/// `middle` as long as they do not touch the menus. The search ends where the bar does, and gets
/// narrower for them; without the room for a word it is its icon.
fn places(bar: Rect, middle: f32, controls_w: f32) -> [[f32; 2]; 2] {
    let x = (middle - controls_w * 0.5).max(bar.min.x + MARGIN).floor();
    let end = bar.max.x - MARGIN;
    let room = (end - x - controls_w - MARGIN).max(0.0);
    let width = match room {
        room if room < SEARCH_MIN_W => room.min(ICON_BUTTON_W),
        room => room.min(SEARCH_W),
    };
    [[x, x + controls_w], [end - width, end]]
}

/// The one box the play controls are in, a line between each two of `slots`.
/// The control that says what happens now is lit: Play while the game runs,
/// Pause while it is paused. Returns where its mark is.
fn play_group(ui: &mut Ui, slots: &[Rect], state: PlayView) -> Option<Rect> {
    let [play, pause, others @ ..] = slots else {
        return None;
    };
    let rect = slots.iter().fold(*play, |all, slot| all.union(*slot));
    let style = ui.style();
    let (palette, edge) = (style.palette, style.metrics.border);
    let round = style.rounding.widget;
    ui.painter().rect_filled(rect, round, palette.header);
    let lit = match state.mode {
        PlayMode::Edit => None,
        PlayMode::Playing => Some(play),
        PlayMode::Paused => Some(pause),
    };
    // Inside the border of the group, which is drawn last.
    let lit = lit.map(|lit| lit.shrink(edge));
    if let Some(inside) = lit {
        ui.painter().selected_segment(inside, round, &style);
    }
    for slot in [pause].into_iter().chain(others) {
        let (top, bottom) = (slot.min, Pos2::new(slot.min.x, slot.max.y));
        ui.painter().line_segment(top, bottom, edge, palette.stroke);
    }
    ui.painter().rect_stroke(rect, round, edge, palette.stroke);
    lit
}

fn transport(ui: &mut Ui, slots: [Rect; 4], ctx: &MainToolbarCtx, action: &mut MenuAction) {
    let [play, pause, stop, eject] = slots;
    let PlayView { mode, ejected } = ctx.play;
    let mut show = |ui: &mut Ui, name: &str, button: Button, enabled: bool, does: MenuAction| {
        ui.name_next(name);
        if button.ghost().enabled(enabled).show(ui).clicked {
            *action = does;
        }
    };

    let (tooltip, does) = match mode {
        PlayMode::Edit if ctx.in_prefab => (
            "Play (F5)\nGo to a scene first: a prefab cannot be played.",
            MenuAction::None,
        ),
        PlayMode::Edit => ("Play (F5)", MenuAction::Play),
        PlayMode::Playing => ("Playing\nF5 stops the game.", MenuAction::None),
        PlayMode::Paused => ("Resume (F6)", MenuAction::Resume),
    };
    // Over a material or a graph it says what it plays: not that document.
    let tooltip = match (mode, ctx.scene_in_front) {
        (PlayMode::Edit, false) => format!("Play the scene {} (F5)", ctx.scene_name),
        _ => tooltip.to_string(),
    };
    // Not faded while the game runs: it is lit then, and says so.
    let button = icon_button(ctx.icons, "play", "P")
        .at(play)
        .icon_tint(own_colors(ctx.in_prefab))
        .tooltip(tooltip);
    let can_play = mode != PlayMode::Playing && !ctx.in_prefab;
    show(ui, "play", button, can_play, does);

    // Lit while paused, and a click on it goes on with the game.
    let (tooltip, does) = match mode {
        PlayMode::Edit => ("Pause (F6)\nWorks while the game runs.", MenuAction::None),
        PlayMode::Playing => ("Pause (F6)", MenuAction::Pause),
        PlayMode::Paused => ("Paused\nF6 goes on with the game.", MenuAction::Resume),
    };
    let enabled = mode != PlayMode::Edit;
    let button = icon_button(ctx.icons, "pause", "II")
        .at(pause)
        .icon_tint(match enabled {
            true => own_colors(false),
            false => ui.style().palette.text_disabled,
        })
        .tooltip(tooltip);
    show(ui, "pause", button, enabled, does);

    let running = mode != PlayMode::Edit;
    let button = icon_button(ctx.icons, "stop", "S")
        .at(stop)
        .icon_tint(if running {
            ui.style().palette.danger_text
        } else {
            ui.style().palette.text_disabled
        })
        .tooltip(if running {
            "Stop (F5)"
        } else {
            "Stop (F5)\nWorks while the game runs."
        });
    show(ui, "stop", button, running, MenuAction::Stop);

    let palette = ui.style().palette;
    let eject_color = match (running, ejected) {
        (false, _) => palette.text_disabled,
        (true, false) => palette.text,
        (true, true) => palette.accent_active,
    };
    let button = icon_button(ctx.icons, "eject", "E")
        .at(eject)
        .icon_tint(eject_color)
        .toggled(ejected)
        .tooltip(match (running, ejected) {
            (false, _) => "Eject (F8)\nFly the camera while the game runs.",
            (true, false) => "Eject (F8)\nLeave the player and fly the camera.",
            (true, true) => "Back to the Game (F8)",
        });
    show(ui, "eject", button, running, MenuAction::ToggleEject);
}

/// The caret after the play controls and its popup, the net-play settings
/// (M9.6). They can be changed in edit mode only; while playing the values
/// are read-only.
fn play_options(
    ui: &mut Ui,
    rect: Rect,
    play_mode: PlayMode,
    icons: &HashMap<String, TextureId>,
    settings: &mut PlaySettings,
) {
    let popup = ui.alloc_id("play_settings_popup");
    ui.name_next("play settings");
    let button = icon_button(icons, "caret-down", "v")
        .at(rect)
        .ghost()
        .open(Popup::is_open(ui, popup))
        .tooltip("Play Settings\nHow the game starts.");
    if button.show(ui).clicked {
        Popup::toggle(ui, popup);
    }

    let locked = play_mode != PlayMode::Edit;
    // The popup's rows are under the button that opens it.
    ui.named("play settings", |ui| {
        // As wide as its rows: the three ways alone need less.
        let width = match settings.mode {
            NetPlayMode::Standalone => PLAY_MODES_W,
            _ => PLAY_SETTINGS_W,
        };
        Popup::new(popup, rect, width).show(ui, |ui| {
            play_settings_rows(ui, settings, locked);
        });
    });
}

/// How the game starts: the modes as rows, and below them what the chosen one
/// needs.
fn play_settings_rows(ui: &mut Ui, settings: &mut PlaySettings, locked: bool) {
    ui.menu_group_header("Play as");
    ui.named("Mode", |ui| {
        for mode in NetPlayMode::ALL {
            ui.menu_radio_enabled(mode.label(), &mut settings.mode, mode, !locked);
        }
    });
    if settings.mode != NetPlayMode::Standalone {
        ui.separator();
        ui.menu_group_header("Server");
        for (label, value) in [
            ("Host", &mut settings.host),
            ("Module", &mut settings.module),
        ] {
            form_row(ui, label, |ui, w| {
                if locked {
                    ReadSlot::new(value).width(w).show(ui);
                } else {
                    TextEdit::new(value).width(w).show(ui);
                }
            });
        }
        form_row(ui, "Players", |ui, w| {
            let count = &mut settings.player_count;
            let height = ui.style().metrics.control_height;
            let rect = ui.allocate(Vec2::new(w.min(PLAYERS_W), height));
            let active = usize::from(count.saturating_sub(1));
            let labels = ["1", "2", "3", "4"];
            let players = SegmentedControl::new("play_players", &labels).enabled(!locked);
            if let Some(i) = players.show(ui, rect, active) {
                *count = i as u8 + 1;
            }
        });
    }
    if locked {
        ui.separator();
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let dim = ui.style().palette.text_secondary;
            Label::new("Stop the game to change these")
                .color(dim)
                .show(ui);
        });
    }
}

/// Looks like a text field and opens the command palette, which has the real
/// one. Returns whether it was clicked.
fn search_field(ui: &mut Ui, rect: Rect, icons: &HashMap<String, TextureId>) -> bool {
    let style = ui.style();
    let id = ui.alloc_id("search");
    ui.name_next("search");
    // The last stop of the toolbar: Enter opens the palette from it.
    let (resp, focused) = ui.interact_tab_stop(id, rect);
    ui.record(id, WidgetKind::Button, "Search", rect);

    let border = if focused {
        style.palette.focus_ring
    } else if resp.hovered {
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
        let left = MARGIN.min((rect.width() - ICON) * 0.5);
        let center = Pos2::new(rect.min.x + left + ICON * 0.5, mid);
        paint_icon(ui, icon, center, ICON, dim);
    }
    let text_x = rect.min.x + MARGIN + ICON + 6.0;
    let keys = "Ctrl+Shift+P";
    let (body, small) = (style.fonts.body, style.fonts.small);
    let width = |ui: &mut Ui, label: &str| ui.painter().measure_text(label, body, None).x;
    // The long words where they and the keys have room.
    let long = "Commands, entities, assets";
    let label = match text_x + width(ui, long) <= rect.max.x - MARGIN {
        true => long,
        false => "Search",
    };
    let label_w = width(ui, label);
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

/// One that is an icon alone, or `fallback` where the icon is missing.
fn icon_button(icons: &HashMap<String, TextureId>, icon: &str, fallback: &str) -> Button {
    let icon = icons.get(icon);
    bar_button(icon, if icon.is_some() { "" } else { fallback })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The places in a window this wide, with the menus and the layout's button of an ordinary
    /// width at its ends.
    fn places_in(window: f32) -> [[f32; 2]; 2] {
        let bar = Rect::from_min_max(Pos2::new(240.0, 0.0), Pos2::new(window - 150.0, 36.0));
        places(bar, window * 0.5, 154.0)
    }

    #[test]
    fn the_play_controls_stay_in_the_middle_and_the_search_gives_way() {
        for window in [900.0, 1280.0, 1600.0, 2560.0] {
            let [controls, search] = places_in(window);
            assert_eq!((controls[0] + controls[1]) * 0.5, window * 0.5, "{window}");
            assert!(search[0] >= controls[1] + MARGIN, "{window}");
            assert_eq!(search[1], window - 150.0 - MARGIN);
        }
        let width = |window: f32| places_in(window)[1][1] - places_in(window)[1][0];
        assert_eq!(width(1600.0), SEARCH_W);
        assert_eq!(width(1280.0), SEARCH_W);
        assert!(width(900.0) < SEARCH_W);
    }

    #[test]
    fn in_a_narrow_window_the_controls_go_beside_the_menus() {
        let [controls, search] = places_in(600.0);
        assert_eq!(controls[0], 248.0);
        assert_eq!(search[1] - search[0], ICON_BUTTON_W);
        let [controls, search] = places_in(560.0);
        assert!(search[0] >= controls[1]);
        assert!(
            search[1] - search[0] < ICON_BUTTON_W,
            "too narrow to be drawn"
        );
    }
}
