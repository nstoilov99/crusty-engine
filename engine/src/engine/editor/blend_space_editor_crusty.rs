//! Blend space preview, draggable input and sample points, and editable axis and sample rows.

use super::asset_browser::AssetBrowserPanel;
use super::asset_docs::{
    split_bar,
    transport::{Transport, Wish},
};
use super::asset_field_crusty::AssetSlot;
use super::document_frame::{section, DocumentFrame};
use super::graph_editor::GraphEditorState;
use super::mesh_editor_crusty::ORBIT_FRAME_HINTS;
use super::row_layout::{label_width, END_W};
use crate::engine::assets::{asset_type::AssetType, AssetId};
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key as UiKey, Modifiers};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::style::Style;
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    field_pair, quantity, splitter_color, Button, CollapsingHeader, ComboBox, DragValue, FormRow,
    Label, Note, Popup, SelectableValue, TextEdit,
};
use std::collections::HashMap;

use super::anim_preview_crusty::{skinned_preview_pane, PreviewPaneCtx};
use super::blend_space_editor::{BlendSpaceEditorState, CanvasMenu, Field, FieldEvent};
use super::blend_space_preview::{clamp_split, DEFAULT_SPLIT, MIN_PANE};
use super::theme::tokens::{asset_color, grid_major, grid_minor};
use super::widgets::segmented_control;
use crate::engine::animation::blend_space::{BlendAxis, BlendSample, BlendSpaceDoc};
use crate::engine::assets::import::asset_label;

// Base metrics at UI scale 1.0; multiplied by the panel's `s` before use.
/// The preview/plot splitter's drawn height and its (taller) grab target.
const SPLITTER_H: f32 = 6.0;
const SPLITTER_HIT: f32 = 14.0;
/// Margins the plot frame leaves in the canvas for the axis labels: the
/// Y column (name, arrows, range) on the left, the X row underneath, the
/// Ctrl hint / readout on top.
pub const MARGIN_L: f32 = 56.0;
pub const MARGIN_B: f32 = 48.0;
pub const MARGIN_R: f32 = 16.0;
pub const MARGIN_T: f32 = 36.0;
/// Height of the one-axis strip.
pub const STRIP_H: f32 = 120.0;
const SAMPLE_R: f32 = 10.0;
/// Half-size of a sample's hit box.
const SAMPLE_HIT: f32 = 12.0;
const ARROW_LEN: f32 = 22.0;
const ARROW_HEAD: f32 = 6.0;
const ARROW_GAP: f32 = 8.0;
const TOAST_MS: f32 = 1800.0;

/// What the panel wants the host to do after the frame. Save is the host's
/// job — only it can reach the caches a written `.blendspace` invalidates.
#[derive(Default)]
pub struct BlendSpaceEditorOutput {
    pub save_requested: bool,
}

pub struct BlendSpaceEditorPanelCtx<'a> {
    pub state: &'a mut BlendSpaceEditorState,
    pub graphs: &'a HashMap<String, GraphEditorState>,
    pub icons: &'a HashMap<String, TextureId>,
    pub assets: &'a mut AssetBrowserPanel,
    pub float_thumbs: Option<&'a HashMap<AssetId, TextureId>>,
    /// Mesh paths used for automatic preview selection.
    pub mesh_assets: &'a [String],
    /// The preview render target's id in *this window's* crusty registry
    /// (`None` until the host registered it).
    pub texture: Option<TextureId>,
    /// `selection.outline` from the live theme (crusty's `Style` has none).
    pub selection_outline: Color,
    /// This tab is the focused tab of its dock (gates keyboard editing).
    pub focused: bool,
    /// True in float windows — the panel handles undo/redo/save/delete
    /// itself. False when docked, where `EditorAction` routing owns them.
    pub handle_shortcuts: bool,
}

pub fn blend_space_editor_panel(
    ui: &mut Ui,
    tab_rect: Rect,
    ctx: BlendSpaceEditorPanelCtx,
) -> BlendSpaceEditorOutput {
    let BlendSpaceEditorPanelCtx {
        state,
        mesh_assets,
        graphs,
        texture,
        selection_outline,
        focused,
        handle_shortcuts,
        icons,
        assets,
        float_thumbs,
    } = ctx;
    let mut out = BlendSpaceEditorOutput::default();
    let path = state.path.clone();
    let panel_id = Id::new(("blend_space_editor", &path));
    state.shown = true;
    state.tick_preview(mesh_assets);
    let frame = DocumentFrame {
        path: &path,
        kind: "Blend Space",
        icon: icons.get("blend-space").copied(),
        color: "animation",
        hints: &[
            ("", "Drag the diamond to preview"),
            ("Shift", "Move freely"),
            ("Esc", "Clear preview"),
            ORBIT_FRAME_HINTS[0],
            ORBIT_FRAME_HINTS[3],
        ],
    };
    let fields = AssetFields {
        icons,
        assets,
        float_thumbs,
    };
    let mut both = (state, fields);
    frame.show(
        ui,
        tab_rect,
        &mut both,
        |ui, column, (state, fields)| {
            let s = ui.style().metrics.row_height / 22.0;
            let split = if !state.doc.is_2d() && state.preview.split == DEFAULT_SPLIT {
                1.0 - 170.0 * s / column.height().max(1.0)
            } else {
                state.preview.split
            };
            let (pane, bar, plot) = split_column(column, split, s);
            preview_pane(ui, pane, panel_id, state, texture, fields, focused);
            splitter(ui, bar, column, s, state);
            canvas(ui, plot, s, selection_outline, state);
            draw_toast(ui, plot, state);
        },
        |ui, (state, fields)| {
            let h = ui.style().metrics.control_height;
            section(ui, "Axes", |ui| {
                let mut count = state.doc.axis_count;
                FormRow::new("Dimensions").show(ui, |ui| {
                    let wide = ui.available_size().x >= 192.0;
                    let labels = if wide {
                        ["1D (one value)", "2D (two values)"]
                    } else {
                        ["1D", "2D"]
                    };
                    let rect = ui.allocate(Vec2::new(ui.available_size().x, h));
                    if let Some(i) = segmented_control(
                        ui,
                        "bs_axis_count",
                        rect,
                        &labels,
                        usize::from(state.doc.is_2d()),
                        true,
                    ) {
                        count = i as u32 + 1;
                    }
                });
                state.set_axis_count(count);
                for axis in 0..state.doc.active_axes().len() {
                    ui.named(if axis == 0 { "x axis" } else { "y axis" }, |ui| {
                        axis_fields(ui, state, axis, graphs)
                    });
                }
            });
            if let Err(e) = &state.compiled {
                Note::new(e).warning().show(ui);
            }
            state.row_hover = None;
            ui.name_next("samples");
            section(ui, "Samples", |ui| samples(ui, state, fields));
        },
    );
    if focused {
        let state = both.0;
        handle_panel_keys(ui, state, handle_shortcuts, &mut out);
    }
    out
}

