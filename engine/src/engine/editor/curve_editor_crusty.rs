//! The curve plot and its editable tracks and keys.
//!
//! Plot world units are pixels at zoom 1: `x = t × PX_PER_SECOND`,
//! `y = −value × PX_PER_UNIT` (screen y grows down, values grow up). Every
//! sample drawn comes from [`curve_asset::Track::sample`] — the same function
//! the interpreter calls — so what the author sees is what the Timeline plays,
//! and the playhead's readouts are literally the runtime's numbers.
//!
//! Gestures: drag keys (the whole selection moves as a body, time clamped
//! against the keys that are *not* moving), box-select on empty plot, Shift to
//! extend, double-click to add, `Del` to remove the selection, drag a tangent
//! arm to shape a cubic segment, right-click for the key menu (which replaced
//! P8b's blind interpolation cycle). Esc abandons whatever is in flight.
//!
//! Policy lives in `curve_editor`: glyphs, footer state, snapping and clamping
//! are decided — and tested — there. This file draws what those say.

use super::asset_browser::{AssetBrowserPanel, BrowserKind};
use super::asset_docs::{
    facts::{about, users},
    split_bar,
    transport::{Transport, Wish},
};
use super::document_frame::{done_note, section, section_named, DocumentFrame};
use super::file_menu::FileMenu;
use super::row_layout::{icon_button, END_W};
use super::snap::{SnapTool, SNAP_GAP};
use super::value_chip::{moment, ValueChip};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::assets::metadata::size_in_words;
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key as UiKey, Modifiers};
use crusty_gui::math::{Color, Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::{PaintCmd, Painter, TextureId};
type Icons = std::collections::HashMap<String, TextureId>;
use crusty_gui::style::Style;
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    context_menu_at, context_menu_opens, show_tooltip_for, Button, Canvas, CanvasScope, Checkbox,
    ColorPicker, ComboBox, DragValue, FormRow, Label, Note, ReadSlot, SelectableValue, TextEdit,
};
use curve_asset::{Interp, Track};

use super::curve_editor::{
    ArmSide, CurveEditorState, FooterState, Shape, TangentMode, MIN_KEY_GAP, PX_PER_SECOND,
    VALUE_PX_MAX, VALUE_PX_MIN,
};
use super::theme::tokens::{grid_major, grid_minor, ramp};

// Base metrics, at UI scale 1.0. Every one of them is multiplied by the
// panel's `s` before it reaches a rect — the design system's rule that a
// fixed pixel number is a bug unless it has been through the scale.
/// The ruler of time along the top of the plot, as high as that of a clip. It owns the
/// playhead drag.
const AXIS_STRIP_H: f32 = 22.0;
/// The column of the values at the left of the plot.
const VALUES_W: f32 = 38.0;
/// Where a fit puts the first time: so far right of the values that the time of the
/// playhead, which stands over its line, covers none of them.
const FIRST_TIME: f32 = VALUES_W + 52.0;
/// Keys that are this much nearer to the pointer than others come first. Of those that are
/// as near, that of the selected track does.
const PILE_PX: f32 = 9.0;
/// Marks of keys that are no farther apart than this are told as keys on one place.
const PILE_GAP: f32 = 2.0;
/// Keys at one place are drawn this far apart, side by side: each is seen.
const PILE_STEP: f32 = 8.0;
/// Key glyph radius in screen pixels: constant against the *view* (a keyframe
/// is a handle, not content, so it must not shrink as you zoom out) but not
/// against UI scale.
const KEY_R: f32 = 6.5;
/// Half-extent of a key's grab box. Comfortably larger than the glyph without
/// making a dense track a minefield.
const KEY_HIT: f32 = 12.0;
/// Screen length of a tangent arm. Fixed, because an arm is a handle: its
/// *angle* is the data, and giving it a length would imply weighted tangents,
/// which the design explicitly punted.
const ARM_LEN: f32 = 54.0;
/// From the end of the curves to the names of the tracks, which is past the keys there,
/// and the room around a name.
const NAME_LEAD: f32 = KEY_R + 10.0;
const NAME_GAP: f32 = 8.0;
/// What a fit leaves behind the end of the curves: the names of the tracks are there.
const NAMES_ROOM: f32 = 96.0;
/// The dot at the end of an arm: from its middle to its edge.
const ARM_DOT: f32 = 5.0;
/// Target screen spacing between axis ticks. Generous on purpose: the grid is
/// a backdrop for curves and handles, and a half-second cadence competes with
/// both.
const TICK_PX: f32 = 112.0;
/// Screen-space step between curve samples. Two pixels reads as smooth and
/// keeps a wide view from shaping thousands of segments.
const SAMPLE_PX: f32 = 2.0;
/// The unselected tracks' contrast against the selected one — applied to
/// strokes *and* fills, so a dimmed track dims as one thing (the GS-2 lesson:
/// a half-dimmed row reads as a rendering bug).
const DIM: f32 = 0.6;
/// A locked track: how much of its colour its line has. Its keys are hollow.
const LOCKED: f32 = 0.55;
/// The lock behind the name of a locked track in the plot, and the gap before it.
const NAME_LOCK: f32 = 12.0;
/// The tick of the time of the selected key in the ruler.
const KEY_TICK: f32 = 8.0;
/// Movement before a press becomes a box select rather than a click.
const MARQUEE_ARM_PX: f32 = 4.0;
/// Marquee fill alpha — the graph canvas' value, so the two sweeps match.
const MARQUEE_FILL_ALPHA: f32 = 0.08;
const LOOP_LINE_ALPHA: f32 = 0.35;
/// How much of the darkest ground lies on the plot behind the end of the curve.
const PAST_END_ALPHA: f32 = 0.5;
/// The letters of the name at the end of a curve.
const NAME_FONT: f32 = 12.0;

/// What the panel wants the host to do after the frame. Save is the host's
/// job — only it can reach the plan/curve caches a written `.curve` invalidates
/// (45-A P8b, Timeline pin refresh).
#[derive(Default)]
pub struct CurveEditorOutput {
    pub save_requested: bool,
}

pub struct CurveEditorPanelCtx<'a> {
    pub state: &'a mut CurveEditorState,
    pub icons: &'a Icons,
    pub assets: &'a mut AssetBrowserPanel,
    /// `selection.outline` from the live theme. Passed in for the same reason
    /// the graph canvas takes it: crusty's `Style` has no counterpart, and
    /// selection and keyboard focus are different jobs with different tokens.
    pub selection_outline: Color,
    /// This tab is the focused tab of its dock (gates keyboard editing).
    pub focused: bool,
    /// True in float windows (no menu/winit edit path) — the panel handles
    /// undo/redo/save/delete itself. False when docked in the main window,
    /// where `EditorAction` routing owns them. The key menu's *numeric*
    /// shortcuts are the panel's either way: nothing else in the editor binds
    /// bare digits, and they only mean anything with keys selected.
    pub handle_shortcuts: bool,
}

/// A track's plot colour.
///
/// Anchored on the **Float pin hue** — a curve track *is* a float output pin
/// on a Timeline node, so a track and the pin it becomes read as the same
/// thing — then strided by 5, which is coprime with 12 and so walks all twelve
/// hues before repeating while leaving neighbours ~150° apart. Ramp indices,
/// never colours: the same discipline `pin_color` follows.
pub fn track_color(index: usize) -> Color {
    ramp()[(FLOAT_HUE + index * 5) % 12].bright
}

/// `PALETTES.pins[Float]` — kept as a named constant here rather than reaching
/// through `pin_color`, which needs a `PinType` and a registry to answer.
const FLOAT_HUE: usize = 4;

pub fn curve_editor_panel(
    ui: &mut Ui,
    tab_rect: Rect,
    ctx: CurveEditorPanelCtx,
) -> CurveEditorOutput {
    let CurveEditorPanelCtx {
        state,
        icons,
        assets,
        selection_outline,
        focused,
        handle_shortcuts,
    } = ctx;
    let mut out = CurveEditorOutput::default();

    // A release that landed while this tab was not being drawn (tab switch
    // mid-drag) leaves a gesture open; the pointer is already up on re-entry,
    // so finalize it here — before any shortcut can act across it.
    // A quick drag can deliver its last movement with the release.
    let input = &ui.ctx().input;
    if input.pointer_pressed || (!input.pointer_down && !input.pointer_released) {
        state.scrubbing = false;
    }
    if !input.pointer_down {
        state.end_drag();
        state.end_arm_drag();
        state.marquee = None;
        state.playhead_drag = false;
    }

    let path = state.path.clone();
    let file = FileMenu::new(&path, assets);
    // Four at most. Play has its key in the tooltip of its button, and the plot moves as
    // every other one does.
    let mut hints = vec![
        ("", "Double-click to add a key"),
        ("", "Right-click a key for its shape"),
        ("Shift", "Select more"),
        ("F", "Fit"),
    ];
    // The hints of a key are for one that can be changed. Why these cannot is said once,
    // in Details, where the key that unlocks is.
    if state
        .key_track()
        .is_some_and(|track| state.is_locked(track))
    {
        hints.drain(..2);
    } else if state.has_selection() {
        hints[0] = ("Del", "Delete key");
    }
    // Of the keys that lie on the selected one only one is on top.
    let next = format!("Next of {} keys", state.pile.len());
    if state.pile.len() > 1 {
        hints.insert(0, ("Tab", &next));
        hints.truncate(4);
    }
    // Tab goes through them while the plot has the keys, and not on to a button.
    let has_plot_keys = focused
        && !ui.ctx().text_has_keys()
        && !ui.ctx().input_blocked_by_modal()
        && ui.ctx().memory.focused_widget.is_none();
    if let Some(back) = take_tab(ui, has_plot_keys && state.pile.len() > 1) {
        state.cycle_pile(state.pile.clone(), back);
    }
    let frame = DocumentFrame {
        path: &path,
        file: &file,
        kind: BrowserKind::of_type(AssetType::Curve),
        icons,
        part: None,
        hints: &hints,
    };
    frame.show(
        ui,
        tab_rect,
        state,
        |ui, rect, state| {
            let s = ui.style().metrics.row_height / 22.0;
            let h = ui.style().metrics.control_height;
            let (bar, mut plot_rect) = split_bar(ui, rect);
            state.tick_preview(crate::engine::utils::clock::now());
            let length = state.doc.duration();
            let id = ui.alloc_id("curve transport");
            let keys = focused
                && !ui.ctx().text_has_keys()
                && !ui.ctx().input_blocked_by_modal()
                && ui.ctx().input.modifiers.is_empty();
            let (wish, mut left) = Transport {
                id,
                what: "curve",
                is_running: state.playing,
                is_looped: state.looping,
                now: state.playhead,
                length,
                blocked: (length <= 0.0).then_some("Add a key after zero to play the curve"),
                beside: None,
            }
            .controls(ui, bar, icons, keys, true);
            match wish {
                Some(Wish::PlayOrPause) => {
                    if !state.playing && state.playhead >= length {
                        state.playhead = 0.0;
                    }
                    state.playing ^= true;
                }
                Some(Wish::Loop(on)) => state.looping = on,
                Some(Wish::GoTo(time)) => {
                    state.playing = false;
                    state.playhead = time;
                }
                Some(Wish::ToStart) => {
                    state.playing = false;
                    state.playhead = 0.0;
                }
                None => {}
            }
            // What does not fit beside the transport goes on a line of its own.
            let mut tools = bar;
            if bar.max.x - left < BAR_TOOLS_W {
                (tools, plot_rect) = split_bar(ui, plot_rect);
                left = tools.min.x + 8.0;
            }
            let top = tools.center().y - h * 0.5;
            let fit_w = fit_button(ui, Pos2::new(tools.max.x - 8.0, top), state);
            // For the track that it writes to, at the playhead: the button never asks for a
            // track or a time, and never changes its word. Where a key is already, it is
            // off and says so; Shift adds the second key of a step there.
            if let Some(target) = state.key_track() {
                let track = &state.doc.tracks[target];
                let at = format!("{:.3} s", state.playhead);
                let is_taken = track.keys.iter().any(|key| key.t == state.playhead);
                let second = ui.ctx().input.modifiers.contains(Modifiers::SHIFT);
                let name = &track.label;
                let why_not = match (state.is_locked(target), is_taken && !second) {
                    (true, _) => Some(format!("{name} is locked")),
                    (false, true) => Some("A key is here. Shift adds a step".to_string()),
                    (false, false) => None,
                };
                let tip = match is_taken {
                    false => format!("Add Key at {at}\n{name}"),
                    true => format!("Add a second key at {at}\n{name}\nThe curve steps there"),
                };
                ui.name_next("Add key");
                let add = Button::add(ui, "Add Key")
                    .tooltip(tip)
                    .blocked(why_not.as_deref());
                let width = add.desired_size(ui).x;
                let place = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, h));
                if add.at(place).show(ui).clicked {
                    state.add_key_at_playhead(target, second);
                }
                left += width + 12.0;
            }
            if tools.max.x - 8.0 - fit_w - left >= SNAP_W {
                snap_group(ui, Pos2::new(left, top), state, icons);
            }
            let menu_at = plot(ui, plot_rect, s, selection_outline, state, icons);
            done_note(ui, plot_rect, &mut state.toast);
            key_menu(ui, state, menu_at);
        },
        |ui, state| {
            section(ui, "Tracks", |ui| {
                tracks(ui, state, icons, selection_outline)
            });

            if !state.doc.tracks.is_empty() {
                let label = &state.doc.tracks[state.selected_track].label;
                let title = match state.selection.as_slice() {
                    [index] => format!(
                        "{label} · Key {} of {}",
                        index + 1,
                        state.doc.tracks[state.selected_track].keys.len()
                    ),
                    [] => "Keys".to_string(),
                    keys => format!("{label} · {} Keys", keys.len()),
                };
                section_named(ui, "Keys", &title, |ui| key_details(ui, state));
            }
            section(ui, "Used by", |ui| {
                let nothing = "Nothing plays it yet. A script graph does, with a Timeline node";
                let files = state.used_by.of(&state.path, assets);
                users(ui, &state.path, nothing, Some(files), icons, assets);
            });
            let tracks = &state.doc.tracks;
            let keys: usize = tracks.iter().map(|track| track.keys.len()).sum();
            let facts = [
                ("Tracks", tracks.len().to_string()),
                ("Keys", keys.to_string()),
                ("File size", size_in_words(state.file_size)),
            ];
            about(ui, &facts);
        },
    );
    file.act(assets);
    if !ui.ctx().input.pointer_down {
        state.scrubbing = false;
    }
    if focused {
        handle_panel_keys(ui, state, handle_shortcuts, &mut out);
    }
    out
}

