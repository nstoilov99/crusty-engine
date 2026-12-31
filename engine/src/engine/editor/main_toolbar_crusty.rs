//! The strip between the menu bar and the dock: Add on the left, the play
//! controls in the middle, search on the right.

use crate::engine::assets::asset_source::with_slashes;
use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{Button, Label, Popup, TextEdit};

use super::asset_browser::{AssetFilter, AssetRegistry};
use super::form_row_crusty::{form_row, form_row_value};
use super::icons::{own_colors, paint_icon};
use super::menu_bar::MenuAction;
use super::new_entity::NewEntity;
use super::pick_list::{self, Pick, PickList, Picked, Picture};
use super::play_mode::PlayView;
use super::play_settings::{NetPlayMode, PlaySettings};
use super::theme::EditorTheme;
use super::widgets::{bar_button, segmented_control};
use crate::engine::assets::AssetType;
use crate::engine::ecs::resources::PlayMode;
use crate::engine::ecs::{sky, SceneView};

pub const HEIGHT: f32 = 36.0;

const BUTTON_H: f32 = 26.0;
const ICON_BUTTON_W: f32 = 28.0;
/// The arrow of the play settings: as wide as it is high, to be hit.
const CARET_W: f32 = 26.0;
/// Edge of the search field's icon.
const ICON: f32 = 16.0;
const MARGIN: f32 = 8.0;
const SEARCH_W: f32 = 310.0;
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
    /// The project's assets, for the prefabs of the Add menu.
    pub assets: &'a AssetRegistry,
    /// A scene or a prefab is in front, and no other document: Add is for it.
    pub scene_in_front: bool,
    /// The scene that Play starts.
    pub scene_name: &'a str,
    /// What Add adds to: it can have one Sky only.
    pub scene: SceneView<'a>,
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
        ui.named("toolbar", |ui| {
            ui.tab_group("toolbar", |ui| toolbar_body(ui, rect, ctx, &mut action))
        });
    });
    action
}

fn toolbar_body(ui: &mut Ui, bar: Rect, ctx: MainToolbarCtx, action: &mut MenuAction) {
    let top = bar.center().y - BUTTON_H * 0.5;
    let slot = |x: f32, w: f32| Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, BUTTON_H));

    // ── left. Add is as wide as its label. Over a material or a sound, which
    // it adds nothing to, it keeps its place and says why it is off.
    let add = add_menu(ui, Pos2::new(bar.min.x + MARGIN, top), &ctx, action);

    // ── middle. In a narrow window it gives way to Add.
    let widths = [PLAY_W, PLAY_W, PLAY_W, PLAY_W, CARET_W];
    let transport_w = widths.iter().sum::<f32>();
    let x = (bar.center().x - transport_w * 0.5).max(add.max.x + MARGIN);
    let controls = slot(x.floor(), transport_w);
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
    let left = (bar.max.x - MARGIN - SEARCH_W).max(controls.max.x + MARGIN);
    let search = slot(left, bar.max.x - MARGIN - left);
    if search.width() > ICON_BUTTON_W && search_field(ui, search, icons) {
        *action = MenuAction::OpenCommandPalette;
    }

    // A hint, not a modal, and driven by the *active* runtime plugin set:
    // before a restart, gameplay may still be live even though the manifest
    // already says otherwise.
    let room = search.min.x - controls.max.x - 2.0 * MARGIN;
    if gameplay_disabled && room > ICON_BUTTON_W {
        let size = ui.style().fonts.small;
        let text = "Gameplay disabled by plugin configuration";
        let shown = ui
            .painter()
            .elide(text, size, room, crusty_gui::text::Elide::End);
        ui.painter().text(
            Pos2::new(controls.max.x + MARGIN, bar.center().y - size * 0.625),
            &shown,
            size,
            theme.palette.status.warning,
            None,
        );
    }
}

/// Returns the rect its button took.
fn add_menu(ui: &mut Ui, min: Pos2, ctx: &MainToolbarCtx, action: &mut MenuAction) -> Rect {
    let editing = ctx.play.mode == PlayMode::Edit;
    let usable = editing && ctx.scene_in_front;
    let list = ui.alloc_id("add_popup");
    let button = bar_button(ctx.icons.get("add"), "Add")
        .ghost()
        .caret()
        .enabled(usable)
        .tooltip(match (ctx.scene_in_front, editing, ctx.in_prefab) {
            (false, _, _) => "Add\nGo to a scene or a prefab first: this document has no entities.",
            (true, true, false) => "Add an entity to the scene",
            (true, true, true) => "Add an entity to the prefab",
            (true, false, _) => "Add\nStop the game first.",
        });
    let rect = fit(ui, &button, min);
    if usable && Popup::is_open(ui, list) {
        open_ground(ui, rect);
    }
    ui.name_next("add");
    if button.at(rect).show(ui).clicked {
        pick_list::toggle(ui, list);
    }
    if !usable {
        Popup::close(ui, list);
    }
    if !Popup::is_open(ui, list) {
        return rect;
    }
    // The same list as Add Component: pictures, groups and a search.
    let picks = new_entities(ctx);
    let room = ui.ctx().screen_rect().max.y - rect.max.y - 60.0;
    let list = PickList {
        id: list,
        anchor: rect,
        nothing: None,
        hint: "Search",
        empty: "Nothing to add",
        mixed: false,
        rows: (room / pick_list::ROW_H).clamp(8.0, 24.0) as usize,
    };
    let picked = ui.named("add", |ui| list.show(ui, &picks, None, |_, _| {}));
    if let Some(Picked::This(entity)) = picked {
        *action = MenuAction::AddEntity(entity);
    }
    rect
}