struct AssetFields<'a> {
    icons: &'a HashMap<String, TextureId>,
    assets: &'a mut AssetBrowserPanel,
    float_thumbs: Option<&'a HashMap<AssetId, TextureId>>,
}
fn axis_fields(
    ui: &mut Ui,
    state: &mut BlendSpaceEditorState,
    axis: usize,
    graphs: &HashMap<String, GraphEditorState>,
) {
    let mut a = state.doc.axes[axis].clone();
    let label = match (state.doc.is_2d(), axis) {
        (false, _) => "Driven by",
        (true, 0) => "X driven by",
        _ => "Y driven by",
    };
    let mut picked = None;
    let field = Field::AxisParam(axis);
    let edit_id = ui.alloc_id(("custom parameter", axis));
    let editing = ui.ctx().memory.data_get::<bool>(edit_id).copied();
    FormRow::new(label)
        .name("Driven by")
        .help("Float parameter in the animation graph")
        .show(ui, |ui| {
            if let Some(first) = editing {
                let mut text = state.text_buffer(field, a.param_name());
                let o = TextEdit::new(&mut text)
                    .request_focus(first)
                    .width(ui.available_size().x)
                    .show_full(ui);
                let value = state.text_event(
                    field,
                    a.param_name(),
                    text,
                    o.focused,
                    o.submitted,
                    o.cancelled,
                );
                if o.cancelled || o.submitted || (!first && !o.focused) {
                    ui.ctx_mut().memory.data_remove::<bool>(edit_id);
                    picked = value;
                } else {
                    ui.ctx_mut().memory.data_insert(edit_id, false);
                }
                return;
            }
            let current = a.param_name();
            ComboBox::new("parameters")
                .selected_text(current)
                .width(ui.available_size().x)
                .show_ui(ui, |ui| {
                    let mut options: std::collections::BTreeSet<&str> = graphs
                        .values()
                        .filter(|g| g.domain.is_animation())
                        .flat_map(|g| g.doc.variables.iter())
                        .filter(|v| v.ty == node_graph_types::PinType::Float)
                        .map(|v| v.slug.as_str())
                        .collect();
                    options.insert(current);
                    let mut chosen = current;
                    for slug in options {
                        if SelectableValue::new(&mut chosen, slug, slug)
                            .show(ui)
                            .clicked
                            && slug != current
                        {
                            picked = Some(slug.to_owned());
                        }
                    }
                    ui.separator();
                    if ui.menu_item("Enter Name") {
                        ui.ctx_mut().memory.data_insert(edit_id, true);
                    }
                    if ui.menu_item("Use Axis Label") {
                        picked = Some(String::new());
                    }
                });
        });
    if let Some(param) = picked {
        if a.name == a.param_name() && !param.is_empty() {
            a.name.clone_from(&param);
        }
        a.param = param;
        state.set_axis(axis, a.clone(), "Set graph parameter");
    }
    let linked = a.param_name() == a.name;
    let label = if axis == 0 {
        "Axis Label"
    } else {
        "Y Axis Label"
    };
    let field_x = ui.cursor().x + label_width(ui.available_size().x);
    CollapsingHeader::new(label)
        .default_open(!linked)
        .show(ui, |ui| {
            let field = Field::AxisName(axis);
            let current = if linked { "" } else { &a.name };
            let mut text = state.text_buffer(field, current);
            let o = FormRow::new("Label")
                .label_width(field_x - ui.cursor().x)
                .help("Leave blank to use the graph parameter")
                .show(ui, |ui| {
                    TextEdit::new(&mut text)
                        .hint("Same as parameter")
                        .width(ui.available_size().x)
                        .show_full(ui)
                })
                .inner;
            if let Some(name) =
                state.text_event(field, current, text, o.focused, o.submitted, o.cancelled)
            {
                let param = a.param_name().to_owned();
                a.name = if name.is_empty() { param.clone() } else { name };
                a.param = param;
                state.set_axis(axis, a.clone(), "Set axis label");
            }
        });
    let min = Field::AxisMin(axis);
    let max = Field::AxisMax(axis);
    let (lo, hi) = pair(
        ui,
        "Min / max",
        ("Minimum", min, a.min),
        ("Maximum", max, a.max),
    );
    let grid = Field::AxisGrid(axis);
    let divisions = FormRow::new("Grid divisions")
        .help("Snap positions along the axis. 1 to 32 divisions.")
        .show(ui, |ui| {
            number(ui, "Grid divisions", grid, a.grid_divisions as f32)
        })
        .inner;
    for (field, label, input) in [
        (min, "minimum", lo),
        (max, "maximum", hi),
        (grid, "grid divisions", divisions),
    ] {
        let write = |a: &mut BlendAxis, v: f32| match field {
            Field::AxisMin(_) => a.min = v,
            Field::AxisMax(_) => a.max = v,
            _ => a.grid_divisions = v.round().max(1.0) as u32,
        };
        match input.event(state) {
            FieldEvent::Live(v) => write(&mut state.doc.axes[axis], v),
            FieldEvent::Commit { from, to } => {
                let mut before = state.doc.axes[axis].clone();
                write(&mut before, from);
                write(&mut state.doc.axes[axis], to);
                state.record_axis(axis, before, &format!("Set {label}"));
            }
            FieldEvent::None => {}
        }
    }
}

fn samples(ui: &mut Ui, state: &mut BlendSpaceEditorState, fields: &mut AssetFields) {
    let st = ui.style();
    let w = ui.available_size().x;
    let h = st.metrics.control_height;
    let two = state.doc.is_2d();
    let mut delete = None;
    if state.doc.samples.is_empty() {
        Label::new("Use Add Sample above the preview to choose a clip.")
            .wrap(true)
            .color(st.palette.text_secondary)
            .show(ui);
    }
    for i in 0..state.doc.samples.len() {
        ui.named(&(i + 1).to_string(), |ui| {
            let sample = state.doc.samples[i].clone();
            let id = ui.alloc_id(("sample", i));
            let row = Rect::from_min_size(ui.cursor(), Vec2::new(w, h));
            let hover = ui.contains_pointer(row);
            if hover {
                state.row_hover = Some(i);
                if ui.ctx().input.pointer_pressed {
                    state.selection = Some(i);
                }
            }
            if state.selection == Some(i) {
                ui.painter().selected_row(row, st.rounding.small, &st);
            } else if hover || state.hovered == Some(i) {
                ui.painter().hovered_row(row, st.rounding.small, &st);
            }
            let left = label_width(w);
            let compact = w - left - END_W < 150.0;
            let name_w = if compact { 42.0 } else { left };
            let button =
                Rect::from_min_size(row.min + Vec2::new(4.0, 0.0), Vec2::new(name_w - 8.0, h));
            let summary = if compact {
                (i + 1).to_string()
            } else {
                caption(&sample, i, two)
            };
            let shown = ui.painter().elide(
                &summary,
                st.fonts.body,
                button.width() - 12.0,
                crusty_gui::text::Elide::End,
            );
            ui.name_next("select");
            if Button::new(shown)
                .tooltip(format!(
                    "Edit Sample {}\n{}",
                    i + 1,
                    caption(&sample, i, two)
                ))
                .at(button)
                .ghost()
                .show(ui)
                .clicked
            {
                state.selection = Some(i);
            }
            let delete_rect = Rect::from_min_size(row.max - Vec2::splat(h), Vec2::splat(h));
            ui.named("Clip", |ui| {
                ui.name_next("remove");
                let tint = if ui.contains_pointer(delete_rect) {
                    st.palette.danger_text
                } else {
                    st.palette.text_secondary
                };
                if Button::new("")
                    .icon(fields.icons.get("delete").copied())
                    .icon_tint(tint)
                    .ghost()
                    .at(delete_rect)
                    .tooltip("Delete Sample (Delete)")
                    .show(ui)
                    .clicked
                {
                    delete = Some(i);
                }
            });
            let slot = AssetSlot {
                is_compact: true,
                window_thumbs: fields.float_thumbs,
                ..AssetSlot::new(id.with("clip"), "Clip", &[AssetType::Animation])
            };
            let pick = FormRow::new("")
                .warning(
                    sample
                        .clip
                        .is_empty()
                        .then_some("Choose a clip for this sample"),
                )
                .label_width(name_w)
                .name("clip")
                .show(ui, |ui| {
                    slot.show(ui, &sample.clip, fields.assets, fields.icons)
                })
                .inner;
            if let Some(clip) = pick.filter(|x| *x != sample.clip) {
                state.set_sample(
                    i,
                    BlendSample {
                        clip,
                        clip_name: None,
                        ..sample.clone()
                    },
                    "Set sample clip",
                );
            }
            if state.selection != Some(i) {
                return;
            }
            let names = state.clip_names(&sample.clip);
            if names.len() > 1 {
                let current = sample.clip_name.clone().unwrap_or_else(|| names[0].clone());
                let mut new = current.as_str();
                FormRow::new("Clip name").show(ui, |ui| {
                    ComboBox::new("take")
                        .selected_text(&current)
                        .width(ui.available_size().x)
                        .show_ui(ui, |ui| {
                            for n in names {
                                SelectableValue::new(&mut new, n.as_str(), n).show(ui);
                            }
                        });
                });
                if current != new {
                    let clip_name = (new != names[0]).then(|| new.to_string());
                    state.set_sample(
                        i,
                        BlendSample {
                            clip_name,
                            ..sample.clone()
                        },
                        "Set clip name",
                    );
                }
            }
            let x = ("X", Field::SampleX(i), sample.x);
            let y = ("Y", Field::SampleY(i), sample.y);
            let rate = ("Rate", Field::SampleRate(i), sample.rate_scale);
            let label = if two {
                "X / Y".into()
            } else {
                format!("{} / rate", state.doc.axes[0].name)
            };
            let (first, second) = pair(ui, &label, x, if two { y } else { rate });
            let extra = two.then(|| {
                FormRow::new("Rate")
                    .show(ui, |ui| number(ui, rate.0, rate.1, rate.2))
                    .inner
            });
            for input in [Some(first), Some(second), extra].into_iter().flatten() {
                let write = |sm: &mut BlendSample, v: f32| match input.field {
                    Field::SampleX(_) => sm.x = v,
                    Field::SampleY(_) => sm.y = v,
                    _ => sm.rate_scale = v,
                };
                match input.event(state) {
                    FieldEvent::Live(v) => write(&mut state.doc.samples[i], v),
                    FieldEvent::Commit { from, to } => {
                        let mut before = state.doc.samples[i].clone();
                        write(&mut before, from);
                        write(&mut state.doc.samples[i], to);
                        let label = if input.field == rate.1 {
                            "Set rate"
                        } else {
                            "Move sample"
                        };
                        state.record_sample(i, before, label);
                    }
                    FieldEvent::None => {}
                }
            }
        });
    }
    if let Some(i) = delete {
        state.remove_sample(i);
    }
}

