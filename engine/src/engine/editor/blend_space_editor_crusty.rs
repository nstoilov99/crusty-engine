//! The tab of a blend space: the picture of the blend, the line or the map with its samples,
//! the table of samples under them, and beside them the axes and who plays the blend space.

use super::asset_browser::{file_ref, AssetBrowserPanel, AssetRegistry, BrowserKind};
use super::asset_docs::{
    facts::{about, users},
    split_bar,
    transport::{Transport, Wish},
};
use super::asset_field_crusty::AssetSlot;
use super::document_frame::{done_note, section, DocumentFrame};
use super::file_menu::FileMenu;
use super::graph_editor::GraphEditorState;
use super::input_editors_crusty::trash_button;
use super::mesh_editor_crusty::ORBIT_FRAME_HINTS;
use super::pick_list::{line_text, name_text};
use super::preview_stage::{floor_button, floor_switch, frame_button};
use super::row_layout::{label_width, GAP, ICON_BUTTON};
use super::status_bar_crusty::reason_shows_where;
use super::value_chip::ValueChip;
use crate::engine::assets::asset_source::{with_slashes, AssetFiles};
use crate::engine::assets::{asset_type::AssetType, AssetId};
use crusty_gui::context::{CursorIcon, Direction, DismissCause, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key as UiKey, Modifiers};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{Painter, TextureId};
use crusty_gui::style::Style;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    context_menu_at, context_menu_opens, field_pair, paint_chevron, quantity, splitter_color,
    Button, ChevronDirection, ComboBox, DragValue, EmptyState, FormRow, Label, Note, Popup,
    ScrollArea, SectionTitle, SelectableValue, TextEdit, Tooltip,
};
use node_graph_types::{parse_graph, GraphDoc, PinType};
use std::collections::{BTreeSet, HashMap};

use super::anim_preview_crusty::{skinned_preview_pane, PreviewPaneCtx};
use super::blend_space_editor::{
    BlendSpaceEditorState, CanvasMenu, Field, FieldEvent, Fresh, SortBy,
};
use super::blend_space_preview::{DEFAULT_SPLIT, MIN_PANE};
use super::theme::tokens::{asset_color, grid_major, grid_minor};
use super::widgets::segmented_control_named;
use crate::engine::animation::blend_space::{BlendAxis, BlendSample, BlendSpaceDoc};
use crate::engine::assets::import::asset_label;
use crate::engine::assets::metadata::size_in_words;

// Base metrics at UI scale 1.0; multiplied by the panel's `s` before use.
/// The splitter's drawn size across, and its (larger) grab target.
const SPLITTER_H: f32 = 6.0;
const SPLITTER_HIT: f32 = 14.0;
/// Margins the plot frame leaves in the canvas for the axis labels: the
/// Y column (name, arrows, range and the numbers of the grid) on the left, the X row
/// underneath, the weights of the samples on top.
pub const MARGIN_L: f32 = 72.0;
pub const MARGIN_B: f32 = 48.0;
pub const MARGIN_R: f32 = 16.0;
pub const MARGIN_T: f32 = 36.0;
/// Height of the one-axis strip where the tab has room, and its least: the name of a sample
/// still fits under its circle. A low band: the samples are on one line, and what is above
/// and below it would be empty.
pub const STRIP_H: f32 = 84.0;
const STRIP_LEAST: f32 = 78.0;
/// Above the strip of one axis. The shares of its samples are inside it: nothing is above
/// that needs [`MARGIN_T`], and the picture gets that height.
const LINE_TOP: f32 = 12.0;
/// What the line of one axis gets of the tab, with its labels.
const LINE_PANE: f32 = STRIP_H + LINE_TOP + MARGIN_B;

/// What the frame leaves above it in the canvas.
fn margin_top(doc: &BlendSpaceDoc) -> f32 {
    match doc.is_2d() {
        true => MARGIN_T,
        false => LINE_TOP,
    }
}
/// The least length of the axes of a map: under that samples cannot be placed by hand.
pub const MAP_MIN: f32 = 260.0;
/// Inside the frame of the line or the map, before the least and after the most of an axis.
pub const ROOM: f32 = 48.0;
/// From the frame to the numbers of its steps: the diamond of the value that is previewed
/// is on the frame, and ends before them.
const LABEL_GAP: f32 = 9.0;
/// Of the size of a number: what its line has above the digits. Taken off below the frame,
/// so that the eye sees [`LABEL_GAP`] there as it does beside the frame.
const LINE_LEAD: f32 = 0.25;
/// Of the line, at each side of its frame: with [`ROOM`] the whole of a name has room under
/// the first and under the last sample.
const LINE_MARGIN: f32 = 20.0;
const SAMPLE_R: f32 = 10.0;
/// Half-size of a sample's hit box.
const SAMPLE_HIT: f32 = 12.0;
/// The number in the circle of a sample.
const DOT_FONT: f32 = 11.0;
/// The ring of the sample that is selected: how far it is outside the circle, and how wide.
const RING_AWAY: f32 = 3.0;
const RING_W: f32 = 2.0;
/// The value that is previewed: how much of white its lines across the map have, from its
/// middle to a corner of the diamond on an axis, and the dot where the lines meet.
const PREVIEW_LINE: f32 = 0.5;
const PREVIEW_DIAMOND: f32 = 5.0;
const PREVIEW_DOT: f32 = 2.0;
/// The clip: 128 for its name, beside the picture and the arrow of the list.
const CLIP_MIN: f32 = 128.0 + 50.0;
/// The room of the dot with the number of a sample.
const DOT_W: f32 = 24.0;
/// The arrow of a list at the end of its field.
const LIST_ARROW: f32 = 20.0;
/// A number of the table in a tab that is too narrow for its own width.
const NUMBER_LEAST: f32 = 64.0;
/// The longest name of a clip on the canvas.
const NAME_W: f32 = 132.0;
/// A name that would be cut to less than this is left out: the list and the tooltip say it.
const NAME_LEAST: f32 = 28.0;
/// The table of samples under the picture and the map: its head and each row.
const TABLE_ROW: f32 = 28.0;
/// The dot with the number there, a number and the gap between fields.
const TABLE_DOT: f32 = 32.0;
const TABLE_NUMBER: f32 = 96.0;
/// Of the place on an axis where the table has two: its head says which axis it is.
const TABLE_AXIS: f32 = 144.0;
/// The widest that the field of the clip is, and the key behind it.
const CLIP_MOST: f32 = 360.0 + ICON_BUTTON + GAP;
const TABLE_GAP: f32 = 8.0;
/// Under the last row of the table.
const TABLE_PAD: f32 = 8.0;
/// What "Add Sample" has of the head.
const TABLE_ADD: f32 = 124.0;
/// The rows that the table shows before it scrolls, and those that it always has: for them
/// the map gives way.
const TABLE_ROWS: usize = 4;
const TABLE_ROWS_LEAST: usize = 3;
/// Where the picture and the map are higher than this, the table gets more rows.
const ABOVE_WISH: f32 = 480.0;

/// Why no sample can be added.
const NO_RANGE: &str = "Give the axis a range first";

/// What the pointer and the keys do on the line or the map, now: `deletes` says which
/// sample Del takes, where one is chosen.
fn map_hints<'a>(state: &BlendSpaceEditorState, deletes: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut hints = vec![("", "Double-click to add a sample")];
    if state.doc.samples.is_empty() {
        return hints;
    }
    // What a press would do, before it: on a sample it moves that, elsewhere it previews.
    hints.insert(0, ("", "Drag the map to preview"));
    hints.insert(0, ("", "Drag a sample to move it"));
    if state.drag.is_some() {
        hints.push(("Shift", "Move freely"));
        hints.push(("Esc", "Put it back"));
    } else if !deletes.is_empty() {
        hints.push(("Del", deletes));
    }
    if state.drag.is_none() && state.preview_point.is_some() {
        hints.push(("Esc", "Clear the preview"));
    }
    hints
}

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
    // The hints are those of the part under the pointer: the picture, or the line or map.
    let picture = ui.ctx().memory.data_get::<Rect>(panel_id.with("picture"));
    let over_picture = picture.is_some_and(|picture| ui.contains_pointer(*picture))
        && !state.doc.samples.is_empty();
    let chosen = state.selection.filter(|i| *i < state.doc.samples.len());
    let deletes = chosen.map(|i| format!("Delete sample {}", i + 1));
    let hints = map_hints(state, deletes.as_deref().unwrap_or_default());
    // The reason beside Save is the way to the first sample that has no clip.
    if focused && state.missing_clips().is_some() && reason_shows_where(ui) {
        state.show_missing_clip();
    }
    let file = FileMenu::new(&path, assets);
    let frame = DocumentFrame {
        path: &path,
        file: &file,
        kind: BrowserKind::of_type(AssetType::BlendSpace),
        icons,
        part: None,
        hints: if over_picture {
            ORBIT_FRAME_HINTS
        } else {
            &hints
        },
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
            let bar = top_bar(ui, column, panel_id, state, fields, focused);
            let table = table_room(&state.doc, bar.rest, state.table_height, s);
            let body = table.as_ref().map_or(bar.rest, |table| table.above);
            let wanted = [state.preview.split, state.preview.split_wide];
            let wanted = wanted.map(|share| (share != DEFAULT_SPLIT).then_some(share));
            let panes = panes(&state.doc, body, wanted, s);
            let memory = &mut ui.ctx_mut().memory;
            memory.data_insert(panel_id.with("picture"), panes.view);
            picture_pane(ui, &panes, panel_id, state, texture, fields.icons, &bar);
            splitter(ui, &panes, body, s, state);
            let chosen = state.selection;
            let map = canvas(ui, panes.plot, s, selection_outline, state);
            if state.selection != chosen {
                state.reveal = state.selection;
            }
            if let Some(table) = table {
                table_splitter(ui, &table, s, state);
                state.row_hover = None;
                ui.named("samples", |ui| {
                    sample_table(ui, table.table, s, state, fields)
                });
            }
            // In the map, where the samples moved: never over the rows of the list.
            done_note(ui, map, &mut state.toast);
        },
        |ui, (state, fields)| {
            if let Some(problem) = state.problem() {
                Note::new(&problem).warning().show(ui);
            }
            section(ui, "Axes", |ui| {
                axes(ui, state, graphs, &fields.assets.registry)
            });
            section(ui, "Used by", |ui| used_by(ui, state, fields));
            let facts = [
                ("Samples", state.doc.samples.len().to_string()),
                ("Axes", state.doc.active_axes().len().to_string()),
                ("File size", size_in_words(state.file_size)),
            ];
            about(ui, &facts);
        },
    );
    file.act(both.1.assets);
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

/// Who has the blend space in it, to go there.
fn used_by(ui: &mut Ui, state: &mut BlendSpaceEditorState, fields: &mut AssetFields) {
    let nothing = "Nothing plays it yet. An animation graph does, with a Blend Space node";
    let (icons, assets) = (fields.icons, &mut *fields.assets);
    let files = state.used_by.of(&state.path, assets);
    users(ui, &state.path, nothing, Some(files), icons, assets);
}

// ── the axes ────────────────────────────────────────────────────────────────

fn axes(
    ui: &mut Ui,
    state: &mut BlendSpaceEditorState,
    graphs: &HashMap<String, GraphEditorState>,
    registry: &AssetRegistry,
) {
    let h = ui.style().metrics.control_height;
    let mut count = state.doc.axis_count;
    let help = "One value blends along a line, two values over a map";
    // The part is "Axes" too: the row says what of them it sets.
    axis_row(ui, "Number of axes", help)
        .name("Dimensions")
        .show(ui, |ui| {
            let rect = ui.allocate(Vec2::new(ui.available_size().x, h));
            // A script calls them by their old words.
            let parts = [("One", "1"), ("Two", "2")];
            let now = usize::from(state.doc.is_2d());
            let id = "bs_axis_count";
            if let Some(i) = segmented_control_named(ui, id, rect, &parts, now, true) {
                count = i as u32 + 1;
            }
        });
    state.set_axis_count(count);
    let two = state.doc.is_2d();
    let all = |path: &str| graph_parameters(path, graphs, registry, &AssetFiles::game());
    let mut is_list_open = false;
    for axis in 0..state.doc.active_axes().len() {
        let name = ["x axis", "y axis"][axis.min(1)];
        let title = axis_head(&state.doc, axis);
        ui.named(name, |ui| {
            // One axis needs no name: the section says what the rows are.
            if two {
                SectionTitle::new(&title).show(ui);
            }
            is_list_open |= axis_fields(ui, state, axis, &all);
        });
    }
    if !is_list_open {
        state.parameters = None;
    }
}

/// A panel narrower than this has the label of a row above its field.
const LABEL_BESIDE: f32 = 300.0;

/// A row of the axes: its label beside the field, as wide as in the Inspector. In a narrow
/// panel the label is above, so that the field shows all of its words.
fn axis_row<'a>(ui: &Ui, label: &'a str, help: &'a str) -> FormRow<'a> {
    let width = ui.available_size().x;
    FormRow::new(label)
        .help(help)
        .label_width(label_width(width))
        .label_above(width < LABEL_BESIDE)
}

