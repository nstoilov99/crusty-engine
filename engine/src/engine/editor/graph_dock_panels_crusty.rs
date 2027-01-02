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

use std::collections::BTreeSet;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::style::Style;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::unique_segments;
use crusty_gui::widgets::{
    Button, ComboBox, EmptyState, ReadSlot, ScrollArea, SelectableValue, TextEdit,
};

use super::anim_preview::AnimPreview;
use super::graph_bone_figure::{moved_bones, paint_figure};
use super::graph_editor::{
    alias_name, name_matches, pin_type_label, variable_matches, CanvasScope, DetailsRename,
    GraphDomain, GraphEditorState, Renamed,
};
use super::graph_editor_crusty::{
    anim_state_name, config_rows, inline_widget, is_changed, is_input_changed, node_doc, pick_of,
    shown_label, start_values, variables_bar, variables_panel, DocResolvers, ErrorIndex,
    InlineKind, PendingField, TEXT_MID,
};
use super::graph_node_look::node_icon;
use super::graph_pickers::Pick;
use super::graph_problems::{problems, quoted, Problem};
use super::graph_variable_crusty::{in_field, variable_body};
use super::icons::{own_colors, paint_icon};
use super::pick_list::found_text;
use super::property_panel::{field_edges, Bar, BAR_H, BODY_X};
use super::theme::tokens::{neutral_tone, node_tone, NodeTone};
use super::theme::Palette;
use crate::engine::animation::graph::machine::ParamValue;
use crate::engine::animation::graph::plan::{
    StateSource, ANIM_ENTRY_TYPE_ID, ANIM_STATE_ALIAS_TYPE_ID, ANIM_STATE_TYPE_ID,
    ANIM_TRANSITION_TYPE_ID,
};
use crate::engine::animation::graph::{
    ANIM_CATEGORY, ANIM_FLOW_DOMAIN, ANIM_PIPE_MACHINE_TYPE_ID, ANIM_PIPE_OUTPUT_TYPE_ID,
};
use crate::engine::assets::import::asset_label;
use crate::engine::node_graph::{
    label_of_slug, CurveResolver, DocDescriptors, GraphDoc, GraphResolver, NodeInst, NodeRegistry,
    PinType, REROUTE_TYPE_ID, TIMELINE_TYPE_ID,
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

fn destination(
    node: &NodeInst,
    domain: GraphDomain,
    registry: &NodeRegistry,
) -> Option<&'static str> {
    match (domain, node.type_id.as_str()) {
        (GraphDomain::Animation, ANIM_PIPE_MACHINE_TYPE_ID | ANIM_PIPE_OUTPUT_TYPE_ID) => {
            Some("Pose")
        }
        (GraphDomain::Animation, ANIM_STATE_TYPE_ID | ANIM_STATE_ALIAS_TYPE_ID) => Some("States"),
        (GraphDomain::Script, TIMELINE_TYPE_ID) => Some("Timelines"),
        (GraphDomain::Script, ty) if ty != REROUTE_TYPE_ID => {
            // Like the canvas, count flow sources, including plugin events.
            let d = registry.get(ty)?;
            (d.outputs.iter().any(|p| p.ty == PinType::Exec)
                && !d.inputs.iter().any(|p| p.ty == PinType::Exec))
            .then_some("Events")
        }
        _ => None,
    }
}

/// The name at the top of Details.
const TITLE: f32 = 15.0;
/// The blue among the tones of the nodes.
const AZURE: u8 = 7;

/// Where the names in the Outline begin, those of variables too.
pub(super) const OUTLINE_X: f32 = BODY_X + 8.0;