struct NumberEdit {
    field: Field,
    before: f32,
    after: f32,
    pressed: bool,
}

impl NumberEdit {
    fn event(&self, state: &mut BlendSpaceEditorState) -> FieldEvent {
        state.numeric_event(self.field, self.before, self.after, self.pressed)
    }
}

fn pair(
    ui: &mut Ui,
    label: &str,
    a: (&str, Field, f32),
    b: (&str, Field, f32),
) -> (NumberEdit, NumberEdit) {
    FormRow::new(label)
        .warning(
            (matches!(a.1, Field::AxisMin(_)) && a.2 >= b.2)
                .then_some("Maximum must be greater than minimum"),
        )
        .show(ui, |ui| {
            field_pair(
                ui,
                |ui| number(ui, a.0, a.1, a.2),
                |ui| number(ui, b.0, b.1, b.2),
            )
        })
        .inner
}

fn number(ui: &mut Ui, label: &str, field: Field, before: f32) -> NumberEdit {
    let mut after = before;
    let value = DragValue::new(&mut after)
        .speed(0.01)
        .width(ui.available_size().x);
    let value = match field {
        Field::AxisGrid(_) => value
            .range(1.0..=32.0)
            .range_line(true)
            .speed(0.1)
            .decimals(0),
        Field::SampleRate(_) => value.unit("×"),
        Field::Smoothing => value.unit("s").range(0.0..=5.0).range_line(true),
        _ => value.range(-1.0e6..=1.0e6).decimals(2),
    };
    ui.name_next(label);
    let pressed = value.show(ui).pressed;
    NumberEdit {
        field,
        before,
        after,
        pressed,
    }
}

fn preview_settings(ui: &mut Ui, state: &mut BlendSpaceEditorState, fields: &mut AssetFields) {
    let before = state.doc.input_smoothing;
    let edit = FormRow::new("Smoothing")
        .help("Time to smooth changes in the input, in seconds")
        .show(ui, |ui| number(ui, "Smoothing", Field::Smoothing, before))
        .inner;
    match edit.event(state) {
        FieldEvent::Live(v) => state.doc.input_smoothing = v,
        FieldEvent::Commit { from, to } => {
            state.doc.input_smoothing = to;
            state.record_smoothing(from);
        }
        FieldEvent::None => {}
    }
    let tip = state.preview.mesh.as_deref().map_or_else(
        || "Choose a mesh with a matching skeleton".to_string(),
        |p| format!("Currently previewing {p}"),
    );
    let chosen = FormRow::new("Preview mesh").help(&tip).show(ui, |ui| {
        let slot = AssetSlot {
            window_thumbs: fields.float_thumbs,
            is_compact: true,
            empty_label: "Automatic",
            ..AssetSlot::new(
                ui.alloc_id("mesh"),
                "mesh",
                &[AssetType::Mesh, AssetType::Model],
            )
        };
        slot.show(ui, &state.doc.preview_mesh, fields.assets, fields.icons)
    });
    if let Some(mesh) = chosen.inner {
        state.set_preview_mesh(mesh);
    }
}

// ── preview pane + splitter (ticket 08) ─────────────────────────────────────

/// Split the canvas into (preview pane, splitter bar, plot) at
/// `split` (clamped so both panes keep [`MIN_PANE`]).
pub fn split_column(column: Rect, split: f32, s: f32) -> (Rect, Rect, Rect) {
    let frac = clamp_split(split, column.height(), (MIN_PANE + SPLITTER_H * 0.5) * s);
    let y = column.min.y + column.height() * frac;
    let half = SPLITTER_H * s * 0.5;
    let pane = Rect::from_min_max(column.min, Pos2::new(column.max.x, y - half));
    let bar = Rect::from_min_max(
        Pos2::new(column.min.x, y - half),
        Pos2::new(column.max.x, y + half),
    );
    let plot = Rect::from_min_max(Pos2::new(column.min.x, y + half), column.max);
    (pane, bar, plot)
}

/// The draggable bar between the preview and the plot; the fraction is
/// session state on the preview.
fn splitter(ui: &mut Ui, bar: Rect, column: Rect, s: f32, state: &mut BlendSpaceEditorState) {
    let st = ui.style();
    let id = ui.alloc_id(("bs_splitter", state.path.as_str()));
    // The grab target is taller than the drawn bar — a 6 px line is hard
    // to catch; the panes underneath only see presses, so overlap is safe.
    let hit = Rect::from_center_size(bar.center(), Vec2::new(bar.width(), SPLITTER_HIT * s));
    ui.name_next("split");
    let resp = ui.interact(id, hit);
    ui.record(id, WidgetKind::Splitter, "split", hit);
    if resp.pressed {
        if let Some(p) = ui.ctx().input.pointer_pos {
            let frac = (p.y - column.min.y) / column.height().max(1.0);
            state.preview.split =
                clamp_split(frac, column.height(), (MIN_PANE + SPLITTER_H * 0.5) * s);
        }
    }
    state.preview.split_drag = resp.pressed;
    let line = splitter_color(ui.ctx_mut(), id, resp.hovered, resp.pressed);
    let mut p = ui.painter();
    p.rect_filled(bar, 0.0, st.palette.panel);
    let y = bar.center().y;
    p.line_segment(
        Pos2::new(bar.min.x, y),
        Pos2::new(bar.max.x, y),
        st.metrics.border,
        line,
    );
    // A short grip in the middle so the bar reads as draggable.
    let gw = 24.0 * s;
    let c = bar.center();
    p.rect_filled(
        Rect::from_center_size(c, Vec2::new(gw, 2.0 * s)),
        1.0 * s,
        match resp.pressed {
            true => line,
            false => st.palette.text_disabled,
        },
    );
}