/// The group of a built-in entity in the Add list, and the name of its icon.
fn entity_look(entity: &NewEntity) -> (&'static str, &'static str) {
    match entity {
        NewEntity::Empty => ("Basic", "empty"),
        NewEntity::Cube | NewEntity::Sphere | NewEntity::Plane => ("Shapes", "mesh"),
        NewEntity::PointLight => ("Lights", "point-light"),
        NewEntity::SpotLight => ("Lights", "light"),
        NewEntity::DirectionalLight => ("Lights", "directional-light"),
        NewEntity::Sky => ("Environment", "directional-light"),
        NewEntity::Camera => ("Cameras", "camera"),
        NewEntity::Prefab(_) => ("Prefabs", "prefab"),
    }
}

/// What Add offers: the built-in entities by group, then the project's prefabs.
fn new_entities(ctx: &MainToolbarCtx) -> Vec<Pick<NewEntity>> {
    let pick = |entity: NewEntity, name: &str, widget: String, words: String| {
        let (group, icon) = entity_look(&entity);
        Pick {
            key: entity,
            name: name.to_string(),
            note: None,
            picture: Picture::Icon(ctx.icons.get(icon).copied()),
            widget,
            words,
            group: group.to_string(),
            blocked: None,
        }
    };
    // The same words as in Add Component, which will not add a second either.
    let blocked = |entity: &NewEntity| {
        let has_sky = sky::has_own_sky(ctx.scene.world());
        (*entity == NewEntity::Sky && has_sky).then_some("The scene has a Sky")
    };
    // In the order of their groups: those of one group are one after the other.
    let mut built_in = NewEntity::BUILT_IN.to_vec();
    let group_at = |entity: &NewEntity| {
        let group = entity_look(entity).0;
        let first = |other: &NewEntity| entity_look(other).0 == group;
        NewEntity::BUILT_IN.iter().position(first)
    };
    built_in.sort_by_key(group_at);
    let mut picks: Vec<_> = built_in
        .into_iter()
        .map(|entity| {
            let name = entity.label().to_string();
            let blocked = blocked(&entity);
            Pick {
                blocked,
                ..pick(entity, &name, name.clone(), String::new())
            }
        })
        .collect();
    let filter = AssetFilter {
        asset_types: Some(vec![AssetType::Prefab]),
        sort_ascending: true,
        ..Default::default()
    };
    for prefab in ctx.assets.query(&filter) {
        let path = with_slashes(&prefab.path);
        // Two folders may each have a prefab of one name: a script names it
        // by its path, and the search finds it by that too.
        let entity = NewEntity::Prefab(path.clone());
        // `lamp_pair` as a name: Lamp Pair.
        let name = title_case(&prefab.display_name);
        picks.push(pick(entity, &name, path.clone(), path));
    }
    picks
}

/// Each word of a file's name with a capital, and spaces between them.
fn title_case(name: &str) -> String {
    let word = |word: &str| {
        let mut letters = word.chars();
        let first = letters.next().map(|first| first.to_uppercase());
        first
            .into_iter()
            .flatten()
            .chain(letters)
            .collect::<String>()
    };
    let words = name.split(['_', '-', ' ']).filter(|word| !word.is_empty());
    words.map(word).collect::<Vec<_>>().join(" ")
}

/// Behind a button whose list is open: the gray of what is chosen, and no
/// line. The line is for a state, and an open list is none.
fn open_ground(ui: &mut Ui, rect: Rect) {
    let style = ui.style();
    let fill = style.palette.selection_fill;
    ui.painter().rect_filled(rect, style.rounding.widget, fill);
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
        .icon_tint(own_colors(!enabled))
        .tooltip(tooltip);
    show(ui, "pause", button, enabled, does);

    let running = mode != PlayMode::Edit;
    let button = icon_button(ctx.icons, "stop", "S")
        .at(stop)
        .icon_tint(own_colors(!running))
        .tooltip(if running {
            "Stop (F5)"
        } else {
            "Stop (F5)\nWorks while the game runs."
        });
    show(ui, "stop", button, running, MenuAction::Stop);

    let button = icon_button(ctx.icons, "eject", "E")
        .at(eject)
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
        .tooltip("Play Settings\nHow the game starts.");
    if Popup::is_open(ui, popup) {
        // Inside the border of the group.
        open_ground(ui, rect.shrink(ui.style().metrics.border));
    }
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
                    form_row_value(ui, value);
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
            if let Some(i) = segmented_control(ui, "play_players", rect, &labels, active, !locked) {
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
        let center = Pos2::new(rect.min.x + MARGIN + ICON * 0.5, mid);
        paint_icon(ui, icon, center, ICON, dim);
    }
    let text_x = rect.min.x + MARGIN + ICON + 6.0;
    let (label, keys) = ("Commands, entities, assets", "Ctrl+Shift+P");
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

/// One that is an icon alone, or `fallback` where the icon is missing.
fn icon_button(icons: &HashMap<String, TextureId>, icon: &str, fallback: &str) -> Button {
    let icon = icons.get(icon);
    bar_button(icon, if icon.is_some() { "" } else { fallback })
}

/// The rect for `button` at `min`: as wide as the button wants, as high as
/// the strip's row.
fn fit(ui: &mut Ui, button: &Button, min: Pos2) -> Rect {
    Rect::from_min_size(min, Vec2::new(button.desired_size(ui).x, BUTTON_H))
}