/// Takes a press of Tab out of this frame where `is_ours`, so that it goes to no widget.
/// Returns whether Shift was down: the way back.
fn take_tab(ui: &mut Ui, is_ours: bool) -> Option<bool> {
    if !is_ours {
        return None;
    }
    let presses = &mut ui.ctx_mut().input.key_presses;
    let tab = presses.iter().position(|press| press.key == UiKey::Tab)?;
    Some(presses.remove(tab).modifiers.contains(Modifiers::SHIFT))
}

/// What Details say about a locked track, beside the key that unlocks it. Returns whether
/// that was clicked.
fn unlock_note(ui: &mut Ui, label: &str) -> bool {
    let text = format!("Unlock {label} to edit its keys");
    let note = Note::new(&text).button(Some("Unlock"));
    ui.named("unlock", |ui| note.show_both(ui)[0])
}

/// Which tracks keep the length from changing, in words: "Height", "Height and Lean".
fn locked_names(state: &CurveEditorState) -> String {
    let tracks = state.doc.tracks.iter().enumerate();
    let locked = tracks.filter(|(i, _)| state.is_locked(*i));
    let names: Vec<&str> = locked.map(|(_, track)| track.label.as_str()).collect();
    match names.split_last() {
        Some((last, [])) => last.to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// Room for "Add Key", the snap group and "Fit" beside the transport.
const BAR_TOOLS_W: f32 = 500.0;
/// The snap group.
const SNAP_W: f32 = 320.0;
/// The steps that the lists of the snap group offer.
const SNAP_STEPS: [f32; 6] = [0.01, 0.05, 0.1, 0.25, 0.5, 1.0];

/// "Fit" at the right end of the bar, which ends at `end`. Its width.
fn fit_button(ui: &mut Ui, end: Pos2, state: &mut CurveEditorState) -> f32 {
    let h = ui.style().metrics.control_height;
    let only = ui.ctx().input.modifiers.contains(Modifiers::SHIFT);
    ui.name_next("Fit all");
    let fit = Button::new("Fit").tooltip(
        "Fit (F)\nBring all tracks into the plot\nWith Shift: only the selected track (Shift+F)",
    );
    let width = fit.desired_size(ui).x;
    let place = Rect::from_min_size(Pos2::new(end.x - width, end.y), Vec2::new(width, h));
    if fit.at(place).show(ui).clicked {
        match only && !state.doc.tracks.is_empty() {
            true => state.frame_track(),
            false => state.frame_all(),
        }
    }
    width
}

/// Both kinds of snapping, with the switches and lists that the viewport has. Each says
/// what it is: no word before the two that is weaker than they are.
fn snap_group(ui: &mut Ui, mut at: Pos2, state: &mut CurveEditorState, icons: &Icons) {
    let snap = &mut state.snap;
    let kinds = [
        (
            ["snap time", "Time snapping", "Snap time"],
            "s",
            &mut snap.time,
            &mut state.time_step,
        ),
        (
            ["snap value", "Value snapping", "Snap value"],
            "",
            &mut snap.value,
            &mut state.value_step,
        ),
    ];
    for ([name, tooltip, word], unit, on, step) in kinds {
        let tool = SnapTool {
            id: Id::new(("curve_snap", &state.path, name)),
            name,
            tooltip,
            icon: "",
            word,
            unit,
            steps: &SNAP_STEPS,
            range: 0.01..=100.0,
            speed: 0.01,
        };
        at.x += tool.show(ui, at, icons, on, step, None) + 2.0 * SNAP_GAP;
    }
}

/// How strong the eye and the lock of a row are that nobody points at.
const REST_KEY: f32 = 0.4;

/// Where the name of a track is in its row, which goes on below the value, and the value.
/// Behind them are two keys that are `key` wide.
fn track_cells(row: Rect, key: f32) -> (Rect, Rect) {
    let end = Pos2::new(row.max.x - key * 2.0, row.max.y);
    let name = Rect::from_min_max(row.min + Vec2::new(30.0, 0.0), end);
    let width = (name.width() * 0.43).min(76.0);
    let value = Rect::from_min_max(Pos2::new(end.x - width, row.min.y), end);
    (name, value)
}

fn tracks(ui: &mut Ui, state: &mut CurveEditorState, icons: &Icons, selection: Color) {
    let st = ui.style();
    let h = st.metrics.control_height;
    let w = ui.available_size().x - END_W;
    let start = state.adding_track && state.new_track.is_empty() && !ui.ctx().text_has_keys();
    if state.adding_track {
        ui.row(h, |ui| {
            ui.name_next("new track");
            let edit = TextEdit::new(&mut state.new_track)
                .request_focus(start)
                .hint("Track name, then Enter")
                .width(w)
                .show_full(ui);
            let left = !edit.focused && !start;
            if edit.cancelled || (left && state.new_track.is_empty()) {
                state.adding_track = false;
            } else if edit.submitted || left {
                // A name that was typed is kept when the field is left, as in a rename.
                let name = state.new_track.clone();
                if state.add_track(&name).is_some() || left {
                    state.adding_track = false;
                }
            }
        });
    }
    if state.doc.tracks.is_empty() && !state.adding_track {
        Label::new("Add a track to start drawing a curve.")
            .color(st.palette.text_secondary)
            .wrap(true)
            .show(ui);
    }
    if !state.doc.tracks.is_empty() {
        // Over the values: that they are those at the playhead, and not those of a key.
        let row = ui.allocate(Vec2::new(w, st.fonts.body * 1.5));
        let (_, value) = track_cells(row, h);
        let text = format!("Value at {:.3} s", state.playhead);
        let id = ui.alloc_id("value time");
        ui.name_next("value time");
        ui.record(id, WidgetKind::Label, &text, value);
        // It ends where the values end, and begins with them where it has the room.
        let width = ui.painter().measure_text(&text, st.fonts.body, None).x;
        let left = (value.min.x + 6.0).min(value.max.x - width).max(row.min.x);
        let color = st.palette.text_secondary;
        super::pick_list::line_text(ui, left, row, value.max.x - left, &text, color);
        // One head for both columns: the names begin where this word does.
        let (name, _) = track_cells(row, h);
        let room = (left - NAME_GAP - name.min.x).max(1.0);
        super::pick_list::line_text(ui, name.min.x, row, room, "Track", color);
    }
    let (mut delete, mut rename) = (None, None);
    for i in 0..state.doc.tracks.len() {
        let t = &state.doc.tracks[i];
        if let Some(rename) = state.rename.as_mut().filter(|r| r.index == i) {
            let first = std::mem::take(&mut rename.first_frame);
            ui.name_next("rename track");
            let edit = TextEdit::new(&mut rename.text)
                .width(w)
                .request_focus(first)
                .show_full(ui);
            if edit.cancelled {
                state.rename = None;
            } else if edit.submitted || (!first && !edit.focused) {
                let label = rename.text.clone();
                state.rename = None;
                state.rename_track(i, &label);
            }
            continue;
        }
        let row = ui.allocate(Vec2::new(w, h));
        let (name, value) = track_cells(row, h);
        let id = ui.alloc_id(("curve_track_row", i));
        let selected = i == state.selected_track;
        let label = t.label.clone();
        let slug = t.slug.clone();
        let n = t.keys.len();
        let count = if n == 1 {
            "1 key".into()
        } else {
            format!("{n} keys")
        };
        // Its key that is with the selected one, of another track: a click takes it.
        let twin = state.twin_key(i).filter(|_| !selected);
        let click = match twin.and_then(|index| t.keys.get(index)) {
            Some(key) => format!("Click for its key at {:.3} s. ", key.t),
            None => String::new(),
        };
        let tip = format!(
            "{label}  ·  {count}  ·  {:.3} s\n{click}Double-click to rename",
            t.duration()
        );
        // As in the plot: the ring around the key that is selected, hollow where it is locked.
        let mark = Mark {
            track: i,
            color: Color::TRANSPARENT,
            edge: st.palette.window,
            ring: (selected && state.has_selection()).then_some(selection),
            is_hollow: state.is_locked(i),
        };
        let live = format!("{:.3}", t.sample(state.playhead));
        let response = ui.named("tracks", |ui| {
            ui.name_next(&slug);
            let r = ui.interact(id, name);
            if let Some(node) = ui.record(id, WidgetKind::Selectable, &label, name) {
                node.checked = Some(selected);
            }
            r
        });
        if selected {
            ui.painter().selected_row(row, st.rounding.small, &st);
        } else if response.hovered {
            ui.painter().hovered_row(row, st.rounding.small, &st);
        }
        if response.hovered {
            ui.tooltip_for(name, &tip);
        }
        if response.clicked {
            state.choose_track(i);
        }
        if response.double_clicked(ui) {
            rename = Some(i);
        }
        let swatch = Rect::from_min_size(row.min + Vec2::new(4.0, 0.0), Vec2::splat(h));
        let color = state
            .colors
            .entry(slug.clone())
            .or_insert_with(|| track_color(i));
        ui.run_at(
            swatch,
            Direction::TopDown,
            id.with("swatch"),
            UiOptions {
                padding: Vec2::ZERO,
                spacing: 0.0,
            },
            |ui| {
                ui.named_in(&["tracks", &slug], |ui| {
                    ui.name_next("color");
                    ColorPicker::new("track color", color)
                        .alpha(false)
                        .width(h)
                        .height(h)
                        .show_with_swatch(ui, |ui, rect, tint, hovered, open| {
                            if hovered || open {
                                ui.painter().hovered_row(rect, st.rounding.small, &st);
                            }
                            let mark = Mark {
                                color: tint,
                                ..mark
                            };
                            mark.paint(&mut ui.painter(), rect.center(), 5.0);
                        });
                })
            },
        );
        if ui.contains_pointer(swatch) {
            ui.tooltip_for(swatch, "Track color in this view");
        }
        super::pick_list::name_text(
            ui,
            name.min.x,
            name,
            (value.min.x - name.min.x - 6.0).max(0.0),
            &label,
            st.palette.text,
        );
        // The same slot in every row: on the selected one it is lighter than that.
        let slot = ReadSlot::number(&live, "").why("Value at the playhead");
        let slot = match selected {
            true => slot.over(st.palette.selection_fill),
            false => slot,
        };
        slot.show_in(ui, value.shrink2(Vec2::new(0.0, 2.0)));
        let (hidden, locked) = (state.is_hidden(i), state.is_locked(i));
        // The two keys of a row are in every row, so that a track is hidden without choosing
        // it first: faint, and full under the pointer, in the selected row and when on.
        let is_near = selected || ui.contains_pointer(row);
        let keys = Rect::from_min_max(Pos2::new(row.max.x - h * 2.0, row.min.y), row.max);
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        // In a part of their own: a key that comes and goes must not renumber what is
        // after it, or an open menu of a row would lose its place.
        ui.run_at(
            keys,
            Direction::LeftToRight,
            id.with("keys"),
            options,
            |ui| {
                ui.named_in(&["tracks", &slug], |ui| {
                    for (name, on, icon, tip) in [
                        (
                            "visible",
                            hidden,
                            ["hidden", "visible"],
                            ["Show Track", "Hide Track"],
                        ),
                        (
                            "lock",
                            locked,
                            ["lock", "unlock"],
                            ["Unlock Track", "Lock Track"],
                        ),
                    ] {
                        let place = ui.allocate(Vec2::splat(h));
                        let pick = usize::from(!on);
                        ui.name_next(name);
                        let key = icon_button(ui, icons.get(icon[pick]).copied(), tip[pick]);
                        let tint = st.palette.text_secondary;
                        let key = match is_near || on {
                            true => key,
                            false => key.icon_tint(tint.with_alpha(tint.a * REST_KEY)),
                        };
                        if key.toggled(on).at(place).show(ui).clicked {
                            match name {
                                "visible" => state.toggle_hidden(i),
                                _ => state.toggle_locked(i),
                            }
                        }
                    }
                });
            },
        );
        let open_at = context_menu_opens(ui, row);
        if open_at.is_some() {
            state.selected_track = i;
            state.clear_selection();
        }
        context_menu_at(ui, ("track menu", i), open_at, |ui| {
            ui.named_in(&["tracks", &slug], |ui| {
                if ui.menu_item("Rename") {
                    rename = Some(i);
                }
                ui.separator();
                if ui.menu_item_danger("Delete Track", None, None) {
                    delete = Some(i);
                }
            });
        });
    }
    if let Some(index) = rename {
        state.rename = Some(super::curve_editor::TrackRename {
            index,
            text: state.doc.tracks[index].label.clone(),
            first_frame: true,
        });
    }
    if !state.adding_track {
        ui.name_next("add track");
        if Button::add(ui, "Add Track").show(ui).clicked {
            state.adding_track = true;
            state.new_track.clear();
        }
    }
    if let Some(i) = delete {
        let label = state.doc.tracks[i].label.clone();
        state.remove_track(i);
        state.toast(format!("Deleted {label}. Ctrl+Z brings it back"));
    }

    length_row(ui, state);
}

/// Below the tracks, which must not move when a lock adds the note under it.
fn length_row(ui: &mut Ui, state: &mut CurveEditorState) {
    let mut duration = state.doc.duration();
    let saved = state.saved.duration();
    let row = FormRow::new("Length").help("Scale all key times together, preserving the shape");
    if duration > 0.0 && !(0..state.doc.tracks.len()).any(|i| state.is_locked(i)) {
        let edit = row
            .reset((saved != duration && saved > 0.0).then(|| format!("{saved:.3} s")))
            .reset_to("saved length")
            .show(ui, |ui| {
                DragValue::new(&mut duration)
                    .speed(0.01)
                    .unit("s")
                    .width(ui.available_size().x)
                    .show_full(ui)
            });
        if edit.reset {
            state.retime(saved);
        } else if edit.inner.changed {
            state.scrub(edit.inner.response.pressed, |state| {
                state.retime(duration.max(MIN_KEY_GAP))
            });
        }
    } else {
        // The length moves the keys of every track: it says which lock is in the way.
        let why = match duration == 0.0 {
            true => "Add a key after zero to set a length".to_string(),
            false => format!("Unlock {} to change the length", locked_names(state)),
        };
        // As every value that cannot be changed here, and below it what to do about it.
        let text = format!("{duration:.3}");
        row.show(ui, |ui| {
            let slot = ReadSlot::number(&text, "s").why(&why);
            slot.width(ui.available_size().x).show(ui)
        });
        // One note for a lock. Where the chosen track is the locked one, Keys have it,
        // with the button that unlocks.
        if duration == 0.0 {
            ui.name_next("length note");
            Note::new(&why).show(ui);
        } else if !state.is_locked(state.selected_track) {
            let note = Note::new(&why).button(Some("Unlock"));
            if ui.named("length note", |ui| note.show_both(ui)[0]) {
                for track in 0..state.doc.tracks.len() {
                    if state.is_locked(track) {
                        state.toggle_locked(track);
                    }
                }
            }
        }
    }
}

fn key_details(ui: &mut Ui, state: &mut CurveEditorState) {
    let f = state.footer();
    let st = ui.style();
    let track = state.selected_track;
    let label = state.doc.tracks[track].label.clone();
    let is_locked = state.is_locked(track);
    if f.count == 0 && is_locked {
        if unlock_note(ui, &label) {
            state.toggle_locked(track);
        }
    } else if f.count == 0 {
        Label::new("Select a key to edit it.")
            .color(st.palette.text_secondary)
            .wrap(true)
            .show(ui);
    } else {
        if is_locked {
            // The values stay in sight, as what is read.
            let why = format!("{label} is locked");
            let number = |value: Option<f32>| value.map_or("Mixed".into(), |v| format!("{v:.3}"));
            let shape = state.shape().map_or("Mixed", Shape::label);
            for (label, text, unit) in [
                ("Time", number(f.t), "s"),
                ("Value", number(f.value), ""),
                ("Shape", shape.to_string(), ""),
            ] {
                FormRow::new(label).show(ui, |ui| {
                    let slot = match label {
                        "Shape" => ReadSlot::new(&text),
                        _ => ReadSlot::number(&text, unit),
                    };
                    slot.why(&why).show(ui)
                });
            }
            if unlock_note(ui, &label) {
                state.toggle_locked(track);
            }
            return;
        }
        let current = &state.doc.tracks[track];
        let saved = state
            .saved
            .track(&current.slug)
            .filter(|tr| tr.keys.len() == current.keys.len())
            .and_then(|tr| match state.selection.as_slice() {
                [index] => tr.keys.get(*index).copied(),
                _ => None,
            });
        for (is_time, label, value, original, unit) in [
            (true, "Time", f.t, saved.map(|k| k.t), "s"),
            (false, "Value", f.value, saved.map(|k| k.value), ""),
        ] {
            let mut v = value.unwrap_or_default();
            let default = original
                .filter(|old| Some(*old) != value)
                .map(|old| format!("{old:.3} {unit}"));
            let edit = FormRow::new(label)
                .reset(default)
                .reset_to("saved value")
                .help(if is_time {
                    "Time in seconds, between neighbouring keys"
                } else {
                    "Output of this track at the key"
                })
                .show(ui, |ui| {
                    let edit = DragValue::new(&mut v)
                        .mixed(value.is_none())
                        .speed(0.001)
                        .width(ui.available_size().x);
                    if is_time {
                        edit.unit(unit)
                    } else {
                        edit.decimals(3)
                    }
                    .show_full(ui)
                });
            if edit.reset || edit.inner.changed {
                if edit.reset {
                    v = original.unwrap_or(v);
                }
                state.scrub(edit.inner.response.pressed, |state| {
                    if is_time {
                        state.set_selection_time(v);
                    } else {
                        state.set_selection_value(v);
                    }
                });
            }
        }
        let mut shape = state.shape();
        FormRow::new("Shape")
            .help("How the curve leaves the key. Free lets you drag the handles.")
            .show(ui, |ui| {
                ui.name_next("shape");
                ComboBox::new("curve shape")
                    .selected_text(shape.map_or("Mixed", Shape::label))
                    .width(ui.available_size().x)
                    .show_ui(ui, |ui| {
                        for mode in Shape::ALL {
                            let row = SelectableValue::new(&mut shape, Some(mode), mode.label())
                                .leading(32.0)
                                .show(ui);
                            shape_preview(ui, row.rect, mode);
                            if row.hovered {
                                let tip = match mode {
                                    Shape::Smooth => {
                                        "Round the curve through the key automatically"
                                    }
                                    Shape::Flat => "Level the curve as it passes the key",
                                    Shape::Linear => "Draw a straight line to the next key",
                                    Shape::Step => "Hold this value until the next key",
                                    Shape::Free => "Drag the handles to set the slope",
                                    Shape::Straighten => "Aim each handle at the neighbouring key",
                                };
                                ui.tooltip_for(row.rect, tip);
                            }
                        }
                    });
            });
        if let Some(new) = shape.filter(|new| Some(*new) != state.shape()) {
            state.set_shape(new);
        }
        // Only where there are two handles to link: the first and the last key have one.
        let has_two = match state.selection.as_slice() {
            &[index] => [ArmSide::In, ArmSide::Out]
                .iter()
                .all(|side| arm_live(&state.doc.tracks[track], index, *side)),
            _ => true,
        };
        if shape == Some(Shape::Free) && has_two {
            let mut linked = state.footer().tangent == Some(TangentMode::User);
            let before = linked;
            FormRow::new("Link handles")
                .help("Move both handles together")
                .show(ui, |ui| Checkbox::new(&mut linked, "").show(ui));
            if before != linked {
                state.set_selection_tangent(if linked {
                    TangentMode::User
                } else {
                    TangentMode::Break
                });
            }
        }
        if let (Some(Shape::Free), &[index]) = (shape, state.selection.as_slice()) {
            slopes(ui, state, track, index);
        }
        // How a key goes away is to be seen, with its key on the keyboard.
        let word = match f.count {
            1 => "Delete Key",
            _ => "Delete Keys",
        };
        let delete = FormRow::new("").name("Delete").show(ui, |ui| {
            let button = Button::new(word).tooltip(format!("{word} (Del)"));
            button.takes_focus(false).show(ui).clicked
        });
        if delete.inner {
            state.delete_selection();
        }
    }
}

/// The slopes of the handles of a key as numbers: one for linked handles, two for a key
/// whose handles are apart. Only for the sides where a handle shapes something.
fn slopes(ui: &mut Ui, state: &mut CurveEditorState, track: usize, index: usize) {
    let tr = &state.doc.tracks[track];
    let Some(key) = tr.keys.get(index) else {
        return;
    };
    let is_linked = TangentMode::of(&key.tangent) == TangentMode::User;
    let sides = [
        (ArmSide::In, "Slope in", tr.in_tangent(index)),
        (ArmSide::Out, "Slope out", tr.out_tangent(index)),
    ];
    let live = sides.map(|(side, ..)| arm_live(tr, index, side));
    for (at, (side, label, slope)) in sides.into_iter().enumerate() {
        // Linked handles have one slope: it is said once, at the first side that has one.
        let is_first = !live[..at].iter().any(|it| *it);
        if !live[at] || (is_linked && !is_first) {
            continue;
        }
        let label = if is_linked { "Slope" } else { label };
        let mut value = slope;
        let edit = FormRow::new(label)
            .help("How steep the curve is at the key, in value for each second")
            .show(ui, |ui| {
                let field = DragValue::new(&mut value)
                    .speed(0.01)
                    .decimals(3)
                    .unit("/s");
                field.width(ui.available_size().x).show_full(ui)
            });
        if edit.inner.changed {
            state.scrub(edit.inner.response.pressed, |state| {
                state.set_slope(side, value)
            });
        }
    }
}

fn shape_preview(ui: &mut Ui, row: Rect, shape: Shape) {
    let at = Pos2::new(row.min.x + 8.0, row.center().y);
    let st = ui.style();
    let mut p = ui.painter();
    let mut points = Vec::new();
    for x in 0..=24 {
        let t = x as f32 / 24.0;
        let y = match shape {
            Shape::Smooth => t * t * (3.0 - 2.0 * t),
            Shape::Flat => 0.5,
            Shape::Linear => t,
            Shape::Step => {
                if x < 20 {
                    0.0
                } else {
                    1.0
                }
            }
            Shape::Free => t + 0.32 * (t * std::f32::consts::TAU).sin(),
            Shape::Straighten => 1.0 - (2.0 * t - 1.0).abs(),
        };
        points.push(at + Vec2::new(x as f32, 5.0 - 10.0 * y));
    }
    p.polyline(&points, 1.5, st.palette.text);
    if matches!(shape, Shape::Free | Shape::Straighten) {
        for index in [4, 20] {
            p.circle_filled(points[index], 2.5, st.palette.text);
        }
    }
}

// ── plot ────────────────────────────────────────────────────────────────────

fn plot(
    ui: &mut Ui,
    rect: Rect,
    s: f32,
    selection: Color,
    state: &mut CurveEditorState,
    icons: &Icons,
) -> Option<Pos2> {
    let st = ui.style();
    ui.painter().rect_filled(rect, 0.0, st.palette.window);

    // A dock can grow after opening the tab. Follow it until the first pan or zoom.
    let fit_id = Id::new(("curve_fit", &state.path));
    // Read as its user: that keeps it for as long as the plot is shown.
    let fitted = ui
        .ctx_mut()
        .memory
        .data_get_mut::<(Vec2, crusty_gui::widgets::CanvasView)>(fit_id)
        .map(|it| *it);
    if state.frame_pending
        || fitted.is_some_and(|(size, view)| size != rect.size() && view == state.view)
    {
        state.frame_pending = false;
        // Into what is below the ruler, and then down by the ruler.
        let ruler = (AXIS_STRIP_H * s).min(rect.height() * 0.3);
        let below = Vec2::new(rect.width(), rect.height() - ruler);
        (state.view, state.value_px) = fit_view(state, below);
        state.view.pan.y -= ruler / state.view.zoom;
        ui.ctx_mut()
            .memory
            .data_insert(fit_id, (rect.size(), state.view));
    }
    let mut view = state.view;
    let mut menu_at = None;
    // The canvas allocates from the *cursor*, so it needs a child Ui rooted at
    // the plot rect — otherwise it lands back at the panel's top-left and
    // paints over the sidebar.
    ui.run_at(
        rect,
        Direction::TopDown,
        Id::new("curve_plot").with(state.path.as_str()),
        UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        },
        |ui| {
            let out = Canvas::new()
                .size(rect.size())
                .zoom_range(ZOOM_MIN, ZOOM_MAX)
                .show(ui, &mut view, |ui, scope| {
                    // Interact first, draw second: a drag then renders at the
                    // position it just reached rather than a frame behind it.
                    let full = ui.clip_rect();
                    // Right of the values, and for the curves below the ruler too.
                    let mut plot = full.intersect(scope.rect());
                    plot.min.x += (VALUES_W * s).min(plot.width() * 0.1);
                    let mut graph = plot;
                    graph.min.y += AXIS_STRIP_H * s;
                    ui.set_clip(plot);
                    let menu = interact(ui, scope, s, state);
                    ui.set_clip(full);
                    let tag = playhead_tag(ui, scope, s, state);
                    // Where the curves end: the bar of the ruler is there.
                    let length = state.doc.duration();
                    let end =
                        (length > 0.0).then(|| to_screen(scope, state.value_px, length, 0.0).x);
                    let of_tag = tag.as_ref().map(|it| it.0);
                    let key_time = key_time(ui, scope, s, state, of_tag);
                    let taken = Taken {
                        tag: of_tag,
                        key: key_time.as_ref().and_then(|it| it.number),
                        end,
                    };
                    // Whose values the numbers at the left are.
                    let chosen = state.selected_track;
                    let name = (state.doc.tracks.get(chosen))
                        .filter(|_| !state.is_hidden(chosen))
                        .map(|track| (track.label.as_str(), track_tint(state, chosen)));
                    draw_axes(ui, scope, state.value_px, s, &st, taken, name);
                    ui.ctx_mut().paint.push(PaintCmd::PushClip(plot));
                    if let Some(time) = key_time {
                        time.paint(ui, scope, s, selection);
                    }
                    draw_loop_extent(ui, scope, s, state, &st);
                    draw_snap_guides(ui, scope, s, state, &st);
                    draw_playhead(ui, scope, s, state, &st, tag);
                    ui.ctx_mut().paint.push(PaintCmd::PopClip);
                    ui.ctx_mut().paint.push(PaintCmd::PushClip(graph));
                    draw_tracks(ui, scope, s, selection, state, &st);
                    draw_track_names(ui, scope, s, state, &st, icons.get("lock").copied());
                    draw_marquee(ui, scope, state, &st);
                    ui.ctx_mut().paint.push(PaintCmd::PopClip);
                    menu
                });
            menu_at = out.inner;
            plot_hint(ui, rect, state, &st);
        },
    );
    state.view = view;
    menu_at
}

/// Zoom limits. Wider than the graph canvas's: a curve is read at both "the
/// whole timeline" and "this one key's neighbourhood".
const ZOOM_MIN: f32 = 0.05;
const ZOOM_MAX: f32 = 12.0;

/// A view that fits every key with a margin, centred — the whole document, or
/// just the selected track when Fit track asked. The same zoom limits
/// apply to a fit and a wheel gesture.
///
/// Returns the view **and the value scale it chose**: a canvas has one zoom
/// for both axes and curve data does not, so the vertical mapping is what
/// makes a fit fill the plot rather than leave the curve in a band across the
/// middle.
pub fn fit_view(state: &CurveEditorState, size: Vec2) -> (crusty_gui::widgets::CanvasView, f32) {
    let tracks: Vec<&Track> = if state.frame_track_only {
        state
            .doc
            .tracks
            .get(state.selected_track)
            .into_iter()
            .collect()
    } else {
        state
            .doc
            .tracks
            .iter()
            .filter(|t| !t.keys.is_empty())
            .collect()
    };
    let mut t_max = tracks.iter().map(|t| t.duration()).fold(0.0, f32::max);
    let (mut v_min, mut v_max) = (0.0_f32, 0.0_f32);
    for k in tracks.iter().flat_map(|t| t.keys.iter()) {
        v_min = v_min.min(k.value);
        v_max = v_max.max(k.value);
    }
    // Floors so an empty or flat document still gets a sane scale rather than
    // dividing by zero.
    if t_max <= 0.0 {
        t_max = 1.0;
    }
    if v_max - v_min < 0.0001 {
        let c = (v_min + v_max) * 0.5;
        v_min = c - 0.5;
        v_max = c + 0.5;
    }
    let w = t_max * PX_PER_SECOND;
    // Time decides the zoom (it is the axis whose unit is fixed and shared
    // with the runtime); the value scale then fills the height that is left.
    let room = (size.x - FIRST_TIME - NAMES_ROOM).max(size.x * 0.6);
    let zoom = ((size.x * 0.90).min(room) / w).clamp(ZOOM_MIN, ZOOM_MAX);
    // The first time is clear of the values. A curve that is shorter than the plot at the
    // closest zoom is in its middle, but the names behind its end keep their room first.
    let spare = size.x - w * zoom;
    let middle = (spare * 0.5).min((spare - NAMES_ROOM).max(0.0));
    let left = middle.max(FIRST_TIME.min(spare));
    let value_px = (size.y * 0.80 / (zoom * (v_max - v_min))).clamp(VALUE_PX_MIN, VALUE_PX_MAX);
    // The values are in the middle: pan is the world point at the canvas's top-left corner.
    let cy = -(v_min + v_max) * 0.5 * value_px;
    (
        crusty_gui::widgets::CanvasView {
            pan: Vec2::new(-left / zoom, cy - size.y * 0.5 / zoom),
            zoom,
        },
        value_px,
    )
}

/// Screen position of `(t, value)`. `vpu` is the document's fitted value
/// scale (`CurveEditorState::value_px`) — the vertical half of the mapping,
/// which is per document rather than a constant.
fn to_screen(scope: &CanvasScope, vpu: f32, t: f32, value: f32) -> Pos2 {
    scope.world_to_screen(Pos2::new(t * PX_PER_SECOND, -value * vpu))
}

/// `(t, value)` at a screen position.
fn to_curve(scope: &CanvasScope, vpu: f32, p: Pos2) -> (f32, f32) {
    let w = scope.screen_to_world(p);
    (w.x / PX_PER_SECOND, -w.y / vpu)
}

/// A "nice" tick step (1/2/5 × 10ⁿ) at least `min` wide.
fn nice_step(min: f32) -> f32 {
    if min <= 0.0 || !min.is_finite() {
        return 1.0;
    }
    let mag = 10.0_f32.powf(min.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if mag * m >= min {
            return mag * m;
        }
    }
    mag * 10.0
}

/// What is in the ruler beside the numbers of its steps, which give way to it.
struct Taken {
    /// The time of the playhead.
    tag: Option<Rect>,
    /// The time of the selected key.
    key: Option<Rect>,
    /// The bar at the end of the curves, across.
    end: Option<f32>,
}

/// Where the number of a step of the ruler begins, if it has room: after its line at `x`,
/// and 6 px clear of the bar at `end` where the step is the end. A number that the bar would
/// cut is left out.
fn tick_label(x: f32, width: f32, end: Option<f32>, s: f32) -> Option<f32> {
    let from = x + 4.0 * s;
    let Some(end) = end else {
        return Some(from);
    };
    // The bar is 2 px wide.
    let bar = (end - s, end + s);
    if (x - end).abs() <= s {
        return Some(bar.1 + 6.0 * s);
    }
    let is_cut = from - 6.0 * s < bar.1 && from + width + 6.0 * s > bar.0;
    (!is_cut).then_some(from)
}

/// Draw the grid, time ruler and values along the left edge.
/// `name`: the track whose values the axis at the left has, and its colour.
fn draw_axes(
    ui: &mut Ui,
    scope: &CanvasScope,
    vpu: f32,
    s: f32,
    st: &Style,
    taken: Taken,
    name: Option<(&str, Color)>,
) {
    let tag = taken.tag;
    let r = scope.rect();
    let (t0, v1) = to_curve(scope, vpu, r.min);
    let (t1, v0) = to_curve(scope, vpu, r.max);
    let t_step = nice_step(TICK_PX * s / (PX_PER_SECOND * scope.zoom()));
    let v_step = nice_step(56.0 * s / (vpu * scope.zoom()));
    let small = st.fonts.small;
    // The grid is a white fraction *of the surface it sits on*, mixed in gamma
    // space — see `tokens::grid_minor`. The plot's surface is `window`.
    let plot_bg = st.palette.window;
    let ruler = Rect::from_min_max(r.min, Pos2::new(r.max.x, r.min.y + AXIS_STRIP_H * s));
    let left = r.min.x + (VALUES_W * s).min(r.width() * 0.1);
    let mut p = ui.painter();
    p.rect_filled(ruler, 0.0, st.palette.header);

    let mut i = (t0 / t_step).floor();
    while i * t_step <= t1 {
        let t = i * t_step;
        i += 1.0;
        let x = to_screen(scope, vpu, t, 0.0).x;
        if x < left - 1.0 || x > r.max.x {
            continue;
        }
        // A line with a number is twice as strong as one without, and zero stronger yet.
        let zero = t.abs() < t_step * 0.5;
        p.line_segment(
            Pos2::new(x, ruler.max.y),
            Pos2::new(x, r.max.y),
            st.metrics.border,
            if zero {
                st.palette.stroke
            } else {
                grid_major(plot_bg, false)
            },
        );
        p.line_segment(
            Pos2::new(x, ruler.max.y - 5.0 * s),
            Pos2::new(x, ruler.max.y),
            st.metrics.border,
            st.palette.stroke,
        );
        let label = format!("{t:.*} s", decimals(t_step));
        let size = p.measure_text_family(&label, small, None, FontFamily::Mono);
        let Some(from) = tick_label(x, size.x, taken.end, s) else {
            continue;
        };
        let to = from + size.x;
        let is_under = [tag, taken.key]
            .iter()
            .flatten()
            .any(|tag| to + 4.0 * s > tag.min.x && from - 4.0 * s < tag.max.x);
        // The last one stays inside.
        if to <= r.max.x && !is_under {
            let at = Pos2::new(from, ruler.center().y - size.y * 0.5);
            p.text_family(
                at,
                &label,
                small,
                st.palette.text_secondary,
                None,
                FontFamily::Mono,
            );
        }
    }

    // Above the numbers of the values, whose they are: in the colour of the track, quieter
    // than its curve.
    let mut top = ruler.max.y + small;
    if let Some((name, color)) = name {
        let size = p.measure_text(name, small, None);
        let at = Pos2::new(r.min.x + 6.0 * s, ruler.max.y + 6.0 * s);
        let ground = Rect::from_min_size(at, size).expand(3.0 * s);
        p.rect_filled(ground, st.rounding.small, st.palette.panel);
        p.text(at, name, small, color.with_alpha(color.a * DIM), None);
        top = ground.max.y + small;
    }

    // Value ticks + labels down the left edge.
    let mut j = (v0 / v_step).floor();
    while j * v_step <= v1 {
        let v = j * v_step;
        j += 1.0;
        let y = to_screen(scope, vpu, 0.0, v).y;
        // A value has its line and its number below the ruler and the name, or neither.
        if y < top || y > r.max.y {
            continue;
        }
        let minor = to_screen(scope, vpu, 0.0, v + 0.5 * v_step).y;
        if minor > ruler.max.y {
            p.line_segment(
                Pos2::new(r.min.x, minor),
                Pos2::new(r.max.x, minor),
                st.metrics.border,
                grid_minor(plot_bg),
            );
        }
        let zero = v.abs() < v_step * 0.5;
        p.line_segment(
            Pos2::new(r.min.x, y),
            Pos2::new(r.max.x, y),
            st.metrics.border,
            if zero {
                st.palette.stroke
            } else {
                grid_major(plot_bg, false)
            },
        );
        let label = format!("{v:.*}", decimals(v_step));
        let size = p.measure_text_family(&label, small, None, FontFamily::Mono);
        let at = Pos2::new(r.min.x + 6.0 * s, y - size.y * 0.5);
        p.rect_filled(
            Rect::from_min_size(at, size).expand(3.0 * s),
            st.rounding.small,
            st.palette.panel,
        );
        p.text_family(
            at,
            &label,
            small,
            st.palette.text_secondary,
            None,
            FontFamily::Mono,
        );
    }
}

/// The times of the selected keys in the ruler, and the number of the one time that they
/// have. The key is where it is while the playhead is somewhere else: this says where.
struct KeyTime {
    /// Across, one for each time.
    ticks: Vec<f32>,
    number: Option<Rect>,
    text: String,
}

/// None where no key is selected, or none in sight. No number under `tag`, the time of
/// the playhead: that says the same there, or is in front.
fn key_time(
    ui: &mut Ui,
    scope: &CanvasScope,
    s: f32,
    state: &CurveEditorState,
    tag: Option<Rect>,
) -> Option<KeyTime> {
    let track = state.doc.tracks.get(state.selected_track)?;
    let keys = state.selection.iter().filter_map(|i| track.keys.get(*i));
    let mut times: Vec<f32> = keys.map(|key| key.t).collect();
    times.sort_by(f32::total_cmp);
    times.dedup();
    let r = scope.rect();
    let left = r.min.x + (VALUES_W * s).min(r.width() * 0.1);
    let across = times
        .iter()
        .map(|t| to_screen(scope, state.value_px, *t, 0.0).x);
    let ticks: Vec<f32> = across.filter(|x| *x >= left && *x <= r.max.x).collect();
    let text = format!("{:.3} s", times.first()?);
    let small = ui.style().fonts.small;
    let size = ui
        .painter()
        .measure_text_family(&text, small, None, FontFamily::Mono);
    let number = match (times.as_slice(), ticks.as_slice()) {
        ([_], [x]) => {
            // After its tick, or before it at the right edge.
            let after = x + 5.0 * s;
            let from = match after + size.x <= r.max.x {
                true => after,
                false => x - 5.0 * s - size.x,
            };
            let top = r.min.y + (AXIS_STRIP_H * s - size.y) * 0.5;
            Some(Rect::from_min_size(Pos2::new(from, top), size))
        }
        _ => None,
    };
    let is_free = |number: &Rect| {
        !tag.is_some_and(|tag| {
            number.max.x + 4.0 * s > tag.min.x && number.min.x - 4.0 * s < tag.max.x
        })
    };
    (!ticks.is_empty()).then_some(KeyTime {
        ticks,
        number: number.filter(is_free),
        text,
    })
}

impl KeyTime {
    fn paint(&self, ui: &mut Ui, scope: &CanvasScope, s: f32, color: Color) {
        let st = ui.style();
        let foot = scope.rect().min.y + AXIS_STRIP_H * s;
        let mut p = ui.painter();
        for x in &self.ticks {
            let tick = Rect::from_min_max(
                Pos2::new(x - st.metrics.border, foot - KEY_TICK * s),
                Pos2::new(x + st.metrics.border, foot),
            );
            p.rect_filled(tick, 0.0, color);
        }
        if let Some(number) = self.number {
            let (small, mono) = (st.fonts.small, FontFamily::Mono);
            p.text_family(number.min, &self.text, small, color, None, mono);
        }
    }
}

/// Decimals a tick label needs at this step — 0.5 wants one, 5 wants none.
fn decimals(step: f32) -> usize {
    if step >= 1.0 {
        0
    } else if step >= 0.1 {
        1
    } else {
        2
    }
}

/// The loop extent: the document's own duration, marked in the ruler and
/// dropped as a dashed line. What a Timeline set to Loop actually replays,
/// stated once and not repeated per track.
fn draw_loop_extent(
    ui: &mut Ui,
    scope: &CanvasScope,
    s: f32,
    state: &CurveEditorState,
    st: &Style,
) {
    let vpu = state.value_px;
    let dur = state.doc.duration();
    if dur <= 0.0 {
        return;
    }
    let r = scope.rect();
    let strip = Rect::from_min_max(r.min, Pos2::new(r.max.x, r.min.y + AXIS_STRIP_H * s));
    let mut p = ui.painter();
    let x = to_screen(scope, vpu, dur, 0.0).x;
    // Behind the end nothing plays: the ground is darker there, under the lines that go on.
    if x < r.max.x {
        let after = Rect::from_min_max(Pos2::new(x.max(r.min.x), strip.max.y), r.max);
        p.rect_filled(after, 0.0, st.palette.input.with_alpha(PAST_END_ALPHA));
    }
    if x >= r.min.x && x <= r.max.x {
        dashed_v_line(
            &mut p,
            x,
            strip.max.y,
            r.max.y,
            st.metrics.border,
            st.palette.text_secondary.with_alpha(LOOP_LINE_ALPHA),
            s,
        );
        p.line_segment(
            Pos2::new(x, strip.min.y),
            Pos2::new(x, strip.max.y),
            2.0 * s,
            st.palette.text_secondary,
        );
    }
}

fn dashed_v_line(p: &mut Painter, x: f32, y0: f32, y1: f32, w: f32, color: Color, s: f32) {
    let dash = 3.0 * s;
    let gap = 4.0 * s;
    let mut y = y0;
    while y < y1 {
        let e = (y + dash).min(y1);
        p.line_segment(Pos2::new(x, y), Pos2::new(x, e), w, color);
        y = e + gap;
    }
}

/// While a gesture is snapping, the grid line it is snapping to lights up —
/// the feedback that tells you snapping is on *without* reading the toolbar.
fn draw_snap_guides(
    ui: &mut Ui,
    scope: &CanvasScope,
    s: f32,
    state: &CurveEditorState,
    st: &Style,
) {
    let vpu = state.value_px;
    let Some(d) = state.drag.as_ref() else { return };
    let snap = state
        .snap
        .effective(ui.ctx().input.modifiers.contains(Modifiers::CTRL));
    if !snap.time && !snap.value {
        return;
    }
    let Some(key) = state
        .doc
        .tracks
        .get(d.track)
        .and_then(|t| t.keys.get(d.anchor))
        .copied()
    else {
        return;
    };
    let r = scope.rect();
    let c = to_screen(scope, vpu, key.t, key.value);
    let mut p = ui.painter();
    let color = st.palette.accent_active.with_alpha(0.7);
    if snap.time {
        p.line_segment(
            Pos2::new(c.x, r.min.y),
            Pos2::new(c.x, r.max.y),
            st.metrics.border,
            color,
        );
    }
    if snap.value {
        p.line_segment(
            Pos2::new(r.min.x, c.y),
            Pos2::new(r.max.x, c.y),
            st.metrics.border,
            color,
        );
    }
    // Committed numbers, at the cursor: the chip says what the release will
    // write, not where the pointer happens to be.
    let chip = format!("{:.3} \u{b7} {:.2}", key.t, key.value);
    let pad = st.spacing.padding;
    let w = p
        .measure_text_family(&chip, st.fonts.body, None, FontFamily::Mono)
        .x
        + pad;
    let h = st.fonts.body * 1.7;
    let cr = Rect::from_min_size(
        Pos2::new(c.x + KEY_HIT * s, c.y - h - KEY_HIT * s),
        Vec2::new(w, h),
    );
    p.rect_filled(cr, st.rounding.small, st.palette.elevated);
    p.rect_stroke(
        cr,
        st.rounding.small,
        st.metrics.border,
        st.palette.stroke_strong,
    );
    p.text_family(
        Pos2::new(cr.min.x + pad * 0.5, cr.center().y - st.fonts.body * 0.62),
        &chip,
        st.fonts.body,
        st.palette.text_mono,
        None,
        FontFamily::Mono,
    );
}

/// The screen direction of key `i`'s tangent on `side`, as a unit vector.
fn arm_dir(scope: &CanvasScope, vpu: f32, track: &Track, i: usize, side: ArmSide) -> Vec2 {
    let slope = match side {
        ArmSide::In => track.in_tangent(i),
        ArmSide::Out => track.out_tangent(i),
    };
    let zoom = scope.zoom();
    let d = Vec2::new(PX_PER_SECOND * zoom, -slope * vpu * zoom);
    let len = (d.x * d.x + d.y * d.y).sqrt().max(1.0e-3);
    let unit = Vec2::new(d.x / len, d.y / len);
    match side {
        ArmSide::Out => unit,
        ArmSide::In => Vec2::new(-unit.x, -unit.y),
    }
}

/// Where an arm's handle sits, in screen pixels.
fn arm_handle(
    scope: &CanvasScope,
    vpu: f32,
    track: &Track,
    i: usize,
    side: ArmSide,
    s: f32,
) -> Option<Pos2> {
    let key = track.keys.get(i)?;
    let c = to_screen(scope, vpu, key.t, key.value);
    let d = arm_dir(scope, vpu, track, i, side);
    Some(Pos2::new(c.x + d.x * ARM_LEN * s, c.y + d.y * ARM_LEN * s))
}

/// Does this side of the key touch a cubic segment? An arm on a linear segment
/// would promise an edit that changes nothing.
fn arm_live(track: &Track, i: usize, side: ArmSide) -> bool {
    match side {
        ArmSide::Out => {
            track.keys.get(i).is_some_and(|k| k.interp == Interp::Cubic) && i + 1 < track.keys.len()
        }
        ArmSide::In => i
            .checked_sub(1)
            .and_then(|p| track.keys.get(p))
            .is_some_and(|k| k.interp == Interp::Cubic),
    }
}

fn track_tint(state: &CurveEditorState, i: usize) -> Color {
    state
        .colors
        .get(&state.doc.tracks[i].slug)
        .copied()
        .unwrap_or_else(|| track_color(i))
}

/// The mark of a key of a track: a form for each, see [`mark_half`].
#[derive(Clone, Copy)]
struct Mark {
    track: usize,
    color: Color,
    /// The dark line around it, which is the ground where it is hollow.
    edge: Color,
    /// Around the one that is selected.
    ring: Option<Color>,
    /// Of a locked track: it cannot be moved.
    is_hollow: bool,
}

impl Mark {
    fn paint(&self, p: &mut Painter, center: Pos2, r: f32) {
        let draw = |p: &mut Painter, r, color| match self.track % 3 {
            0 => p.circle_filled(center, r, color),
            1 => p.rect_filled(
                Rect::from_center_size(center, Vec2::splat(r * 1.85)),
                0.0,
                color,
            ),
            _ => p.convex_polygon_filled(diamond(center, r * 1.25), color),
        };
        if let Some(ring) = self.ring {
            draw(p, r + 3.0, ring);
        }
        draw(p, r + 1.0, self.edge);
        draw(p, r, self.color);
        if self.is_hollow {
            draw(p, r * 0.55, self.edge);
        }
    }
}

#[derive(Clone, Copy)]
struct PlotKey {
    addr: (usize, usize),
    at: Pos2,
}

/// The keys in sight, each where its time and its value are.
fn plot_keys(scope: &CanvasScope, state: &CurveEditorState, s: f32) -> Vec<PlotKey> {
    let mut keys = Vec::new();
    let clip = scope.rect().expand(KEY_HIT * s);
    for (ti, tr) in state.doc.tracks.iter().enumerate() {
        if state.is_hidden(ti) {
            continue;
        }
        for (index, key) in tr.keys.iter().enumerate() {
            let at = to_screen(scope, state.value_px, key.t, key.value);
            if clip.contains(at) {
                keys.push(PlotKey {
                    addr: (ti, index),
                    at,
                });
            }
        }
    }
    keys
}

/// From the middle of the mark of a key to its edge, with the dark line around it. The
/// tracks have three forms, see [`Mark`].
fn mark_half(track: usize, s: f32) -> f32 {
    let r = KEY_R * s;
    1.0 + match track % 3 {
        0 => r,
        1 => r * 0.925,
        _ => r * 1.25,
    }
}

/// The keys that lie on one another, for each such place: those whose marks touch, or are
/// no more than [`PILE_GAP`] apart. The marks are as large at every zoom, so what looks like
/// one key is told as several at every zoom. One key alone is no pile.
fn piles(keys: &[PlotKey], s: f32) -> Vec<(Pos2, Vec<(usize, usize)>)> {
    let mut piles: Vec<(Pos2, usize, Vec<(usize, usize)>)> = Vec::new();
    for key in keys {
        let near = |at: Pos2, track: usize| {
            let reach = mark_half(track, s) + mark_half(key.addr.0, s) + PILE_GAP * s;
            (at.x - key.at.x).abs() < reach && (at.y - key.at.y).abs() < reach
        };
        match piles.iter_mut().find(|(at, track, _)| near(*at, *track)) {
            Some((_, _, pile)) => pile.push(key.addr),
            None => piles.push((key.at, key.addr.0, vec![key.addr])),
        }
    }
    piles.retain(|(_, _, pile)| pile.len() > 1);
    piles.into_iter().map(|(at, _, pile)| (at, pile)).collect()
}

/// The keys where they are drawn: those of which one would cover the other side by side,
/// [`PILE_STEP`] apart and around their place, in their order across. That is more than
/// half a mark: each shows its own edge, and two are seen as two before a pointer is near.
/// The pointer takes them where they are.
fn spread(keys: &[PlotKey], s: f32) -> Vec<PlotKey> {
    let step = PILE_STEP * s;
    // As high as a mark: what is farther apart up or down is seen as it is.
    let reach = 2.0 * KEY_R * s;
    let mut drawn = keys.to_vec();
    let mut is_placed = vec![false; keys.len()];
    for first in 0..keys.len() {
        if is_placed[first] {
            continue;
        }
        let at = keys[first].at;
        let is_there = |i: &usize| {
            let other = keys[*i].at;
            !is_placed[*i] && (other.x - at.x).abs() < step && (other.y - at.y).abs() < reach
        };
        let mut there: Vec<usize> = (first..keys.len()).filter(is_there).collect();
        there.sort_by(|a, b| keys[*a].at.x.total_cmp(&keys[*b].at.x));
        let count = there.len() as f32;
        let center = there.iter().map(|i| keys[*i].at.x).sum::<f32>() / count;
        let middle = (count - 1.0) * 0.5;
        for (n, i) in there.into_iter().enumerate() {
            is_placed[i] = true;
            drawn[i].at.x = center + (n as f32 - middle) * step;
        }
    }
    drawn
}

fn draw_tracks(
    ui: &mut Ui,
    scope: &CanvasScope,
    s: f32,
    selection: Color,
    state: &CurveEditorState,
    st: &Style,
) {
    let vpu = state.value_px;
    let keys = spread(&plot_keys(scope, state, s), s);
    let key_r = KEY_R * s;
    let r = scope.rect();
    let (t0, _) = to_curve(scope, vpu, r.min);
    let (t1, _) = to_curve(scope, vpu, r.max);
    // Unselected tracks first, so the one being edited draws on top.
    let order: Vec<usize> = (0..state.doc.tracks.len())
        .filter(|i| *i != state.selected_track)
        .chain(std::iter::once(state.selected_track))
        .collect();

    for i in order {
        let Some(track) = state.doc.tracks.get(i) else {
            continue;
        };
        if state.is_hidden(i) {
            continue;
        }
        let sel = i == state.selected_track;
        // The keys of a locked track cannot be moved: they have no handles.
        let locked = state.is_locked(i);
        let base = track_tint(state, i);
        // Fills *and* strokes dim together: a dimmed curve with full-strength
        // keys reads as a bug, not as depth.
        let color = match (locked, sel) {
            (true, _) => base.with_alpha(LOCKED),
            (false, true) => base,
            (false, false) => base.with_alpha(DIM),
        };
        let pts = sample_polyline(track, scope, vpu, t0, t1);
        if pts.len() >= 2 {
            let mut p = ui.painter();
            p.polyline(
                &pts,
                if sel {
                    2.5 * s
                } else {
                    st.metrics.edge_accent * s
                },
                color,
            );
        }
        if !sel {
            continue;
        }
        for (k, key) in track.keys.iter().enumerate() {
            let c = to_screen(scope, vpu, key.t, key.value);
            if !r.contains(c) {
                continue;
            }
            let selected = state.is_selected(k);
            // Arms come first so the glyph sits on top of its own handles.
            if selected && !locked {
                let mode = TangentMode::of(&key.tangent);
                for side in [ArmSide::In, ArmSide::Out] {
                    if !arm_live(track, k, side) {
                        continue;
                    }
                    let Some(h) = arm_handle(scope, vpu, track, k, side, s) else {
                        continue;
                    };
                    // A derived mode (Auto/Flat/Linear) still shows where its
                    // slope points — as a *ghost*, which is both an honest
                    // readout and the affordance that makes "drag to shape it"
                    // discoverable (grabbing one promotes the key to User).
                    // Only on a *single* selected key, though: on a
                    // multi-selection the design wants arms to mean "this key
                    // is in an arm mode", and a plot full of ghosts would say
                    // the opposite.
                    let ghost = !mode.has_arms();
                    if ghost && state.selection.len() > 1 {
                        continue;
                    }
                    // A thin grey line and a light dot with a dark ring: what is pulled, and
                    // no second curve. Yellow is the key that it belongs to.
                    let (line, dot) = (st.palette.text_secondary, st.palette.text);
                    let dot_r = ARM_DOT * s;
                    let mut p = ui.painter();
                    p.line_segment(c, h, 1.0 * s, line);
                    p.circle_filled(h, dot_r + 1.5 * s, st.palette.window);
                    match ghost {
                        // Hollow: the shape of the key sets this slope, until it is pulled.
                        true => p.circle_stroke(h, dot_r - 0.75 * s, 1.5 * s, dot),
                        false => p.circle_filled(h, dot_r, dot),
                    }
                }
            }
        }
    }
    let mut p = ui.painter();
    // Each key at its own time and value. Those of the selected track last, on top.
    for on_top in [false, true] {
        for key in keys
            .iter()
            .filter(|key| (key.addr.0 == state.selected_track) == on_top)
        {
            let (ti, index) = key.addr;
            let selected = on_top && state.is_selected(index);
            let mark = Mark {
                track: ti,
                color: track_tint(state, ti),
                edge: st.palette.window,
                // Yellow also where the track is locked: the key is chosen, and hollow says
                // that it stays where it is.
                ring: selected.then_some(selection),
                is_hollow: state.is_locked(ti),
            };
            mark.paint(&mut p, key.at, key_r);
        }
    }
}

/// Where the name of a track is: `lead` after the `end` of the curves, else before it or at
/// the right edge of `view`. Right above its own line, or right below it where another
/// name is or the line of another track goes through. `lines` gives the height of each
/// curve at a place across, its own first.
fn name_place(
    size: Vec2,
    end: f32,
    view: Rect,
    (lead, gap): (f32, f32),
    lines: &[&dyn Fn(f32) -> f32],
    taken: &[Rect],
) -> Rect {
    let after = end + lead;
    let x = match after + size.x + gap <= view.max.x {
        true => after,
        // No room behind the end: before its last key, or at the edge where it is far.
        false => end.min(view.max.x) - 2.0 * gap - size.x,
    };
    let x = x.max(view.min.x + gap);
    // From the highest to the lowest point of each line under the name.
    let bands: Vec<(f32, f32)> = lines
        .iter()
        .map(|line| {
            let across = [0.0, 0.25, 0.5, 0.75, 1.0].map(|part| line(x + size.x * part));
            let top = across.iter().copied().fold(f32::MAX, f32::min);
            let bottom = across.iter().copied().fold(f32::MIN, f32::max);
            (top, bottom)
        })
        .collect();
    let (top, bottom) = bands.first().copied().unwrap_or((view.min.y, view.min.y));
    let step = size.y + 2.0;
    // The nearest to its line that is free: above it first.
    let mut places = (0..6)
        .flat_map(|n| {
            let far = n as f32 * step;
            [top - 4.0 - size.y - far, bottom + 4.0 + far]
        })
        .map(|y| Rect::from_min_size(Pos2::new(x, y), size));
    let is_free = |place: &Rect| {
        let meets = |other: &Rect| {
            let other = other.expand(1.0);
            other.min.x < place.max.x
                && place.min.x < other.max.x
                && other.min.y < place.max.y
                && place.min.y < other.max.y
        };
        // With the air that a line needs to be read beside letters.
        let is_crossed =
            |(top, bottom): &(f32, f32)| *top - 3.0 < place.max.y && place.min.y < *bottom + 3.0;
        place.min.y >= view.min.y
            && place.max.y <= view.max.y
            && !taken.iter().any(meets)
            && !bands.iter().any(is_crossed)
    };
    let first = Rect::from_min_size(Pos2::new(x, (top - 4.0 - size.y).max(view.min.y)), size);
    places.find(is_free).unwrap_or(first)
}

/// The name of each track at the right end of its curve, in its colour: nobody has to match
/// colours with the list. On the ground of the plot, so that no line of the grid goes
/// through the letters.
fn draw_track_names(
    ui: &mut Ui,
    scope: &CanvasScope,
    s: f32,
    state: &CurveEditorState,
    st: &Style,
    lock: Option<TextureId>,
) {
    let vpu = state.value_px;
    let r = scope.rect();
    let view = Rect::from_min_max(
        Pos2::new(r.min.x + VALUES_W * s, r.min.y + AXIS_STRIP_H * s),
        r.max,
    );
    let (font, medium) = (NAME_FONT * s, FontFamily::Medium);
    let end = to_screen(scope, vpu, state.doc.duration(), 0.0).x;
    let mut p = ui.painter();
    let mut taken: Vec<Rect> = Vec::new();
    let is_drawn = |i: &usize| !state.is_hidden(*i) && !state.doc.tracks[*i].keys.is_empty();
    let height = |i: usize, x: f32| {
        let (t, _) = to_curve(scope, vpu, Pos2::new(x, 0.0));
        to_screen(scope, vpu, t, state.doc.tracks[i].sample(t)).y
    };
    // That of the selected track first: it keeps its place where two meet.
    let chosen = state.selected_track;
    let others = (0..state.doc.tracks.len()).filter(|i| *i != chosen);
    let shown: Vec<usize> = std::iter::once(chosen)
        .chain(others)
        .filter(|i| *i < state.doc.tracks.len())
        .filter(is_drawn)
        .collect();
    for &i in &shown {
        let track = &state.doc.tracks[i];
        let words = p.measure_text_family(&track.label, font, None, medium);
        // The lock of a locked one is behind its name: it says why its keys are hollow.
        let lock = lock.filter(|_| state.is_locked(i));
        let lock_w = lock.map_or(0.0, |_| (4.0 + NAME_LOCK) * s);
        let size = Vec2::new(words.x + lock_w, words.y);
        let own = |x: f32| height(i, x);
        let rest = shown.iter().filter(|other| **other != i);
        let rest: Vec<_> = rest.map(|other| move |x: f32| height(*other, x)).collect();
        let mut lines: Vec<&dyn Fn(f32) -> f32> = vec![&own];
        lines.extend(rest.iter().map(|line| line as &dyn Fn(f32) -> f32));
        let room = (NAME_LEAD * s, NAME_GAP * s);
        let place = name_place(size, end, view, room, &lines, &taken);
        // Behind the end the ground is darker.
        let ground = match place.min.x >= end {
            true => st.palette.input.with_alpha(PAST_END_ALPHA),
            false => Color::TRANSPARENT,
        };
        let area = place.expand(2.0 * s);
        p.rect_filled(area, 0.0, st.palette.window);
        p.rect_filled(area, 0.0, ground);
        let color = track_tint(state, i);
        p.text_family(place.min, &track.label, font, color, None, medium);
        if let Some(lock) = lock {
            let middle = Pos2::new(place.max.x - NAME_LOCK * s * 0.5, place.center().y);
            let at = Rect::from_center_size(middle, Vec2::splat(NAME_LOCK * s));
            p.image(at, lock, color);
        }
        taken.push(place);
    }
}

fn diamond(c: Pos2, r: f32) -> Vec<Pos2> {
    vec![
        Pos2::new(c.x, c.y - r),
        Pos2::new(c.x + r, c.y),
        Pos2::new(c.x, c.y + r),
        Pos2::new(c.x - r, c.y),
    ]
}

/// Sample a track across the visible time range, at the curve's own keys plus
/// a screen-space step between them. `Track::sample` is the interpreter's
/// function, never a local reimplementation.
fn sample_polyline(track: &Track, scope: &CanvasScope, vpu: f32, t0: f32, t1: f32) -> Vec<Pos2> {
    if track.keys.is_empty() {
        return Vec::new();
    }
    let dt = SAMPLE_PX / (PX_PER_SECOND * scope.zoom()).max(1.0e-3);
    let mut ts: Vec<f32> = Vec::new();
    let mut t = t0;
    while t < t1 {
        ts.push(t);
        t += dt;
    }
    ts.push(t1);
    // Land on both sides of every visible key. A `Constant` segment ends in a
    // genuine discontinuity: sampling only *at* the key draws the riser as a
    // diagonal across one sample step, so the pair (just-before, exactly-on)
    // is what makes a hold read as a hold.
    let eps = (t1 - t0) * 1.0e-4;
    for k in track
        .keys
        .iter()
        .map(|k| k.t)
        .filter(|k| *k >= t0 && *k <= t1)
    {
        ts.push((k - eps).max(t0));
        ts.push(k);
    }
    ts.sort_by(f32::total_cmp);
    ts.iter()
        .map(|t| to_screen(scope, vpu, *t, track.sample(*t)))
        .collect()
}

fn draw_marquee(ui: &mut Ui, scope: &CanvasScope, state: &CurveEditorState, st: &Style) {
    let vpu = state.value_px;
    let Some(m) = state.marquee else { return };
    if !m.armed {
        return;
    }
    let a = to_screen(scope, vpu, m.start.0, m.start.1);
    let b = to_screen(scope, vpu, m.cur.0, m.cur.1);
    let r = Rect::from_min_max(
        Pos2::new(a.x.min(b.x), a.y.min(b.y)),
        Pos2::new(a.x.max(b.x), a.y.max(b.y)),
    );
    let mut p = ui.painter();
    // Translucent, not glass: the sweep has to reveal the keys it is picking
    // up (the graph canvas learned this the hard way).
    p.rect_filled_translucent(
        r,
        Rounding::ZERO,
        st.palette.accent_active.with_alpha(MARQUEE_FILL_ALPHA),
    );
    p.rect_stroke(
        r,
        Rounding::ZERO,
        st.metrics.border,
        st.palette.accent_active,
    );
}

/// Where the time of the playhead is in the ruler, and its chip. None while it is out of
/// sight.
fn playhead_tag(
    ui: &mut Ui,
    scope: &CanvasScope,
    s: f32,
    state: &CurveEditorState,
) -> Option<(Rect, ValueChip)> {
    let r = scope.rect();
    let x = to_screen(scope, state.value_px, state.playhead, 0.0).x;
    if x < r.min.x - 1.0 || x > r.max.x + 1.0 {
        return None;
    }
    let chip = ValueChip::new(moment(state.playhead));
    let width = chip.size(ui).x;
    let left = (x - width * 0.5)
        .min(r.max.x - width)
        .max(r.min.x + VALUES_W * s);
    let size = Vec2::new(width, (AXIS_STRIP_H - 2.0) * s);
    Some((
        Rect::from_min_size(Pos2::new(left, r.min.y + s), size),
        chip,
    ))
}

/// The playhead: a line with its time in the ruler, and a dot on every visible track
/// where the line crosses it, in that track's colour.
fn draw_playhead(
    ui: &mut Ui,
    scope: &CanvasScope,
    s: f32,
    state: &CurveEditorState,
    st: &Style,
    tag: Option<(Rect, ValueChip)>,
) {
    let Some((place, chip)) = tag else { return };
    let vpu = state.value_px;
    let r = scope.rect();
    let x = to_screen(scope, vpu, state.playhead, 0.0).x;
    ui.painter().line_segment(
        Pos2::new(x, r.min.y),
        Pos2::new(x, r.max.y),
        st.metrics.border,
        st.palette.text,
    );
    chip.paint(ui, place);
    let mut p = ui.painter();
    for (i, v) in state.playhead_readouts() {
        let c = to_screen(scope, vpu, state.playhead, v);
        p.circle_filled(c, 3.0 * s, track_tint(state, i));
    }
}

/// Everything the pointer does inside the plot. Returns the position at which
/// the key menu should open, if this frame's right-click asked for one.
fn interact(
    ui: &mut Ui,
    scope: &CanvasScope,
    s: f32,
    state: &mut CurveEditorState,
) -> Option<Pos2> {
    let vpu = state.value_px;
    let hit_r = KEY_HIT * s;
    let r = scope.rect();
    let input_ctrl = ui.ctx().input.modifiers.contains(Modifiers::CTRL);
    let shift = ui.ctx().input.modifiers.contains(Modifiers::SHIFT);
    let snap = state.snap.effective(input_ctrl);
    let pointer = ui.ctx().input.pointer_pos;
    let pointer_down = ui.ctx().input.pointer_down;

    // Escape abandons whatever is in flight and puts the document back — a
    // canvas gesture, not a bound action, so it is handled here rather than in
    // the keymap and works identically docked and floated.
    if ui.ctx().input.key_pressed(UiKey::Escape) {
        if state.gesture_in_flight() {
            state.cancel_gestures();
            return None;
        }
        state.menu_anchor = None;
    }

    // A live gesture owns the pointer: no hit test can steal it mid-drag.
    if state.arm.is_some() {
        if let Some(p) = pointer {
            let a = state.arm.expect("arm");
            if let Some(key) = state
                .doc
                .tracks
                .get(a.track)
                .and_then(|t| t.keys.get(a.index))
            {
                let (t, v) = to_curve(scope, vpu, p);
                let dt = t - key.t;
                // Value-per-second, the schema's unit. Close to vertical the
                // slope is meaningless, so the arm holds rather than flipping.
                if dt.abs() > MIN_KEY_GAP {
                    state.arm_to((v - key.value) / dt);
                }
            }
        }
        if !pointer_down {
            state.end_arm_drag();
        }
        return None;
    }
    if state.drag.is_some() {
        if let Some(p) = pointer {
            let (t, v) = to_curve(scope, vpu, p);
            state.drag_to(t, v, snap);
        }
        if !pointer_down {
            state.end_drag();
        }
        return None;
    }
    if state.playhead_drag {
        if let Some(p) = pointer {
            state.set_playhead(to_curve(scope, vpu, p).0, snap);
        }
        if !pointer_down {
            state.playhead_drag = false;
        }
        return None;
    }
    if let Some(m) = state.marquee {
        let mut m = m;
        if let Some(p) = pointer {
            m.cur = to_curve(scope, vpu, p);
            let a = to_screen(scope, vpu, m.start.0, m.start.1);
            if (p.x - a.x).abs() > MARQUEE_ARM_PX * s || (p.y - a.y).abs() > MARQUEE_ARM_PX * s {
                m.armed = true;
            }
        }
        state.marquee = Some(m);
        if !pointer_down {
            if m.armed {
                state.select_in_box((m.start.0, m.cur.0), (m.start.1, m.cur.1), m.add);
            }
            state.marquee = None;
        }
        return None;
    }

    // The playhead strip owns the top band, so grabbing the cursor never
    // fights a key that happens to be up there.
    let strip = Rect::from_min_max(r.min, Pos2::new(r.max.x, r.min.y + AXIS_STRIP_H * s));
    let strip_id = ui.alloc_id("curve_playhead_strip");
    ui.name_next("playhead");
    let strip_resp = ui.interact(strip_id, strip);
    if strip_resp.pressed {
        state.playhead_drag = true;
        if let Some(p) = pointer {
            state.set_playhead(to_curve(scope, vpu, p).0, snap);
        }
        return None;
    }

    let ti = state.selected_track;
    let locked = state.is_locked(ti);
    // A snapshot, so hit-testing can read the track while the gestures below
    // write to the document. Keys are `Copy` and a hand-authored curve is
    // small — this is cheaper than threading indices through five closures.
    let track = state.doc.tracks.get(ti).cloned()?;
    let track = &track;
    let mut points = plot_keys(scope, state, s);
    // Arms first: they belong to the selected keys and sit away from them, so
    // grabbing one must not be intercepted by the key it points at. A key that lies under
    // the end of an arm wins: it could not be taken otherwise.
    let on_key = pointer.is_some_and(|p| {
        let on = |key: &PlotKey| {
            let reach = mark_half(key.addr.0, s);
            (key.at.x - p.x).abs() <= reach && (key.at.y - p.y).abs() <= reach
        };
        points.iter().any(on)
    });
    if !locked && !state.is_hidden(ti) && !on_key {
        let single = state.selection.len() == 1;
        let arms: Vec<(usize, ArmSide, Rect)> = state
            .selection
            .iter()
            .filter_map(|k| track.keys.get(*k).map(|_| *k))
            .flat_map(|k| {
                [ArmSide::In, ArmSide::Out]
                    .into_iter()
                    .filter_map(move |side| {
                        (arm_live(track, k, side)
                            && (single || TangentMode::of(&track.keys[k].tangent).has_arms()))
                        .then(|| arm_handle(scope, vpu, track, k, side, s))
                        .flatten()
                        .map(|h| (k, side, Rect::from_center_size(h, Vec2::splat(hit_r * 2.0))))
                    })
            })
            .collect();
        for (k, side, b) in arms {
            let arm_id = ui.alloc_id(("curve_arm", ti, k, side == ArmSide::Out));
            // `keys/3/out`: the tangent handles of the third key.
            let resp = ui.named_in(&["keys", &(k + 1).to_string()], |ui| {
                ui.name_next(if side == ArmSide::Out { "out" } else { "in" });
                ui.interact(arm_id, b)
            });
            if resp.pressed {
                state.begin_arm_drag(ti, k, side);
                return None;
            }
        }
    }

    let piles = piles(&points, s);
    // Those that lie on the selected key, for Tab and for the hint that says so.
    let selected = state.selected_key();
    let is_own = |pile: &&Vec<(usize, usize)>| selected.is_some_and(|key| pile.contains(&key));
    let own = piles.iter().map(|(_, pile)| pile).find(is_own);
    state.pile = own.cloned().unwrap_or_default();
    if let Some(pos) = pointer {
        // The nearest first. Of those on one another, that of the selected track: it is
        // the one that is seen.
        let order = |key: &PlotKey| {
            let far = (key.at.x - pos.x).hypot(key.at.y - pos.y);
            ((far / (PILE_PX * s)) as u32, key.addr.0 != ti, far)
        };
        points.sort_by(|a, b| {
            let (a, b) = (order(a), order(b));
            (a.0, a.1).cmp(&(b.0, b.1)).then(a.2.total_cmp(&b.2))
        });
    }
    let mut hovered_key = None;
    let mut press = None;
    // Where keys lie on one another, by number: a replay points at them so.
    for (n, (at, _)) in piles.iter().enumerate() {
        let id = Id::new(("curve_pile", state.path.as_str(), n));
        let place = Rect::from_center_size(*at, Vec2::splat(2.0 * KEY_R * s));
        ui.named("piles", |ui| {
            ui.name_next(&(n + 1).to_string());
            ui.record(id, WidgetKind::Region, "", place);
        });
    }
    for point in &points {
        let (ti, k) = point.addr;
        let target = Rect::from_center_size(point.at, Vec2::splat(hit_r * 2.0));
        let id = ui.alloc_id(("curve_key", ti, k));
        let name = if ti == state.selected_track {
            "keys".to_string()
        } else {
            format!("keys of {}", state.doc.tracks[ti].slug)
        };
        let response = ui.named(&name, |ui| {
            ui.name_next(&(k + 1).to_string());
            let response = ui.interact(id, target);
            if let Some(node) = ui.record(id, WidgetKind::Region, "", target) {
                node.checked = Some(ti == state.selected_track && state.is_selected(k));
            }
            response
        });
        if response.hovered && hovered_key.is_none() {
            hovered_key = Some(*point);
        }
        if response.pressed && press.is_none() {
            press = Some(*point);
        }
    }
    if let Some(point) = hovered_key {
        let (index, k) = point.addr;
        let tr = &state.doc.tracks[index];
        let key = tr.keys[k];
        let shape = Shape::of(key.interp, TangentMode::of(&key.tangent));
        let pile = piles.iter().find(|(_, pile)| pile.contains(&point.addr));
        let mut group = pile.map_or(vec![point.addr], |(_, pile)| pile.clone());
        group.sort_unstable();
        let text = match group.len() {
            1 => format!(
                "{} · {:.3} s · {:.3} · {}",
                tr.label,
                key.t,
                key.value,
                shape.label()
            ),
            // How many there are is said here, and not beside the keys.
            count => {
                let keys = group.iter().map(|(track, index)| {
                    let track = &state.doc.tracks[*track];
                    (track.label.as_str(), track.keys[*index])
                });
                let keys: Vec<_> = keys.collect();
                let place = match keys.iter().all(|(_, other)| other.t == key.t) {
                    true => format!("at {:.3} s", key.t),
                    false => "here".to_string(),
                };
                let values = keys
                    .iter()
                    .map(|(label, key)| format!("{label} {:.3}", key.value));
                let values: Vec<String> = values.collect();
                format!(
                    "{count} keys {place}\n{}\nTab for the next one, or click its track in Tracks",
                    values.join(" · ")
                )
            }
        };
        show_tooltip_for(
            ui,
            Rect::from_center_size(point.at, Vec2::splat(hit_r * 2.0)),
            &text,
        );
        // Under the pointer Tab cycles them unless a field owns the key.
        if group.len() > 1 && ui.ctx().input.key_pressed(UiKey::Tab) && !ui.ctx().text_has_keys() {
            state.cycle_pile(group, shift);
            ui.ctx_mut().memory.focused_widget = None;
            return None;
        }
    }
    if let Some(point) = press {
        let (track, index) = point.addr;
        if shift && track == ti {
            state.toggle_select(index);
        } else if let Some(p) = pointer {
            state.begin_drag(track, index, to_curve(scope, vpu, p));
        }
        return None;
    }
    let mut menu_at = None;
    if let Some(p) = scope.right_clicked() {
        if let Some(point) = hovered_key {
            let (track, index) = point.addr;
            if track != ti || !state.is_selected(index) {
                state.selected_track = track;
                state.select_only(index);
            }
            state.menu_anchor = Some((p.x, p.y));
            menu_at = Some(p);
        } else {
            state.menu_anchor = None;
        }
    }

    // Double-click on empty plot adds a key; a plain press starts a box
    // select, which is also how an empty sweep deselects.
    let bg = ui.alloc_id("curve_plot_bg");
    ui.name_next("plot");
    let resp = ui.interact(bg, r);
    if resp.double_clicked(ui) && hovered_key.is_none() {
        if let Some(p) = pointer {
            let (t, v) = to_curve(scope, vpu, p);
            let (t, v) = (
                if snap.time {
                    super::curve_editor::snap_to(t, state.time_step)
                } else {
                    t
                },
                if snap.value {
                    super::curve_editor::snap_to(v, state.value_step)
                } else {
                    v
                },
            );
            state.add_key(ti, t, v);
        }
        return menu_at;
    }
    if resp.pressed && hovered_key.is_none() {
        if let Some(p) = pointer {
            // Clicking a dimmed curve selects its track — the editor-wide
            // "click the thing to select it" grammar, so the sidebar is not the
            // only way in. Anything else arms a sweep.
            match track_under(scope, s, state, p) {
                Some(i) => {
                    state.selected_track = i;
                    state.clear_selection();
                }
                None => {
                    let start = to_curve(scope, vpu, p);
                    state.marquee = Some(super::curve_editor::Marquee {
                        start,
                        cur: start,
                        add: shift,
                        armed: false,
                    });
                }
            }
        }
    }
    menu_at
}

/// The topmost *visible, unselected* track whose curve passes within a grab
/// radius of `p`. Vertical distance at the cursor's own time — the curve is a
/// function of t, so that is the whole test.
fn track_under(scope: &CanvasScope, s: f32, state: &CurveEditorState, p: Pos2) -> Option<usize> {
    let vpu = state.value_px;
    let (t, _) = to_curve(scope, vpu, p);
    let grab = 6.0 * s;
    state
        .doc
        .tracks
        .iter()
        .enumerate()
        .filter(|(i, tr)| *i != state.selected_track && !tr.keys.is_empty() && !state.is_hidden(*i))
        .map(|(i, tr)| (i, (to_screen(scope, vpu, t, tr.sample(t)).y - p.y).abs()))
        .filter(|(_, d)| *d <= grab)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

// ── key context menu ────────────────────────────────────────────────────────

/// Right-click menu for the selected keys: interpolation, tangent mode, and
/// the two actions. Every row applies to the whole selection as one entry, and
/// every row carries the number key that does the same thing.
fn key_menu(ui: &mut Ui, state: &mut CurveEditorState, open_at: Option<Pos2>) {
    if state.menu_anchor.is_none() {
        return;
    }
    let f = state.footer();
    if f.count == 0 {
        state.menu_anchor = None;
        return;
    }
    let mut picked = None;
    let active = state.shape();
    crusty_gui::widgets::context_menu_at(ui, "curve_key_menu", open_at, |ui| {
        ui.menu_group_header("Shape");
        for (shape, key) in Shape::ALL.into_iter().zip(SHAPE_KEYS) {
            if ui.menu_choice_with_key(shape.label(), active == Some(shape), Some(&key.to_string()))
            {
                picked = Some(shape);
            }
        }
    });
    if let Some(shape) = picked {
        state.set_shape(shape);
        state.menu_anchor = None;
    }
}

/// What to do when there is nothing to look at. A bare grid is
/// indistinguishable from a broken panel, and double-click-to-add is the one
/// gesture here that nothing else announces — so the empty states are where
/// it gets said.
fn plot_hint(ui: &mut Ui, rect: Rect, state: &CurveEditorState, st: &Style) {
    let (head, sub) = if state.doc.tracks.is_empty() {
        (
            "No tracks yet".to_string(),
            "Use Add Track to start a curve".to_string(),
        )
    } else {
        match state.doc.tracks.get(state.selected_track) {
            Some(t) if t.keys.is_empty() => (
                format!("No keys on \u{201c}{}\u{201d}", t.label),
                "Double-click the plot to add one".to_string(),
            ),
            _ => return,
        }
    };
    let mut p = ui.painter();
    let w = p.measure_text(&head, st.fonts.body, None).x;
    p.text(
        Pos2::new(
            rect.center().x - w * 0.5,
            rect.center().y - st.fonts.body * 1.4,
        ),
        &head,
        st.fonts.body,
        st.palette.text_secondary,
        None,
    );
    let w = p.measure_text(&sub, st.fonts.body, None).x;
    p.text(
        Pos2::new(rect.center().x - w * 0.5, rect.center().y),
        &sub,
        st.fonts.body,
        st.palette.text_secondary,
        None,
    );
}

// ── keyboard ────────────────────────────────────────────────────────────────

const SHAPE_KEYS: [char; 6] = ['4', '7', '2', '1', '5', '9'];

/// Keep the old shortcuts for cubic interpolation and tangent operations.
fn numeric_shortcut(key: char, f: &FooterState) -> Option<CurveShortcut> {
    if f.count == 0 {
        return None;
    }
    if let Some(i) = SHAPE_KEYS.iter().position(|k| key == *k) {
        return Some(CurveShortcut::Shape(Shape::ALL[i]));
    }
    match key {
        '3' => Some(CurveShortcut::Cubic),
        '6' if f.tangent_enabled => Some(CurveShortcut::Break),
        '8' if f.tangent_enabled => Some(CurveShortcut::Flatten),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CurveShortcut {
    Shape(Shape),
    Cubic,
    Break,
    Flatten,
}

fn handle_panel_keys(
    ui: &Ui,
    state: &mut CurveEditorState,
    handle_shortcuts: bool,
    out: &mut CurveEditorOutput,
) {
    let input = &ui.ctx().input;
    if ui.ctx().text_has_keys() || ui.ctx().modal_any_open() || state.rename.is_some() {
        // A focused text field owns the keyboard: Del must delete a character.
        return;
    }
    if input.key_pressed(UiKey::Char('f')) {
        if input.modifiers == Modifiers::SHIFT {
            state.frame_track();
        } else if input.modifiers.is_empty() {
            state.frame_all();
        }
    }
    // The key menu's digits are the panel's in both hosting modes: nothing in
    // the editor keymap binds a bare digit, and they only do anything with
    // keys selected — the same condition that puts the menu on screen.
    if input.modifiers.is_empty() {
        let f = state.footer();
        for d in ['1', '2', '3', '4', '5', '6', '7', '8', '9'] {
            if input.key_pressed(UiKey::Char(d)) {
                match numeric_shortcut(d, &f) {
                    Some(CurveShortcut::Shape(shape)) => state.set_shape(shape),
                    Some(CurveShortcut::Cubic) => state.set_selection_interp(Interp::Cubic),
                    Some(CurveShortcut::Break) => state.set_selection_tangent(TangentMode::Break),
                    Some(CurveShortcut::Flatten) => state.flatten_selection(),
                    None => {}
                }
            }
        }
    }
    if !handle_shortcuts {
        return;
    }
    let ctrl = input.modifiers == Modifiers::CTRL;
    if ctrl && input.key_pressed(UiKey::Char('z')) {
        state.undo();
    }
    if (ctrl && input.key_pressed(UiKey::Char('y')))
        || (input.modifiers == Modifiers::CTRL.union(Modifiers::SHIFT)
            && input.key_pressed(UiKey::Char('z')))
    {
        state.redo();
    }
    if ctrl && input.key_pressed(UiKey::Char('s')) {
        out.save_requested = true;
    }
    if input.key_pressed(UiKey::Delete) {
        state.delete_selection();
    }
}

#[cfg(test)]
mod tests {

    use super::super::panel_input_tests::Screen;
    use crusty_gui::input::Event;

    fn curve_screen(mut doc: CurveDoc) -> Option<Screen<CurveEditorState>> {
        doc.tracks[0].keys[0].interp = Interp::Cubic;
        doc.tracks[0].keys[0].tangent = Tangent::User { tangent: 1.0 };
        let mut state = CurveEditorState::from_doc(doc, "test.curve");
        state.select_only(0);
        Screen::new(state, |ui, rect, state, assets| {
            curve_editor_panel(
                ui,
                rect,
                CurveEditorPanelCtx {
                    state,
                    assets,
                    icons: &Default::default(),
                    focused: true,
                    handle_shortcuts: true,
                    selection_outline: ui.style().palette.text,
                },
            );
        })
    }

    #[test]
    fn separate_drags() {
        let Some(mut screen) = curve_screen(doc()) else {
            return;
        };
        for field in ["Keys/Slope", "Keys/Time"] {
            if field == "Keys/Time" {
                screen.state.doc.tracks[0].keys[0].t = 0.01;
            }
            for i in 0..2 {
                let p = screen.point(field);
                screen.frame(vec![Event::PointerMoved(p)]);
                screen.button(p, true);
                if field == "Keys/Time" && i == 1 {
                    screen.frame(vec![Event::PointerMoved(p - Vec2::new(120.0, 0.0))]);
                }
                let end = p + Vec2::new(
                    if field == "Keys/Time" && i == 0 {
                        -60.0
                    } else {
                        30.0
                    },
                    0.0,
                );
                screen.frame(vec![Event::PointerMoved(end)]);
                screen.frame(vec![Event::PointerMoved(end + Vec2::new(10.0, 0.0))]);
                screen.button(end, false);
                screen.frame(vec![]);
                assert_eq!(screen.state.stack.undo_len(), i + 1, "{field}");
            }
            screen.state.undo();
            screen.state.undo();
        }
    }

    #[test]
    fn empty_track_loses_focus() {
        let Some(mut screen) = curve_screen(doc()) else {
            return;
        };
        screen.click("Tracks/add track");
        assert!(screen.state.adding_track);
        screen.click("Fit all");
        assert!(!screen.state.adding_track);
    }

    #[test]
    fn tab_in_details() {
        let mut doc = doc();
        let mut twin = Track::new("other", "Other");
        twin.keys = doc.tracks[0].keys.clone();
        doc.tracks.push(twin);
        let Some(mut screen) = curve_screen(doc) else {
            return;
        };
        screen.click("Keys/Value");
        let p = screen.point("piles/1");
        screen.frame(vec![Event::PointerMoved(p)]);
        assert!(screen.ctx.text_focused());
        screen.key(UiKey::Tab, Modifiers::empty());
        assert_eq!(screen.state.selected_key(), Some((0, 0)));
    }

    use super::*;
    use crate::engine::editor::curve_editor::CurveEditorState;
    use curve_asset::{CurveDoc, Key, Tangent, Track};

    fn doc() -> CurveDoc {
        let mut d = CurveDoc::default();
        let mut t = Track::new("h", "H");
        t.keys = vec![
            Key {
                t: 0.0,
                value: -1.0,
                interp: Interp::Linear,
                tangent: Tangent::Auto,
            },
            Key {
                t: 2.0,
                value: 3.0,
                interp: Interp::Linear,
                tangent: Tangent::Auto,
            },
        ];
        d.tracks = vec![t];
        d
    }

    #[test]
    fn keys_on_one_another_are_one_pile_at_their_own_place() {
        let at = [0.0, 3.0, 40.0, 5.0];
        let keys: Vec<PlotKey> = (0..4)
            .map(|track| PlotKey {
                addr: (track, 0),
                at: Pos2::new(at[track], 0.0),
            })
            .collect();
        let piles = piles(&keys, 1.0);
        assert_eq!(piles.len(), 1, "a key alone is no pile");
        assert_eq!(piles[0].0, Pos2::ZERO, "it is where its first key is");
        assert_eq!(piles[0].1, vec![(0, 0), (1, 0), (3, 0)]);
    }

    #[test]
    fn keys_at_one_place_are_drawn_side_by_side() {
        let key = |track: usize, x: f32, y: f32| PlotKey {
            addr: (track, 0),
            at: Pos2::new(x, y),
        };
        // Two of which one covers the other, one that is clear of them, one far away.
        let keys = [
            key(0, 10.0, 5.0),
            key(1, 11.0, 15.0),
            key(2, 19.0, 5.0),
            key(3, 80.0, 5.0),
        ];
        let drawn = spread(&keys, 1.0);
        let across: Vec<f32> = drawn.iter().map(|key| key.at.x).collect();
        assert_eq!(across, [6.5, 14.5, 19.0, 80.0]);
        let down: Vec<f32> = drawn.iter().map(|key| key.at.y).collect();
        assert_eq!(down, [5.0, 15.0, 5.0, 5.0], "each at its value");
        // Three are around their place, and as far apart at every scale of the UI.
        let three = [key(0, 0.0, 0.0), key(1, 0.0, 1.0), key(2, 0.0, 0.0)];
        let across: Vec<f32> = spread(&three, 2.0).iter().map(|key| key.at.x).collect();
        assert_eq!(across, [-16.0, 0.0, 16.0]);
        // One above the other with air between them stays where it is.
        let apart = [key(0, 10.0, 5.0), key(1, 10.0, 20.0)];
        let across: Vec<f32> = spread(&apart, 1.0).iter().map(|key| key.at.x).collect();
        assert_eq!(across, [10.0, 10.0]);
    }

    #[test]
    fn marks_that_touch_are_a_pile_and_marks_with_air_between_are_not() {
        let pair = |apart: f32| {
            let keys = [(0, 0.0), (1, apart)].map(|(track, x)| PlotKey {
                addr: (track, 0),
                at: Pos2::new(x, 0.0),
            });
            piles(&keys, 1.0).len()
        };
        // A circle and a square: 7.5 and about 7 from the middle to the edge.
        let touch = mark_half(0, 1.0) + mark_half(1, 1.0);
        assert_eq!(pair(touch - 1.0), 1, "one lies on the other");
        assert_eq!(pair(touch + PILE_GAP - 0.1), 1, "no air to see between");
        assert_eq!(pair(touch + PILE_GAP + 0.1), 0);
        // The marks are as large at every zoom: so is what tells them apart.
        assert!(mark_half(2, 1.0) > mark_half(0, 1.0));
    }

    #[test]
    fn the_name_of_a_track_is_behind_the_end_or_before_it_and_off_its_line() {
        let view = Rect::from_min_max(Pos2::new(40.0, 20.0), Pos2::new(400.0, 300.0));
        let size = Vec2::new(40.0, 12.0);
        let flat = |_: f32| 100.0;
        // Room behind the end: there, above the line.
        let room = (30.0, 8.0);
        let behind = name_place(size, 300.0, view, room, &[&flat], &[]);
        assert_eq!(behind.min, Pos2::new(330.0, 84.0));
        // A second track that ends at the same height: its name is below the line.
        let second = name_place(size, 300.0, view, room, &[&flat], &[behind]);
        assert_eq!(second.min, Pos2::new(330.0, 104.0));
        // The line of another track is where the name would be: below its own line then,
        // and below that one too if it is there.
        let above = |_: f32| 90.0;
        let under = name_place(size, 300.0, view, room, &[&flat, &above], &[]);
        assert_eq!(under.min, Pos2::new(330.0, 104.0));
        let near = |_: f32| 108.0;
        let clear = name_place(size, 300.0, view, room, &[&flat, &above, &near], &[]);
        assert!(clear.max.y <= 90.0 - 3.0 || clear.min.y >= 108.0 + 3.0);
        // No room behind: before the end, over the highest of the line there.
        let rising = |x: f32| 300.0 - x * 0.5;
        let before = name_place(size, 380.0, view, room, &[&rising], &[]);
        assert_eq!(before.max.x, 364.0);
        assert!(before.max.y < rising(364.0));
        // The end is far right of the view: at the edge. At the top of the view: below.
        let high = |_: f32| 24.0;
        let edge = name_place(size, 900.0, view, room, &[&high], &[]);
        assert_eq!(edge.max.x, 384.0);
        assert_eq!(edge.min.y, 28.0);
    }

    #[test]
    fn the_number_of_a_step_is_clear_of_the_bar_at_the_end() {
        // No end in sight: after its line.
        assert_eq!(tick_label(100.0, 30.0, None, 1.0), Some(104.0));
        assert_eq!(tick_label(100.0, 30.0, Some(300.0), 1.0), Some(104.0));
        // The step is the end: 6 px after the bar.
        assert_eq!(tick_label(100.0, 30.0, Some(100.0), 1.0), Some(107.0));
        // The bar would go through the number, or touch it.
        assert_eq!(tick_label(100.0, 30.0, Some(120.0), 1.0), None);
        assert_eq!(tick_label(100.0, 30.0, Some(138.0), 1.0), None);
        assert_eq!(tick_label(100.0, 30.0, Some(99.0), 1.0), Some(106.0));
        assert_eq!(tick_label(100.0, 30.0, Some(142.0), 1.0), Some(104.0));
    }

    #[test]
    fn tick_steps_are_nice_and_never_too_fine() {
        for min in [0.003_f32, 0.02, 0.3, 1.0, 3.0, 47.0, 1200.0] {
            let s = nice_step(min);
            assert!(s >= min, "{s} < {min}");
            let m = s / 10.0_f32.powf(s.log10().floor());
            assert!(
                [1.0, 2.0, 5.0].iter().any(|k| (k - m).abs() < 1e-3),
                "{s} is not a 1/2/5 step (mantissa {m})"
            );
        }
        // Degenerate input answers rather than dividing by zero.
        assert_eq!(nice_step(0.0), 1.0);
        assert_eq!(decimals(5.0), 0);
        assert_eq!(decimals(0.5), 1);
        assert_eq!(decimals(0.05), 2);
    }

    /// A fit puts every key on screen with margin, centred, and never
    /// exceeds the canvas zoom limit.
    #[test]
    fn fit_view_frames_every_key() {
        let st = CurveEditorState::from_doc(doc(), "t.curve");
        let size = Vec2::new(800.0, 600.0);
        let (view, vpu) = fit_view(&st, size);
        let scope_min = view.pan;
        let scope_max = view.pan + size / view.zoom;
        for k in st.doc.tracks[0].keys.iter() {
            let (x, y) = (k.t * PX_PER_SECOND, -k.value * vpu);
            assert!(x >= scope_min.x && x <= scope_max.x, "t {} off screen", k.t);
            assert!(
                y >= scope_min.y && y <= scope_max.y,
                "v {} off screen",
                k.value
            );
        }
        assert!(view.zoom <= ZOOM_MAX + 1e-4);
        // The first key is so far from the value labels that the time of the playhead,
        // which stands over it, covers none of them.
        let margin = -scope_min.x * view.zoom;
        assert!((margin - FIRST_TIME).abs() < 0.001);
        // Behind the end there is room for the names of the tracks.
        let end = (st.doc.duration() * PX_PER_SECOND - scope_min.x) * view.zoom;
        assert!(size.x - end >= NAMES_ROOM - 0.001);
        // A plot so wide that a tenth of it is more than that room: the curve takes nine tenths.
        let wide = Vec2::new(2000.0, 600.0);
        let (wide_view, _) = fit_view(&st, wide);
        assert!((wide_view.zoom * st.doc.duration() * PX_PER_SECOND / wide.x - 0.90).abs() < 0.001);

        // An empty document still gets a usable scale rather than NaN.
        let empty = CurveEditorState::from_doc(CurveDoc::default(), "e.curve");
        let (v, vpu) = fit_view(&empty, size);
        assert!(v.zoom.is_finite() && v.zoom > 0.0);
        assert!(v.pan.x.is_finite() && v.pan.y.is_finite());
        assert!(
            (VALUE_PX_MIN..=VALUE_PX_MAX).contains(&vpu),
            "value scale stays sane: {vpu}"
        );
    }

    /// Fit track answers about one track, not the document: a second track
    /// living an order of magnitude away must not flatten the one being
    /// edited.
    #[test]
    fn fit_track_frames_only_the_selected_track() {
        let mut st = CurveEditorState::from_doc(doc(), "t.curve");
        st.add_track("Big").expect("added");
        st.doc.tracks[1].keys = vec![
            Key {
                t: 0.0,
                value: 0.0,
                interp: Interp::Linear,
                tangent: Tangent::Auto,
            },
            Key {
                t: 40.0,
                value: 900.0,
                interp: Interp::Linear,
                tangent: Tangent::Auto,
            },
        ];
        st.selected_track = 0;
        st.frame_track();
        let all = {
            let mut s2 = CurveEditorState::from_doc(st.doc.clone(), "t.curve");
            s2.frame_all();
            fit_view(&s2, Vec2::new(800.0, 600.0))
        };
        let one = fit_view(&st, Vec2::new(800.0, 600.0));
        assert!(
            one.0.zoom > all.0.zoom,
            "one track fills more of the plot horizontally: {:?} vs {:?}",
            one.0,
            all.0
        );
        assert!(
            one.1 > all.1,
            "…and vertically: the value scale is per fit, not a constant ({} vs {})",
            one.1,
            all.1
        );
    }

    /// Track colours come off the ramp, start on the Float pin hue (a track
    /// *is* a float pin) and adjacent tracks are distinct — the sidebar bar,
    /// the curve and the playhead chip are the same lookup, so a collision
    /// would make two tracks unreadable in three places at once.
    #[test]
    fn track_colors_are_ramp_entries_and_neighbours_differ() {
        let ramp = ramp();
        assert_eq!(
            track_color(0),
            ramp[FLOAT_HUE].bright,
            "track 0 is the Float hue"
        );
        let mut seen = Vec::new();
        for i in 0..24 {
            let c = track_color(i);
            assert!(
                ramp.iter().any(|h| h.bright == c),
                "track {i} is not a ramp hue"
            );
            assert_ne!(c, track_color(i + 1), "tracks {i} and {} collide", i + 1);
            if i < 12 {
                assert!(
                    !seen.contains(&c),
                    "hue repeats before all twelve are spent"
                );
                seen.push(c);
            }
        }
    }

    #[test]
    fn numeric_shortcuts_match_the_menu_even_on_a_linear_key() {
        let mut f = FooterState::empty();
        assert_eq!(numeric_shortcut('1', &f), None);
        f.count = 1;
        for (digit, shape) in SHAPE_KEYS.into_iter().zip(Shape::ALL) {
            assert_eq!(
                numeric_shortcut(digit, &f),
                Some(CurveShortcut::Shape(shape))
            );
        }
        assert_eq!(numeric_shortcut('3', &f), Some(CurveShortcut::Cubic));
        assert_eq!(numeric_shortcut('6', &f), None);
        assert_eq!(numeric_shortcut('8', &f), None);
        f.tangent_enabled = true;
        assert_eq!(numeric_shortcut('6', &f), Some(CurveShortcut::Break));
        assert_eq!(numeric_shortcut('8', &f), Some(CurveShortcut::Flatten));
        assert_eq!(numeric_shortcut('0', &f), None);
    }
}