/// The shared 3D preview, with editable axes in the playback bar.
fn preview_pane(
    ui: &mut Ui,
    rect: Rect,
    panel_id: Id,
    state: &mut BlendSpaceEditorState,
    texture: Option<TextureId>,
    fields: &mut AssetFields,
    focused: bool,
) {
    let st = ui.style();
    let h = st.metrics.control_height;
    let s = st.metrics.row_height / 22.0;
    let icons = fields.icons;
    let mut input = state.preview_input();
    let (bar, mut view) = split_bar(ui, rect);
    let pv = &mut state.preview;
    let time = pv.time();
    let keys = focused
        && !ui.ctx().input_blocked_by_modal()
        && !ui.ctx().text_was_focused()
        && ui.ctx().input.modifiers.is_empty();
    let (wish, mut left) = Transport {
        id: panel_id.with("transport"),
        is_running: pv.playing,
        is_looped: pv.looping,
        now: time,
        length: pv.length,
        blocked: (pv.status.is_some() || pv.length <= 0.0)
            .then_some("Choose a playable clip and matching mesh"),
    }
    .controls(ui, bar, icons, keys, false);
    match wish {
        Some(Wish::PlayOrPause) => {
            if !pv.playing && time >= pv.length {
                pv.seek(0.0, input);
            }
            pv.playing ^= true;
        }
        Some(Wish::Loop(on)) => {
            if !on {
                let running = pv.playing;
                pv.seek(time, input);
                pv.playing = running;
            }
            pv.looping = on;
        }
        Some(Wish::ToStart) => pv.seek(0.0, input),
        Some(Wish::GoTo(t)) => pv.seek(t, input),
        None => {}
    }
    let frame = Rect::from_center_size(
        Pos2::new(rect.max.x - h * 0.5 - 8.0, bar.center().y),
        Vec2::splat(h),
    );
    ui.name_next("frame");
    let pressed = Button::new("")
        .at(frame)
        .icon(icons.get("focus").copied())
        .ghost()
        .tooltip("Frame (F)")
        .blocked(pv.status.as_deref())
        .show(ui)
        .clicked;
    let mut controls = bar;
    let axes = state.doc.active_axes();
    if frame.min.x - left < 220.0 + axes.len() as f32 * 120.0 {
        (controls, view) = split_bar(ui, view);
        left = controls.min.x + 8.0;
    }
    let right = if controls == bar {
        frame.min.x
    } else {
        controls.max.x - 4.0
    };
    let top = controls.center().y - h * 0.5;
    let settings = panel_id.with("settings");
    ui.name_next("Preview");
    let menu = Button::new("Preview")
        .caret()
        .open(Popup::is_open(ui, settings))
        .at(Rect::from_min_size(
            Pos2::new(right - 88.0, top),
            Vec2::new(84.0, h),
        ))
        .tooltip("Preview Settings\nSmoothing and preview mesh")
        .show(ui);
    if menu.clicked {
        Popup::toggle(ui, settings);
    }
    let x = right - 202.0;
    ui.name_next("Add sample");
    let add = Button::new("Add Sample")
        .tooltip("Add at the preview point or in the widest gap if occupied")
        .blocked(
            axes.iter()
                .any(|a| a.min >= a.max)
                .then_some("Fix the axis range first"),
        )
        .icon(icons.get("add").copied())
        .at(Rect::from_min_size(Pos2::new(x, top), Vec2::new(108.0, h)))
        .show(ui);
    let width = ((x - left) / axes.len() as f32).min(172.0);
    let mut edited = false;
    for (i, axis) in axes.iter().enumerate() {
        let start = left + i as f32 * width;
        let area = Rect::from_min_size(Pos2::new(start, top), Vec2::new((width - 8.0).max(0.0), h));
        let label = if width >= 136.0 {
            &axis.name
        } else if i == 0 {
            "X"
        } else {
            "Y"
        };
        let label_w = (width - 100.0).clamp(16.0, 68.0);
        super::pick_list::name_text(
            ui,
            start,
            area,
            label_w - 4.0,
            label,
            st.palette.text_secondary,
        );
        let field = Rect::from_min_max(area.min + Vec2::new(label_w, 0.0), area.max);
        ui.run_at(
            field,
            Direction::TopDown,
            panel_id.with(("preview axis", i)),
            UiOptions {
                padding: Vec2::ZERO,
                spacing: 0.0,
            },
            |ui| {
                let speed = if ui.ctx().input.modifiers.contains(Modifiers::SHIFT) {
                    0.01
                } else {
                    0.1
                };
                ui.name_next(if i == 0 { "preview X" } else { "preview Y" });
                edited |= DragValue::new(&mut input[i])
                    .range(axis.min.min(axis.max)..=axis.min.max(axis.max))
                    .range_line(true)
                    .speed(speed)
                    .width(ui.available_size().x)
                    .decimals(2)
                    .min_decimals(2)
                    .show_full(ui)
                    .changed;
            },
        );
    }
    if let Some(gpu) = &mut pv.gpu {
        let first = gpu.size.0 == 0 || gpu.size.1 == 0;
        if first || pressed || (keys && ui.ctx().input.key_pressed(UiKey::Char('f'))) {
            gpu.size = ui.ctx().pixel_size(view);
            gpu.orbit_pitch = 10.0_f32.to_radians();
            gpu.frame();
            if let Some(skeleton) = &pv.skeleton {
                let (min, max) = skeleton
                    .model_space
                    .iter()
                    .map(|m| m.w_axis.truncate())
                    .fold(
                        (glam::Vec3::splat(f32::MAX), glam::Vec3::splat(f32::MIN)),
                        |(lo, hi), pos| (lo.min(pos), hi.max(pos)),
                    );
                let size = max - min;
                let aspect = view.width() / view.height().max(1.0);
                if size.is_finite() && size.z > 0.01 {
                    gpu.orbit_target = (min + max) * 0.5;
                    gpu.orbit_distance = size.z.max(size.x.hypot(size.y) / aspect.max(0.1)) * 1.6;
                }
            }
        }
    }
    ui.painter()
        .rect_filled(view, 0.0, super::anim_preview_crusty::PREVIEW_BG);
    if let (Some(gpu), Some(skeleton)) = (&pv.gpu, &pv.skeleton) {
        ground(ui, view, gpu, &skeleton.model_space);
    }
    skinned_preview_pane(
        ui,
        view,
        s,
        panel_id.with("bs_preview"),
        PreviewPaneCtx {
            gpu: pv.gpu.as_mut(),
            texture,
            status: pv.status.as_deref(),
            chip: None,
            icons,
            camera_hints: false,
            chip_sub: None,
            playing: None,
            time,
        },
    );
    if edited {
        state.set_preview(input);
    }
    if add.clicked {
        state.add_at_preview(input);
    }
    Popup::new(settings, menu.rect, 358.0)
        .opener(menu.id)
        .show(ui, |ui| preview_settings(ui, state, fields));
}

/// A metre grid in the same camera as the preview. The transparent target
/// goes over it so grid lines never cross the character.
fn ground(
    ui: &mut Ui,
    view: Rect,
    gpu: &super::mesh_editor::MeshPreviewState,
    joints: &[glam::Mat4],
) {
    use crusty_gui::paint::PaintCmd;
    use glam::Vec3;

    if gpu.camera_position().z <= 0.0 || view.height() <= 0.0 {
        return;
    }
    let project = gpu.compute_view_projection(view.width() / view.height());
    let screen = |point| {
        let p = project.project_point3(point);
        (0.0..1.0)
            .contains(&p.z)
            .then(|| view.center() + Vec2::new(p.x * view.width(), p.y * view.height()) * 0.5)
    };
    let tint = ui.style().palette.text_secondary;
    ui.ctx_mut().paint.push(PaintCmd::PushClip(view));
    let mut painter = ui.painter();
    for x in -6..=6 {
        for y in -6..=6 {
            let at = Vec3::new(x as f32, y as f32, 0.0);
            let Some(a) = screen(at) else { continue };
            for step in [Vec3::X, Vec3::Y] {
                let fade = (1.0 - (at + step * 0.5).length() / 6.0).max(0.0);
                if let Some(b) = screen(at + step).filter(|_| fade > 0.0) {
                    painter.line_segment(a, b, 1.0, tint.with_alpha(0.16 * fade));
                }
            }
        }
    }
    // A soft contact patch follows the low joints and fades when they lift.
    let mut center = Vec3::ZERO;
    let mut weight = 0.0;
    for joint in joints {
        let p = joint.w_axis.truncate();
        let contact = (1.0 - p.z.abs() / 0.2).max(0.0);
        center += p * contact;
        weight += contact;
    }
    if weight > 0.0 {
        center /= weight;
        center.z = 0.0;
        for ring in 1..=12 {
            let radius = ring as f32 * 0.045;
            let points = (0..32)
                .map(|i| {
                    let (s, c) = (std::f32::consts::TAU * i as f32 / 32.0).sin_cos();
                    screen(center + Vec3::new(c, s, 0.0) * radius)
                })
                .collect::<Option<Vec<_>>>();
            if let Some(points) = points {
                painter
                    .convex_polygon_filled(points, Color::BLACK.with_alpha(0.06 * weight.min(1.0)));
            }
        }
    }
    ui.ctx_mut().paint.push(PaintCmd::PopClip);
}

