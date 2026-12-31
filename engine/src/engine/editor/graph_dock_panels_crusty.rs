//! The graph document's dock panels — Details and Variables (per-document
//! layouts ticket 02).
//!
//! Both are thin views over the *focused graph document*'s `GraphEditorState`.
//! The host resolves which document that is (`focused_graph_key`) and draws
//! the "No graph focused" line itself when there is none, so a panel here
//! always has a state to show. Nothing in this file has edit logic of its
//! own: Details renders the selection's config rows through the same
//! `config_rows` / `inline_widget` pair the canvas band uses — one
//! `SetProperty` path, so an edit here undoes, dirties and saves exactly as
//! the same edit on the node would — and Variables is the tab's strip
//! (`variables_panel`) drawn docked. The strip and these panels share the
//! document state, so they cannot disagree.

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::style::Style;
use crusty_gui::text::Elide;
use crusty_gui::widgets::{ComboBox, ScrollArea, SelectableValue, TextEdit};

use super::anim_preview::AnimPreview;
use super::graph_bone_figure::{moved_bones, paint_figure};
use super::graph_editor::{
    alias_name, pin_type_label, prop_display, variable_use_nodes, CanvasScope, DetailsRename,
    GraphDomain, GraphEditorState,
};
use super::graph_editor_crusty::{
    anim_state_name, config_rows, inline_widget, is_changed, is_input_changed, node_doc, pick_of,
    shown_label, start_values, variables_panel, DocResolvers, InlineKind, PendingField, TEXT_MID,
};
use super::graph_node_look::node_icon;
use super::graph_pickers::Pick;
use super::graph_problems::{problems, Problem};
use super::icons::paint_icon;
use super::object_values::may_be_per_object;
use super::property_panel::field_edges;
use super::theme::tokens::{neutral_tone, node_tone, NodeTone};
use super::theme::Palette;
use crate::engine::animation::graph::machine::ParamValue;
use crate::engine::animation::graph::plan::{
    ANIM_ENTRY_TYPE_ID, ANIM_STATE_ALIAS_TYPE_ID, ANIM_STATE_TYPE_ID, ANIM_TRANSITION_TYPE_ID,
};
use crate::engine::animation::graph::{ANIM_CATEGORY, ANIM_FLOW_DOMAIN};
use crate::engine::assets::import::asset_label;
use crate::engine::node_graph::{
    CurveResolver, DocDescriptors, GraphDoc, GraphResolver, NodeInst, NodeRegistry, PinType,
    REROUTE_TYPE_ID,
};

/// The row pitch the label column is scaled against.
const BASE_ROW_H: f32 = 22.0;
/// The icon at the top of the panel, on its tile, at UI scale 1.
const TILE: f32 = 32.0;
const TILE_ICON: f32 = 18.0;
/// The icon in front of a row, at UI scale 1.
const ROW_ICON: f32 = 14.0;
/// The bone figure, at UI scale 1.
const FIGURE_H: f32 = 144.0;

pub struct GraphDetailsPanelCtx<'a> {
    pub state: &'a mut GraphEditorState,
    pub registry: &'a NodeRegistry,
    /// Same resolvers the tab binds, so a state's rows see the same document
    /// descriptors the canvas does.
    pub resolver: &'a dyn GraphResolver,
    pub curves: &'a dyn CurveResolver,
    /// Every `.mesh` in the project: the ENTRY node's Preview Mesh dropdown
    /// (per-document layouts ticket 03).
    pub mesh_assets: &'a [String],
    /// The mesh the Preview panel auto-picked for this graph, when the
    /// document names none — spelled in the dropdown as "Automatic: name".
    pub auto_mesh: Option<&'a str>,
    /// The graph as it plays now, for the values its parameters have.
    pub anim: Option<&'a AnimPreview>,
}

pub struct GraphVariablesPanelCtx<'a> {
    pub state: &'a mut GraphEditorState,
    pub registry: &'a NodeRegistry,
}

/// The Variables panel: the tab's strip, docked. A locate raised here has no
/// canvas to frame on, so it is parked on the state for the tab's next draw.
pub fn graph_variables_panel(ui: &mut Ui, rect: Rect, ctx: GraphVariablesPanelCtx) {
    let GraphVariablesPanelCtx { state, registry } = ctx;
    // Same beat as the tab: a default drag closes when the pointer does,
    // whichever surface it was made on.
    if !ui.ctx().input.pointer_down {
        state.flush_var_default_edit(registry);
    }
    let mut locate = None;
    variables_panel(
        ui,
        rect,
        state,
        registry,
        Id::new("graph_vars_dock"),
        true,
        &mut locate,
    );
    if locate.is_some() {
        state.locate_request = locate;
    }
}