type OutlineGroup = (&'static str, Vec<(u64, String)>);

fn outline(state: &GraphEditorState, registry: &NodeRegistry) -> Vec<OutlineGroup> {
    let groups = if state.domain.is_animation() {
        ["Pose", "States"]
    } else {
        ["Events", "Timelines"]
    };
    let docd = DocDescriptors::new(&state.doc, registry);
    let mut rows = groups.map(|title| (title, Vec::new()));
    for node in &state.doc.nodes {
        if let Some(group) = destination(node, state.domain, registry) {
            let (name, kind) = node_identity(state, registry, node, &docd);
            // "Timeline: duck_hop" stands under Timelines.
            let own = name.strip_prefix(&format!("{kind}: "));
            let name = own.map_or(name.clone(), str::to_string);
            rows[usize::from(group == groups[1])]
                .1
                .push((node.id, name));
        }
    }
    let mut rows: Vec<_> = rows
        .into_iter()
        .filter(|(_, group)| !group.is_empty())
        .collect();
    for (_, group) in &mut rows {
        group.sort_by_key(|(id, _)| *id);
        let names = unique_segments(group.iter().map(|(_, name)| name.as_str()));
        for ((_, name), unique) in group.iter_mut().zip(names) {
            *name = unique;
        }
    }
    rows
}

/// Enter the right canvas before its next draw. A jump preserves the zoom
/// even on the first visit, when a scope would normally fit all its nodes.
fn jump(state: &mut GraphEditorState, registry: &NodeRegistry, node: u64) {
    if state.doc.node(node).is_none() {
        return;
    }
    state.close_rule_scope(registry);
    let zoom = state.view.zoom;
    state.reveal(node, registry);
    state.view.zoom = zoom;
    state.frame_all_on_open = false;
    state.locate_request = Some(node);
}

/// Variables stay at the top. Each list owns its scroll and keyboard focus.
pub fn graph_variables_panel(ui: &mut Ui, rect: Rect, ctx: GraphVariablesPanelCtx) {
    let GraphVariablesPanelCtx { state, registry } = ctx;
    // Same beat as the tab: a default drag closes when the pointer does,
    // whichever surface it was made on.
    if !ui.ctx().input.pointer_down {
        state.flush_var_default_edit(registry);
    }
    let groups = outline(state, registry);
    let root = Id::new(("graph_vars_dock", state.path.as_str()));
    let mut vars = rect;
    let query = state.vars.filter.trim().to_string();
    let found = (state.doc.variables.iter()).filter(|v| variable_matches(v, &query));
    let found = found.count();
    if !groups.is_empty() || !query.is_empty() {
        let style = ui.style();
        // As high as its rows, or as what is said without any: the rest follows right below.
        let rows = match (query.is_empty(), found) {
            (true, 0) => 4.0,
            _ => found as f32,
        };
        let bar = ui.ctx().memory.get(variables_bar(root));
        let is_folded = bar.is_some_and(|bar| !bar.bool_state);
        let filter = style.metrics.control_height + style.spacing.padding;
        let wanted = match (rows == 0.0, is_folded) {
            (true, _) => filter,
            (_, true) => filter + BAR_H,
            _ => filter + BAR_H + style.spacing.padding + rows * style.metrics.row_height,
        };
        let half = (rect.height() * 0.5).floor();
        vars.max.y = vars.min.y
            + if state.vars.new_var.is_some() {
                half
            } else {
                wanted.min(half)
            };
    }
    let mut locate = None;
    variables_panel(ui, vars, state, registry, root, true, &mut locate);
    if locate.is_some() {
        state.locate_request = locate;
    }
    let groups: Vec<OutlineGroup> = groups
        .into_iter()
        .map(|(title, rows)| {
            let rows = rows
                .into_iter()
                .filter(|(_, name)| name_matches(name, &query));
            (title, rows.collect::<Vec<_>>())
        })
        .filter(|(_, rows)| !rows.is_empty())
        .collect();
    let area = Rect::from_min_max(Pos2::new(rect.min.x, vars.max.y), rect.max);
    if groups.is_empty() {
        if found == 0 && !query.is_empty() {
            let none = EmptyState::nothing_matches(&query)
                .hint("Variables, events and states are searched by name.");
            if none.show(ui, area) {
                state.vars.filter.clear();
            }
        }
        return;
    }
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    // As the variables have it: without the edges of the panel beside the rows.
    let ground = ui.style().palette.panel;
    ui.painter().rect_filled(area, 0.0, ground);
    ui.run_at(
        area,
        Direction::TopDown,
        root.with("outline"),
        options,
        |ui| {
            let mut left = groups.len();
            for (title, rows) in groups {
                let bar = Bar {
                    id: Some(root.with(title)),
                    ..Bar::new(None, title)
                };
                let section = bar.show(ui);
                let room = ui.available_size().y - BAR_H * (left - 1) as f32;
                let height = (room / left as f32 - 2.0).max(0.0);
                left -= 1;
                section.list(ui, |ui| {
                    let style = ui.style();
                    let h = style.metrics.control_height;
                    let scroll = ScrollArea::new(height.min(rows.len() as f32 * h))
                        .inset(0.0)
                        .spacing(0.0);
                    scroll.show(ui, |ui| {
                        for (node, name) in rows {
                            let mut selected = state.selection.contains(&node);
                            let room = (ui.available().width() - OUTLINE_X - 8.0).max(0.0);
                            ui.name_next(&name);
                            // The row without its text: a search marks the letters it found.
                            let hit = SelectableValue::new(&mut selected, true, "").show(ui);
                            found_text(
                                ui,
                                hit.rect.min.x + OUTLINE_X,
                                hit.rect,
                                room,
                                &name,
                                &query,
                                style.palette.text,
                            );
                            if hit.hovered {
                                ui.tooltip_for(hit.rect, &name);
                            }
                            if hit.clicked {
                                jump(state, registry, node);
                            }
                        }
                    });
                });
            }
        },
    );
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
        state.flush_var_default_edit(registry);
    }
    // A name that was typed for what is not shown any more goes to that, as
    // it does on a click elsewhere.
    let shown = shown_here(state);
    if let Some(d) = state
        .details_rename
        .take_if(|d| Some(&d.of) != shown.as_ref())
    {
        commit_name(state, registry, &d.of, &d.buf);
    }
    let st = ui.style();
    let pad = st.spacing.padding;
    // Salted by document: a field focused here must not carry its focus to
    // the same-numbered node of the next graph that takes the document focus.
    let root = Id::new(("graph_details_dock", state.path.as_str()));
    let ctx = BodyCtx {
        errors: ErrorIndex::of(state),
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
                            header(ui, None, &neutral_tone(), &title, Some("Selected"), &st);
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

/// The one thing that the panel is about, if it is about one.
fn shown_here(state: &GraphEditorState) -> Option<Renamed> {
    let mut nodes = (state.selection.iter()).filter(|id| state.doc.node(**id).is_some());
    match (nodes.next(), nodes.next()) {
        (Some(id), None) => Some(Renamed::Node(*id)),
        (None, _) => state.vars.selected.clone().map(Renamed::Variable),
        _ => None,
    }
}

/// The read-only inputs the bodies draw against.
pub(super) struct BodyCtx<'a> {
    errors: ErrorIndex,
    pub registry: &'a NodeRegistry,
    resolvers: DocResolvers<'a>,
    mesh_assets: &'a [String],
    auto_mesh: Option<&'a str>,
    pub anim: Option<&'a AnimPreview>,
    pub root: Id,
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
pub(super) fn node_list(
    ui: &mut Ui,
    state: &GraphEditorState,
    ctx: &BodyCtx,
    title: &str,
    nodes: &[u64],
    st: &Style,
    locate: &mut Option<u64>,
) {
    section(ui, title, st);
    let links: Vec<_> = nodes.iter().map(|node| ctx.link(state, *node)).collect();
    let names = unique_segments(links.iter().map(|link| link.name.as_str()));
    for (link, name) in links.iter().zip(&names) {
        let id = ctx.root.with(("graph_details_node", link.node));
        ui.name_next(name);
        link.show(ui, id, "", None, st, locate);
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
    // A script graph has the icon that it has in Assets and on its tab.
    let (icon, tone) = match state.domain {
        GraphDomain::Script => {
            let icon = Color::WHITE;
            (
                "graph",
                NodeTone {
                    icon,
                    ..node_tone("", Some(AZURE))
                },
            )
        }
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
        (n, CanvasScope::Pipeline) => format!(" \u{b7} {n} in State Machine"),
        (n, CanvasScope::Machine) => format!(" \u{b7} {n} outside State Machine"),
    };
    let size = format!(
        "{}{elsewhere} \u{b7} {}",
        count(here, "node"),
        count(state.doc.variables.len(), "variable"),
    );
    paragraph(ui, &size, st.palette.text_secondary, st);

    use crate::engine::node_graph::GraphRealm;
    let runs_on = match state.doc.realm {
        GraphRealm::Shared => "Client and server",
        GraphRealm::Server => "Server",
        GraphRealm::Client => "Client",
        GraphRealm::Editor => "Editor",
    };
    let cell = labelled_row(ui, "Runs on", st);
    ui.run_at(
        cell,
        Direction::LeftToRight,
        ctx.root.with("runs on"),
        UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        },
        |ui| ReadSlot::new(runs_on).show(ui),
    );
    ui.name_next("realm");
    ui.record(
        ctx.root.with("realm"),
        crusty_gui::ui_tree::WidgetKind::Label,
        runs_on,
        cell,
    );
    let found = ctx.problems(state);
    if found.is_empty() {
        if let Some(now) = &state.running_on {
            paragraph(ui, now, st.palette.text, st);
        }
    } else {
        section(ui, "Problems", st);
    }
    let (missing, rest): (Vec<_>, Vec<_>) = found
        .into_iter()
        .enumerate()
        .partition(|(_, p)| p.missing.is_some());
    missing_variables(ui, state, ctx, &missing, st, locate);
    for (i, p) in rest {
        let name = p.node.map(|node| ctx.link(state, node).name);
        let id = ctx.root.with(("graph_details_problem", i));
        let go = p.node.is_some().then_some((id, &mut *locate));
        if go.is_some() {
            ui.name_next(&format!("problem {}", i + 1));
        }
        problem_row(ui, state, &p, name.as_deref(), go, st);
    }
    let entry = |n: &NodeInst| n.type_id == ANIM_ENTRY_TYPE_ID;
    if state.doc.nodes.iter().any(entry) {
        preview_section(ui, state, ctx, st);
    }
}

/// The variables that nodes name and that are not there, each once with those nodes and a
/// button that adds it.
fn missing_variables(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    ctx: &BodyCtx,
    problems: &[(usize, Problem)],
    st: &Style,
    locate: &mut Option<u64>,
) {
    let slugs: BTreeSet<&str> = problems
        .iter()
        .filter_map(|(_, p)| p.missing.as_deref())
        .collect();
    for slug in slugs {
        let its = || {
            let of = move |it: &&(usize, Problem)| it.1.missing.as_deref() == Some(slug);
            problems.iter().filter(of)
        };
        let all = Problem {
            node: None,
            text: match its().count() {
                1 => "A node uses it.".to_string(),
                n => format!("{n} nodes use it."),
            },
            warning: false,
            missing: None,
        };
        let name = format!("No variable {}", quoted(&label_of_slug(slug)));
        problem_row(ui, state, &all, Some(&name), None, st);
        for (i, node) in its().filter_map(|(i, p)| Some((*i, p.node?))) {
            let id = ctx.root.with(("graph_details_problem", i));
            ui.name_next(&format!("problem {}", i + 1));
            ctx.link(state, node).show(ui, id, "", None, st, locate);
        }
        add_variable_button(ui, state, ctx.registry, slug);
    }
}

/// `Add “Steps”`, which declares the variable that is missing.
fn add_variable_button(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    registry: &NodeRegistry,
    slug: &str,
) {
    ui.add_space(4.0);
    ui.name_next(&format!("add {slug}"));
    let name = quoted(&label_of_slug(slug));
    let ty = pin_type_label(&state.missing_variable_type(slug, registry));
    let button = Button::new(format!("Add {name} ({ty})"));
    let button = button.tooltip("Adds the variable, with the type that its wires need.");
    if button.show(ui).clicked {
        state.add_missing_variable(slug, registry);
    }
    ui.add_space(6.0);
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
        let mut doc = format!("{}.", doc.trim_end_matches('.'));
        if n.type_id == ANIM_STATE_TYPE_ID {
            doc = format!("{doc} {}", what_it_plays(state, n));
        }
        paragraph(ui, &doc, st.palette.text_secondary, st);
    }
    for p in ctx.problems(state).iter().filter(|p| p.node == Some(n.id)) {
        problem_row(ui, state, p, None, None, st);
        if let Some(slug) = &p.missing {
            add_variable_button(ui, state, registry, slug);
        }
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
        let of = Renamed::Node(n.id);
        name_row(ui, state, registry, of, &shown_name(n), cell, ctx.root);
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
        let source = match title == "Animation" && plays_a_file(state, n) {
            true => Some(plays_row(ui, state, ctx, n, st)),
            false => None,
        };
        for (key, label, row) in rows {
            // Only the field of what it plays: the others do nothing.
            let of = StateSource::of_key(&key);
            if source.is_some() && of.is_some() && of != source {
                continue;
            }
            let pick = pick_of(n, &key);
            value_row(ui, state, ctx, n, &key, &label, &row, pick, st);
            if pick == Some(Pick::Limb) {
                limb_rows(ui, state, ctx, n, &key, &row, st);
            }
        }
    }
    if !links.is_empty() {
        section(ui, "Connections", st);
        let names = unique_segments(links.iter().map(|(_, _, link)| link.name.as_str()));
        for (i, ((label, arrow, link), name)) in links.iter().zip(&names).enumerate() {
            let id = ctx.root.with(("graph_details_link", n.id, i));
            ui.name_next(name);
            link.show(ui, id, label, Some(arrow), st, locate);
        }
    }
}

/// What a state plays now, as a sentence.
fn what_it_plays(state: &GraphEditorState, n: &NodeInst) -> String {
    if !plays_a_file(state, n) {
        return "Plays the blend tree in it.".to_string();
    }
    let source = StateSource::of(n);
    let kind = source.label().to_lowercase();
    match source.file(n) {
        Some(path) => format!("Plays the {kind} {}.", quoted(asset_label(path))),
        None => format!("Plays nothing until a {kind} is chosen."),
    }
}

/// A state without a tree of its own plays one file.
fn plays_a_file(state: &GraphEditorState, n: &NodeInst) -> bool {
    let tree = state.doc.regions.get(&n.id);
    n.type_id == ANIM_STATE_TYPE_ID && tree.is_none_or(|it| it.nodes.is_empty())
}

/// The kind of file that a state plays, as a list. Returns the kind whose field is to be shown.
fn plays_row(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    ctx: &BodyCtx,
    n: &NodeInst,
    st: &Style,
) -> StateSource {
    let now = StateSource::of(n);
    let mut picked = now;
    let cell = labelled_row(ui, "Plays", st);
    in_field(ui, cell, ctx.root.with(("plays", n.id)), |ui| {
        ui.name_next("Plays");
        ComboBox::new("graph_state_plays")
            .selected_text(now.label())
            .width(cell.width())
            .show_ui(ui, |ui| {
                for it in StateSource::ALL {
                    SelectableValue::new(&mut picked, it, it.label()).show(ui);
                }
            });
    });
    if picked != now {
        state.choose_state_source(n.id, picked, ctx.registry);
    }
    picked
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
            if ctx.errors.is_field_wrong(n.id, key) {
                let (round, width) = (st.rounding.widget, st.metrics.border);
                let red = st.palette.danger_text;
                ui.painter().rect_stroke(cell, round, width, red);
            }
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
pub(super) fn value_now(ui: &mut Ui, anim: Option<&AnimPreview>, slug: &str, st: &Style) {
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
                // Of a transition the state that is at its other end: this one is known.
                let end = match step && n.type_id != ANIM_TRANSITION_TYPE_ID {
                    true => far_state(&state.doc, end, output).unwrap_or(end),
                    false => end,
                };
                let link = NodeLink::to(state, ctx.registry, &docd, end);
                let arrow = if output { "\u{2192}" } else { "\u{2190}" };
                // Several wires of one pin are under one label.
                out.push((std::mem::take(&mut label), arrow, link));
            }
        }
    }
    out
}