// ── canvas ──────────────────────────────────────────────────────────────────

/// The plot frame: the canvas rect minus the margins the axis labels live
/// in. `left` is the Y-label column width (the caller measures it so a
/// long axis name gets room). One axis: a strip of fixed height centred in
/// the frame, keeping the same left/bottom margins.
pub fn plot_rect(doc: &BlendSpaceDoc, canvas: Rect, left: f32, s: f32) -> Rect {
    let min = canvas.min + Vec2::new(left, MARGIN_T * s);
    let max = canvas.max - Vec2::new(MARGIN_R * s, MARGIN_B * s);
    let frame = Rect::from_min_max(min, Pos2::new(max.x.max(min.x), max.y.max(min.y)));
    if doc.is_2d() {
        frame
    } else {
        let h = (STRIP_H * s).min(frame.height());
        Rect::from_center_size(frame.center(), Vec2::new(frame.width(), h))
    }
}

fn norm(a: &BlendAxis, v: f32) -> f32 {
    let span = a.max - a.min;
    if span.abs() < 1e-6 {
        0.5
    } else {
        (v - a.min) / span
    }
}

/// Axis units → screen: min at the left/bottom edge of `plot`, max at the
/// right/top. `y` is the strip's centreline for one axis.
pub fn doc_to_screen(doc: &BlendSpaceDoc, plot: Rect, p: [f32; 2]) -> Pos2 {
    let y = if doc.is_2d() {
        plot.max.y - norm(&doc.axes[1], p[1]) * plot.height()
    } else {
        plot.center().y
    };
    Pos2::new(plot.min.x + norm(&doc.axes[0], p[0]) * plot.width(), y)
}

/// Screen → axis units (unclamped). One-axis spaces report `y = 0`.
pub fn screen_to_doc(doc: &BlendSpaceDoc, plot: Rect, p: Pos2) -> [f32; 2] {
    let ax = &doc.axes[0];
    let x = ax.min + ((p.x - plot.min.x) / plot.width().max(1e-3)) * (ax.max - ax.min);
    let y = if doc.is_2d() {
        let ay = &doc.axes[1];
        ay.min + ((plot.max.y - p.y) / plot.height().max(1e-3)) * (ay.max - ay.min)
    } else {
        0.0
    };
    [x, y]
}

/// The plot region under the preview pane: a fixed plot frame that
/// stretches with the panel.
fn canvas(ui: &mut Ui, rect: Rect, s: f32, selection: Color, state: &mut BlendSpaceEditorState) {
    let st = ui.style();
    let name_w = if state.doc.is_2d() {
        ui.painter()
            .measure_text(&state.doc.axes[1].name, st.fonts.body, None)
            .x
    } else {
        0.0
    };
    let max_label = state
        .doc
        .samples
        .iter()
        .enumerate()
        .map(|(i, sm)| {
            ui.painter()
                .measure_text(&caption(sm, i, state.doc.is_2d()), st.fonts.body, None)
                .x
        })
        .fold(0.0_f32, f32::max)
        .min(160.0);
    let margin = (max_label * 0.5 + 12.0 * s)
        .max(24.0 * s)
        .min(rect.width() * 0.25);
    // Keep endpoint captions and dots clear of the Y axis title.
    let left = if state.doc.is_2d() {
        (name_w + st.spacing.padding * 2.0).max(48.0 * s) + margin
    } else {
        margin
    }
    .max(MARGIN_L * s)
    .min(rect.width() * 0.32);
    let inset = Rect::from_min_max(
        rect.min,
        Pos2::new(rect.max.x - (margin - MARGIN_R * s).max(0.0), rect.max.y),
    );
    let plot = plot_rect(&state.doc, inset, left, s);
    ui.run_at(
        rect,
        Direction::TopDown,
        Id::new("blend_space_canvas").with(state.path.as_str()),
        UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        },
        |ui| {
            ui.set_clip(rect.intersect(ui.clip_rect()));
            ui.painter().rect_filled(rect, 0.0, st.palette.window);
            // Interact first, draw second: a drag renders where it landed.
            interact(ui, rect, plot, s, state);
            let y_labels =
                Rect::from_min_size(rect.min, Vec2::new((left - margin).max(0.0), rect.height()));
            draw_frame_and_grid(ui, plot, y_labels, s, state, &st);
            if state.doc.is_2d() {
                draw_triangulation(ui, plot, s, state, &st);
            }
            draw_samples(ui, plot, s, selection, state, &st);
        },
    );
    canvas_menu(ui, state);
}

/// Everything the pointer does on the canvas: primary presses on samples
/// and the background, a right press for the menu.
fn interact(ui: &mut Ui, canvas: Rect, plot: Rect, s: f32, state: &mut BlendSpaceEditorState) {
    let input = &ui.ctx().input;
    let ctrl = input.modifiers.contains(Modifiers::CTRL);
    let shift = input.modifiers.contains(Modifiers::SHIFT);
    let pointer = input.pointer_pos;
    let pointer_down = input.pointer_down;
    let pressed = input.pointer_pressed;
    let right_pressed = input.right_pressed;
    let escape = input.key_pressed(UiKey::Escape);
    let modal = ui.ctx().modal_any_open();
    let text_focused = ui.ctx().text_focused();
    state.hovered = None;

    // Escape: abandon the gesture in flight, else drop the preview point.
    // A canvas gesture, not a bound action, so it works docked and floated.
    if escape && !modal && !text_focused {
        if state.drag.is_some() {
            state.cancel_drag();
        } else if state.preview_drag {
            state.preview_drag = false;
        } else {
            state.clear_preview();
        }
        return;
    }
    let to_doc = |doc: &BlendSpaceDoc, p: Pos2| screen_to_doc(doc, plot, p);

    // A live gesture owns the pointer: no hit test can steal it mid-drag.
    if state.drag.is_some() {
        if let Some(p) = pointer {
            let d = to_doc(&state.doc, p);
            state.drag_to(d, !shift);
        }
        if !pointer_down {
            state.end_drag();
        }
        return;
    }
    if state.preview_drag {
        if let Some(p) = pointer {
            let d = to_doc(&state.doc, p + Vec2::new(0.0, state.marker_offset));
            state.set_preview(d);
        }
        if !pointer_down {
            state.preview_drag = false;
        }
        return;
    }

    let hit_r = SAMPLE_HIT * s;
    // A separate handle leaves a sample directly under the preview editable.
    let marker = preview_marker(state, plot, s);
    let handle = Rect::from_center_size(marker, Vec2::splat(2.0 * hit_r));
    let id = ui.alloc_id("preview point");
    ui.name_next("preview point");
    let preview = ui.interact(id, handle);
    ui.record(id, WidgetKind::Region, "Preview point", handle);
    if preview.hovered {
        ui.tooltip_for(handle, "Drag to preview (Esc to clear)");
    }
    if preview.pressed && pressed && !modal {
        state.preview_drag = true;
        state.marker_offset =
            doc_to_screen(&state.doc, plot, state.preview_input()).y - pointer.unwrap_or(marker).y;
        state.set_preview(state.preview_input());
        return;
    }
    let mut hits: Vec<(usize, Rect)> = state
        .doc
        .samples
        .iter()
        .enumerate()
        .map(|(i, sm)| {
            let c = doc_to_screen(&state.doc, plot, [sm.x, sm.y]);
            (i, Rect::from_center_size(c, Vec2::splat(hit_r * 2.0)))
        })
        .collect();
    // The nearest sample wins where the larger hit areas overlap.
    if let Some(p) = pointer {
        hits.sort_by(|(_, a), (_, b)| {
            let d = |r: &Rect| {
                let v = r.center() - p;
                v.x * v.x + v.y * v.y
            };
            d(b).total_cmp(&d(a))
        });
    }
    let mut press: Option<usize> = None;
    for (i, b) in &hits {
        let id = ui.alloc_id(("bs_sample", *i));
        // A sample's point on the plot: `points/2`.
        let resp = ui.named("points", |ui| {
            ui.name_next(&(i + 1).to_string());
            let resp = ui.interact(id, *b);
            if let Some(node) = ui.record(id, WidgetKind::Region, "", *b) {
                node.checked = Some(state.selection == Some(*i));
            }
            resp
        });
        if resp.hovered {
            state.hovered = Some(*i);
        }
        if resp.hovered && pressed && !modal {
            press = Some(*i);
        }
    }
    if let (Some(i), false) = (state.hovered, pointer_down) {
        let sm = &state.doc.samples[i];
        let name = if sm.clip.is_empty() {
            "(no clip)".to_string()
        } else {
            asset_label(&sm.clip).to_string()
        };
        let text = if state.doc.is_2d() {
            format!(
                "{name}  \u{00B7}  {} {:.2}  {} {:.2}",
                state.doc.axes[0].name, sm.x, state.doc.axes[1].name, sm.y
            )
        } else {
            format!("{name}  \u{00B7}  {} {:.2}", state.doc.axes[0].name, sm.x)
        };
        if let Some((_, b)) = hits.iter().find(|(k, _)| *k == i) {
            let rate = quantity(sm.rate_scale, "×");
            crusty_gui::widgets::show_tooltip_for(ui, *b, &format!("{text}\nRate {rate}"));
        }
    }

    // Right press: the menu for what is under the pointer. A right press
    // that dismissed another transient surface hands its position on
    // (`context_menu_for`'s rule) so dismiss-and-reopen is one gesture.
    let right = if right_pressed && ui.contains_pointer(canvas) {
        pointer
    } else {
        ui.ctx().modal_reopen_at().filter(|p| canvas.contains(*p))
    };
    if let Some(p) = right {
        ui.ctx_mut().take_modal_reopen();
        let sample = hits
            .iter()
            .rev()
            .find(|(_, b)| b.contains(p))
            .map(|(i, _)| *i);
        if sample.is_some() {
            state.selection = sample;
        }
        let at = to_doc(&state.doc, p);
        state.menu = Some(CanvasMenu {
            open_at: Some([p.x, p.y]),
            at,
            sample,
            snap: !shift,
        });
        return;
    }

    if let Some(i) = press {
        if ctrl {
            let sm = &state.doc.samples[i];
            let d = [sm.x, sm.y];
            state.marker_offset = 0.0;
            state.preview_drag = true;
            state.set_preview(d);
        } else {
            state.begin_drag(i);
        }
        return;
    }
    // Dragging empty plot space also previews.
    let Some(p) = pointer.filter(|_| ui.contains_pointer(canvas)) else {
        return;
    };
    if pressed && !modal && !state.preview.split_drag {
        if ctrl || plot.contains(p) {
            let d = to_doc(&state.doc, p);
            state.marker_offset = 0.0;
            state.preview_drag = true;
            state.set_preview(d);
        } else {
            state.selection = None;
        }
    }
}