/// The Details panel: the selection's properties, or the document's summary.
pub fn graph_details_panel(ui: &mut Ui, rect: Rect, ctx: GraphDetailsPanelCtx) {
    let GraphDetailsPanelCtx {
        state,
        registry,
        resolver,
        curves,
        mesh_assets,
        auto_mesh,
        anim,
    } = ctx;
    if !ui.ctx().input.pointer_down {
        state.flush_prop_edit(registry);
    }
    let st = ui.style();
    let pad = st.spacing.padding;
    // Salted by document: a field focused here must not carry its focus to
    // the same-numbered node of the next graph that takes the document focus.
    let root = Id::new(("graph_details_dock", state.path.as_str()));
    let ctx = BodyCtx {
        registry,
        resolvers: DocResolvers {
            graphs: resolver,
            curves,
        },
        mesh_assets,
        auto_mesh,
        anim,
        root,
    };
    // The node to show on the canvas, when a row that names one is clicked.
    let mut locate = None;
    ui.heavier_text(|ui| {
        ui.run_at(
            rect,
            Direction::TopDown,
            root,
            UiOptions {
                padding: Vec2::splat(pad),
                spacing: pad * 0.5,
            },
            |ui| {
                let h = ui.available().height();
                let area = ScrollArea::new(h).keep_gutter().inset(0.0);
                area.show(ui, |ui| {
                    let selected: Vec<u64> = state
                        .selection
                        .iter()
                        .copied()
                        // An id the document no longer has shows nothing.
                        .filter(|id| state.doc.node(*id).is_some())
                        .collect();
                    match selected.as_slice() {
                        // No node selected: the strip's selected variable is the
                        // next most specific thing the user has pointed at.
                        [] => match state.vars.selected.clone() {
                            Some(slug) if state.doc.variable(&slug).is_some() => {
                                variable_body(ui, state, &ctx, &slug, &st, &mut locate)
                            }
                            _ => summary_body(ui, state, &ctx, &st, &mut locate),
                        },
                        [id] => {
                            if let Some(n) = state.doc.node(*id).cloned() {
                                node_body(ui, state, &ctx, &n, &st, &mut locate)
                            }
                        }
                        many => {
                            let title = format!("{} nodes", many.len());
                            let icon = state.library.icon("select");
                            header(ui, icon, &neutral_tone(), &title, Some("Selected"), &st);
                            node_list(ui, state, &ctx, "Nodes", many, &st, &mut locate);
                        }
                    }
                });
            },
        )
    });
    ui.ctx_mut().style = st;
    if locate.is_some() {
        state.locate_request = locate;
    }
}

/// The read-only inputs the bodies draw against.
struct BodyCtx<'a> {
    registry: &'a NodeRegistry,
    resolvers: DocResolvers<'a>,
    mesh_assets: &'a [String],
    auto_mesh: Option<&'a str>,
    anim: Option<&'a AnimPreview>,
    root: Id,
}

impl BodyCtx<'_> {
    fn problems(&self, state: &GraphEditorState) -> Vec<Problem> {
        problems(state, &self.resolvers.bind(&state.doc, self.registry))
    }

    fn link(&self, state: &GraphEditorState, node: u64) -> NodeLink {
        let docd = self.resolvers.bind(&state.doc, self.registry);
        NodeLink::to(state, self.registry, &docd, node)
    }
}

/// A section that names nodes, each once.
fn node_list(
    ui: &mut Ui,
    state: &GraphEditorState,
    ctx: &BodyCtx,
    title: &str,
    nodes: &[u64],
    st: &Style,
    locate: &mut Option<u64>,
) {
    section(ui, title, st);
    for &node in nodes {
        let id = ctx.root.with(("graph_details_node", node));
        ctx.link(state, node).show(ui, id, "", None, st, locate);
    }
}

/// Nothing selected: what the document is, and what is wrong with it.
fn summary_body(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    ctx: &BodyCtx,
    st: &Style,
    locate: &mut Option<u64>,
) {
    let (icon, tone) = match state.domain {
        GraphDomain::Script => ("script", node_tone("Flow", None)),
        _ => ("anim-graph", node_tone(ANIM_CATEGORY, None)),
    };
    let icon = state.library.icon(icon);
    let name = asset_label(&state.path);
    header(ui, icon, &tone, name, Some(domain_label(state.domain)), st);
    let count = |n: usize, one: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    };
    // The nodes of this canvas first: a count of all of them names more than
    // can be seen, without a word on where the others are.
    let (here, elsewhere) = state.nodes_here_and_elsewhere();
    let elsewhere = match (elsewhere, state.scope) {
        (0, _) => String::new(),
        (n, CanvasScope::Pipeline) => format!(" \u{b7} {n} inside State Machine"),
        (n, CanvasScope::Machine) => format!(" \u{b7} {n} outside State Machine"),
    };
    let size = format!(
        "{}{elsewhere} \u{b7} {}",
        count(here, "node"),
        count(state.doc.variables.len(), "variable"),
    );
    paragraph(ui, &size, st.palette.text_secondary, st);

    let found = ctx.problems(state);
    section(ui, "Problems", st);
    if found.is_empty() {
        ready_row(ui, state, st);
    }
    for (i, mut p) in found.into_iter().enumerate() {
        if let Some(node) = p.node {
            p.text = format!("{}: {}", ctx.link(state, node).name, p.text);
        }
        let id = ctx.root.with(("graph_details_problem", i));
        let go = p.node.is_some().then_some((id, &mut *locate));
        problem_row(ui, state, &p, go, st);
    }
    let entry = |n: &NodeInst| n.type_id == ANIM_ENTRY_TYPE_ID;
    if state.doc.nodes.iter().any(entry) {
        preview_section(ui, state, ctx, st);
    }
}

/// The strip's selected variable, read back as a declaration. Read-only on
/// purpose: its editor is the Variables panel's footer, and a third rename
/// surface would be one more thing to keep from fighting.
fn variable_body(
    ui: &mut Ui,
    state: &GraphEditorState,
    ctx: &BodyCtx,
    slug: &str,
    st: &Style,
    locate: &mut Option<u64>,
) {
    let Some(decl) = state.doc.variable(slug) else {
        return;
    };
    let icon = state.library.icon("node-variable");
    let kind = format!("Variable \u{b7} {}", pin_type_label(&decl.ty));
    header(
        ui,
        icon,
        &node_tone("Data", None),
        &decl.label,
        Some(&kind),
        st,
    );
    section(ui, "Value", st);
    let default = decl
        .default
        .as_ref()
        .map(prop_display)
        .unwrap_or_else(|| "\u{2014}".to_string());
    read_row(ui, "Default", &default, st, st.palette.text_mono);
    if decl.per_object && may_be_per_object(state.domain, &decl.ty) {
        read_row(ui, "Set on", "Each object", st, st.palette.text);
    }
    value_now(ui, ctx.anim, slug, st);
    if let Some(group) = &decl.group {
        read_row(ui, "Group", group, st, st.palette.text);
    }
    if decl.slug != decl.label {
        read_row(ui, "Saved as", &decl.slug, st, st.palette.text_mono);
    }
    let mut uses = variable_use_nodes(&state.doc, slug);
    uses.dedup();
    if uses.is_empty() {
        section(ui, "Used by", st);
        caption(ui, "No node uses it.", st);
    } else {
        node_list(ui, state, ctx, "Used by", &uses, st, locate);
    }
}