/// The numbers that an axis can follow: those of the animation graphs that use the blend space
/// at `path`, and those of the graphs that are open, as they are now.
fn graph_parameters(
    path: &str,
    open: &HashMap<String, GraphEditorState>,
    registry: &AssetRegistry,
    files: &AssetFiles,
) -> BTreeSet<String> {
    let numbers = |doc: &GraphDoc| {
        let all = doc.variables.iter();
        let numbers = all.filter(|variable| variable.ty == PinType::Float);
        numbers.map(|it| it.slug.clone()).collect::<Vec<_>>()
    };
    let open_ones = open.values().filter(|graph| graph.domain.is_animation());
    let mut found: BTreeSet<String> = open_ones.flat_map(|it| numbers(&it.doc)).collect();
    for file in registry.paths(AssetType::AnimGraph) {
        if open.contains_key(&file) {
            continue;
        }
        let text = files.read_bytes(&file).ok();
        let text = text.and_then(|bytes| String::from_utf8(bytes).ok());
        let text = text.filter(|text| file_ref(text, path));
        if let Some(doc) = text.and_then(|text| parse_graph(text).ok()) {
            found.extend(numbers(&doc));
        }
    }
    found
}

/// Returns whether the list of parameters is open.
fn axis_fields(
    ui: &mut Ui,
    state: &mut BlendSpaceEditorState,
    axis: usize,
    find_parameters: &dyn Fn(&str) -> BTreeSet<String>,
) -> bool {
    let st = ui.style();
    let h = st.metrics.control_height;
    let mut a = state.doc.axes[axis].clone();

    // A name can be typed: the graph that has the parameter need not be open, or made yet.
    let field = Field::AxisParam(axis);
    let mut text = state.text_buffer(field, a.param_name());
    let mut chosen = None;
    let mut is_list_open = false;
    let help = "The number of the animation graph that moves along this axis. \
                Type its name, or choose one from the list: it has those of the graphs that \
                use this blend space or are open";
    let typed = axis_row(ui, "Parameter", help)
        .show(ui, |ui| {
            // One field: the name can be typed, and the arrow in it opens the list.
            ui.name_next("parameter");
            let edit = TextEdit::new(&mut text)
                .hint("Name in the graph")
                .width(ui.available_size().x)
                .inert_end(h)
                .show_full(ui);
            let field = edit.response.rect;
            let end = Rect::from_min_max(Pos2::new(field.max.x - h, field.min.y), field.max);
            let list = ui.alloc_id("parameters");
            ui.name_next("parameters");
            let arrow = ui.interact(list.with("arrow"), end);
            ui.record(arrow.id, WidgetKind::Button, "Parameters", end);
            is_list_open = Popup::is_open(ui, list);
            crusty_gui::widgets::paint_field_chevron(ui, field, is_list_open);
            if arrow.clicked {
                Popup::toggle(ui, list);
            }
            Tooltip::new("The numbers of the graphs that use this blend space").show_for(ui, end);
            // From the left edge of the field, and as wide.
            Popup::new(list, field, field.width().max(180.0))
                .opener(arrow.id)
                .show(ui, |ui| {
                    let path = &state.path;
                    let find = || find_parameters(path);
                    let parameters = &*state.parameters.get_or_insert_with(find);
                    if parameters.is_empty() {
                        let none = "No animation graph with a number uses it";
                        Label::new(none)
                            .wrap(true)
                            .color(st.palette.text_secondary)
                            .show(ui);
                    }
                    // As every list: the one that the axis follows is marked.
                    let mut now = a.param_name();
                    for slug in parameters {
                        SelectableValue::new(&mut now, slug.as_str(), slug.as_str()).show(ui);
                    }
                    if now != a.param_name() {
                        chosen = Some(now.to_string());
                    }
                });
            edit
        })
        .inner;
    let typed = state.text_event(
        field,
        a.param_name(),
        text,
        typed.focused,
        typed.submitted,
        typed.cancelled,
    );
    if let Some(param) = chosen.or(typed).filter(|param| !param.trim().is_empty()) {
        // A label that nobody wrote goes with the parameter.
        if a.name == a.param_name() {
            a.name.clone_from(&param);
        }
        a.param = param;
        state.set_axis(axis, a.clone(), "Set graph parameter");
    }

    let linked = a.param_name() == a.name;
    let field = Field::AxisName(axis);
    let current = if linked { "" } else { &a.name };
    let mut text = state.text_buffer(field, current);
    let help = "What the axis is called here. Empty: the name of the parameter";
    let edit = axis_row(ui, "Label", help)
        .reset((!linked).then_some("the parameter"))
        .show(ui, |ui| {
            ui.name_next("label");
            TextEdit::new(&mut text)
                .hint("Same as parameter")
                .width(ui.available_size().x)
                .show_full(ui)
        });
    let o = &edit.inner;
    let typed = state.text_event(field, current, text, o.focused, o.submitted, o.cancelled);
    let new = if edit.reset {
        Some(String::new())
    } else {
        typed
    };
    if let Some(name) = new {
        let param = a.param_name().to_owned();
        a.name = if name.trim().is_empty() {
            param.clone()
        } else {
            name
        };
        a.param = param;
        state.set_axis(axis, a.clone(), "Set axis label");
    }

    let min = Field::AxisMin(axis);
    let max = Field::AxisMax(axis);
    let help = "The lowest and the highest value of the parameter that the axis shows";
    let (lo, hi) = axis_row(ui, "Range", help)
        .warning((a.min >= a.max).then_some("Max must be greater than Min"))
        .show(ui, |ui| {
            field_pair(
                ui,
                |ui| named_number(ui, "Minimum", "Min", min, a.min),
                |ui| named_number(ui, "Maximum", "Max", max, a.max),
            )
        })
        .inner;
    let grid = Field::AxisGrid(axis);
    let help = "Into how many steps the axis is cut, 1 to 32. Samples snap to them";
    let steps = axis_row(ui, "Grid steps", help)
        .show(ui, |ui| {
            number(ui, "Grid steps", grid, a.grid_divisions as f32)
        })
        .inner;
    for (field, label, input) in [
        (min, "minimum", lo),
        (max, "maximum", hi),
        (grid, "grid steps", steps),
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
    is_list_open
}

// ── the samples ─────────────────────────────────────────────────────────────

/// Where the parts of a row of a sample are, from its left edge.
struct Columns {
    /// The clip: where it begins and how wide it is.
    clip: (f32, f32),
    /// The numbers: the place on an axis for each axis, and the rate.
    numbers: Vec<(f32, f32)>,
    /// Where the fields end, and the key to delete begins.
    end: f32,
}

impl Columns {
    /// The clip has what the numbers leave, up to [`CLIP_MOST`]: a name is not read across
    /// the whole tab. The numbers are right behind it, each as wide as it `wishes`, and the
    /// bin behind them. In a tab that is too narrow for that the clip gives way down to its
    /// least, then the numbers. At the end of the head is "Add Sample".
    fn table(width: f32, wishes: &[f32]) -> Self {
        let room = width - TABLE_DOT - TABLE_GAP - ICON_BUTTON - TABLE_ADD;
        let gaps = wishes.len() as f32 * TABLE_GAP;
        let wish: f32 = wishes.iter().sum();
        let share = ((room - CLIP_MIN - gaps) / wish.max(1.0)).min(1.0);
        let widths = wishes.iter().map(|wish| (wish * share).max(NUMBER_LEAST));
        let widths: Vec<f32> = widths.collect();
        let clip_w = (room - gaps - widths.iter().sum::<f32>()).clamp(CLIP_MIN, CLIP_MOST);
        let mut left = TABLE_DOT + clip_w + TABLE_GAP;
        let place = |width: &f32| {
            let at = (left, *width);
            left += width + TABLE_GAP;
            at
        };
        Self {
            clip: (TABLE_DOT, clip_w),
            numbers: widths.iter().map(place).collect(),
            end: left,
        }
    }

    /// How wide the numbers of a sample wish to be: the place on each axis, and the rate.
    fn wishes(doc: &BlendSpaceDoc) -> Vec<f32> {
        let axis = match doc.is_2d() {
            true => TABLE_AXIS,
            false => TABLE_NUMBER,
        };
        let mut wishes = vec![axis; doc.active_axes().len()];
        wishes.push(TABLE_NUMBER);
        wishes
    }
}

/// The name of a sample on the canvas and in a tooltip: that of its clip.
fn sample_name(sample: &BlendSample) -> String {
    match (&sample.clip_name, sample.clip.is_empty()) {
        (_, true) => "No clip".into(),
        (Some(take), _) => take.clone(),
        (None, _) => asset_label(&sample.clip).to_string(),
    }
}

/// What a sample without a clip says at its place on the map, where the name of one is.
const NO_CLIP: &str = "Choose a clip";

/// The names of the samples on the map, and behind each what tells it from another with the
/// same clip, which is drawn quieter: how fast it plays it, `×0.5`, or else where it is,
/// `3.0`. One without a clip says what to do about it. `two`: the map has two axes.
fn map_names(samples: &[BlendSample], two: bool) -> Vec<(String, String)> {
    let names: Vec<String> = samples.iter().map(sample_name).collect();
    let behind = |at: usize| {
        let sample = &samples[at];
        let others = (0..samples.len()).filter(|other| *other != at);
        let same: Vec<usize> = others.filter(|other| names[*other] == names[at]).collect();
        let is_faster = |other: &usize| samples[*other].rate_scale != sample.rate_scale;
        match (same.is_empty(), same.iter().any(is_faster), two) {
            (true, ..) => String::new(),
            (false, true, _) => quantity(sample.rate_scale, "\u{d7}"),
            (false, false, false) => format!("{:.1}", sample.x),
            (false, false, true) => format!("{:.1}, {:.1}", sample.x, sample.y),
        }
    };
    let name = |at: usize| match samples[at].clip.is_empty() {
        true => (NO_CLIP.to_string(), String::new()),
        false => (names[at].clone(), behind(at)),
    };
    (0..samples.len()).map(name).collect()
}

/// The heading of an axis where there are two: which one it is, and its name.
fn axis_head(doc: &BlendSpaceDoc, axis: usize) -> String {
    let which = ["X axis", "Y axis"][axis.min(1)];
    match doc.active_axes().get(axis).map(|axis| axis.name.as_str()) {
        Some(name) if !name.is_empty() => format!("{which} \u{b7} {name}"),
        _ => which.to_string(),
    }
}

/// The dot of a sample with its number: filled, or hollow while it has no clip.
fn sample_dot(
    p: &mut Painter,
    center: Pos2,
    radius: f32,
    number: usize,
    has_clip: bool,
    st: &Style,
) {
    let (font, family) = (DOT_FONT, FontFamily::Medium);
    let text = number.to_string();
    let size = p.measure_text_family(&text, font, None, family);
    let at = center - size * 0.5;
    if has_clip {
        p.circle_filled(center, radius, asset_color("animation"));
        p.text_family(at, &text, font, st.palette.window, None, family);
    } else {
        p.circle_filled(center, radius, st.palette.window);
        p.circle_stroke(center, radius - 0.75, 1.5, st.palette.text_secondary);
        p.text_family(at, &text, font, st.palette.text, None, family);
    }
}

/// What the numbers of a sample are: the name of each axis, and the rate.
fn number_names(doc: &BlendSpaceDoc) -> Vec<String> {
    let axes = doc.active_axes().iter();
    let mut heads: Vec<String> = axes.map(|axis| axis.name.clone()).collect();
    heads.push("Rate".into());
    heads
}

/// What the heads of the table say over them: with two axes which axis a name is, in the
/// words of the details.
fn number_heads(doc: &BlendSpaceDoc) -> Vec<String> {
    let mut heads = number_names(doc);
    if doc.is_2d() {
        let axes = doc.active_axes().len();
        for (axis, head) in heads.iter_mut().enumerate().take(axes) {
            *head = axis_head(doc, axis);
        }
    }
    heads
}

/// The head of the table, which says what the columns are. A click on a number puts the
/// rows in its order: the arrow after the word says which way.
fn table_head(ui: &mut Ui, head: Rect, columns: &Columns, state: &mut BlendSpaceEditorState) {
    /// The arrow, and the gap before it.
    const MARK: f32 = 14.0;
    let st = ui.style();
    let secondary = st.palette.text_secondary;
    let heads = number_heads(&state.doc);
    let (x, width) = (head.min.x + columns.clip.0, columns.clip.1);
    line_text(ui, x, head, width, "Clip", secondary);
    for (at, (x, width)) in columns.numbers.iter().enumerate() {
        let area = Rect::from_min_size(
            Pos2::new(head.min.x + x, head.min.y),
            Vec2::new(*width, head.height()),
        );
        let by = sort_of(at, heads.len());
        let sorted = state.sort.filter(|(now, _)| *now == by);
        let id = ui.alloc_id(("sort", at));
        // A script calls the column by the name of its axis, with one axis and with two.
        ui.name_next(&format!("sort by {}", number_names(&state.doc)[at]));
        let response = ui.interact(id, area);
        ui.record(id, WidgetKind::Column, &heads[at], area);
        if response.hovered {
            // The words keep their place: the ground goes 6 px beyond them.
            let ground = Rect::from_min_max(area.min - Vec2::new(6.0, 0.0), area.max);
            ui.painter().hovered_row(ground, st.rounding.small, &st);
        }
        let color = match sorted {
            Some(_) => st.palette.text,
            None => secondary,
        };
        let room = (*width - MARK).max(1.0);
        let shown = ui
            .painter()
            .elide(&heads[at], st.fonts.body, room, Elide::Middle);
        let words = ui.painter().measure_text(&shown, st.fonts.body, None).x;
        name_text(ui, area.min.x, area, room, &heads[at], color);
        if let Some((_, is_down)) = sorted {
            let toward = match is_down {
                true => ChevronDirection::Down,
                false => ChevronDirection::Up,
            };
            let center = Pos2::new(area.min.x + words + 9.0, area.center().y);
            paint_chevron(&mut ui.ctx_mut().paint, center, 3.5, 1.5, toward, color);
        }
        let tip = format!("{}\nClick to sort by it", head_tip(&state.doc, at));
        Tooltip::new(tip).show_for(ui, area);
        if response.clicked {
            state.sort_by(by);
        }
    }
}

/// Which number the heading at this place of `count` is: the rate is the last one.
fn sort_of(at: usize, count: usize) -> SortBy {
    match (at + 1 == count, at) {
        (true, _) => SortBy::Rate,
        (false, 0) => SortBy::X,
        (false, _) => SortBy::Y,
    }
}

/// What the number at this place of a sample is: its name, and what it says.
fn head_tip(doc: &BlendSpaceDoc, at: usize) -> String {
    let heads = number_heads(doc);
    match (at + 1 == heads.len(), doc.is_2d(), at) {
        (true, ..) => "Rate\nHow fast the clip plays at this sample. 1 is its own speed".into(),
        (false, ..) => format!("{}\nWhere the sample is on the axis", heads[at]),
    }
}

/// The key that adds a sample, at the end of the head of the table.
fn add_sample(ui: &mut Ui, state: &mut BlendSpaceEditorState, end: Rect) {
    let wrong = state.doc.active_axes().iter().any(|a| a.min >= a.max);
    let add = Button::add(ui, "Add Sample")
        .tooltip("Add Sample\nAt the value that is previewed, or in the widest gap if a sample is there. Then choose its clip")
        .blocked(wrong.then_some(NO_RANGE));
    let size = add.desired_size(ui);
    let min = Pos2::new(end.max.x - size.x, end.center().y - size.y * 0.5);
    ui.name_next("Add sample");
    if add.at(Rect::from_min_size(min, size)).show(ui).clicked {
        state.add_at_preview(state.preview_input());
    }
}

/// The rows of the samples, each with its number as its name.
fn sample_rows(
    ui: &mut Ui,
    state: &mut BlendSpaceEditorState,
    fields: &mut AssetFields,
    columns: &Columns,
) {
    let mut delete = None;
    // A sample that was to be shown can be gone by now.
    state.reveal = state.reveal.filter(|i| *i < state.doc.samples.len());
    state.wants_clip = state.wants_clip.filter(|i| *i < state.doc.samples.len());
    // In the order of the heading that was clicked. A row keeps the number of its sample,
    // and its place while somebody drags a number or types one.
    let input = &ui.ctx().input;
    let holds = input.pointer_down || input.pointer_released || ui.ctx().text_has_keys();
    // A sample that is chosen on the map has its row in sight.
    let chosen_id = ui.alloc_id("chosen before");
    let before = ui.ctx().memory.data_get::<Option<usize>>(chosen_id);
    if before.copied() != Some(state.selection) {
        state.reveal = state.selection.or(state.reveal);
    }
    ui.ctx_mut().memory.data_insert(chosen_id, state.selection);
    for i in state.rows(holds) {
        ui.named(&(i + 1).to_string(), |ui| {
            sample_row(ui, state, fields, columns, i, &mut delete);
        });
    }
    if let Some(i) = delete {
        state.remove_sample(i);
    }
}

/// The samples as a table under the picture and the map: a head that says what the columns
/// are and has the key that adds one, then a row for each sample. It scrolls.
fn sample_table(
    ui: &mut Ui,
    area: Rect,
    s: f32,
    state: &mut BlendSpaceEditorState,
    fields: &mut AssetFields,
) {
    let st = ui.style();
    let row = TABLE_ROW * s;
    let id = Id::new("blend_space_samples").with(state.path.as_str());
    let inside = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    ui.run_at(area, Direction::TopDown, id, inside, |ui| {
        ui.set_clip(area.intersect(ui.clip_rect()));
        ui.painter().rect_filled(area, 0.0, st.palette.panel);
        let columns = Columns::table(area.width(), &Columns::wishes(&state.doc));
        let head = ui.allocate(Vec2::new(area.width(), row));
        ui.painter().rect_filled(head, 0.0, st.palette.header);
        table_head(ui, head, &columns, state);
        let end = Rect::from_min_max(head.min, head.max - Vec2::new(TABLE_GAP, 0.0));
        add_sample(ui, state, end);
        ScrollArea::new(area.max.y - head.max.y - TABLE_PAD * s)
            .rows(row)
            .auto_shrink(false)
            .inset(0.0)
            .spacing(0.0)
            .show(ui, |ui| sample_rows(ui, state, fields, &columns));
    });
}

/// One sample: its dot, the clip, where it is, how fast it plays, and the key that deletes it.
fn sample_row(
    ui: &mut Ui,
    state: &mut BlendSpaceEditorState,
    fields: &mut AssetFields,
    columns: &Columns,
    i: usize,
    delete: &mut Option<usize>,
) {
    let st = ui.style();
    let h = st.metrics.control_height;
    let w = ui.available_size().x;
    let two = state.doc.is_2d();
    let sample = state.doc.samples[i].clone();
    let id = ui.alloc_id(("sample", i));
    let takes = state.clip_names(&sample.clip).to_vec();
    let has_takes = takes.len() > 1;
    // A file with several clips says which one beside the file.
    let s = st.metrics.row_height / 22.0;
    let row = ui.allocate(Vec2::new(w, TABLE_ROW * s));
    let first = row.min.y + (row.height() - h) * 0.5;
    if state.reveal == Some(i) {
        state.reveal = None;
        ui.scroll_to(row);
    }
    let hover = ui.contains_pointer(row);
    if hover {
        state.row_hover = Some(i);
        if ui.ctx().input.pointer_pressed {
            state.selection = Some(i);
        }
    }
    if state.selection == Some(i) {
        ui.painter().selected_row(row, 0.0, &st);
    } else if hover || state.hovered == Some(i) {
        ui.painter().hovered_row(row, 0.0, &st);
    }
    let dot = Pos2::new(row.min.x + columns.clip.0 * 0.5 + 1.0, row.center().y);
    sample_dot(
        &mut ui.painter(),
        dot,
        8.0,
        i + 1,
        !sample.clip.is_empty(),
        &st,
    );
    ui.name_next("select");
    let dot_area = Rect::from_center_size(dot, Vec2::new(DOT_W, h));
    ui.record(
        id.with("dot"),
        WidgetKind::Label,
        &format!("Sample {}", i + 1),
        dot_area,
    );
    Tooltip::new(format!(
        "Sample {}\nThe dot with this number on the canvas",
        i + 1
    ))
    .show_for(ui, dot_area);

    let inside = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    // The clip. A new sample opens its list at once, and Esc there takes the sample back.
    let slot_id = id.with("clip");
    let clip_w = match has_takes {
        true => (columns.clip.1 * 0.6).floor() - TABLE_GAP,
        false => columns.clip.1,
    };
    let clip_area = Rect::from_min_size(
        Pos2::new(row.min.x + columns.clip.0, first),
        Vec2::new(clip_w, h),
    );
    let is_fresh = state.fresh.is_some_and(|fresh| fresh.index == i);
    // The table goes to the row first: a list opens at a field that is in view.
    let view = ui.clip_rect();
    let is_seen = view.min.y <= row.min.y + 1.0 && row.max.y <= view.max.y + 1.0;
    let is_new = matches!(state.fresh, Some(Fresh { is_open: false, .. })) && is_fresh;
    if (is_new || state.wants_clip == Some(i)) && !is_seen {
        ui.scroll_to(row);
    } else if is_new {
        if !Popup::is_open(ui, slot_id) {
            Popup::toggle(ui, slot_id);
        }
        state.fresh = Some(Fresh {
            index: i,
            is_open: true,
        });
    } else if state.wants_clip == Some(i) {
        state.wants_clip = None;
        if !Popup::is_open(ui, slot_id) {
            Popup::toggle(ui, slot_id);
        }
    }
    let is_fresh = is_fresh && matches!(state.fresh, Some(Fresh { is_open: true, .. }));
    let (pick, _) = ui.run_at(
        clip_area,
        Direction::TopDown,
        id.with("clip cell"),
        inside,
        |ui| {
            // The field of an asset as everywhere: one row, with its key.
            let slot = AssetSlot {
                is_compact: true,
                can_be_none: false,
                in_file: true,
                window_thumbs: fields.float_thumbs,
                empty_label: "Choose clip\u{2026}",
                ..AssetSlot::new(slot_id, "clip", &[AssetType::Animation])
            };
            slot.show(ui, &sample.clip, fields.assets, fields.icons)
        },
    );
    if sample.clip.is_empty() && !Popup::is_open(ui, slot_id) {
        // Inside the field, before the arrow of its list. Behind the field are its two keys.
        let end = clip_area.max.x - 2.0 * (ICON_BUTTON + GAP) - LIST_ARROW;
        let field = Rect::from_min_max(clip_area.min, Pos2::new(end, clip_area.max.y));
        crusty_gui::widgets::error_sign(ui, field);
    }
    let mut picked = pick.filter(|clip| *clip != sample.clip);
    if is_fresh && picked.is_none() && !Popup::is_open(ui, slot_id) {
        // The list was left without a clip: by Esc the sample goes, by a click elsewhere it
        // stays and waits for one.
        let cause = ui.ctx().modal_dismissed(slot_id.with("popup_area"));
        match cause {
            Some(DismissCause::Escape) => state.take_back_fresh(),
            _ => state.settle_fresh(),
        }
        return;
    }

    // The numbers, edited where they stand. The head says what they are.
    let x = ("X", Field::SampleX(i), sample.x);
    let y = ("Y", Field::SampleY(i), sample.y);
    let rate = ("Rate", Field::SampleRate(i), sample.rate_scale);
    let cells = if two { vec![x, y, rate] } else { vec![x, rate] };
    let mut edits = Vec::new();
    for (cell, (left, width)) in cells.iter().zip(&columns.numbers) {
        let area = Rect::from_min_size(Pos2::new(row.min.x + left, first), Vec2::new(*width, h));
        let (edit, _) = ui.run_at(area, Direction::TopDown, id.with(cell.0), inside, |ui| {
            number(ui, cell.0, cell.1, cell.2)
        });
        edits.push(edit);
    }
    for input in edits {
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
                let label = match input.field {
                    Field::SampleRate(_) => "Set rate",
                    _ => "Move sample",
                };
                state.record_sample(i, before, label);
            }
            FieldEvent::None => {}
        }
    }

    // A file with several clips says which one, always: nothing comes or goes with the mark.
    if has_takes {
        let to = row.min.x + columns.clip.0 + columns.clip.1;
        let area = Rect::from_min_max(
            Pos2::new(clip_area.max.x + TABLE_GAP, first),
            Pos2::new(to, first + h),
        );
        let current = sample.clip_name.clone().unwrap_or_else(|| takes[0].clone());
        let mut new = current.as_str();
        ui.run_at(area, Direction::TopDown, id.with("take"), inside, |ui| {
            ui.name_next("clip in file");
            let list = ComboBox::new("take")
                .selected_text(current.as_str())
                .width(area.width())
                .show_ui(ui, |ui| {
                    for name in &takes {
                        SelectableValue::new(&mut new, name.as_str(), name.as_str()).show(ui);
                    }
                });
            Tooltip::new(
                "Clip in the file\nThe file has several clips. This sample plays this one",
            )
            .show_for(ui, list.rect);
        });
        if current != new {
            let clip_name = (new != takes[0]).then(|| new.to_string());
            let to = BlendSample {
                clip_name,
                ..sample.clone()
            };
            state.set_sample(i, to, "Set clip in the file");
        }
    }

    // The bin is quiet until the row is selected, or the pointer or Tab is in it: the eye
    // goes down the numbers.
    let bin = Pos2::new(row.min.x + columns.end, row.center().y - ICON_BUTTON * 0.5);
    let bin = Rect::from_min_size(bin, Vec2::splat(ICON_BUTTON));
    let quiet_in = (state.selection != Some(i)).then_some(row);
    let tip = "Delete Sample (Del)";
    if trash_button(ui, quiet_in, bin, "remove", tip, fields.icons) {
        *delete = Some(i);
    }

    // What the keys of an asset field do is in the menu of the row.
    let meta = fields
        .assets
        .registry
        .get_by_path(std::path::Path::new(&sample.clip))
        .cloned();
    let types = [AssetType::Animation];
    let selected = fields.assets.selection.primary();
    let selected = selected.and_then(|id| fields.assets.registry.get(id));
    let selected = selected.filter(|it| fields.assets.registry.can_be_picked(it, &types));
    let selected = selected.map(|it| with_slashes(&it.path));
    let open_at = context_menu_opens(ui, row);
    if open_at.is_some() {
        state.selection = Some(i);
    }
    let (mut uses, mut shows, mut deletes) = (false, false, false);
    context_menu_at(ui, ("sample menu", i), open_at, |ui| {
        let why = selected
            .is_none()
            .then_some("Select a clip in Assets first");
        let name = selected.as_deref().map_or("the Selected Clip", asset_label);
        uses = ui.menu_item_blocked(format!("Use {name}"), None, why);
        let why = meta.is_none().then_some("The sample has no clip to show");
        shows = ui.menu_item_blocked("Show Clip in Assets", None, why);
        ui.separator();
        deletes = ui.menu_item_danger("Delete Sample", Some("Del"), None);
    });
    if let (true, Some(clip)) = (uses, selected) {
        picked = Some(clip);
    }
    if let (true, Some(meta)) = (shows, &meta) {
        fields.assets.show_asset(meta.id);
    }
    if deletes {
        *delete = Some(i);
    }
    if let Some(clip) = picked {
        state.set_clip(i, clip);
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

fn number(ui: &mut Ui, label: &str, field: Field, before: f32) -> NumberEdit {
    named_number(ui, label, "", field, before)
}

/// A number with `word` in its field, which says what it is where no label does.
fn named_number(ui: &mut Ui, label: &str, word: &str, field: Field, before: f32) -> NumberEdit {
    let mut after = before;
    let value = DragValue::new(&mut after)
        .speed(0.01)
        .width(ui.available_size().x);
    let value = match word {
        "" => value,
        word => value.named(word),
    };
    let value = match field {
        Field::AxisGrid(_) => value
            .range(1.0..=32.0)
            .range_line(true)
            .speed(0.1)
            .decimals(0),
        Field::SampleRate(_) => value.unit("×").range(0.0..=100.0),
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
        .help("How long the blend takes to follow a change of the value, in seconds")
        .no_reset()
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
        || "Choose a mesh whose skeleton fits the clips".to_string(),
        |mesh| format!("Shown now: {}", asset_label(mesh)),
    );
    let chosen = FormRow::new("Preview mesh")
        .help(&tip)
        .no_reset()
        .show(ui, |ui| {
            let slot = AssetSlot {
                window_thumbs: fields.float_thumbs,
                is_compact: true,
                in_file: true,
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

// ── the picture, the bar over it and the splitter ───────────────────────────

/// Where the picture, the bar between and the line or map are.
pub struct Panes {
    pub view: Rect,
    pub bar: Rect,
    pub plot: Rect,
    /// The picture is at the left of the map, and not above it.
    pub is_wide: bool,
}

/// The least that the line or the map needs along the splitter's way.
fn plot_least(doc: &BlendSpaceDoc, is_wide: bool, s: f32) -> f32 {
    match (doc.is_2d(), is_wide) {
        (false, _) => (STRIP_LEAST + LINE_TOP + MARGIN_B) * s,
        (true, true) => (MAP_MIN + MARGIN_L + MARGIN_R) * s,
        (true, false) => (MAP_MIN + MARGIN_T + MARGIN_B) * s,
    }
}

/// One axis: the picture above its line. Two: the picture at the left of a map with axes
/// of one length, or above it in a tab that is too narrow for both. `wanted` is where the
/// user put the splitter, for the two ways: the share of the picture.
pub fn panes(doc: &BlendSpaceDoc, body: Rect, wanted: [Option<f32>; 2], s: f32) -> Panes {
    let bar = SPLITTER_H * s;
    let view_least = MIN_PANE * s;
    let wide_least = plot_least(doc, true, s);
    let is_wide = doc.is_2d() && body.width() >= wide_least + view_least + bar;
    let total = if is_wide { body.width() } else { body.height() };
    let least = plot_least(doc, is_wide, s);
    let plot = match (doc.is_2d(), is_wide) {
        (false, _) => LINE_PANE * s,
        // As wide as the map is high: its axes have one length.
        (true, true) => body.height() - (MARGIN_T + MARGIN_B) * s + (MARGIN_L + MARGIN_R) * s,
        (true, false) => least,
    };
    let share = wanted[usize::from(is_wide)].unwrap_or(1.0 - (plot + bar) / total.max(1.0));
    let (low, high) = (view_least, total - least - bar);
    let view = match low <= high {
        true => (share * total).clamp(low, high),
        // Not room for both: the picture gives way first.
        false => (total - least - bar).max(total * 0.3),
    };
    let cut = |from: f32, to: f32| match is_wide {
        true => Rect::from_min_max(
            Pos2::new(body.min.x + from, body.min.y),
            Pos2::new(body.min.x + to, body.max.y),
        ),
        false => Rect::from_min_max(
            Pos2::new(body.min.x, body.min.y + from),
            Pos2::new(body.max.x, body.min.y + to),
        ),
    };
    Panes {
        view: cut(0.0, view),
        bar: cut(view, view + bar),
        plot: cut(view + bar, total),
        is_wide,
    }
}

/// Where the table of samples is under the picture and the line or map.
pub struct TableRoom {
    /// What the picture and the line or map have.
    pub above: Rect,
    pub bar: Rect,
    pub table: Rect,
}

/// The least height that the picture and the line or map need, in a tab of this `width`.
fn above_least(doc: &BlendSpaceDoc, width: f32, s: f32) -> f32 {
    let bar = SPLITTER_H * s;
    let picture = MIN_PANE * s;
    let is_wide = doc.is_2d() && width >= plot_least(doc, true, s) + picture + bar;
    match is_wide {
        true => plot_least(doc, false, s),
        false => picture + bar + plot_least(doc, false, s),
    }
}

/// The table has the foot of the tab: its head, as many rows as there are samples, four at
/// most where the map above has no more than it needs, and more in a higher tab, and
/// [`TABLE_PAD`] under them. `wanted` is the height that the user gave it. The head and three
/// rows it has always: in a tab that is too low for all, the map gives way. `None` without a
/// sample.
pub fn table_room(
    doc: &BlendSpaceDoc,
    body: Rect,
    wanted: Option<f32>,
    s: f32,
) -> Option<TableRoom> {
    let bar = SPLITTER_H * s;
    let row = TABLE_ROW * s;
    let pad = TABLE_PAD * s;
    let rows = doc.samples.len();
    if rows == 0 {
        return None;
    }
    let of = |rows: usize| row * (1 + rows) as f32 + pad;
    let least = of(rows.min(TABLE_ROWS_LEAST));
    let most = body.height() - bar - above_least(doc, body.width(), s);
    // Whole rows: what is left of one goes to the picture, and no row is cut.
    let most = ((most - pad) / row).floor() * row + pad;
    let most = most.min(of(rows)).max(least);
    let spare = body.height() - bar - of(rows.min(TABLE_ROWS)) - ABOVE_WISH * s;
    let own = of(rows.min(TABLE_ROWS)) + (spare / row).floor().max(0.0) * row;
    let height = wanted.unwrap_or(own).clamp(least, most);
    let cut = |from: f32, to: f32| {
        Rect::from_min_max(
            Pos2::new(body.min.x, body.min.y + from),
            Pos2::new(body.max.x, body.min.y + to),
        )
    };
    let top = (body.height() - height).max(bar);
    Some(TableRoom {
        above: cut(0.0, top - bar),
        bar: cut(top - bar, top),
        table: cut(top, body.height()),
    })
}

/// The bar between the map and the table of samples: a drag gives the table more or fewer
/// rows, whole ones.
fn table_splitter(ui: &mut Ui, room: &TableRoom, s: f32, state: &mut BlendSpaceEditorState) {
    let bar = room.bar;
    let id = ui.alloc_id(("bs_table_splitter", state.path.as_str()));
    let hit = Rect::from_center_size(bar.center(), Vec2::new(bar.width(), SPLITTER_HIT * s));
    ui.name_next("samples split");
    let resp = ui.interact(id, hit);
    ui.record(id, WidgetKind::Splitter, "samples split", hit);
    if let Some(p) = ui.ctx().input.pointer_pos.filter(|_| resp.pressed) {
        let (row, pad) = (TABLE_ROW * s, TABLE_PAD * s);
        let height = room.table.max.y - p.y - bar.height() * 0.5 - pad;
        state.table_height = Some((height / row).round() * row + pad);
    }
    if resp.hovered || resp.pressed {
        ui.ctx_mut().set_cursor_icon(CursorIcon::ResizeNs);
    }
    split_line(ui, id, bar, false, s, resp.hovered, resp.pressed);
}

/// The line of a bar that is dragged, with a short grip in its middle.
fn split_line(
    ui: &mut Ui,
    id: Id,
    bar: Rect,
    is_upright: bool,
    s: f32,
    hovered: bool,
    pressed: bool,
) {
    let st = ui.style();
    let line = splitter_color(ui.ctx_mut(), id, hovered, pressed);
    let mut p = ui.painter();
    p.rect_filled(bar, 0.0, st.palette.panel);
    let c = bar.center();
    let (from, to, grip) = match is_upright {
        true => (
            Pos2::new(c.x, bar.min.y),
            Pos2::new(c.x, bar.max.y),
            Vec2::new(2.0 * s, 24.0 * s),
        ),
        false => (
            Pos2::new(bar.min.x, c.y),
            Pos2::new(bar.max.x, c.y),
            Vec2::new(24.0 * s, 2.0 * s),
        ),
    };
    p.line_segment(from, to, st.metrics.border, line);
    // A short grip in the middle so the bar reads as draggable.
    p.rect_filled(
        Rect::from_center_size(c, grip),
        1.0 * s,
        match pressed {
            true => line,
            false => st.palette.text_disabled,
        },
    );
}

/// The draggable bar between the picture and the line or map. Where it is put is kept
/// while the tab is open, for one axis and for two apart.
fn splitter(ui: &mut Ui, panes: &Panes, body: Rect, s: f32, state: &mut BlendSpaceEditorState) {
    let bar = panes.bar;
    let id = ui.alloc_id(("bs_splitter", state.path.as_str()));
    // The grab target is larger than the drawn bar: a 6 px line is hard to catch. The
    // panes underneath only see presses, so overlap is safe.
    let grab = SPLITTER_HIT * s;
    let hit = match panes.is_wide {
        true => Rect::from_center_size(bar.center(), Vec2::new(grab, bar.height())),
        false => Rect::from_center_size(bar.center(), Vec2::new(bar.width(), grab)),
    };
    ui.name_next("split");
    let resp = ui.interact(id, hit);
    ui.record(id, WidgetKind::Splitter, "split", hit);
    if resp.pressed {
        if let Some(p) = ui.ctx().input.pointer_pos {
            let share = match panes.is_wide {
                true => (p.x - body.min.x) / body.width().max(1.0),
                false => (p.y - body.min.y) / body.height().max(1.0),
            };
            match panes.is_wide {
                true => state.preview.split_wide = share.clamp(0.0, 1.0),
                false => state.preview.split = share.clamp(0.0, 1.0),
            }
        }
    }
    if resp.hovered || resp.pressed {
        ui.ctx_mut().set_cursor_icon(match panes.is_wide {
            true => CursorIcon::ResizeEw,
            false => CursorIcon::ResizeNs,
        });
    }
    state.preview.split_drag = resp.pressed;
    split_line(ui, id, bar, panes.is_wide, s, resp.hovered, resp.pressed);
}

/// What the bar over the picture and the plot leaves, and what it was asked for.
struct TopBar {
    rest: Rect,
    /// The picture is to be framed again.
    frames: bool,
    /// The keys without a modifier are for this tab.
    keys: bool,
}

/// The bar over both parts: what plays, the value that is previewed, and how it is shown.
fn top_bar(
    ui: &mut Ui,
    column: Rect,
    panel_id: Id,
    state: &mut BlendSpaceEditorState,
    fields: &mut AssetFields,
    focused: bool,
) -> TopBar {
    let st = ui.style();
    let h = st.metrics.control_height;
    let icons = fields.icons;
    let mut input = state.preview_input();
    let (bar, mut rest) = split_bar(ui, column);
    let pv = &mut state.preview;
    let time = pv.time();
    let keys = focused
        && !ui.ctx().input_blocked_by_modal()
        && !ui.ctx().text_has_keys()
        && ui.ctx().input.modifiers.is_empty();
    // Without a sample there is nothing that plays, and no value to look at.
    let has_samples = !state.doc.samples.is_empty();
    let transport = Transport {
        id: panel_id.with("transport"),
        what: "preview",
        is_running: pv.playing,
        is_looped: pv.looping,
        now: time,
        length: pv.length,
        blocked: (pv.status.is_some() || pv.length <= 0.0)
            .then_some("Add a sample with a clip that the preview mesh can play"),
        beside: None,
    };
    let (wish, left) = match has_samples {
        true => transport.controls(ui, bar, icons, keys, false),
        false => (None, bar.min.x),
    };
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
    let frame = frame_button(ui, bar, "frame", pv.status.as_deref());
    let frames = frame.clicked;
    let pad = st.spacing.padding;
    let floor = floor_button(ui, bar, left + pad, frame.rect.min.x - pad);
    let after = floor.unwrap_or(frame.rect);
    // "View", as the menu of the picture is called in the clip and in the mesh.
    let settings = panel_id.with("settings");
    let view = Button::new("View")
        .caret()
        .open(Popup::is_open(ui, settings));
    let menu_w = view.desired_size(ui).x;
    let menu_at = Rect::from_min_size(
        Pos2::new(after.min.x - pad - menu_w, bar.center().y - h * 0.5),
        Vec2::new(menu_w, h),
    );
    ui.name_next("Preview");
    let menu = view
        .at(menu_at)
        .tooltip("View Settings\nSmoothing, and the mesh that shows the blend")
        .show(ui);
    if menu.clicked {
        Popup::toggle(ui, settings);
    }

    // The value that the picture shows, for each axis. In a second line where the first
    // has no room for it.
    let axes = match has_samples {
        true => state.doc.active_axes(),
        false => &[],
    };
    const FIELD_W: f32 = 76.0;
    const BETWEEN: f32 = 12.0;
    // The diamond of the map stands before the name of its axis: the field is its value.
    const DIAMOND: f32 = 5.0;
    const MARK_W: f32 = DIAMOND * 2.0 + 6.0;
    let font = st.fonts.body;
    let widths: Vec<f32> = axes
        .iter()
        .map(|axis| {
            ui.painter()
                .measure_text(&axis.name, font, None)
                .x
                .min(132.0)
                + MARK_W
                + 6.0
        })
        .collect();
    // "Preview" before them: the fields are the value that is shown, and not the time.
    let word = "Preview";
    let word_w = ui.painter().measure_text(word, font, None).x + BETWEEN;
    let needed: f32 = word_w + widths.iter().map(|w| w + FIELD_W + BETWEEN).sum::<f32>();
    let mut line = bar;
    let mut start = left;
    let is_beside = menu_at.min.x - left >= needed + BETWEEN;
    if !is_beside {
        (line, rest) = split_bar(ui, rest);
        start = line.min.x + st.spacing.padding;
    }
    let top = line.center().y - h * 0.5;
    if !axes.is_empty() {
        if is_beside {
            // A line between the time and the value.
            let (from, to) = (line.center().y - h * 0.5, line.center().y + h * 0.5);
            let x = start + 0.5;
            let color = st.palette.stroke;
            ui.painter()
                .line_segment(Pos2::new(x, from), Pos2::new(x, to), 1.0, color);
            start += BETWEEN;
        }
        let area = Rect::from_min_size(Pos2::new(start, top), Vec2::new(word_w, h));
        line_text(ui, start, area, word_w, word, st.palette.text_secondary);
        start += word_w;
    }
    let mut edited = false;
    for (i, axis) in axes.iter().enumerate() {
        let label_w = widths[i].min((line.max.x - start - FIELD_W - BETWEEN).max(0.0));
        let area = Rect::from_min_size(Pos2::new(start, top), Vec2::new(label_w, h));
        let mark = Pos2::new(start + DIAMOND, area.center().y);
        diamond(&mut ui.painter(), mark, DIAMOND, st.palette.text);
        name_text(
            ui,
            start + MARK_W,
            area,
            label_w - MARK_W - 6.0,
            &axis.name,
            st.palette.text_secondary,
        );
        let field = Rect::from_min_size(Pos2::new(start + label_w, top), Vec2::new(FIELD_W, h));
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
        let both = Rect::from_min_max(area.min, field.max);
        let tip = format!(
            "{}\nThe value that the picture shows. The diamond on the map is the same",
            axis.name
        );
        Tooltip::new(tip).under(both).show_for(ui, area);
        start = field.max.x + BETWEEN;
    }
    if edited {
        state.set_preview(input);
    }

    // Below its button, the right edges in one line, and never over the panel beside.
    const POPUP_W: f32 = 320.0;
    let from = (menu.rect.max.x - POPUP_W).max(column.min.x + 4.0);
    let anchor = Rect::from_min_max(Pos2::new(from, menu.rect.min.y), menu.rect.max);
    Popup::new(settings, anchor, POPUP_W)
        .opener(menu.id)
        .show(ui, |ui| {
            let area = Rect::from_min_size(ui.cursor(), ui.available_size());
            let inside = UiOptions {
                padding: Vec2::splat(4.0),
                spacing: 4.0,
            };
            let id = ui.alloc_id("preview settings");
            let (_, used) = ui.run_at(area, Direction::TopDown, id, inside, |ui| {
                preview_settings(ui, state, fields);
                if floor.is_none() {
                    floor_switch(ui);
                }
            });
            ui.allocate(used.size());
        });
    TopBar { rest, frames, keys }
}

/// The picture of the blend, with the floor under it.
fn picture_pane(
    ui: &mut Ui,
    panes: &Panes,
    panel_id: Id,
    state: &mut BlendSpaceEditorState,
    texture: Option<TextureId>,
    icons: &HashMap<String, TextureId>,
    bar: &TopBar,
) {
    let view = panes.view;
    if state.doc.samples.is_empty() {
        no_samples(ui, view, state);
        return;
    }
    let s = ui.style().metrics.row_height / 22.0;
    let pv = &mut state.preview;
    let time = pv.time();
    if let Some(gpu) = &mut pv.gpu {
        let first = gpu.size.0 == 0 || gpu.size.1 == 0;
        let by_key = bar.keys && ui.ctx().input.key_pressed(UiKey::Char('f'));
        if first || bar.frames || by_key {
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
    let joints = pv.skeleton.as_ref().map(|it| it.model_space.as_slice());
    skinned_preview_pane(
        ui,
        view,
        s,
        panel_id.with("bs_preview"),
        PreviewPaneCtx {
            gpu: pv.gpu.as_mut(),
            joints: joints.unwrap_or_default(),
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
}

/// Instead of the picture while there is nothing to show: what a sample is, and the way to
/// add the first one.
fn no_samples(ui: &mut Ui, view: Rect, state: &mut BlendSpaceEditorState) {
    let ground = ui.style().palette.panel;
    ui.painter().rect_filled(view, 0.0, ground);
    let hint = "A sample is a clip at a place on the axis";
    let wrong = state.doc.active_axes().iter().any(|a| a.min >= a.max);
    let add = Button::add(ui, "Add Sample").blocked(wrong.then_some(NO_RANGE));
    let is_asked = EmptyState::new("No samples yet")
        .hint(hint)
        .button(add)
        .show(ui, view);
    if is_asked {
        state.add_at_preview(state.preview_input());
    }
}

// ── canvas ──────────────────────────────────────────────────────────────────

/// The plot frame: the canvas rect minus the margins the axis labels live
/// in. `left` is the Y-label column width (the caller measures it so a
/// long axis name gets room). One axis: a strip of fixed height centred in
/// the frame, keeping the same left/bottom margins. Two: a square in the middle of
/// it, so that a step on X is as long as a step on Y.
pub fn plot_rect(doc: &BlendSpaceDoc, canvas: Rect, left: f32, s: f32) -> Rect {
    let min = canvas.min + Vec2::new(left, margin_top(doc) * s);
    let max = canvas.max - Vec2::new(MARGIN_R * s, MARGIN_B * s);
    let frame = Rect::from_min_max(min, Pos2::new(max.x.max(min.x), max.y.max(min.y)));
    if doc.is_2d() {
        let side = frame.width().min(frame.height());
        Rect::from_center_size(frame.center(), Vec2::splat(side))
    } else {
        let h = (STRIP_H * s).min(frame.height());
        Rect::from_center_size(frame.center(), Vec2::new(frame.width(), h))
    }
}

/// Where the values of the axes are in the frame `plot`: [`ROOM`] inside it at both ends, so
/// that a sample at the least or the most has its circle, its name and its share in the
/// frame, and not on its edge. A line has that along it only.
pub fn value_rect(doc: &BlendSpaceDoc, plot: Rect) -> Rect {
    // A small frame keeps three quarters of itself for the values: its samples are near
    // one another as it is.
    let room = |length: f32| ROOM.min(length / 8.0);
    let x = room(plot.width());
    let y = match doc.is_2d() {
        true => room(plot.height()),
        false => 0.0,
    };
    Rect::from_min_max(plot.min + Vec2::new(x, y), plot.max - Vec2::new(x, y))
}

fn norm(a: &BlendAxis, v: f32) -> f32 {
    let span = a.max - a.min;
    if span.abs() < 1e-6 {
        0.5
    } else {
        (v - a.min) / span
    }
}

/// Axis units → screen: min at the left/bottom of the [`value_rect`] of the frame `plot`,
/// max at its right/top. `y` is the strip's centreline for one axis.
pub fn doc_to_screen(doc: &BlendSpaceDoc, plot: Rect, p: [f32; 2]) -> Pos2 {
    let plot = value_rect(doc, plot);
    let y = if doc.is_2d() {
        plot.max.y - norm(&doc.axes[1], p[1]) * plot.height()
    } else {
        plot.center().y
    };
    Pos2::new(plot.min.x + norm(&doc.axes[0], p[0]) * plot.width(), y)
}

/// Screen → axis units (unclamped). One-axis spaces report `y = 0`.
pub fn screen_to_doc(doc: &BlendSpaceDoc, plot: Rect, p: Pos2) -> [f32; 2] {
    let plot = value_rect(doc, plot);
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

/// The line or the map beside the picture, with its samples and the value that is previewed.
/// Returns where its frame is.
fn canvas(
    ui: &mut Ui,
    rect: Rect,
    s: f32,
    selection: Color,
    state: &mut BlendSpaceEditorState,
) -> Rect {
    let st = ui.style();
    let two = state.doc.is_2d();
    let (left, right) = match two {
        true => (MARGIN_L * s, 0.0),
        false => (LINE_MARGIN * s, ((LINE_MARGIN - MARGIN_R) * s).max(0.0)),
    };
    let inset = Rect::from_min_max(rect.min, Pos2::new(rect.max.x - right, rect.max.y));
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
            let y_labels = Rect::from_min_max(
                Pos2::new((plot.min.x - left).max(rect.min.x), plot.min.y),
                Pos2::new(plot.min.x - LABEL_GAP * s, plot.max.y),
            );
            let y_name = draw_frame_and_grid(ui, plot, y_labels, s, state, &st);
            if two {
                draw_triangulation(ui, plot, s, state, &st);
            }
            draw_samples(ui, rect, plot, selection, state, &st, y_name);
        },
    );
    canvas_menu(ui, state);
    plot
}

/// Everything the pointer does on the canvas: primary presses on samples
/// and the background, a double click that adds a sample, a right press for the menu.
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
    let text_focused = ui.ctx().text_has_keys();
    state.hovered = None;
    let hit_r = SAMPLE_HIT * s;
    let to_doc = |doc: &BlendSpaceDoc, p: Pos2| screen_to_doc(doc, plot, p);

    // The ground of the plot, under the samples and the diamond: a double click on it
    // adds a sample there.
    let ground = ui.alloc_id("plot");
    ui.name_next("plot");
    let on_plot = ui.interact(ground, plot);
    ui.record(ground, WidgetKind::Region, "Plot", plot);
    let marker = doc_to_screen(&state.doc, plot, state.preview_input());
    let handle = Rect::from_center_size(marker, Vec2::splat(2.0 * hit_r));
    let on_sample = |p: Pos2| {
        state.doc.samples.iter().any(|sm| {
            let at = doc_to_screen(&state.doc, plot, [sm.x, sm.y]);
            (at.x - p.x).abs() <= hit_r && (at.y - p.y).abs() <= hit_r
        })
    };
    let is_free = |p: Pos2| !on_sample(p) && (state.doc.samples.is_empty() || !handle.contains(p));
    // The diamond is on its value, which can be that of a sample: there the sample is taken.
    let is_on_sample = pointer.is_some_and(on_sample);
    let range_ok = state.doc.active_axes().iter().all(|a| a.min < a.max);
    if on_plot.double_clicked(ui) && !modal && range_ok {
        if let Some(p) = pointer.filter(|p| is_free(*p)) {
            state.preview_drag = false;
            let at = to_doc(&state.doc, p);
            state.begin_sample_at(at, !shift);
            return;
        }
    }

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

    // There is no value to preview without a sample. The menu can add one.
    let has_samples = !state.doc.samples.is_empty();

    // A live gesture owns the pointer: no hit test can steal it mid-drag.
    if state.drag.is_some() {
        ui.ctx_mut().set_cursor_icon(CursorIcon::Move);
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
        ui.ctx_mut().set_cursor_icon(CursorIcon::Crosshair);
        if let Some(p) = pointer {
            let d = to_doc(&state.doc, p + Vec2::new(0.0, state.marker_offset));
            state.set_preview(d);
        }
        if !pointer_down {
            state.preview_drag = false;
        }
        return;
    }

    if has_samples {
        let id = ui.alloc_id("preview point");
        ui.name_next("preview point");
        let preview = ui.interact(id, handle);
        ui.record(id, WidgetKind::Region, "Preview point", handle);
        if preview.hovered && !is_on_sample {
            ui.tooltip_for(
                handle,
                "Preview\nDrag to see the blend at another value. Esc puts it back",
            );
        }
        if preview.pressed && pressed && !modal && !is_on_sample {
            state.preview_drag = true;
            state.marker_offset = marker.y - pointer.unwrap_or(marker).y;
            state.set_preview(state.preview_input());
            return;
        }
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
    // The pointer says what a press would do, before it.
    if state.hovered.is_some() {
        ui.ctx_mut().set_cursor_icon(CursorIcon::Move);
    } else if has_samples && pointer.is_some_and(|p| plot.contains(p)) && on_plot.hovered {
        ui.ctx_mut().set_cursor_icon(CursorIcon::Crosshair);
    }
    if let (Some(i), false) = (state.hovered, pointer_down) {
        let sm = &state.doc.samples[i];
        let axes = state.doc.active_axes();
        let place: Vec<String> = axes
            .iter()
            .zip([sm.x, sm.y])
            .map(|(axis, value)| format!("{} {value:.2}", axis.name))
            .collect();
        let text = format!(
            "{}\n{} · Rate {}",
            sample_name(sm),
            place.join(", "),
            quantity(sm.rate_scale, "×")
        );
        if let Some((_, b)) = hits.iter().find(|(k, _)| *k == i) {
            crusty_gui::widgets::show_tooltip_for(ui, *b, &text);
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
    if pressed && !modal && !state.preview.split_drag && has_samples {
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

/// The right-click menu: "Add Sample Here" on the background, "Delete
/// Sample" on a sample, and the preview point (set here / clear) — the
/// discoverable route to what Ctrl+click does.
fn canvas_menu(ui: &mut Ui, state: &mut BlendSpaceEditorState) {
    let Some(mut m) = state.menu else { return };
    let open_at = m.open_at.take().map(|a| Pos2::new(a[0], a[1]));
    state.menu = Some(m);
    let has_preview = state.preview_point.is_some();
    let (mut add, mut delete, mut preview, mut clear) = (false, false, false, false);
    context_menu_at(ui, ("bs_canvas_menu", state.path.as_str()), open_at, |ui| {
        if m.sample.is_none() {
            add = ui.menu_item("Add Sample Here");
        }
        if !state.doc.samples.is_empty() {
            preview = ui.menu_item("Preview Here");
        }
        if has_preview {
            clear = ui.menu_item_shortcut("Clear Preview", "Esc", true);
        }
        if m.sample.is_some() {
            ui.separator();
            delete = ui.menu_item_danger("Delete Sample", Some("Del"), None);
        }
    });
    if add {
        state.begin_sample_at(m.at, m.snap);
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

/// The frame, its grid, and the axis labels in the margins around it. Gives back where the
/// name of the Y axis is.
fn draw_frame_and_grid(
    ui: &mut Ui,
    frame: Rect,
    y_labels: Rect,
    s: f32,
    state: &BlendSpaceEditorState,
    st: &Style,
) -> Option<Rect> {
    let doc = &state.doc;
    let bg = st.palette.panel;
    let small = st.fonts.body;
    let mut p = ui.painter();
    p.rect_filled(frame, 0.0, bg);

    // The steps are where the values are: the first and the last a little inside the frame.
    let values = value_rect(doc, frame);
    let ax = &doc.axes[0];
    let count = ax.grid_divisions.clamp(1, 64);
    for i in 0..=count {
        let x = values.min.x + values.width() * i as f32 / count as f32;
        p.line_segment(
            Pos2::new(x, frame.min.y),
            Pos2::new(x, frame.max.y),
            st.metrics.border,
            grid_minor(bg),
        );
    }
    if doc.is_2d() {
        let ay = &doc.axes[1];
        let count = ay.grid_divisions.clamp(1, 64);
        for j in 0..=count {
            let y = values.min.y + values.height() * j as f32 / count as f32;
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

    // Margin labels: the values of the steps in mono along the edges, and the name of each
    // axis as plain words at the end to which it grows (and the parameter it reads, when
    // that differs).
    let mono = FontFamily::Mono;
    let secondary = st.palette.text_secondary;
    let fmt = |v: f32| {
        format!("{v:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    };
    let below = frame.max.y + LABEL_GAP * s;
    let count = ax.grid_divisions.clamp(1, 64);
    let skip = ((count as f32 * 42.0 / values.width().max(1.0)).ceil() as u32).max(1);
    for i in numbered_steps(ax.min, ax.max, count, skip) {
        let f = i as f32 / count as f32;
        let label = fmt(ax.min + (ax.max - ax.min) * f);
        let width = p.measure_text_family(&label, small, None, mono).x;
        let x = values.min.x + values.width() * f;
        p.text_family(
            Pos2::new(x - width * 0.5, below - small * LINE_LEAD),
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
    let title = p.elide(&title, st.fonts.body, frame.width(), Elide::Middle);
    let tw = p.measure_text(&title, st.fonts.body, None).x;
    let at = Pos2::new(frame.max.x - tw, below + small * 1.3);
    p.text(at, &title, st.fonts.body, st.palette.text, None);
    if !doc.is_2d() {
        return None;
    }
    let ay = &doc.axes[1];
    // The values of the steps beside the edge, as under the X axis.
    let count = ay.grid_divisions.clamp(1, 64);
    let skip = ((count as f32 * 26.0 / values.height().max(1.0)).ceil() as u32).max(1);
    for j in numbered_steps(ay.min, ay.max, count, skip) {
        let f = j as f32 / count as f32;
        let y = values.max.y - values.height() * f;
        let label = fmt(ay.min + (ay.max - ay.min) * f);
        let size = p.measure_text_family(&label, small, None, mono);
        p.text_family(
            Pos2::new(y_labels.max.x - size.x, y - size.y * 0.5),
            &label,
            small,
            secondary,
            None,
            mono,
        );
    }
    // The name over the upper end of the axis, as that of X is under its right end.
    let title = param_note(ay).map_or_else(
        || ay.name.clone(),
        |driver| format!("{} · {driver}", ay.name),
    );
    let room = y_labels.width() + frame.width() * 0.5;
    let title = p.elide(&title, st.fonts.body, room.max(0.0), Elide::Middle);
    let size = p.measure_text(&title, st.fonts.body, None);
    let x = (y_labels.max.x - size.x).max(y_labels.min.x + 8.0 * s);
    let at = Pos2::new(x, frame.min.y - small * 0.7 - 6.0 * s - size.y);
    p.text(at, &title, st.fonts.body, st.palette.text, None);
    Some(Rect::from_min_size(at, size))
}

/// Which of the `count + 1` steps of an axis have their number, where only every `skip`th
/// has room. The two ends always, and zero if it is a step between them: the others are
/// counted from zero, so that the numbers are the same at both sides of it, or else from
/// the first step. One that is nearer to an end than `skip` gives way to that.
fn numbered_steps(min: f32, max: f32, count: u32, skip: u32) -> Vec<u32> {
    let span = max - min;
    let zero = match span.abs() > 1e-6 {
        true => -min / span * count as f32,
        false => 0.0,
    };
    let is_step = zero > 0.5 && zero < count as f32 - 0.5 && (zero - zero.round()).abs() < 1e-3;
    let from = if is_step { zero.round() as u32 } else { 0 };
    let has_number = |i: &u32| {
        let is_end = *i == 0 || *i == count;
        let has_room = *i >= skip && count - *i >= skip;
        is_end || *i == from || (i.abs_diff(from) % skip == 0 && has_room)
    };
    (0..=count).filter(has_number).collect()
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

/// Whether two rects share any room.
fn overlap(a: Rect, b: Rect) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

/// The place of a label at a point that is `away` wide: under it, else above it, else
/// at its right, else at its left. Inside `bounds`, and on nothing that is `occupied`.
fn place_label(
    point: Pos2,
    away: f32,
    size: Vec2,
    bounds: Rect,
    occupied: &mut Vec<Rect>,
) -> Option<Rect> {
    let centred = (point.x - size.x * 0.5)
        .min(bounds.max.x - size.x)
        .max(bounds.min.x);
    let level = point.y - size.y * 0.5;
    let candidates = [
        Pos2::new(centred, point.y + away),
        Pos2::new(centred, point.y - away - size.y),
        Pos2::new(point.x + away + 2.0, level),
        Pos2::new(point.x - away - 2.0 - size.x, level),
    ];
    let free = |at: &Pos2| {
        let area = Rect::from_min_size(*at, size);
        let inside = area.min.x >= bounds.min.x
            && area.max.x <= bounds.max.x
            && area.min.y >= bounds.min.y
            && area.max.y <= bounds.max.y;
        inside
            && occupied
                .iter()
                .all(|other| !overlap(other.expand(2.0), area))
    };
    let at = candidates.into_iter().find(free)?;
    let rect = Rect::from_min_size(at, size);
    occupied.push(rect);
    Some(rect)
}

/// How far the weight of a sample is moved from its place to be free: not at all, else by
/// lines, the nearest first.
fn weight_steps(height: f32) -> impl Iterator<Item = f32> {
    std::iter::once(0.0).chain((1..=5).flat_map(move |i| {
        let d = i as f32 * (height + 3.0);
        [-d, d]
    }))
}

/// Whether `area` is between `low` and `high` and on nothing that is `occupied`.
fn is_free(area: Rect, occupied: &[Rect], low: f32, high: f32) -> bool {
    let is_clear = |other: &Rect| !overlap(other.expand(2.0), area);
    area.min.y >= low && area.max.y <= high && occupied.iter().all(is_clear)
}

/// A free place for the weight of a sample: at `area`, else the nearest line above or below.
fn free_label(area: Rect, occupied: &mut Vec<Rect>, low: f32, high: f32) -> Option<Rect> {
    let moved = |by: f32| area.translate(Vec2::new(0.0, by));
    let by = weight_steps(area.height()).find(|by| is_free(moved(*by), occupied, low, high))?;
    occupied.push(moved(by));
    Some(moved(by))
}

/// Where the weights of the samples are: all moved by the same way, so that those of
/// samples at one height stand on one line. Each for itself where no line has room for all.
fn weight_places(
    areas: &[Rect],
    occupied: &mut Vec<Rect>,
    low: f32,
    high: f32,
) -> Vec<Option<Rect>> {
    let height = areas.first().map_or(0.0, |area| area.height());
    let moved = |area: &Rect, by: f32| area.translate(Vec2::new(0.0, by));
    let fits_all = |by: &f32| {
        let mut taken = occupied.clone();
        areas.iter().all(|area| {
            let area = moved(area, *by);
            let is_ok = is_free(area, &taken, low, high);
            taken.push(area);
            is_ok
        })
    };
    match weight_steps(height).find(fits_all) {
        Some(by) => {
            let places: Vec<Rect> = areas.iter().map(|area| moved(area, by)).collect();
            occupied.extend(&places);
            places.into_iter().map(Some).collect()
        }
        None => {
            let each = areas.iter();
            each.map(|area| free_label(*area, occupied, low, high))
                .collect()
        }
    }
}

fn draw_samples(
    ui: &mut Ui,
    canvas: Rect,
    plot: Rect,
    selection: Color,
    state: &BlendSpaceEditorState,
    st: &Style,
    y_name: Option<Rect>,
) {
    let s = st.metrics.row_height / 22.0;
    let doc = &state.doc;
    let two = doc.is_2d();
    let r = SAMPLE_R * s;
    let font = st.fonts.body;
    let weights = state.preview_weights();
    // The diamond is on the value that is previewed.
    let marker = doc_to_screen(doc, plot, state.preview_input());
    let white = st.palette.text;
    let centers: Vec<Pos2> = doc
        .samples
        .iter()
        .map(|sm| doc_to_screen(doc, plot, [sm.x, sm.y]))
        .collect();
    let mut p = ui.painter();

    // The picture beside it says that there is no sample, and has the key that adds one.
    if doc.samples.is_empty() {
        return;
    }

    // The value that is previewed: a thin line across the map from each axis. Its diamond
    // is on the axis and a dot is where the lines meet, both drawn after the samples, so
    // nothing of it is around a circle: that is the ring of the sample that is selected.
    let line = white.with_alpha(PREVIEW_LINE);
    let (from, to) = (
        Pos2::new(marker.x, plot.min.y),
        Pos2::new(marker.x, plot.max.y),
    );
    p.line_segment(from, to, st.metrics.border, line);
    if two {
        let (from, to) = (
            Pos2::new(plot.min.x, marker.y),
            Pos2::new(plot.max.x, marker.y),
        );
        p.line_segment(from, to, st.metrics.border, line);
    }
    // Where the value is on a sample, its dot would be under the circle: a hollow diamond
    // around the sample says it, outside of the ring of the one that is selected. Before
    // the names and the shares, which stay whole where a corner reaches them.
    let reach = r + (RING_AWAY + RING_W + PREVIEW_DOT) * s;
    let on = centers.iter().find(|c| (**c - marker).length() < reach);
    if let Some(c) = on {
        let half = (r + (RING_AWAY + RING_W + 3.0) * s) * std::f32::consts::SQRT_2;
        let mut corners = diamond_points(*c, half).to_vec();
        corners.push(corners[0]);
        p.polyline(&corners, 1.5 * s, white);
    }
    // On a sample the value is that of the sample: its row and the bar say it.
    let is_under = |c: &Pos2| (c.x - marker.x).abs() < r && (c.y - marker.y).abs() < r;
    let over = centers.iter().any(is_under);
    let half = (PREVIEW_DOT + 2.0) * s;
    let [x, y] = state.preview_input();
    let text = if two {
        format!("{x:.2}, {y:.2}")
    } else {
        format!("{x:.2}")
    };
    let value = ValueChip::new(text);
    let chip_size = value.size(ui);
    // The chip with the value is above the diamond, or on the side that is free. It stays
    // in the canvas, and beside a map out of the values of its Y axis: at an edge the chip
    // is moved, the diamond is on its value.
    let left = if two { plot.min.x - 4.0 } else { canvas.min.x };
    let bounds = Rect::from_min_max(Pos2::new(left, canvas.min.y), canvas.max);
    let away = half + 5.0 * s;
    let beside = chip_size.x * 0.5 + away;
    let weight_h = ui
        .painter()
        .measure_text_family("100%", font, None, FontFamily::Mono)
        .y
        + 10.0 * s;
    let above = marker - Vec2::new(0.0, away + chip_size.y * 0.5);
    let after = marker + Vec2::new(beside, 0.0);
    let before = marker - Vec2::new(beside, 0.0);
    let places = [above, after, before]
        .map(|place| kept_inside(Rect::from_center_size(place, chip_size), bounds));
    let is_free = |chip: &Rect| {
        // The name of a sample is under its dot.
        let covers = |c: &Pos2| {
            let sample = Rect::from_min_max(
                *c - Vec2::new(NAME_W * 0.25, r + 2.0),
                *c + Vec2::new(NAME_W * 0.25, r + 22.0 * s),
            );
            !is_under(c) && overlap(sample, *chip)
        };
        !overlap(
            *chip,
            Rect::from_center_size(marker, Vec2::splat(2.0 * half)),
        ) && !centers.iter().any(covers)
    };
    let chip = places.iter().copied().find(is_free).unwrap_or(places[0]);
    let mut occupied = vec![Rect::from_center_size(
        marker,
        Vec2::splat(2.0 * half + 2.0 * s),
    )];
    occupied.extend(y_name);
    // No chip beside the name and the share of a sample that the value is on.
    if !over {
        occupied.push(chip);
        value.paint(ui, chip);
    }
    let mut p = ui.painter();

    for (i, sm) in doc.samples.iter().enumerate() {
        let c = centers[i];
        let hovered = state.hovered == Some(i) || state.row_hover == Some(i);
        // The lines of the preview end before a circle, and before the ring of the one
        // that is selected: they go through neither.
        let clear = match state.selection == Some(i) {
            true => RING_AWAY + RING_W + 2.0,
            false => 2.0,
        };
        p.circle_filled(c, r + clear * s, st.palette.panel);
        if hovered && state.selection != Some(i) {
            p.circle_stroke(c, r + 2.0 * s, st.metrics.border, white);
        }
        sample_dot(&mut p, c, r, i + 1, !sm.clip.is_empty(), st);
        occupied.push(Rect::from_center_size(c, Vec2::splat(2.0 * r + 4.0 * s)));
    }

    // The name of the clip: under its dot, or where there is room beside it.
    let bounds = match two {
        true => Rect::from_min_max(
            Pos2::new(plot.min.x - 6.0 * s, plot.min.y - 30.0 * s),
            Pos2::new(plot.max.x + 12.0 * s, plot.max.y),
        ),
        false => Rect::from_min_max(
            Pos2::new(canvas.min.x + 2.0, plot.min.y),
            Pos2::new(canvas.max.x - 2.0, plot.max.y),
        ),
    };
    let names = map_names(&doc.samples, two);
    for (i, (name, behind)) in names.iter().enumerate() {
        // Always centred under its circle: cut to what has room there, and on a line to
        // what the neighbours leave.
        let c = centers[i];
        let beside = 2.0 * (c.x - bounds.min.x).min(bounds.max.x - c.x);
        let room = match two {
            true => beside,
            false => beside.min(name_room(&centers, i)),
        };
        if room < NAME_LEAST {
            continue;
        }
        // What tells it from its like stays whole: the name gives way.
        let behind_w = match behind.is_empty() {
            true => 0.0,
            false => p.measure_text(behind, font, None).x + 4.0 * s,
        };
        let name_room = (room.min(NAME_W) - behind_w).max(NAME_LEAST);
        let name = p.elide(name, font, name_room, Elide::Middle);
        let name_size = p.measure_text(&name, font, None);
        let size = Vec2::new(name_size.x + behind_w, name_size.y);
        // Under the ring of the one that is selected, too.
        let away = r + (RING_AWAY + RING_W + 2.0) * s;
        if let Some(area) = place_label(c, away, size, bounds, &mut occupied) {
            if area.min.x < marker.x && marker.x < area.max.x {
                // The line from the value to the axis does not go through the name.
                p.rect_filled(area.expand(2.0), 0.0, st.palette.panel);
            }
            p.text(area.min, &name, font, st.palette.text, None);
            let after = Pos2::new(area.max.x - behind_w + 4.0 * s, area.min.y);
            p.text(after, behind, font, st.palette.text_secondary, None);
        }
    }

    // How much of each sample is in the blend: over its dot, all on one line where they can.
    let low = plot.min.y - 32.0 * s;
    let high = plot.max.y;
    let fill = asset_color("animation");
    let mut labels = Vec::new();
    for &(i, weight) in &weights {
        let Some(c) = centers.get(i).copied() else {
            continue;
        };
        let pct = format!("{:.0}%", weight * 100.0);
        let size = p.measure_text_family(&pct, font, None, FontFamily::Mono);
        let w = size.x.max(48.0 * s);
        let height = weight_h;
        let mut x = c.x - w * 0.5;
        let is_here = is_under(&c);
        // The line from the value goes up beside a sample that it is not on.
        if !is_here && (marker.x - c.x).abs() < w * 0.5 + 12.0 * s {
            x += if c.x < plot.center().x { w } else { -w };
        }
        if two {
            // Beside a map are the values of its Y axis.
            x = x.min(plot.max.x - w).max(plot.min.x - 12.0 * s);
        }
        let area = Rect::from_min_size(Pos2::new(x, c.y - 45.0 * s), Vec2::new(w, height));
        labels.push((area, pct, size, weight));
    }
    let areas: Vec<Rect> = labels.iter().map(|label| label.0).collect();
    for (area, (_, pct, size, weight)) in weight_places(&areas, &mut occupied, low, high)
        .into_iter()
        .zip(&labels)
    {
        let Some(area) = area else {
            continue;
        };
        let w = area.width();
        let words = Rect::from_min_size(area.min + Vec2::new((w - size.x) * 0.5, 0.0), *size);
        if words.min.x < marker.x && marker.x < words.max.x {
            // Nor through the share of the sample that it is on, down to its bar: no
            // corner of the diamond shows between the two.
            let ground = Rect::from_min_max(words.min, Pos2::new(words.max.x, area.max.y));
            p.rect_filled(ground.expand(2.0).intersect(plot), 0.0, st.palette.panel);
        }
        p.text_family(
            words.min,
            pct,
            font,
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
    let mark = PREVIEW_DIAMOND * s;
    diamond(&mut p, Pos2::new(marker.x, plot.max.y), mark, white);
    if two {
        diamond(&mut p, Pos2::new(plot.min.x, marker.y), mark, white);
    }
    // The dot is never on a circle or on the ring around one: the diamond is there.
    if on.is_none() {
        p.circle_filled(marker, PREVIEW_DOT * s, white);
    }
    // Last, and whole: nothing lies over what says which sample is selected.
    if let Some(c) = state.selection.and_then(|i| centers.get(i)) {
        let middle = r + (RING_AWAY + RING_W * 0.5) * s;
        p.circle_stroke(*c, middle, RING_W * s, selection);
    }
}

/// How wide the name under sample `i` of a line can be: to the middle between it and the
/// nearest one at each side, less a gap.
fn name_room(centers: &[Pos2], i: usize) -> f32 {
    let others = centers.iter().enumerate().filter(|(at, _)| *at != i);
    let nearest = others
        .map(|(_, c)| (c.x - centers[i].x).abs())
        .fold(f32::INFINITY, f32::min);
    nearest - 8.0
}

/// The corners of a diamond around `at`: `half` is from its middle to a corner.
fn diamond_points(at: Pos2, half: f32) -> [Pos2; 4] {
    [
        at - Vec2::new(0.0, half),
        at + Vec2::new(half, 0.0),
        at + Vec2::new(0.0, half),
        at - Vec2::new(half, 0.0),
    ]
}

/// The mark of the value that is previewed: on the map, and before its name in the bar.
fn diamond(p: &mut crusty_gui::paint::Painter, at: Pos2, half: f32, color: Color) {
    p.convex_polygon_filled(diamond_points(at, half).to_vec(), color);
}

/// `rect` moved as little as needed to be in `bounds`.
fn kept_inside(rect: Rect, bounds: Rect) -> Rect {
    let x = (bounds.min.x - rect.min.x).max(0.0) - (rect.max.x - bounds.max.x).max(0.0);
    let y = (bounds.min.y - rect.min.y).max(0.0) - (rect.max.y - bounds.max.y).max(0.0);
    rect.translate(Vec2::new(x, y))
}

fn handle_panel_keys(
    ui: &Ui,
    state: &mut BlendSpaceEditorState,
    handle_shortcuts: bool,
    out: &mut BlendSpaceEditorOutput,
) {
    let input = &ui.ctx().input;
    if ui.ctx().text_has_keys() || ui.ctx().modal_any_open() {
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

    #[test]
    fn escape_keeps_preview() {
        use super::super::panel_input_tests::Screen;
        let mut state = BlendSpaceEditorState::from_doc(doc_2d(), "test.blendspace");
        state.preview_point = Some([0.0, 0.0]);
        let Some(mut screen) = Screen::new(state, |ui, rect, state, assets| {
            blend_space_editor_panel(
                ui,
                rect,
                BlendSpaceEditorPanelCtx {
                    state,
                    graphs: &HashMap::new(),
                    icons: &HashMap::new(),
                    assets,
                    float_thumbs: None,
                    mesh_assets: &[],
                    texture: None,
                    selection_outline: ui.style().palette.text,
                    focused: true,
                    handle_shortcuts: true,
                },
            );
        }) else {
            return;
        };
        screen.write("Axes/x axis/Label/label", "New name");
        assert!(screen.state.preview_point.is_some());
        screen.key(UiKey::Escape, Modifiers::empty());
        assert_eq!(screen.state.preview_point, Some([0.0, 0.0]));
    }

    use super::*;
    use node_graph_types::{PropValue, VarDecl};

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
    fn a_name_is_under_its_dot_and_goes_to_the_free_side() {
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 100.0));
        let size = Vec2::new(50.0, 14.0);
        let mut occupied = Vec::new();
        let dot = Pos2::new(100.0, 40.0);
        let under = place_label(dot, 15.0, size, bounds, &mut occupied).unwrap();
        assert_eq!(under.min, Pos2::new(75.0, 55.0));
        // Another dot at the same place: its name does not lie on the first.
        let above = place_label(dot, 15.0, size, bounds, &mut occupied).unwrap();
        assert_eq!(above.max.y, 25.0);
        // At the lower edge there is no room under the dot.
        let low = Pos2::new(200.0, 95.0);
        let name = place_label(low, 15.0, size, bounds, &mut occupied).unwrap();
        assert!(name.max.y <= 80.0);
        // At the left edge the name stays inside.
        let edge = place_label(Pos2::new(5.0, 40.0), 15.0, size, bounds, &mut occupied).unwrap();
        assert_eq!(edge.min.x, 0.0);
    }

    #[test]
    fn neighbouring_weights_use_separate_lines() {
        let mut occupied = Vec::new();
        let area = Rect::from_min_size(Pos2::new(20.0, 40.0), Vec2::new(50.0, 14.0));
        let mut next = || free_label(area, &mut occupied, 0.0, 60.0).unwrap();
        let first = next();
        let second = next();
        assert!(second.max.y < first.min.y);
    }

    #[test]
    fn the_weights_of_samples_at_one_height_stand_on_one_line() {
        let size = Vec2::new(48.0, 24.0);
        let areas = [
            Rect::from_min_size(Pos2::new(0.0, 100.0), size),
            Rect::from_min_size(Pos2::new(200.0, 100.0), size),
        ];
        // Something is on the place of the second: both go up, not one.
        let chip = Rect::from_min_size(Pos2::new(210.0, 104.0), Vec2::new(40.0, 16.0));
        let mut occupied = vec![chip];
        let places = weight_places(&areas, &mut occupied, 0.0, 200.0);
        let [Some(first), Some(second)] = places[..] else {
            panic!("{places:?}");
        };
        assert_eq!(first.min.y, second.min.y);
        assert!(second.max.y < chip.min.y);
        assert_eq!(occupied.len(), 3);
        // No line is free for both: each takes the nearest of its own, or is left out.
        let wall = Rect::from_min_size(Pos2::new(200.0, 0.0), Vec2::new(48.0, 90.0));
        let mut occupied = vec![chip, wall];
        let places = weight_places(&areas, &mut occupied, 0.0, 130.0);
        assert_eq!(places, [Some(areas[0]), None]);
    }

    #[test]
    fn doc_and_screen_are_inverses_and_y_grows_up() {
        let d = doc_2d();
        let p = plot();
        let w = doc_to_screen(&d, p, [3.0, 1.0]);
        // An eighth of the 300 that it is high: less than [`ROOM`].
        let top = 50.0 + 37.5;
        assert_eq!(
            w,
            Pos2::new(300.0, top),
            "max y is at the top, inside the edge"
        );
        let back = screen_to_doc(&d, p, w);
        assert!((back[0] - 3.0).abs() < 1e-5 && (back[1] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn one_axis_maps_onto_the_strip_centreline() {
        let mut d = doc_2d();
        d.axis_count = 1;
        let p = plot();
        let end = 500.0 - ROOM;
        assert_eq!(doc_to_screen(&d, p, [6.0, 0.7]), Pos2::new(end, 200.0));
        assert_eq!(screen_to_doc(&d, p, Pos2::new(500.0, 3.0))[1], 0.0);
    }

    #[test]
    fn the_chip_of_the_value_is_moved_into_the_canvas() {
        let canvas = Rect::from_min_max(Pos2::new(10.0, 10.0), Pos2::new(210.0, 110.0));
        let chip = Rect::from_min_size(Pos2::new(-20.0, 100.0), Vec2::new(60.0, 20.0));
        let kept = kept_inside(chip, canvas);
        assert_eq!(kept.min, Pos2::new(10.0, 90.0));
        assert_eq!(kept.size(), chip.size());
        let inside = Rect::from_min_size(Pos2::new(40.0, 40.0), Vec2::new(60.0, 20.0));
        assert_eq!(kept_inside(inside, canvas), inside);
    }

    #[test]
    fn the_values_have_room_inside_the_plot_rect_at_any_size() {
        let d = doc_2d();
        // A small one keeps three quarters of itself for the values.
        for (size, room) in [
            (Vec2::new(400.0, 384.0), Vec2::splat(ROOM)),
            (Vec2::new(1200.0, 224.0), Vec2::new(ROOM, 28.0)),
        ] {
            let p = Rect::from_min_size(Pos2::new(17.0, 23.0), size);
            assert_eq!(
                doc_to_screen(&d, p, [0.0, -1.0]),
                Pos2::new(p.min.x + room.x, p.max.y - room.y),
                "min → left/bottom"
            );
            assert_eq!(
                doc_to_screen(&d, p, [6.0, 1.0]),
                Pos2::new(p.max.x - room.x, p.min.y + room.y),
                "max → right/top"
            );
        }
        // A line has it along it only: its samples are on the middle of the strip.
        let mut line = d.clone();
        line.axis_count = 1;
        let p = plot();
        assert_eq!(value_rect(&line, p).height(), p.height());
        assert_eq!(value_rect(&line, p).width(), p.width() - 2.0 * ROOM);
    }

    #[test]
    fn the_name_under_a_sample_of_a_line_ends_before_its_neighbours() {
        let at = |x: f32| Pos2::new(x, 50.0);
        let centers = [at(100.0), at(160.0), at(400.0)];
        assert_eq!(name_room(&centers, 0), 52.0);
        assert_eq!(name_room(&centers, 1), 52.0);
        assert_eq!(name_room(&centers, 2), 232.0);
        // One alone has all the room.
        assert_eq!(name_room(&centers[..1], 0), f32::INFINITY);
    }

    #[test]
    fn plot_rect_is_a_square_for_two_axes_and_a_strip_for_one() {
        let canvas = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(600.0, 400.0));
        let d = doc_2d();
        let r = plot_rect(&d, canvas, MARGIN_L, 1.0);
        let side = 400.0 - MARGIN_T - MARGIN_B;
        assert_eq!(r.size(), Vec2::splat(side), "X and Y have one length");
        assert_eq!(r.min.y, 20.0 + MARGIN_T);
        let room = Rect::from_min_max(
            Pos2::new(10.0 + MARGIN_L, 20.0 + MARGIN_T),
            Pos2::new(610.0 - MARGIN_R, 420.0 - MARGIN_B),
        );
        assert_eq!(r.center(), room.center());
        let mut one = d.clone();
        one.axis_count = 1;
        let strip = plot_rect(&one, canvas, MARGIN_L, 1.0);
        assert_eq!(strip.height(), STRIP_H);
        // The line has less above it than the map: the shares are inside its strip.
        let room = Rect::from_min_max(
            Pos2::new(10.0 + MARGIN_L, 20.0 + LINE_TOP),
            Pos2::new(610.0 - MARGIN_R, 420.0 - MARGIN_B),
        );
        // A low pane has what its labels leave, down to the least.
        let low = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, plot_least(&one, false, 1.0)));
        assert_eq!(plot_rect(&one, low, MARGIN_L, 1.0).height(), STRIP_LEAST);
        assert_eq!(strip.center().y, room.center().y);
        assert_eq!((strip.min.x, strip.max.x), (room.min.x, room.max.x));
        // Never inverted, however small the panel.
        let tiny = plot_rect(
            &d,
            Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(30.0, 30.0)),
            MARGIN_L,
            1.0,
        );
        assert!(tiny.width() >= 0.0 && tiny.height() >= 0.0);
    }

    #[test]
    fn two_axes_get_a_map_beside_the_picture_and_one_a_line_below_it() {
        // The tab at 1280 x 720, under its bar.
        let body = Rect::from_min_size(Pos2::new(0.0, 130.0), Vec2::new(920.0, 388.0));
        let two = panes(&doc_2d(), body, [None, None], 1.0);
        assert!(two.is_wide);
        assert_eq!(two.view.height(), body.height(), "side by side");
        let map = plot_rect(&doc_2d(), two.plot, MARGIN_L, 1.0);
        assert!(
            map.width() >= MAP_MIN && map.width() == map.height(),
            "{map:?}"
        );
        assert!(two.view.width() >= MIN_PANE);

        let mut one = doc_2d();
        one.axis_count = 1;
        let line = panes(&one, body, [None, None], 1.0);
        assert!(!line.is_wide);
        assert!((line.plot.height() - LINE_PANE).abs() < 0.01);
        assert_eq!(line.view.width(), body.width());

        // Too narrow for both beside each other: the map is below, and keeps its size.
        let narrow = Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 700.0));
        let stacked = panes(&doc_2d(), narrow, [None, None], 1.0);
        assert!(!stacked.is_wide);
        assert!(plot_rect(&doc_2d(), stacked.plot, MARGIN_L, 1.0).height() >= MAP_MIN);
    }

    #[test]
    fn the_splitter_keeps_room_for_the_map_and_for_the_picture() {
        let body = Rect::from_min_size(Pos2::ZERO, Vec2::new(920.0, 388.0));
        let least = MAP_MIN + MARGIN_L + MARGIN_R;
        let far_right = panes(&doc_2d(), body, [None, Some(1.0)], 1.0);
        assert_eq!(far_right.plot.width(), least);
        let far_left = panes(&doc_2d(), body, [None, Some(0.0)], 1.0);
        assert_eq!(far_left.view.width(), MIN_PANE);
    }

    #[test]
    fn the_table_of_samples_is_always_under_the_map() {
        let mut doc = doc_2d();
        doc.samples = vec![BlendSample::default(); 6];
        let body = |w: f32, h: f32| Rect::from_min_size(Pos2::new(0.0, 100.0), Vec2::new(w, h));
        let room = |w: f32, h: f32, wanted| table_room(&doc, body(w, h), wanted, 1.0);
        let rows = |rows: f32| (1.0 + rows) * TABLE_ROW + TABLE_PAD;
        // A tab of 1280x720 with the height that the frame gives it: the head and four rows,
        // and the last row does not touch what is under the table.
        let own = room(920.0, 574.0, None).expect("a table");
        assert_eq!(own.table.height(), rows(4.0));
        assert_eq!(own.table.max.y, 674.0);
        assert_eq!(own.bar.max.y, own.table.min.y);
        let above = panes(&doc, own.above, [None; 2], 1.0);
        assert!(plot_rect(&doc, above.plot, MARGIN_L, 1.0).height() >= MAP_MIN);
        // 180 px lower the map would be under its least size with four: three stay, and the
        // map gives way. A narrow tab has them too.
        let low = room(920.0, 386.0, None).expect("a table");
        assert_eq!(low.table.height(), rows(3.0));
        assert!(room(600.0, 700.0, None).is_some());
        // A high tab shows more rows, and never more than there are.
        let high = room(1240.0, 754.0, None).expect("a table");
        assert_eq!(high.table.height(), rows(6.0));
        // What the user drags stays between three rows and what the map leaves.
        let least = room(920.0, 574.0, Some(10.0)).expect("a table");
        assert_eq!(least.table.height(), rows(3.0));
        let much = room(920.0, 574.0, Some(900.0)).expect("a table");
        assert_eq!(much.table.height(), rows(6.0));
        assert!(much.above.height() >= MAP_MIN + MARGIN_T + MARGIN_B);
        // One sample is one row. Without samples there is no table: the picture says so.
        doc.samples.truncate(1);
        let one = table_room(&doc, body(920.0, 386.0), None, 1.0).expect("a table");
        assert_eq!(one.table.height(), rows(1.0));
        doc.samples.clear();
        assert!(table_room(&doc, body(920.0, 529.0), None, 1.0).is_none());
    }

    #[test]
    fn a_low_tab_with_one_axis_shows_three_samples() {
        let mut doc = doc_2d();
        doc.axis_count = 1;
        doc.samples = vec![BlendSample::default(); 4];
        // The tab at 1280 x 720 with Assets open under it.
        let body = Rect::from_min_size(Pos2::new(0.0, 98.0), Vec2::new(918.0, 434.0));
        let room = table_room(&doc, body, None, 1.0).expect("a table");
        assert_eq!(room.table.height(), 4.0 * TABLE_ROW + TABLE_PAD);
        let above = panes(&doc, room.above, [None; 2], 1.0);
        assert!(above.view.height() >= MIN_PANE);
        let strip = plot_rect(&doc, above.plot, 24.0, 1.0);
        assert!(strip.height() >= STRIP_LEAST, "{strip:?}");
        // With room the line has its whole height.
        let high = Rect::from_min_size(Pos2::new(0.0, 98.0), Vec2::new(918.0, 590.0));
        let room = table_room(&doc, high, None, 1.0).expect("a table");
        let above = panes(&doc, room.above, [None; 2], 1.0);
        assert_eq!(plot_rect(&doc, above.plot, 24.0, 1.0).height(), STRIP_H);
    }

    #[test]
    fn the_clip_is_no_wider_than_a_name_and_the_numbers_are_right_behind_it() {
        let after = ICON_BUTTON + TABLE_ADD;
        let two = [TABLE_AXIS, TABLE_AXIS, TABLE_NUMBER];
        let wide = Columns::table(1240.0, &two);
        assert_eq!(wide.clip.1, CLIP_MOST, "a name is not read across the tab");
        assert_eq!(
            wide.numbers[0],
            (TABLE_DOT + CLIP_MOST + TABLE_GAP, TABLE_AXIS)
        );
        assert_eq!(wide.numbers[2].1, TABLE_NUMBER);
        let last = wide.numbers[2];
        assert_eq!(
            wide.end,
            last.0 + last.1 + TABLE_GAP,
            "the bin is behind the rate"
        );
        // One axis: its number is where the first of two is.
        let one = Columns::table(1240.0, &[TABLE_NUMBER, TABLE_NUMBER]);
        assert_eq!((one.clip, one.numbers[0].0), (wide.clip, wide.numbers[0].0));
        // Narrower than that the clip is at its least, and the numbers give way.
        let narrow = Columns::table(600.0, &[TABLE_NUMBER; 3]);
        assert_eq!(narrow.clip.1, CLIP_MIN);
        assert!(narrow.numbers[0].1 < TABLE_NUMBER && narrow.numbers[0].1 >= NUMBER_LEAST);
        assert_eq!(narrow.end + after, 600.0);
    }

    #[test]
    fn zero_has_its_number_and_the_steps_are_the_same_at_both_sides_of_it() {
        // Every step where all have room.
        assert_eq!(numbered_steps(0.0, 6.0, 6, 1), [0, 1, 2, 3, 4, 5, 6]);
        // From -1 to 1 in ten steps, every second one: counted from zero in the middle.
        assert_eq!(numbered_steps(-1.0, 1.0, 10, 2), [0, 3, 5, 7, 10]);
        // One that is nearer to an end than a number needs gives way to the end.
        assert_eq!(numbered_steps(-1.0, 1.0, 10, 3), [0, 5, 10]);
        assert_eq!(numbered_steps(0.0, 6.0, 6, 4), [0, 6]);
        // Zero that is no step, or an end, changes nothing: from the first step then.
        assert_eq!(numbered_steps(-1.0, 2.0, 4, 2), [0, 2, 4]);
        assert_eq!(numbered_steps(2.0, 2.0, 4, 2), [0, 2, 4]);
    }

    #[test]
    fn two_samples_with_one_clip_say_how_fast_each_plays_it() {
        let sample = |clip: &str, rate: f32| BlendSample {
            clip: clip.to_string(),
            rate_scale: rate,
            ..BlendSample::default()
        };
        let samples = [
            sample("anims/Defeated.anim", 0.5),
            sample("anims/Walking.anim", 1.0),
            sample("anims/Defeated.anim", 2.0),
            sample("", 1.0),
        ];
        let names = map_names(&samples, false);
        let pair = |name: &str, behind: &str| (name.to_string(), behind.to_string());
        assert_eq!(
            names,
            [
                pair("Defeated", "\u{d7}0.5"),
                pair("Walking", ""),
                pair("Defeated", "\u{d7}2.0"),
                pair(NO_CLIP, ""),
            ]
        );
        // The same clip as fast: where each is tells them apart.
        let mut same = [
            sample("anims/Walking.anim", 1.0),
            sample("anims/Walking.anim", 1.0),
        ];
        same[1].x = 3.0;
        assert_eq!(
            map_names(&same, false),
            [pair("Walking", "0.0"), pair("Walking", "3.0")]
        );
        assert_eq!(map_names(&same, true)[1], pair("Walking", "3.0, 0.0"));
    }

    #[test]
    fn the_hints_are_those_of_what_can_be_done_now() {
        let mut doc = doc_2d();
        doc.samples = vec![BlendSample::default(); 2];
        let mut state = BlendSpaceEditorState::from_doc(doc, "a.blendspace");
        let keys = |hints: Vec<(&str, &str)>| -> Vec<String> {
            let with_key = hints.iter().filter(|(key, _)| !key.is_empty());
            with_key
                .map(|(key, does)| format!("{key} {does}"))
                .collect()
        };
        assert_eq!(keys(map_hints(&state, "")), [""; 0]);
        // What a press does is said before it: on a sample, and elsewhere.
        let first: Vec<&str> = map_hints(&state, "").iter().map(|hint| hint.1).collect();
        assert_eq!(
            first[..2],
            ["Drag a sample to move it", "Drag the map to preview"]
        );
        assert_eq!(
            keys(map_hints(&state, "Delete sample 2")),
            ["Del Delete sample 2"]
        );
        state.preview_point = Some([0.0, 0.0]);
        assert_eq!(keys(map_hints(&state, "")), ["Esc Clear the preview"]);
        state.doc.samples.clear();
        assert_eq!(map_hints(&state, "").len(), 1);
    }

    #[test]
    fn a_closed_graph_that_uses_the_blend_space_offers_its_numbers() {
        let name = format!("blend_parameters_{}", std::process::id());
        let content = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&content).unwrap();
        let file = |name: &str, clip: &str| {
            let mut doc = GraphDoc::default();
            // Which part of the file names the blend space does not matter here.
            let named = Some(PropValue::Str(clip.into()));
            for (slug, ty, default) in [
                ("speed", PinType::Float, None),
                ("grounded", PinType::Bool, named),
            ] {
                doc.variables.push(VarDecl {
                    slug: format!("{name}_{slug}"),
                    label: slug.into(),
                    ty,
                    default,
                    group: None,
                    per_object: false,
                });
            }
            let text = node_graph_types::serialize_graph(&doc).unwrap();
            std::fs::write(content.join(format!("{name}.animgraph")), text).unwrap();
        };
        file("walker", "moves/walk.blendspace");
        file("other", "moves/swim.blendspace");
        let mut registry = AssetRegistry::new(content.clone());
        registry.scan_directory();
        let files = AssetFiles::in_folder(&content);
        let path = "moves/walk.blendspace";
        let found = graph_parameters(path, &HashMap::new(), &registry, &files);
        std::fs::remove_dir_all(&content).unwrap();
        assert_eq!(found.into_iter().collect::<Vec<_>>(), ["walker_speed"]);
    }
}