/// The right-click menu: "Add sample here" on the background, "Delete
/// sample" on a sample, and the preview point (set here / clear) — the
/// discoverable route to what Ctrl+click does.
fn canvas_menu(ui: &mut Ui, state: &mut BlendSpaceEditorState) {
    let Some(mut m) = state.menu else { return };
    let open_at = m.open_at.take().map(|a| Pos2::new(a[0], a[1]));
    state.menu = Some(m);
    let has_preview = state.preview_point.is_some();
    let (mut add, mut delete, mut preview, mut clear) = (false, false, false, false);
    crusty_gui::widgets::context_menu_at(
        ui,
        ("bs_canvas_menu", state.path.as_str()),
        open_at,
        |ui| {
            if m.sample.is_none() {
                add = ui.menu_item("Add Sample Here");
            }
            preview = ui.menu_item("Set Preview Point Here");
            if has_preview {
                clear = ui.menu_item("Clear Preview Point");
            }
            if m.sample.is_some() {
                ui.separator();
                delete = ui.menu_item_danger("Delete Sample", Some("Delete"), None);
            }
        },
    );
    if add {
        state.add_sample_at(m.at, m.snap);
        state.menu = None;
    }
    if preview {
        state.set_preview(m.at);
        state.menu = None;
    }
    if delete {
        if let Some(i) = m.sample {
            state.remove_sample(i);
        }
        state.menu = None;
    }
    if clear {
        state.clear_preview();
        state.menu = None;
    }
}