/// One node: what it is and what it does, its values in groups, and what it
/// is connected to. The values are the same rows, with the same widgets, as
/// on the node itself, plus those the node leaves out.
fn node_body(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    ctx: &BodyCtx,
    n: &NodeInst,
    st: &Style,
    locate: &mut Option<u64>,
) {
    let registry = ctx.registry;
    let (title, kind, (icon, tone)) = {
        let docd = ctx.resolvers.bind(&state.doc, registry);
        let (title, kind) = node_identity(state, registry, n, &docd);
        (title, kind, look_of(state, &docd, n))
    };
    // The kind only when the title is not already it.
    let kind = Some(kind.as_str()).filter(|k| *k != title);
    header(ui, icon, &tone, &title, kind, st);
    if let Some(doc) = node_doc(registry, &ctx.resolvers, state, n.id) {
        // Some descriptions are written without their full stop.
        let doc = format!("{}.", doc.trim_end_matches('.'));
        paragraph(ui, &doc, st.palette.text_secondary, st);
    }
    for p in ctx.problems(state).iter().filter(|p| p.node == Some(n.id)) {
        problem_row(ui, state, p, None, st);
    }
    // The ENTRY node carries the document's preview mesh (ticket 03): the
    // one row the Preview panel is configured from, so it lives where the
    // rest of the document's identity does rather than on the canvas band.
    // The inline State Machine (Task 41.7 D6) shows the same row as a second
    // access point. A nested State Machine previews with its own file's mesh.
    if n.type_id == ANIM_ENTRY_TYPE_ID {
        preview_section(ui, state, ctx, st);
    } else if state.is_inline_machine(n.id) {
        caption(ui, "Double-click the node to see its states.", st);
        preview_section(ui, state, ctx, st);
    }
    // A state's or alias's Name: the only title the animation library
    // spells back to the user, so it gets a row (spec: Name / Clip / …).
    if matches!(
        n.type_id.as_str(),
        ANIM_STATE_TYPE_ID | ANIM_STATE_ALIAS_TYPE_ID
    ) {
        let cell = labelled_row(ui, "Name", st);
        name_row(ui, state, registry, n, cell, ctx.root);
    }
    if n.type_id == ANIM_TRANSITION_TYPE_ID {
        let rule = state.doc.regions.get(&n.id).map_or(0, |r| r.nodes.len());
        let text = match rule {
            0 => "empty \u{2014} always taken".to_string(),
            1 => "1 node".to_string(),
            k => format!("{k} nodes"),
        };
        read_row(ui, "Rule", &text, st, st.palette.text);
    }
    // Rows are owned copies: the descriptor binding borrows the document,
    // and the widgets below need it mutably.
    let groups = {
        let docd = ctx.resolvers.bind(&state.doc, registry);
        value_groups(state, &docd, n)
    };
    let links = connections(state, ctx, n);
    if groups.is_empty() && links.is_empty() && n.type_id != ANIM_ENTRY_TYPE_ID {
        caption(ui, "This node has no values to set.", st);
    }
    for (title, rows) in groups {
        section(ui, title, st);
        if title == BODY_GROUP {
            bone_figure(ui, state, n, &tone, st);
        }
        for (key, label, row) in rows {
            let pick = pick_of(n, &key);
            value_row(ui, state, ctx, n, &key, &label, &row, pick, st);
            if pick == Some(Pick::Limb) {
                limb_rows(ui, state, ctx, n, &key, &row, st);
            }
        }
    }
    if !links.is_empty() {
        section(ui, "Connections", st);
        for (i, (label, arrow, link)) in links.iter().enumerate() {
            let id = ctx.root.with(("graph_details_link", n.id, i));
            link.show(ui, id, label, Some(arrow), st, locate);
        }
    }
}

/// The skeleton with the bones this node moves in the color of its kind.
fn bone_figure(ui: &mut Ui, state: &GraphEditorState, n: &NodeInst, tone: &NodeTone, st: &Style) {
    let Some(moved) = moved_bones(n, &state.bones).filter(|m| !m.is_empty()) else {
        return;
    };
    let s = ui_scale(st);
    let rect = ui.allocate(Vec2::new(ui.available().width(), FIGURE_H * s));
    let small = st.fonts.small;
    let mut p = ui.painter();
    p.rect_filled(rect, 6.0 * s, st.palette.input);
    let foot = 22.0 * s;
    let room = Rect::from_min_max(
        Pos2::new(rect.min.x + 10.0 * s, rect.min.y + 10.0 * s),
        Pos2::new(rect.max.x - 10.0 * s, rect.max.y - foot),
    );
    paint_figure(
        &mut p,
        room,
        &state.bones,
        &moved,
        tone.line,
        st.palette.stroke_strong,
    );
    let count = moved.iter().filter(|m| **m).count();
    p.text(
        Pos2::new(rect.min.x + 10.0 * s, rect.max.y - foot + 3.0 * s),
        &format!("{count} of {} bones", moved.len()),
        small,
        st.palette.text_secondary,
        None,
    );
    ui.allocate(Vec2::new(1.0, 2.0 * s));
}

/// The mesh the Preview panel shows the graph on.
fn preview_section(ui: &mut Ui, state: &mut GraphEditorState, ctx: &BodyCtx, st: &Style) {
    section(ui, "Preview", st);
    let cell = labelled_row(ui, "Preview mesh", st);
    preview_mesh_row(
        ui,
        state,
        ctx.registry,
        cell,
        ctx.root,
        ui_scale(st),
        ctx.mesh_assets,
        ctx.auto_mesh,
        st,
    );
}

/// The heading of the bones a node moves, with the figure that shows them.
const BODY_GROUP: &str = "Part of the body";