/// The state that the transition `node` leads to, or with `!to` comes from.
fn far_state(doc: &GraphDoc, node: u64, to: bool) -> Option<u64> {
    if doc.node(node)?.type_id != ANIM_TRANSITION_TYPE_ID {
        return None;
    }
    let mut edges = doc.edges.iter();
    match to {
        true => edges.find(|e| e.from_node == node).map(|e| e.to_node),
        false => edges.find(|e| e.to_node == node).map(|e| e.from_node),
    }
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
pub(super) fn labelled_row(ui: &mut Ui, label: &str, st: &Style) -> Rect {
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
/// as one edit (never per keystroke). Until edited, the field shows the name
/// that the thing has.
pub(super) fn name_row(
    ui: &mut Ui,
    state: &mut GraphEditorState,
    registry: &NodeRegistry,
    of: Renamed,
    shown: &str,
    cell: Rect,
    root: Id,
) {
    let draft = state.details_rename.take_if(|d| d.of == of);
    let had_focus = draft.is_some();
    let mut buf = draft.map_or_else(|| shown.to_string(), |d| d.buf);
    let (mut submitted, mut cancelled, mut focused) = (false, false, false);
    let field_bg = ui.style().palette.input;
    let id = match &of {
        Renamed::Node(id) => root.with(("graph_details_name", *id)),
        Renamed::Variable(slug) => root.with(("graph_details_name", slug.as_str())),
    };
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    ui.run_at(cell, Direction::TopDown, id, options, |ui| {
        ui.name_next("name");
        let out = TextEdit::new(&mut buf)
            .width(cell.width())
            .fill(field_bg)
            .show_full(ui);
        submitted = out.submitted;
        cancelled = out.cancelled;
        focused = out.focused;
    });
    if cancelled {
        return;
    }
    if submitted || (had_focus && !focused) {
        commit_name(state, registry, &of, &buf);
    } else if focused {
        state.details_rename = Some(DetailsRename { of, buf });
    }
}

/// Give what `of` says the typed name, as one undo entry — unless it is blank,
/// already its name, or the thing is gone.
fn commit_name(state: &mut GraphEditorState, registry: &NodeRegistry, of: &Renamed, buf: &str) {
    let text = buf.trim();
    let now = match of {
        Renamed::Node(id) => state.doc.node(*id).map(shown_name),
        Renamed::Variable(slug) => state.doc.variable(slug).map(|v| v.label.clone()),
    };
    if text.is_empty() || now.is_none_or(|now| now == text) {
        return;
    }
    match of {
        Renamed::Node(id) => state.set_node_title(*id, Some(text.to_string()), registry),
        Renamed::Variable(slug) => state.rename_variable(slug, text, registry),
    };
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
            // The preview names the state that plays, which often is another one.
            return (shown_name(n), "Selected state".to_string());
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

pub(super) fn ui_scale(st: &Style) -> f32 {
    (st.metrics.row_height / BASE_ROW_H).max(0.1)
}

/// What the panel is about: its icon on a tile in the colors of its kind, if it
/// is of one kind, its name, and under it what kind of thing it is.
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
    let mut x = row.min.x;
    if let Some(icon) = icon {
        ui.painter().rect_filled(tile, 7.0 * s, tone.deep);
        paint_icon(ui, icon, tile.center(), TILE_ICON * s, tone.icon);
        x = tile.max.x + 10.0 * s;
    }
    let room = row.max.x - x;
    let (big, small) = (TITLE, st.fonts.body);
    let title_y = match kind {
        Some(_) => tile.min.y - 3.0 * s,
        None => tile.center().y - big * TEXT_MID,
    };
    let color = st.palette.text;
    let bold = FontFamily::Medium;
    let title = ui
        .text_mut()
        .elide_family(title, big, room.max(1.0), Elide::End, bold);
    let at = Pos2::new(x, title_y);
    ui.painter().text_family(at, &title, big, color, None, bold);
    if let Some(kind) = kind {
        let at = Pos2::new(x, tile.max.y - small * 1.1);
        line(ui, at, kind, small, st.palette.text_secondary, room);
    }
}

/// The start of a group of rows: a hairline, and what they are about.
pub(super) fn section(ui: &mut Ui, title: &str, st: &Style) {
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

    /// Draw it behind `label`, or over the whole width without one. The
    /// caller names it: two links of a list may lead to nodes of one title.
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
        let hit = ui.interact(id, cell);
        if hit.hovered {
            let round = st.rounding.small;
            let mut p = ui.painter();
            p.rect_filled(cell, round, st.palette.hover);
            ui.tooltip_for(cell, "Show this node");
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

/// One problem: its sign, what it is about if that is not the node shown here, and what to do.
/// With a `go`, a click shows the node.
fn problem_row(
    ui: &mut Ui,
    state: &GraphEditorState,
    problem: &Problem,
    name: Option<&str>,
    go: Option<(Id, &mut Option<u64>)>,
    st: &Style,
) {
    let s = ui_scale(st);
    let sign = if problem.warning { "warning" } else { "error" };
    let inset = (ROW_ICON + 7.0) * s;
    let (w, px) = (ui.available().width(), st.fonts.body);
    let text_w = Some((w - inset).max(1.0));
    let h = ui.painter().measure_text(&problem.text, px, text_w).y;
    let name_h = name.map_or(0.0, |_| (px * 1.5).round());
    let h = h + name_h;
    let pad = 4.0 * s;
    let row = ui.allocate(Vec2::new(w, h + pad * 2.0));
    if let Some((id, locate)) = go {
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
        paint_icon(ui, icon, at, ROW_ICON * s, own_colors(false));
    }
    let at = Pos2::new(row.min.x + inset, row.min.y + pad);
    // The sign has the colour, and not the words.
    let text = st.palette.text;
    if let Some(name) = name {
        line(ui, at, name, px, text, w - inset);
    }
    let at = Pos2::new(at.x, at.y + name_h);
    ui.painter().text(at, &problem.text, px, text, text_w);
}

/// Wrapped text over the whole width: what a node does, what is wrong with it.
fn paragraph(ui: &mut Ui, text: &str, color: Color, st: &Style) {
    let (w, px) = (ui.available().width(), st.fonts.body);
    let h = ui.painter().measure_text(text, px, Some(w)).y;
    let row = ui.allocate(Vec2::new(w, h + st.spacing.item));
    ui.painter().text(row.min, text, px, color, Some(w));
}

/// A note in place of what is not there. It is read, so it is not dimmer than a label.
pub(super) fn caption(ui: &mut Ui, text: &str, st: &Style) {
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
    fn a_transition_knows_the_state_at_each_end() {
        let doc = GraphDoc {
            nodes: vec![
                node(1, "state"),
                node(2, ANIM_TRANSITION_TYPE_ID),
                node(3, "state"),
            ],
            edges: vec![wire(1, 2), wire(2, 3)],
            ..GraphDoc::default()
        };
        assert_eq!(far_state(&doc, 2, false), Some(1));
        assert_eq!(far_state(&doc, 2, true), Some(3));
        assert_eq!(far_state(&doc, 1, true), None, "it is a state");
    }

    #[test]
    fn outline_numbers_duplicate_events_in_id_order_and_omits_empty_groups() {
        let mut reg = NodeRegistry::new();
        node_graph_types::register_std_nodes(&mut reg).unwrap();
        node_graph_types::register_std_events(&mut reg).unwrap();
        let mut state = super::super::graph_editor::test_state("graphs/test.graph");
        state.doc.nodes = vec![
            node(7, "event_tick"),
            node(2, "event_tick"),
            node(3, "print"),
        ];
        assert_eq!(
            outline(&state, &reg),
            vec![("Events", vec![(2, "Tick".into()), (7, "Tick#2".into())])]
        );
        state.doc.nodes.push(node(8, TIMELINE_TYPE_ID));
        assert_eq!(outline(&state, &reg)[1].0, "Timelines");
    }

    #[test]
    fn outline_jumps_between_canvases_without_zooming_or_editing() {
        let mut state = super::super::graph_editor::test_state("graphs/test.animgraph");
        let reg = NodeRegistry::new();
        state.doc.nodes = vec![
            node(1, ANIM_PIPE_MACHINE_TYPE_ID),
            node(2, ANIM_STATE_TYPE_ID),
        ];
        assert_eq!(outline(&state, &reg).len(), 2);
        state.view.zoom = 0.75;
        for (node, scope) in [
            (2, CanvasScope::Machine),
            (1, CanvasScope::Pipeline),
            (2, CanvasScope::Machine),
        ] {
            jump(&mut state, &reg, node);
            assert_eq!(state.scope, scope);
            assert_eq!(state.view.zoom, 0.75);
            assert_eq!(state.locate_request.take(), Some(node));
            assert!(!state.frame_all_on_open);
        }
        state.doc.nodes.clear();
        assert!(outline(&state, &reg).is_empty());
        jump(&mut state, &reg, 1);
        assert!(state.locate_request.is_none());
        assert_eq!(state.stack.undo_len(), 0);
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
    #[test]
    fn details_show_what_was_chosen_last_and_take_a_typed_name() {
        let mut reg = NodeRegistry::new();
        node_graph_types::register_std_nodes(&mut reg).unwrap();
        let mut state = super::super::graph_editor::test_state("graphs/test.graph");
        state.doc.nodes.push(node(7, "print"));
        let score = state.add_variable("Score", PinType::Int, &reg);
        state.select_only(7);
        assert_eq!(shown_here(&state), Some(Renamed::Node(7)));
        state.choose_variable(Some(score.clone()));
        let shown = Renamed::Variable(score.clone());
        assert_eq!(shown_here(&state).as_ref(), Some(&shown));
        assert!(state.vars.asks_details, "opens Details");

        let depth = state.stack.undo_len();
        commit_name(&mut state, &reg, &shown, " Points ");
        // The same again, or nothing, is no edit.
        commit_name(&mut state, &reg, &shown, "Points");
        commit_name(&mut state, &reg, &shown, "  ");
        assert_eq!(state.doc.variable(&score).unwrap().label, "Points");
        assert_eq!(state.stack.undo_len(), depth + 1);
    }
}