/// The frame, its grid, and the axis labels in the margins around it.
fn draw_frame_and_grid(
    ui: &mut Ui,
    frame: Rect,
    y_labels: Rect,
    s: f32,
    state: &BlendSpaceEditorState,
    st: &Style,
) {
    let doc = &state.doc;
    let bg = st.palette.panel;
    let small = st.fonts.body;
    let mut p = ui.painter();
    p.rect_filled(frame, 0.0, bg);

    let ax = &doc.axes[0];
    for i in 1..ax.grid_divisions.clamp(1, 64) {
        let x = frame.min.x + frame.width() * i as f32 / ax.grid_divisions as f32;
        p.line_segment(
            Pos2::new(x, frame.min.y),
            Pos2::new(x, frame.max.y),
            st.metrics.border,
            grid_minor(bg),
        );
    }
    if doc.is_2d() {
        let ay = &doc.axes[1];
        for j in 1..ay.grid_divisions.clamp(1, 64) {
            let y = frame.min.y + frame.height() * j as f32 / ay.grid_divisions as f32;
            p.line_segment(
                Pos2::new(frame.min.x, y),
                Pos2::new(frame.max.x, y),
                st.metrics.border,
                grid_minor(bg),
            );
        }
    } else {
        // One axis: the strip's centreline is where the samples sit.
        let y = frame.center().y;
        p.line_segment(
            Pos2::new(frame.min.x, y),
            Pos2::new(frame.max.x, y),
            st.metrics.border,
            grid_major(bg, false),
        );
    }
    p.rect_stroke(frame, 0.0, st.metrics.border, grid_major(bg, true));

    // Margin labels: range ends in mono at the plot's corners, the axis name
    // (and the parameter it reads, when that differs) centred on the edge
    // between a pair of arrows — the mockup's "← Yaw →".
    let mono = FontFamily::Mono;
    let secondary = st.palette.text_secondary;
    let fmt = |v: f32| {
        format!("{v:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    };
    let below = frame.max.y + small * 0.4;
    let count = ax.grid_divisions.clamp(1, 64);
    let skip = ((count as f32 * 42.0 / frame.width().max(1.0)).ceil() as u32).max(1);
    for i in 0..=count {
        if i != count && i % skip != 0 {
            continue;
        }
        let f = i as f32 / count as f32;
        let label = fmt(ax.min + (ax.max - ax.min) * f);
        let width = p.measure_text_family(&label, small, None, mono).x;
        let x = frame.min.x + frame.width() * f;
        p.text_family(
            Pos2::new(x - width * 0.5, below),
            &label,
            small,
            secondary,
            None,
            mono,
        );
    }
    let title = param_note(ax).map_or_else(
        || ax.name.clone(),
        |driver| format!("{} · {driver}", ax.name),
    );
    let title = p.elide(
        &title,
        st.fonts.body,
        (frame.width() - 70.0 * s).max(0.0),
        crusty_gui::text::Elide::Middle,
    );
    let tw = p.measure_text(&title, st.fonts.body, None).x;
    let ty = below + small * 1.3;
    let tx = frame.center().x - tw * 0.5;
    p.text(
        Pos2::new(tx, ty),
        &title,
        st.fonts.body,
        st.palette.text,
        None,
    );
    let mid = ty + st.fonts.body * 0.62;
    let gap = ARROW_GAP * s;
    let len = ARROW_LEN * s;
    arrow(
        &mut p,
        Pos2::new(tx - gap, mid),
        Pos2::new(tx - gap - len, mid),
        s,
        secondary,
    );
    arrow(
        &mut p,
        Pos2::new(tx + tw + gap, mid),
        Pos2::new(tx + tw + gap + len, mid),
        s,
        secondary,
    );
    if doc.is_2d() {
        let ay = &doc.axes[1];
        let cx = y_labels.center().x;
        let lo = fmt(ay.min);
        let lw = p.measure_text_family(&lo, small, None, mono).x;
        p.text_family(
            Pos2::new(cx - lw * 0.5, frame.max.y - small * 1.2),
            &lo,
            small,
            secondary,
            None,
            mono,
        );
        let hi = fmt(ay.max);
        let hw = p.measure_text_family(&hi, small, None, mono).x;
        p.text_family(
            Pos2::new(cx - hw * 0.5, frame.min.y),
            &hi,
            small,
            secondary,
            None,
            mono,
        );
        // Name stacked between an up and a down arrow, centred in the left
        // column; the arrows step aside when the frame is too short to hold
        // the stack clear of the range labels.
        let name = p.elide(
            &ay.name,
            st.fonts.body,
            y_labels.width(),
            crusty_gui::text::Elide::Middle,
        );
        let tw = p.measure_text(&name, st.fonts.body, None).x;
        let cy = frame.center().y;
        let half = st.fonts.body * 0.62;
        p.text(
            Pos2::new(cx - tw * 0.5, cy - half),
            &name,
            st.fonts.body,
            st.palette.text,
            None,
        );
        if frame.height() > 2.0 * (half + gap + len) + 3.0 * small {
            arrow(
                &mut p,
                Pos2::new(cx, cy - half - gap),
                Pos2::new(cx, cy - half - gap - len),
                s,
                secondary,
            );
            arrow(
                &mut p,
                Pos2::new(cx, cy + half + gap),
                Pos2::new(cx, cy + half + gap + len),
                s,
                secondary,
            );
        }
        if let Some(param) = param_note(ay) {
            let pw = p.measure_text_family(&param, small, None, mono).x;
            p.text_family(
                Pos2::new(cx - pw * 0.5, cy + half + st.fonts.body * 0.2),
                &param,
                small,
                secondary,
                None,
                mono,
            );
        }
    }
}

/// A thin line from `from` to `to` with a filled head at `to`.
fn arrow(p: &mut crusty_gui::paint::Painter, from: Pos2, to: Pos2, s: f32, color: Color) {
    let d = to - from;
    let l = (d.x * d.x + d.y * d.y).sqrt();
    if l < 1e-3 {
        return;
    }
    let (ux, uy) = (d.x / l, d.y / l);
    let head = ARROW_HEAD * s;
    let base = Pos2::new(to.x - ux * head, to.y - uy * head);
    p.line_segment(from, base, 1.0 * s, color);
    let (nx, ny) = (-uy * head * 0.5, ux * head * 0.5);
    p.triangle(
        to,
        Pos2::new(base.x + nx, base.y + ny),
        Pos2::new(base.x - nx, base.y - ny),
        color,
    );
}

/// The parameter an axis reads, when it is not simply the axis name.
fn param_note(a: &BlendAxis) -> Option<String> {
    (!a.param.is_empty() && a.param != a.name).then(|| format!("Driven by {}", a.param))
}

/// Interior Delaunay edges in the quiet stroke, the hull loop stronger —
/// the region the input clamps to reads as the boundary it is.
fn draw_triangulation(ui: &mut Ui, plot: Rect, s: f32, state: &BlendSpaceEditorState, st: &Style) {
    let Ok(space) = &state.compiled else { return };
    let doc = &state.doc;
    let at = |i: usize| doc_to_screen(doc, plot, space.points()[i]);
    let mut p = ui.painter();
    let hull = space.hull();
    for t in space.triangles() {
        p.polygon_stroke(
            &[at(t[0]), at(t[1]), at(t[2])],
            st.metrics.border,
            st.palette.stroke,
        );
    }
    match hull.len() {
        0 | 1 => {}
        2 => p.line_segment(at(hull[0]), at(hull[1]), 1.5 * s, st.palette.stroke_strong),
        _ => {
            let pts: Vec<Pos2> = hull.iter().map(|i| at(*i)).collect();
            p.polygon_stroke(&pts, 1.5 * s, st.palette.stroke_strong);
        }
    }
}

fn caption(sample: &BlendSample, index: usize, two: bool) -> String {
    if two {
        format!("{} · {:.2}, {:.2}", index + 1, sample.x, sample.y)
    } else {
        format!(
            "{} · {:.2}   {}",
            index + 1,
            sample.x,
            quantity(sample.rate_scale, "×")
        )
    }
}

fn free_label(at: Pos2, size: Vec2, occupied: &mut Vec<Rect>, low: f32, high: f32) -> Option<Rect> {
    let mut candidates = std::iter::once(at.y).chain((1..=5).flat_map(|i| {
        let d = i as f32 * (size.y + 3.0);
        [at.y - d, at.y + d]
    }));
    let y = candidates.find(|y| {
        let area = Rect::from_min_size(Pos2::new(at.x, *y), size);
        area.min.y >= low
            && area.max.y <= high
            && occupied.iter().all(|other| {
                let overlap = other.expand(2.0).intersect(area);
                overlap.width() <= 0.0 || overlap.height() <= 0.0
            })
    })?;
    let rect = Rect::from_min_size(Pos2::new(at.x, y), size);
    occupied.push(rect);
    Some(rect)
}

fn draw_samples(
    ui: &mut Ui,
    plot: Rect,
    s: f32,
    selection: Color,
    state: &BlendSpaceEditorState,
    st: &Style,
) {
    let doc = &state.doc;
    let fill = asset_color("animation");
    let r = SAMPLE_R * s;
    let label_px = st.fonts.body;
    let weights = state.preview_weights();
    let marker = preview_marker(state, plot, s);
    let at = doc_to_screen(doc, plot, state.preview_input());
    let accent = st.palette.text;
    let mut occupied = vec![Rect::from_center_size(marker, Vec2::splat(18.0 * s))];
    let mut p = ui.painter();
    let [x, y] = state.preview_input();
    let text = if doc.is_2d() {
        format!("{x:.2}, {y:.2}")
    } else {
        format!("{x:.2}")
    };
    let size = p.measure_text_family(&text, label_px, None, FontFamily::Mono);
    let above = marker - Vec2::new(0.0, 21.0 * s);
    let cover = Rect::from_center_size(above, size).expand(18.0 * s);
    let overlaps = doc
        .samples
        .iter()
        .any(|sm| cover.contains(doc_to_screen(doc, plot, [sm.x, sm.y])));
    let place = if marker.y - plot.min.y < -4.0 * s || overlaps {
        marker
            + Vec2::new(
                (size.x * 0.5 + 18.0 * s)
                    * if marker.x < plot.center().x {
                        1.0
                    } else {
                        -1.0
                    },
                0.0,
            )
    } else {
        above
    };
    let chip = Rect::from_center_size(place, size + Vec2::new(12.0 * s, 4.0 * s));
    occupied.push(chip);
    p.line_segment(
        marker,
        at - Vec2::new(0.0, 12.0 * s),
        st.metrics.border,
        accent,
    );
    p.rect_filled(chip, st.rounding.small, accent);
    p.text_family(
        place - size * 0.5,
        &text,
        label_px,
        st.palette.input,
        None,
        FontFamily::Mono,
    );
    for (i, sm) in doc.samples.iter().enumerate() {
        let c = doc_to_screen(doc, plot, [sm.x, sm.y]);
        let hovered = state.hovered == Some(i) || state.row_hover == Some(i);
        let selected = state.selection == Some(i);
        let base = if sm.clip.is_empty() {
            st.palette.text_secondary
        } else {
            fill
        };
        let radius = if hovered { r + 1.0 * s } else { r };
        p.circle_filled(
            c,
            radius,
            if hovered {
                base.lerp(st.palette.text, 0.42)
            } else {
                base
            },
        );
        let n = (i + 1).to_string();
        let size = p.measure_text(&n, label_px, None);
        p.text(c - size * 0.5, &n, label_px, st.palette.window, None);
        if selected {
            p.circle_stroke(c, radius + 3.0 * s, st.metrics.edge_accent * s, selection);
        }
        occupied.push(Rect::from_center_size(c, Vec2::splat(28.0 * s)));
    }
    let low = plot.min.y - 32.0 * s;
    let high = plot.max.y;
    for &(i, weight) in &weights {
        let Some(sm) = doc.samples.get(i) else {
            continue;
        };
        let c = doc_to_screen(doc, plot, [sm.x, sm.y]);
        let pct = format!("{:.0}%", weight * 100.0);
        let size = p.measure_text_family(&pct, label_px, None, FontFamily::Mono);
        let w = size.x.max(48.0 * s);
        let mut x = c.x - w * 0.5;
        if (marker.x - c.x).abs() < w * 0.5 + 12.0 * s {
            x += if c.x < plot.center().x { w } else { -w };
        }
        if let Some(area) = free_label(
            Pos2::new(x, c.y - 45.0 * s),
            Vec2::new(w, size.y + 10.0 * s),
            &mut occupied,
            low,
            high,
        ) {
            p.text_family(
                area.min + Vec2::new((w - size.x) * 0.5, 0.0),
                &pct,
                label_px,
                st.palette.text,
                None,
                FontFamily::Mono,
            );
            let start = Pos2::new(area.min.x, area.max.y - 4.0 * s);
            p.rect_filled(
                Rect::from_min_size(start, Vec2::new(w, 4.0 * s)),
                st.rounding.small,
                st.palette.stroke_strong,
            );
            p.rect_filled(
                Rect::from_min_size(start, Vec2::new(w * weight, 4.0 * s)),
                st.rounding.small,
                fill,
            );
        }
    }
    for (i, sm) in doc.samples.iter().enumerate() {
        let c = doc_to_screen(doc, plot, [sm.x, sm.y]);
        let label = p.elide(
            &caption(sm, i, doc.is_2d()),
            label_px,
            plot.width().min(160.0),
            crusty_gui::text::Elide::Middle,
        );
        let size = p.measure_text(&label, label_px, None);
        if let Some(area) = free_label(
            Pos2::new(c.x - size.x * 0.5, c.y + 17.0 * s),
            size,
            &mut occupied,
            low,
            high,
        ) {
            p.text(area.min, &label, label_px, st.palette.text, None);
        }
    }
    let r = 8.0 * s;
    p.convex_polygon_filled(
        vec![
            marker - Vec2::new(0.0, r),
            marker + Vec2::new(r, 0.0),
            marker + Vec2::new(0.0, r),
            marker - Vec2::new(r, 0.0),
        ],
        accent,
    );
}

fn preview_marker(state: &BlendSpaceEditorState, plot: Rect, s: f32) -> Pos2 {
    let at = doc_to_screen(&state.doc, plot, state.preview_input());
    at - Vec2::new(
        0.0,
        if state.doc.is_2d() {
            24.0 * s
        } else {
            42.0 * s
        },
    )
}

fn draw_toast(ui: &mut Ui, rect: Rect, state: &mut BlendSpaceEditorState) {
    let Some((msg, at)) = state.toast.clone() else {
        return;
    };
    if crate::engine::utils::clock::elapsed(at).as_secs_f32() * 1000.0 > TOAST_MS {
        state.toast = None;
        return;
    }
    let st = ui.style();
    let pad = st.spacing.padding;
    let mut p = ui.painter();
    let size = p.measure_text(&msg, st.fonts.body, None) + Vec2::splat(pad * 2.0);
    let r = Rect::from_min_size(Pos2::new(rect.max.x - size.x - pad, rect.min.y + pad), size);
    p.rect_filled(r, st.rounding.small, st.palette.elevated);
    p.rect_stroke(r, st.rounding.small, st.metrics.border, st.palette.stroke);
    p.text(
        r.min + Vec2::splat(pad),
        &msg,
        st.fonts.body,
        st.palette.text,
        None,
    );
}

fn handle_panel_keys(
    ui: &Ui,
    state: &mut BlendSpaceEditorState,
    handle_shortcuts: bool,
    out: &mut BlendSpaceEditorOutput,
) {
    let input = &ui.ctx().input;
    if ui.ctx().text_focused() || ui.ctx().modal_any_open() {
        return;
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
    use super::*;

    fn doc_2d() -> BlendSpaceDoc {
        let mut d = BlendSpaceDoc::default();
        d.axis_count = 2;
        d.axes[0] = BlendAxis::new("Speed", 0.0, 6.0);
        d.axes[1] = BlendAxis::new("Direction", -1.0, 1.0);
        d
    }

    fn plot() -> Rect {
        Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(400.0, 300.0))
    }

    #[test]
    fn neighbouring_captions_use_separate_lines() {
        let mut occupied = Vec::new();
        let mut next = || {
            free_label(
                Pos2::new(20.0, 40.0),
                Vec2::new(50.0, 14.0),
                &mut occupied,
                0.0,
                60.0,
            )
            .unwrap()
        };
        let first = next();
        let second = next();
        assert!(second.max.y < first.min.y);
    }

    #[test]
    fn doc_and_screen_are_inverses_and_y_grows_up() {
        let d = doc_2d();
        let p = plot();
        let w = doc_to_screen(&d, p, [3.0, 1.0]);
        assert_eq!(w, Pos2::new(300.0, 50.0), "max y is the top edge");
        let back = screen_to_doc(&d, p, w);
        assert!((back[0] - 3.0).abs() < 1e-5 && (back[1] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn one_axis_maps_onto_the_strip_centreline() {
        let mut d = doc_2d();
        d.axis_count = 1;
        let p = plot();
        assert_eq!(doc_to_screen(&d, p, [6.0, 0.7]), Pos2::new(500.0, 200.0));
        assert_eq!(screen_to_doc(&d, p, Pos2::new(500.0, 3.0))[1], 0.0);
    }

    #[test]
    fn preview_handle_stays_above_coincident_samples() {
        for (axes, gap) in [(1, 42.0), (2, 24.0)] {
            let mut d = doc_2d();
            d.axis_count = axes;
            let state = BlendSpaceEditorState::from_doc(d, "test.blendspace");
            let at = doc_to_screen(&state.doc, plot(), state.preview_input());
            assert_eq!(
                preview_marker(&state, plot(), 1.5),
                at - Vec2::new(0.0, gap * 1.5)
            );
        }
    }

    #[test]
    fn mapping_fills_the_plot_rect_at_any_size() {
        let d = doc_2d();
        for size in [Vec2::new(400.0, 300.0), Vec2::new(1200.0, 90.0)] {
            let p = Rect::from_min_size(Pos2::new(17.0, 23.0), size);
            assert_eq!(
                doc_to_screen(&d, p, [0.0, -1.0]),
                Pos2::new(p.min.x, p.max.y),
                "min → left/bottom"
            );
            assert_eq!(
                doc_to_screen(&d, p, [6.0, 1.0]),
                Pos2::new(p.max.x, p.min.y),
                "max → right/top"
            );
        }
    }

    #[test]
    fn plot_rect_insets_the_margins_and_centres_the_strip() {
        let canvas = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(600.0, 400.0));
        let d = doc_2d();
        let r = plot_rect(&d, canvas, MARGIN_L, 1.0);
        assert_eq!(r.min, Pos2::new(10.0 + MARGIN_L, 20.0 + MARGIN_T));
        assert_eq!(r.max, Pos2::new(610.0 - MARGIN_R, 420.0 - MARGIN_B));
        let mut one = d.clone();
        one.axis_count = 1;
        let strip = plot_rect(&one, canvas, MARGIN_L, 1.0);
        assert_eq!(strip.height(), STRIP_H);
        assert_eq!(strip.center().y, r.center().y);
        assert_eq!((strip.min.x, strip.max.x), (r.min.x, r.max.x));
        // Never inverted, however small the panel.
        let tiny = plot_rect(
            &d,
            Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(30.0, 30.0)),
            MARGIN_L,
            1.0,
        );
        assert!(tiny.width() >= 0.0 && tiny.height() >= 0.0);
    }
}