/// The heading a property is under.
fn group_of(key: &str) -> &'static str {
    use crate::engine::animation::graph::plan::{
        CLIP_NAME_PROP, CLIP_PROP, DURATION_PROP, GRAPH_PROP, IK_ANKLE_OFFSET_PROP, IK_AXIS_X_PROP,
        IK_AXIS_Y_PROP, IK_AXIS_Z_PROP, IK_BONES_PROP, IK_FOOT_PROP, IK_MAX_ANGLE_PROP,
        IK_PELVIS_PROP, IK_SOLVER_PROP, IK_WEIGHT_PARAM_PROP, PRIORITY_PROP, SLOT_FADE_IN_PROP,
        SLOT_FADE_OUT_PROP, SLOT_TRIGGER_PROP, SPACE_PROP, SPEED_PROP,
    };
    use crate::engine::animation::graph::{
        ALIAS_GLOBAL_PROP, LAYER_INCLUDE_ROOT_PROP, LAYER_WEIGHT_PARAM_PROP, MASK_BONES_PROP,
    };
    use crate::engine::node_graph::EVENT_PAYLOAD_PREFIX;
    #[allow(unreachable_patterns)] // Some of these are one name in two nodes.
    match key {
        IK_BONES_PROP | MASK_BONES_PROP | LAYER_INCLUDE_ROOT_PROP | IK_SOLVER_PROP => BODY_GROUP,
        IK_WEIGHT_PARAM_PROP | LAYER_WEIGHT_PARAM_PROP => "Blend",
        CLIP_PROP | CLIP_NAME_PROP | SPACE_PROP | GRAPH_PROP | SPEED_PROP => "Animation",
        SLOT_TRIGGER_PROP | SLOT_FADE_IN_PROP | SLOT_FADE_OUT_PROP | DURATION_PROP
        | PRIORITY_PROP => "Timing",
        IK_AXIS_X_PROP | IK_AXIS_Y_PROP | IK_AXIS_Z_PROP | IK_MAX_ANGLE_PROP => "Direction",
        IK_FOOT_PROP | IK_ANKLE_OFFSET_PROP | IK_PELVIS_PROP => "Foot",
        ALIAS_GLOBAL_PROP => "States",
        _ if key.starts_with(super::graph_editor_crusty::ALIAS_STATE_ROW_PREFIX) => "States",
        _ if key.starts_with(EVENT_PAYLOAD_PREFIX) => "Fields",
        _ => "Settings",
    }
}

/// A heading and its rows: `(key, label, row)`.
type Group = (&'static str, Vec<(String, String, InputRow)>);

/// The properties of a node under their headings, then its free inputs.
fn value_groups(state: &GraphEditorState, docd: &DocDescriptors, n: &NodeInst) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut add = |title, row| match groups.iter_mut().find(|(t, _)| *t == title) {
        Some((_, rows)) => rows.push(row),
        None => groups.push((title, vec![row])),
    };
    let start = start_values(n, docd);
    for (key, label, kind) in config_rows(n, docd) {
        let changed = is_changed(n, &start, &key, &kind);
        add(group_of(&key), (key, label, InputRow::Value(kind, changed)));
    }
    for row in input_rows(state, docd, n) {
        add("Inputs", row);
    }
    groups
}

#[allow(clippy::too_many_arguments)]
fn value_row(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    ctx: &BodyCtx,
    n: &NodeInst,
    key: &str,
    label: &str,
    row: &InputRow,
    pick: Option<Pick>,
    st: &Style,
) {
    let (kind, changed) = match row {
        InputRow::Value(kind, changed) => (kind, *changed),
        InputRow::Fixed(text) => {
            return read_row(ui, label, text, st, st.palette.text_disabled);
        }
    };
    let cell = labelled_row(ui, label, st);
    match kind {
        _ if kind.editable() => {
            let id = ctx.root.with(("graph_details_inline", n.id, key, label));
            let field = PendingField {
                slug: key.to_string(),
                cell,
                kind: kind.clone(),
                changed,
                pick,
            };
            // The row's label names its value: `dock/graph_details/Weight`.
            ui.named_field(label, |ui| {
                inline_widget(ui, state, ctx.registry, n.id, &field, 1.0, id)
            });
        }
        InlineKind::Chip(text) => plain_value(ui, cell, text, st, st.palette.text_secondary),
        InlineKind::Raw(text) => {
            plain_value(ui, cell, text, st, Palette::invariant_status().warning)
        }
        InlineKind::Color(c) => {
            let hex = format!("{:02X}{:02X}{:02X}", chan(c[0]), chan(c[1]), chan(c[2]));
            plain_value(ui, cell, &hex, st, st.palette.text_mono);
        }
        _ => {}
    }
    if let InlineKind::Choice { value, .. } = kind {
        value_now(ui, ctx.anim, value, st);
    }
}

/// Where a limb starts and where it bends, under the row that says where it
/// ends. They are chosen with the end; a rig with bones in between may need
/// others.
fn limb_rows(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    ctx: &BodyCtx,
    n: &NodeInst,
    key: &str,
    row: &InputRow,
    st: &Style,
) {
    let InputRow::Value(InlineKind::Str(value), _) = row else {
        return;
    };
    for (part, label) in [(Pick::LimbStart, "Starts at"), (Pick::LimbBend, "Bends at")] {
        if part.is_possible(&state.bones, value) {
            value_row(ui, state, ctx, n, key, label, row, Some(part), st);
        }
    }
}

/// What the variable `slug` is at this moment, while the graph plays.
fn value_now(ui: &mut Ui, anim: Option<&AnimPreview>, slug: &str, st: &Style) {
    let Some(param) = anim.and_then(|a| a.params.iter().find(|p| p.slug == slug)) else {
        return;
    };
    let v = match param.value {
        ParamValue::Float(v) => v,
        ParamValue::Bool(on) | ParamValue::Trigger(on) => {
            let text = if on { "yes" } else { "no" };
            return read_row(ui, "Value now", text, st, st.palette.text);
        }
    };
    let s = ui_scale(st);
    let cell = labelled_row(ui, "Value now", st);
    let (lo, hi) = param.range;
    let part = ((v - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0);
    let number_w = 44.0 * s;
    let bar = Rect::from_min_size(
        Pos2::new(cell.min.x, cell.center().y - 2.0 * s),
        Vec2::new((cell.width() - number_w).max(0.0), 4.0 * s),
    );
    let mut p = ui.painter();
    p.rect_filled(bar, 2.0 * s, st.palette.hover);
    if part > 0.0 {
        let full = Rect::from_min_size(bar.min, Vec2::new(bar.width() * part, bar.height()));
        p.rect_filled(full, 2.0 * s, st.palette.accent_active);
    }
    let text = format!("{v:.2}");
    let px = st.fonts.body;
    let w = p.measure_text(&text, px, None).x;
    let at = Pos2::new(cell.max.x - w, cell.center().y - px * TEXT_MID);
    p.text(at, &text, px, st.palette.text, None);
}

/// Every wire of a node: `(label of the pin, arrow, the node at the other end)`.
fn connections(
    state: &GraphEditorState,
    ctx: &BodyCtx,
    n: &NodeInst,
) -> Vec<(String, &'static str, NodeLink)> {
    let docd = ctx.resolvers.bind(&state.doc, ctx.registry);
    let Some(desc) = docd.descriptor(n.id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (pins, output) in [(&desc.inputs, false), (&desc.outputs, true)] {
        for pin in pins {
            // A step in the order of things: what comes before, what after.
            let step = matches!(&pin.ty, PinType::Domain(d) if d == ANIM_FLOW_DOMAIN);
            let mut label = match shown_label(&pin.label, &pin.ty) {
                "" if output => "Runs next",
                "" => "Runs after",
                _ if step && output => "To",
                _ if step => "From",
                label => label,
            }
            .to_string();
            for end in ends_of(&state.doc, n.id, &pin.slug, output) {
                let link = NodeLink::to(state, ctx.registry, &docd, end);
                let arrow = if output { "\u{2192}" } else { "\u{2190}" };
                // Several wires of one pin are under one label.
                out.push((std::mem::take(&mut label), arrow, link));
            }
        }
    }
    out
}

/// The nodes a pin is wired to. A reroute is only a bend in the wire: what
/// lies behind it counts, unless nothing does.
fn ends_of(doc: &GraphDoc, node: u64, pin: &str, output: bool) -> Vec<u64> {
    let next = |node: u64, pin: Option<&str>| -> Vec<u64> {
        let edges = doc.edges.iter();
        edges
            .filter_map(|e| {
                let (near, near_pin, far) = match output {
                    true => (e.from_node, &e.from_pin, e.to_node),
                    false => (e.to_node, &e.to_pin, e.from_node),
                };
                (near == node && pin.is_none_or(|p| p == near_pin)).then_some(far)
            })
            .collect()
    };
    let mut ends = Vec::new();
    let mut open = next(node, Some(pin));
    open.reverse();
    // A file could wire reroutes in a ring.
    let mut left = doc.edges.len();
    while let Some(at) = open.pop() {
        let bend = doc.node(at).is_some_and(|n| n.type_id == REROUTE_TYPE_ID);
        let behind = if bend { next(at, None) } else { Vec::new() };
        if behind.is_empty() || left == 0 {
            ends.push(at);
            continue;
        }
        left -= 1;
        open.extend(behind.into_iter().rev());
    }
    ends
}

/// A row with its label drawn; the rest of it, for the value.
fn labelled_row(ui: &mut Ui, label: &str, st: &Style) -> Rect {
    let row = ui.allocate(Vec2::new(ui.available().width(), st.metrics.control_height));
    row_label(ui, row, label, st);
    let (left, right) = edges_of(row, st);
    Rect::from_min_max(Pos2::new(left, row.min.y), Pos2::new(right, row.max.y))
}

/// Where the value of a row begins and ends: where it does in every other panel.
fn edges_of(row: Rect, st: &Style) -> (f32, f32) {
    let pad = st.spacing.padding;
    field_edges(row.min.x - pad, row.max.x + pad + ScrollArea::GUTTER)
}

/// What sets an input of a node.
enum InputRow {
    /// Its own constant, and whether it is another than on a new node.
    Value(InlineKind, bool),
    /// No value of its own: what stands in its place.
    Fixed(String),
}

/// The node's data inputs without a wire, as Details rows:
/// `(slug, label, row)`. One with a wire is under Connections.
fn input_rows(
    state: &GraphEditorState,
    docd: &DocDescriptors,
    n: &NodeInst,
) -> Vec<(String, String, InputRow)> {
    let Some(desc) = docd.descriptor(n.id) else {
        return Vec::new();
    };
    // Animation nodes take poses, which no row can show.
    let is_value = |ty: &PinType| !matches!(ty, PinType::Exec | PinType::Domain(_));
    desc.inputs
        .iter()
        .filter(|p| is_value(&p.ty) && !has_wire(state, n.id, &p.slug))
        .map(|p| {
            let own = n.properties.get(&p.slug);
            let row = match own.or(p.default.as_ref()) {
                Some(v) => InputRow::Value(
                    InlineKind::of_property(n, &p.slug, v, &p.variants),
                    is_input_changed(n, &p.slug, p.default.as_ref()),
                ),
                None => InputRow::Fixed(match InlineKind::unset(&p.ty) {
                    Some(InlineKind::Note(text)) => text.to_string(),
                    _ => "not connected".to_string(),
                }),
            };
            (p.slug.clone(), p.label.clone(), row)
        })
        .collect()
}

fn has_wire(state: &GraphEditorState, node: u64, input: &str) -> bool {
    let edges = &state.doc.edges;
    edges.iter().any(|e| e.to_node == node && e.to_pin == input)
}

/// "Automatic" + every `.mesh` in the project; a pick is one undoable
/// `SetProperty` on the ENTRY node (`set_preview_mesh`) — the blend space
/// tab's Mesh row, one document kind over.
#[allow(clippy::too_many_arguments)]
fn preview_mesh_row(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    registry: &NodeRegistry,
    cell: Rect,
    root: Id,
    s: f32,
    mesh_assets: &[String],
    auto_mesh: Option<&str>,
    st: &Style,
) {
    let current = state.preview_mesh();
    let shown = if current.is_empty() {
        match auto_mesh {
            Some(m) => format!("Automatic: {}", asset_label(m)),
            None => "Automatic".to_string(),
        }
    } else {
        asset_label(&current).to_string()
    };
    let mut pick: Option<String> = None;
    ui.run_at(
        cell,
        Direction::LeftToRight,
        root.with("graph_details_preview_mesh"),
        UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        },
        |ui| {
            ui.name_next("preview mesh");
            ComboBox::new(format!("graph_preview_mesh_{}", state.path))
                .selected_text(shown)
                .width(cell.width())
                .popup_width(cell.width().max(260.0 * s))
                .show_ui(ui, |ui| {
                    let mut auto = current.is_empty();
                    if SelectableValue::new(&mut auto, true, "Automatic")
                        .show(ui)
                        .clicked
                    {
                        pick = Some(String::new());
                    }
                    for path in mesh_assets {
                        let mut sel = *path == current;
                        if SelectableValue::new(&mut sel, true, path.as_str())
                            .show(ui)
                            .clicked
                        {
                            pick = Some(path.clone());
                        }
                    }
                });
        },
    );
    if let Some(mesh) = pick {
        if mesh != current {
            state.set_preview_mesh(mesh, registry);
        }
    }
    if !current.is_empty() && !mesh_assets.contains(&current) {
        let row = ui.allocate(Vec2::new(ui.available().width(), st.metrics.row_height));
        let px = st.fonts.small;
        let at = Pos2::new(row.min.x, row.center().y - px * TEXT_MID);
        let text = format!("\u{26A0} Not in the project: {current}");
        let color = Palette::invariant_status().warning;
        line(ui, at, &text, px, color, row.width());
    }
}

/// The Name entry: one text field over a draft that lives on the state, so
/// typing survives frames; committed on Enter or on losing a focus it had,
/// as one `SetNodeTitle` (never per keystroke). Until edited, the field
/// shows the name as the canvas spells it.
fn name_row(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    registry: &NodeRegistry,
    n: &NodeInst,
    cell: Rect,
    root: Id,
) {
    let shown = shown_name(n);
    let mut draft = None;
    if let Some(d) = state.details_rename.take() {
        if d.node == n.id {
            draft = Some(d);
        } else if d.seen_focus {
            // Selecting another node while typing is a blur: the text goes
            // to the node it was typed for, exactly as clicking away would.
            commit_title(state, registry, d.node, &d.buf);
        }
    }
    let seen_focus = draft.as_ref().is_some_and(|d| d.seen_focus);
    let mut buf = draft.map(|d| d.buf).unwrap_or_else(|| shown.clone());
    let (mut submitted, mut cancelled, mut focused) = (false, false, false);
    let field_bg = ui.style().palette.input;
    ui.run_at(
        cell,
        Direction::TopDown,
        root.with(("graph_details_name", n.id)),
        UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        },
        |ui| {
            ui.name_next("name");
            let out = TextEdit::new(&mut buf)
                .width(cell.width())
                .fill(field_bg)
                .show_full(ui);
            submitted = out.submitted;
            cancelled = out.cancelled;
            focused = out.focused;
        },
    );
    if cancelled {
        return;
    }
    if submitted || (seen_focus && !focused) {
        commit_title(state, registry, n.id, &buf);
        return;
    }
    if focused {
        state.details_rename = Some(DetailsRename {
            node: n.id,
            buf,
            seen_focus: true,
        });
    }
}

/// Apply a typed name to `node` as one undo entry — unless it is blank or
/// already what the canvas shows for that node.
fn commit_title(state: &mut GraphEditorState, registry: &NodeRegistry, node: u64, buf: &str) {
    let text = buf.trim();
    let Some(current) = state.doc.node(node).map(shown_name) else {
        return;
    };
    if !text.is_empty() && text != current {
        state.set_node_title(node, Some(text.to_string()), registry);
    }
}

/// The name the canvas spells for a state or alias — the Name row's baseline.
fn shown_name(n: &NodeInst) -> String {
    if n.type_id == ANIM_STATE_ALIAS_TYPE_ID {
        alias_name(n)
    } else {
        anim_state_name(n)
    }
}

/// Title + type tag for the header, by the canvas's own naming rules.
fn node_identity(
    state: &GraphEditorState,
    registry: &NodeRegistry,
    n: &NodeInst,
    docd: &DocDescriptors,
) -> (String, String) {
    let type_name = registry
        .get(&n.type_id)
        .map(|d| d.name.clone())
        .unwrap_or_else(|| n.type_id.clone());
    if state.domain.is_animation() {
        if n.type_id == ANIM_STATE_TYPE_ID {
            return (shown_name(n), "State".to_string());
        }
        if n.type_id == ANIM_STATE_ALIAS_TYPE_ID {
            return (shown_name(n), "State Alias".to_string());
        }
        if n.type_id == ANIM_TRANSITION_TYPE_ID {
            let from = state
                .doc
                .edges
                .iter()
                .find(|e| e.to_node == n.id)
                .map(|e| e.from_node);
            let to = state
                .doc
                .edges
                .iter()
                .find(|e| e.from_node == n.id)
                .map(|e| e.to_node);
            let end = |id: Option<u64>| {
                id.and_then(|id| state.doc.node(id))
                    .map(|s| {
                        if s.type_id == ANIM_STATE_ALIAS_TYPE_ID {
                            alias_name(s)
                        } else {
                            anim_state_name(s)
                        }
                    })
                    .unwrap_or_else(|| "?".to_string())
            };
            return (
                format!("{} \u{2192} {}", end(from), end(to)),
                "Transition".to_string(),
            );
        }
    }
    let title = docd.display_name(n.id).unwrap_or_else(|| type_name.clone());
    (title, type_name)
}

fn domain_label(domain: GraphDomain) -> &'static str {
    match domain {
        GraphDomain::Script => "Script Graph",
        GraphDomain::Animation => "Animation Graph",
        GraphDomain::AnimationRule { .. } => "Transition Rule",
    }
}

fn ui_scale(st: &Style) -> f32 {
    (st.metrics.row_height / BASE_ROW_H).max(0.1)
}

/// What the panel is about: its icon on a tile in the colors of its kind, its
/// name, and under it what kind of thing it is.
pub(super) fn header(
    ui: &mut Ui,
    icon: Option<TextureId>,
    tone: &NodeTone,
    title: &str,
    kind: Option<&str>,
    st: &Style,
) {
    let s = ui_scale(st);
    let row = ui.allocate(Vec2::new(ui.available().width(), (TILE + 8.0) * s));
    let tile = Rect::from_min_size(
        Pos2::new(row.min.x, row.center().y - TILE * s * 0.5),
        Vec2::splat(TILE * s),
    );
    ui.painter().rect_filled(tile, 7.0 * s, tone.deep);
    if let Some(icon) = icon {
        paint_icon(ui, icon, tile.center(), TILE_ICON * s, tone.icon);
    }
    let x = tile.max.x + 10.0 * s;
    let room = row.max.x - x;
    let (big, small) = (st.fonts.title, st.fonts.small);
    let title_y = match kind {
        Some(_) => tile.min.y - 4.0 * s,
        None => tile.center().y - big * TEXT_MID,
    };
    let color = st.palette.text;
    line(ui, Pos2::new(x, title_y), title, big, color, room);
    if let Some(kind) = kind {
        let at = Pos2::new(x, tile.max.y - small * 1.1);
        line(ui, at, kind, small, st.palette.text_secondary, room);
    }
}

/// The start of a group of rows: a hairline, and what they are about.
fn section(ui: &mut Ui, title: &str, st: &Style) {
    let s = ui_scale(st);
    let row = ui.allocate(Vec2::new(ui.available().width(), 30.0 * s));
    let line = Rect::from_min_size(
        Pos2::new(row.min.x, row.min.y + 5.0 * s),
        Vec2::new(row.width(), 1.0),
    );
    let mut p = ui.painter();
    p.rect_filled(line, 0.0, st.palette.elevated);
    p.text(
        Pos2::new(row.min.x, row.max.y - st.fonts.body * 1.3),
        title,
        st.fonts.body,
        st.palette.text,
        Some(row.width()),
    );
}

/// The icon and the colors a node has on the canvas.
fn look_of(
    state: &GraphEditorState,
    docd: &DocDescriptors,
    n: &NodeInst,
) -> (Option<TextureId>, NodeTone) {
    if n.type_id == ANIM_ENTRY_TYPE_ID {
        return (state.library.icon("play"), node_tone("Logic", None));
    }
    let category = match docd.descriptor(n.id) {
        Some(d) => d.category.clone(),
        None if state.domain.is_animation() => ANIM_CATEGORY.to_string(),
        None => "Dev".to_string(),
    };
    (
        state.library.icon(node_icon(&n.type_id, &category)),
        node_tone(&category, n.tint),
    )
}

/// A row that names a node, with the icon it has on the canvas. A click shows
/// the node there.
struct NodeLink {
    node: u64,
    name: String,
    icon: Option<TextureId>,
    tone: NodeTone,
}

impl NodeLink {
    fn to(
        state: &GraphEditorState,
        registry: &NodeRegistry,
        docd: &DocDescriptors,
        node: u64,
    ) -> Self {
        let (name, (icon, tone)) = match state.doc.node(node) {
            Some(n) => (
                node_identity(state, registry, n, docd).0,
                look_of(state, docd, n),
            ),
            None => ("a missing node".to_string(), (None, neutral_tone())),
        };
        Self {
            node,
            name,
            icon,
            tone,
        }
    }

    /// Draw it behind `label`, or over the whole width without one.
    /// `arrow` says which way the wire goes.
    fn show(
        &self,
        ui: &mut Ui,
        id: Id,
        label: &str,
        arrow: Option<&str>,
        st: &Style,
        locate: &mut Option<u64>,
    ) {
        let s = ui_scale(st);
        let row = ui.allocate(Vec2::new(ui.available().width(), st.metrics.control_height));
        if !label.is_empty() {
            row_label(ui, row, label, st);
        }
        let start = match arrow {
            Some(_) => edges_of(row, st).0,
            None => row.min.x,
        };
        let cell = Rect::from_min_max(Pos2::new(start, row.min.y), row.max);
        ui.name_next(&self.name);
        let hit = ui.interact(id, cell);
        if hit.hovered {
            let round = st.rounding.small;
            let mut p = ui.painter();
            p.rect_filled(cell, round, st.palette.hover);
        }
        if hit.clicked {
            *locate = Some(self.node);
        }
        let body = st.fonts.body;
        let y = row.center().y - body * TEXT_MID;
        let mut x = cell.min.x + 4.0 * s;
        if let Some(arrow) = arrow {
            let mut p = ui.painter();
            p.text(Pos2::new(x, y), arrow, body, st.palette.text_disabled, None);
            x += 17.0 * s;
        }
        if let Some(icon) = self.icon {
            let at = Pos2::new(x + ROW_ICON * s * 0.5, row.center().y);
            paint_icon(ui, icon, at, ROW_ICON * s, self.tone.icon);
        }
        x += (ROW_ICON + 6.0) * s;
        let color = st.palette.text;
        line(ui, Pos2::new(x, y), &self.name, body, color, cell.max.x - x);
    }
}

/// One problem: its sign, and what to do about it. With a `go`, a click shows
/// the node it is about.
fn problem_row(
    ui: &mut Ui,
    state: &GraphEditorState,
    problem: &Problem,
    go: Option<(Id, &mut Option<u64>)>,
    st: &Style,
) {
    let s = ui_scale(st);
    let status = Palette::invariant_status();
    let (sign, color) = if problem.warning {
        ("warning", status.warning)
    } else {
        ("error", status.error)
    };
    let inset = (ROW_ICON + 7.0) * s;
    let (w, px) = (ui.available().width(), st.fonts.body);
    let text_w = Some((w - inset).max(1.0));
    let h = ui.painter().measure_text(&problem.text, px, text_w).y;
    let pad = 4.0 * s;
    let row = ui.allocate(Vec2::new(w, h + pad * 2.0));
    if let Some((id, locate)) = go {
        ui.name_next("problem");
        let hit = ui.interact(id, row);
        if hit.hovered {
            let round = st.rounding.small;
            ui.painter().rect_filled(row, round, st.palette.hover);
        }
        if hit.clicked {
            *locate = problem.node;
        }
    }
    let first_line = row.min.y + pad + px * TEXT_MID;
    if let Some(icon) = state.library.icon(sign) {
        let at = Pos2::new(row.min.x + ROW_ICON * s * 0.5, first_line);
        paint_icon(ui, icon, at, ROW_ICON * s, color);
    }
    let at = Pos2::new(row.min.x + inset, row.min.y + pad);
    ui.painter().text(at, &problem.text, px, color, text_w);
}

/// Wrapped text over the whole width: what a node does, what is wrong with it.
fn paragraph(ui: &mut Ui, text: &str, color: Color, st: &Style) {
    let (w, px) = (ui.available().width(), st.fonts.body);
    let h = ui.painter().measure_text(text, px, Some(w)).y;
    let row = ui.allocate(Vec2::new(w, h + st.spacing.item));
    ui.painter().text(row.min, text, px, color, Some(w));
}

/// In place of the problems when there are none: the tick says it before the words.
fn ready_row(ui: &mut Ui, state: &GraphEditorState, st: &Style) {
    let s = ui_scale(st);
    let px = st.fonts.body;
    let row = ui.allocate(Vec2::new(ui.available().width(), st.metrics.row_height));
    let middle = row.center().y;
    if let Some(icon) = state.library.icon("success") {
        let at = Pos2::new(row.min.x + ROW_ICON * s * 0.5, middle);
        paint_icon(
            ui,
            icon,
            at,
            ROW_ICON * s,
            Palette::invariant_status().success,
        );
    }
    let at = Pos2::new(row.min.x + (ROW_ICON + 7.0) * s, middle - px * TEXT_MID);
    ui.painter()
        .text(at, "Ready to run", px, st.palette.text, None);
}

/// A note in place of what is not there. It is read, so it is not dimmer than a label.
fn caption(ui: &mut Ui, text: &str, st: &Style) {
    let row = ui.allocate(Vec2::new(ui.available().width(), st.metrics.row_height));
    ui.painter().text(
        Pos2::new(row.min.x, row.center().y - st.fonts.body * TEXT_MID),
        text,
        st.fonts.body,
        st.palette.text_secondary,
        Some(row.width()),
    );
}

fn row_label(ui: &mut Ui, row: Rect, label: &str, st: &Style) {
    let (px, left) = (st.fonts.body, edges_of(row, st).0);
    let room = left - row.min.x - st.spacing.item;
    let at = Pos2::new(row.min.x, row.center().y - px * TEXT_MID);
    line(ui, at, label, px, st.palette.text_secondary, room);
}

/// A read-only row: label, then the value.
fn read_row(ui: &mut Ui, label: &str, value: &str, st: &Style, color: Color) {
    let cell = labelled_row(ui, label, st);
    plain_value(ui, cell, value, st, color);
}

fn plain_value(ui: &mut Ui, cell: Rect, text: &str, st: &Style, color: Color) {
    let px = st.fonts.body;
    let at = Pos2::new(cell.min.x, cell.center().y - px * TEXT_MID);
    line(ui, at, text, px, color, cell.width());
}

/// Text on one line: what is longer than `room` ends in dots.
fn line(ui: &mut Ui, at: Pos2, text: &str, px: f32, color: Color, room: f32) {
    let text = ui.text_mut().elide(text, px, room.max(1.0), Elide::End);
    ui.painter().text(at, &text, px, color, None);
}

fn chan(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::node_graph::Edge;

    fn node(id: u64, type_id: &str) -> NodeInst {
        NodeInst {
            id,
            type_id: type_id.to_string(),
            type_version: 1,
            position: [0.0, 0.0],
            properties: Default::default(),
            subgraph: None,
            title: None,
            tint: None,
        }
    }

    fn wire(from_node: u64, to_node: u64) -> Edge {
        Edge {
            from_node,
            from_pin: "out".into(),
            to_node,
            to_pin: "in".into(),
        }
    }

    #[test]
    fn a_connection_names_the_node_behind_a_bend_in_the_wire() {
        let mut doc = GraphDoc {
            nodes: vec![
                node(1, "a"),
                node(2, REROUTE_TYPE_ID),
                node(3, REROUTE_TYPE_ID),
                node(4, "b"),
                node(5, "c"),
            ],
            edges: vec![wire(1, 2), wire(2, 3), wire(3, 4), wire(1, 5)],
            ..Default::default()
        };
        assert_eq!(ends_of(&doc, 1, "out", true), [4, 5]);
        assert_eq!(ends_of(&doc, 4, "in", false), [1]);
        // A bend that leads nowhere is shown itself, and a ring has an end.
        doc.edges[2] = wire(3, 2);
        doc.edges.remove(0);
        doc.edges.push(wire(1, 3));
        assert_eq!(ends_of(&doc, 1, "out", true), [5, 3]);
    }
}
