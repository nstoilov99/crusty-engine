//! Crusty-gui dock layout for the editor.
//!
//! Sits on top of crusty-gui's `DockNode`/`DockState`: stable string tab ids
//! map 1:1 to [`EditorTab`], the layout persists as RON, and the default tree
//! is `Hierarchy | Viewport | Inspector` over a bottom panel as wide as the
//! window.
//!
//! # Layout profiles (per-document layouts)
//!
//! Document tabs (viewports, graphs, curves, blend spaces, meshes, input
//! editors) all live in one *document strip*, whose tabs are a row across the
//! window; the panels under it belong to a [`LayoutProfile`] chosen by the
//! focused document's kind. A document can also be docked beside another, in a
//! leaf with a tab bar of its own, but never as a tab among the side panels,
//! nor a side panel among the documents ([`can_join`]). Only the active
//! profile's tree is live (`tree`); every other profile is stored with the
//! marker tab [`DOCUMENTS_TAB`] standing in for the strip. Swapping profiles
//! ([`CrustyDockLayout::swap_profile`]) writes the live tree back in that
//! form, then fills the incoming tree's marker leaf with every document tab.
//! The marker itself never appears in the live tree.

use super::dock_layout::EditorTab;
use super::dock_sizes::{side_ratios, PanelSizes, Room, ABOVE_BOTTOM};
use super::graph_editor::GraphDomain;
use super::play_settings::PlaySettings;
use super::scene_tab::{DormantScene, SceneId};
use super::secondary_kind::AssetDocKind;
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::dock::{tab_scope, DockNode, DockState, Leaf, DOCK_SCOPE};
use crusty_gui::id::Id;
pub use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{paint_chevron, ChevronDirection, Label};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

pub use crusty_gui::dock::{DockArea, DockResponse, ExternalDrag, TabBarSlot};

/// Layout file name stored in the current directory.
const LAYOUT_FILE: &str = "editor_layout_crusty.ron";

/// Stable string id for a tab, used as the crusty dock `TabId`.
pub fn tab_id(tab: &EditorTab) -> String {
    match tab {
        EditorTab::Viewport(id) => format!("viewport:{}", id.0),
        EditorTab::Hierarchy => "hierarchy".to_string(),
        EditorTab::Inspector => "inspector".to_string(),
        EditorTab::AssetBrowser => "assets".to_string(),
        EditorTab::Console => "console".to_string(),
        EditorTab::Profiler => "profiler".to_string(),
        EditorTab::MeshEditor(key) => format!("mesh:{key}"),
        EditorTab::GraphEditor(key) => format!("graph:{key}"),
        EditorTab::CurveEditor(key) => format!("curve:{key}"),
        EditorTab::BlendSpace(key) => format!("blendspace:{key}"),
        EditorTab::Table(key) => format!("table:{key}"),
        EditorTab::Asset(kind, key) => format!("{}:{key}", kind.prefix()),
        EditorTab::GraphDetails => "graph_details".to_string(),
        EditorTab::GraphVariables => "graph_variables".to_string(),
        EditorTab::AnimPreview => "anim_preview".to_string(),
        EditorTab::Plugin(id) => format!("plugin:{id}"),
    }
}

/// Every tab id in a dock tree, in traversal order.
///
/// The tree has `contains_tab` but no enumeration, and restoring a layout
/// needs one: a per-file editor tab read back from disk has no state behind
/// it until something walks the tree and opens its document.
pub fn collect_tabs(node: &DockNode, out: &mut Vec<String>) {
    match node {
        DockNode::Leaf(leaf) => out.extend(leaf.tabs.iter().map(|t| t.to_string())),
        DockNode::Split(split) => {
            collect_tabs(&split.first, out);
            collect_tabs(&split.second, out);
        }
    }
}

/// Inverse of [`tab_id`]. `None` for ids this build doesn't know.
pub fn parse_tab(id: &str) -> Option<EditorTab> {
    if let Some((kind, key)) = id.split_once(':') {
        return match kind {
            "viewport" => key.parse().ok().map(|n| EditorTab::Viewport(SceneId(n))),
            "mesh" => Some(EditorTab::MeshEditor(key.to_string())),
            "graph" => Some(EditorTab::GraphEditor(key.to_string())),
            "curve" => Some(EditorTab::CurveEditor(key.to_string())),
            "blendspace" => Some(EditorTab::BlendSpace(key.to_string())),
            "table" => Some(EditorTab::Table(key.to_string())),
            // Always parses, even for a panel id nothing registers this
            // session: the tab must keep its place in the tree and degrade
            // visibly, not vanish and quietly reshape the user's layout.
            "plugin" => Some(EditorTab::Plugin(key.to_string())),
            kind => AssetDocKind::of_prefix(kind).map(|kind| EditorTab::Asset(kind, key.into())),
        };
    }
    match id {
        "hierarchy" => Some(EditorTab::Hierarchy),
        "inspector" => Some(EditorTab::Inspector),
        "assets" => Some(EditorTab::AssetBrowser),
        "console" => Some(EditorTab::Console),
        "profiler" => Some(EditorTab::Profiler),
        "graph_details" => Some(EditorTab::GraphDetails),
        "graph_variables" => Some(EditorTab::GraphVariables),
        "anim_preview" => Some(EditorTab::AnimPreview),
        _ => None,
    }
}

/// The set of side panels around the document strip, keyed by the focused
/// document's kind (doc-layouts spec).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
pub enum LayoutProfile {
    #[default]
    Scene,
    AnimGraph,
    ScriptGraph,
    BlendSpace,
    Curve,
    Mesh,
    Table,
}

/// Marker tab id standing in for the document strip inside a *stored*
/// profile tree. Never rendered: the live tree has the real document tabs
/// where the marker was.
pub const DOCUMENTS_TAB: &str = "documents";

/// True for tabs that live in the document strip (every such tab has a
/// [`LayoutProfile`]); false for side panels.
pub fn is_document(tab: &EditorTab) -> bool {
    let is_asset = |tab: &EditorTab| {
        let kind = tab.to_window_kind();
        kind.is_some_and(|(kind, _)| kind.document_name().is_some())
    };
    matches!(tab, EditorTab::Viewport(_)) || is_asset(tab)
}

/// True for the id of a scene tab.
pub fn is_scene_id(id: &str) -> bool {
    matches!(parse_tab(id), Some(EditorTab::Viewport(_)))
}

/// [`is_document`] on a tab id.
pub fn is_document_id(id: &str) -> bool {
    parse_tab(id).is_some_and(|t| is_document(&t))
}

/// The height of a tab bar, the document strip's row included.
pub const TAB_BAR_H: f32 = 30.0;
/// A tab is as wide as its name, and never narrower than this: something to
/// take hold of.
pub const MIN_TAB_W: f32 = 56.0;

/// Documents share a tab bar with documents and side panels with side panels
/// ([`DockArea::can_join`]). Either can be docked beside the other. A leaf
/// without tabs is the document strip.
pub fn can_join(carried: &str, first_tab: Option<&str>) -> bool {
    is_document_id(carried) == first_tab.is_none_or(is_document_id)
}

/// The panels that share the bottom of the window, in the order of their tabs.
pub const BOTTOM_PANELS: [EditorTab; 3] = [
    EditorTab::AssetBrowser,
    EditorTab::Console,
    EditorTab::Profiler,
];

/// The shares of the width of the Hierarchy and the Inspector.
const LEFT_PANEL: f32 = 0.17;
const RIGHT_PANEL: f32 = 0.23;

fn is_bottom_id(id: &str) -> bool {
    parse_tab(id).is_some_and(|tab| BOTTOM_PANELS.contains(&tab))
}

/// The narrowest a panel is drawn while its neighbours have room to give
/// ([`DockArea::min_panel_width`]). The property panels have rows that do not
/// wrap: a label and three number fields.
pub fn min_panel_width(tab: &str) -> f32 {
    match parse_tab(tab) {
        Some(EditorTab::Inspector | EditorTab::GraphDetails) => 280.0,
        _ => 0.0,
    }
}

/// Who gets the keys that act on a selection, such as Delete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyOwner {
    /// The scene, with the panels about it (Hierarchy, Inspector, ...).
    Scene,
    /// The asset browser.
    Assets,
    /// The asset document with this tab id.
    Document(String),
}

/// The one rule for who gets the keys: the panel clicked last. The graph side
/// panels (Details, Variables, Preview) are about the focused document, so the
/// keys stay with it, as they do before any click.
pub fn key_owner(focused_tab: Option<&str>, focused_document: Option<&str>) -> KeyOwner {
    let document = || match focused_document {
        Some(id) if !is_scene_id(id) => KeyOwner::Document(id.to_string()),
        _ => KeyOwner::Scene,
    };
    match focused_tab.and_then(parse_tab) {
        Some(EditorTab::AssetBrowser) => KeyOwner::Assets,
        None
        | Some(EditorTab::GraphDetails | EditorTab::GraphVariables | EditorTab::AnimPreview) => {
            document()
        }
        Some(tab) if is_document(&tab) => document(),
        Some(_) => KeyOwner::Scene,
    }
}

/// The panel whose hints the status bar says while the pointer is over no canvas: the one that
/// was clicked last if it is about nothing else, or else the document in front.
pub fn hinted_panel<'a>(
    focused_tab: Option<&'a str>,
    document: Option<&'a str>,
) -> Option<&'a str> {
    let has_hints = |tab: &&str| is_bottom_id(tab) || parse_tab(tab) == Some(EditorTab::Hierarchy);
    focused_tab.filter(has_hints).or(document)
}

/// A panel that says what the mouse and the keys do in it
/// ([`leave_hints`](super::hints::leave_hints)).
pub fn has_canvas(tab: &str) -> bool {
    let of_panel = |tab| matches!(tab, EditorTab::AnimPreview | EditorTab::Profiler);
    is_document_id(tab) || parse_tab(tab).is_some_and(of_panel)
}

/// Layout profile of a document tab; `None` for side panels. A graph's
/// profile follows its loaded domain; unknown/unloaded → `ScriptGraph`.
pub fn profile_of(tab: &EditorTab, graph_domain: Option<GraphDomain>) -> Option<LayoutProfile> {
    Some(match tab {
        EditorTab::Viewport(_) => LayoutProfile::Scene,
        EditorTab::MeshEditor(_) => LayoutProfile::Mesh,
        EditorTab::CurveEditor(_) => LayoutProfile::Curve,
        EditorTab::BlendSpace(_) => LayoutProfile::BlendSpace,
        EditorTab::Table(_) => LayoutProfile::Table,
        // As that of a mesh: the document and nothing beside it.
        EditorTab::Asset(..) => LayoutProfile::Mesh,
        EditorTab::GraphEditor(_) => match graph_domain {
            Some(d) if d.is_animation_family() => LayoutProfile::AnimGraph,
            _ => LayoutProfile::ScriptGraph,
        },
        _ => return None,
    })
}

/// A stored (inactive) profile: its tree with the [`DOCUMENTS_TAB`] marker
/// in place of the document strip, plus the dock state it had when it was
/// last live.
#[derive(Serialize, Deserialize)]
pub struct ProfileLayout {
    pub tree: DockNode,
    #[serde(default)]
    pub state: DockState,
    #[serde(default)]
    sizes: PanelSizes,
}

/// The layouts that come with the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ReadyLayout {
    LevelDesign,
    Animation,
    Scripting,
    AssetEditing,
    Debug,
}

impl ReadyLayout {
    pub const ALL: [Self; 5] = [
        Self::LevelDesign,
        Self::Animation,
        Self::Scripting,
        Self::AssetEditing,
        Self::Debug,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::LevelDesign => "Level Design",
            Self::Animation => "Animation",
            Self::Scripting => "Scripting",
            Self::AssetEditing => "Asset Editing",
            Self::Debug => "Debug",
        }
    }

    /// The one a kind of document has until the user chooses another.
    fn of(profile: LayoutProfile) -> Self {
        match profile {
            LayoutProfile::Scene => Self::LevelDesign,
            LayoutProfile::AnimGraph => Self::Animation,
            LayoutProfile::ScriptGraph => Self::Scripting,
            LayoutProfile::BlendSpace
            | LayoutProfile::Curve
            | LayoutProfile::Mesh
            | LayoutProfile::Table => Self::AssetEditing,
        }
    }

    /// Its tree in a window this wide, marker in place of the document strip.
    fn tree(self, window: f32) -> DockNode {
        let docs = DockNode::leaf(DOCUMENTS_TAB);
        let leaf = |t: EditorTab| DockNode::leaf(tab_id(&t));
        let strip = |a: EditorTab, b: EditorTab| DockNode::tabs([tab_id(&a), tab_id(&b)]);
        // One needs the height more often than its files or messages: hidden until asked for.
        let document = |docs| {
            let mut below = Leaf::new(BOTTOM_PANELS[..2].iter().map(tab_id).collect(), 0);
            below.collapsed = true;
            DockNode::split_v(0.75, docs, DockNode::Leaf(below))
        };
        let beside = |shares, left, docs, right| {
            let (first, second) = side_ratios(window, shares);
            DockNode::split_h(first, left, DockNode::split_h(second, docs, right))
        };
        // Hierarchy (17%) | documents (60%) | Inspector (23%).
        let scene = |docs| {
            let beside_left = 1.0 - LEFT_PANEL;
            let shares = (LEFT_PANEL, (beside_left - RIGHT_PANEL) / beside_left);
            let (left, right) = (leaf(EditorTab::Hierarchy), leaf(EditorTab::Inspector));
            beside(shares, left, docs, right)
        };
        match self {
            // Over a bottom panel as wide as the window.
            Self::LevelDesign => DockNode::split_v(ABOVE_BOTTOM, scene(docs), bottom_panel()),
            // Variables (18%) | documents over Assets/Console (57%) | Preview
            // over Details (25%, split evenly). Wider than the Inspector of a
            // scene (23%) so the preview keeps a usable aspect.
            Self::Animation => {
                let (preview, details) = (EditorTab::AnimPreview, EditorTab::GraphDetails);
                let right = DockNode::split_v(0.5, leaf(preview), leaf(details));
                let left = leaf(EditorTab::GraphVariables);
                beside((0.18, 0.70), left, document(docs), right)
            }
            // Variables (18%) | documents over Assets/Console (62%) | Details
            // (20%).
            Self::Scripting => {
                let (left, right) = (EditorTab::GraphVariables, EditorTab::GraphDetails);
                beside((0.18, 0.75), leaf(left), document(docs), leaf(right))
            }
            // These documents have their own details and preview: documents
            // over Assets/Console.
            Self::AssetEditing => document(docs),
            // The scene over the Console and the Profiler, both in view. The
            // Profiler needs the width.
            Self::Debug => DockNode::split_v(
                0.60,
                scene(docs),
                DockNode::split_h(
                    0.5,
                    strip(EditorTab::Console, EditorTab::AssetBrowser),
                    leaf(EditorTab::Profiler),
                ),
            ),
        }
    }
}

/// Which layout: one that comes with the editor, or one the user saved.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum LayoutName {
    Ready(ReadyLayout),
    Own(String),
}

/// Why a name is not free for a layout of the user's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameClash {
    /// Nothing, or only spaces.
    Empty,
    /// A layout that comes with the editor has it.
    Ready(ReadyLayout),
    /// One of the user's own has it, spelled so; it may be replaced.
    Own(String),
}

impl LayoutName {
    pub fn label(&self) -> &str {
        match self {
            Self::Ready(ready) => ready.label(),
            Self::Own(name) => name,
        }
    }
}

/// Default tree of a profile in a window this wide, marker in place of the document strip.
fn default_tree(profile: LayoutProfile, window: f32) -> DockNode {
    ReadyLayout::of(profile).tree(window)
}

/// Assets, Console and Profiler as tabs of one leaf.
fn bottom_panel() -> DockNode {
    DockNode::tabs(BOTTOM_PANELS.map(|tab| tab_id(&tab)))
}

/// Crusty dock tree + per-frame drag/focus state, persisted together.
///
/// File format v2: `tree`/`state` are the *active* profile's live copy (so a
/// v1 reader still finds a tree); the inactive profiles sit in `profiles`
/// with the [`DOCUMENTS_TAB`] marker. `profiles` never contains `active`.
/// A v1 file (no `version`/`profiles`) loads as the `Scene` profile.
#[derive(Serialize, Deserialize)]
pub struct CrustyDockLayout {
    /// 1 = single tree (pre-profiles), 2 = per-profile trees.
    #[serde(default = "v1")]
    pub version: u32,
    pub tree: DockNode,
    pub state: DockState,
    /// Editor net-play settings (M9.6) — ride along in the layout file so
    /// no extra config file appears; old layouts parse via the default.
    #[serde(default)]
    pub play_settings: PlaySettings,
    /// The profile `tree` belongs to.
    #[serde(default)]
    pub active: LayoutProfile,
    /// Stored trees of the inactive profiles.
    #[serde(default)]
    pub profiles: BTreeMap<LayoutProfile, ProfileLayout>,
    /// The layout the user chose for a profile; without one it has
    /// [`ReadyLayout::of`].
    #[serde(default)]
    chosen: BTreeMap<LayoutProfile, LayoutName>,
    /// The layouts the user saved, by name, as they were saved. Every
    /// [`LayoutName::Own`] in `chosen` and `shelved` is a key here.
    #[serde(default)]
    own: BTreeMap<String, DockNode>,
    /// How the user left the layouts they have been in, for each profile.
    /// Never has the one a profile is in now.
    #[serde(default)]
    shelved: BTreeMap<LayoutProfile, BTreeMap<LayoutName, ProfileLayout>>,
    /// Those of the live tree.
    #[serde(default)]
    sizes: PanelSizes,
    #[serde(skip)]
    room: Room,
}

fn v1() -> u32 {
    1
}

impl Default for CrustyDockLayout {
    fn default() -> Self {
        Self::new()
    }
}

impl CrustyDockLayout {
    /// Default layout: the `Scene` profile with the first scene's viewport
    /// in the document strip.
    pub fn new() -> Self {
        let room = Room::default();
        let mut tree = default_tree(LayoutProfile::Scene, room.window.x);
        attach_documents(&mut tree, &[tab_id(&EditorTab::Viewport(SceneId(0)))], None);
        Self {
            version: 2,
            tree,
            state: DockState::default(),
            play_settings: PlaySettings::default(),
            active: LayoutProfile::Scene,
            profiles: BTreeMap::new(),
            chosen: BTreeMap::new(),
            own: BTreeMap::new(),
            shelved: BTreeMap::new(),
            sizes: PanelSizes::made_for(room.window.x),
            room,
        }
    }

    /// Called before the panels are drawn, with the size of the window and the height of the
    /// dock in it: gives the panels their widths and the front one of the bottom dock its
    /// height.
    pub fn fit(&mut self, window: Vec2, dock_h: f32) {
        self.room = Room { window, dock_h };
        if let LayoutName::Ready(ready) = self.current_layout() {
            let made = |window| ready.tree(window);
            self.sizes.fit_width(&mut self.tree, window.x, made);
        }
        self.sizes.fit_height(&mut self.tree, window.y, dock_h);
    }

    /// The layout the side panels of the active profile come from.
    pub fn current_layout(&self) -> LayoutName {
        let chosen = self.chosen.get(&self.active);
        // A hand-edited file may name one that is not there.
        let known = chosen.filter(|name| match name {
            LayoutName::Ready(_) => true,
            LayoutName::Own(name) => self.own.contains_key(name),
        });
        let default = LayoutName::Ready(ReadyLayout::of(self.active));
        known.cloned().unwrap_or(default)
    }

    /// The names of the user's own layouts, in order.
    pub fn own_layouts(&self) -> impl ExactSizeIterator<Item = &str> {
        self.own.keys().map(String::as_str)
    }

    /// Why `name` is not free for a layout of the user's own, if it is not.
    /// Names are compared without regard to case: two rows of the menu must
    /// not look alike.
    pub fn name_clash(&self, name: &str) -> Option<NameClash> {
        let name = name.trim();
        if name.is_empty() {
            return Some(NameClash::Empty);
        }
        let lower = name.to_lowercase();
        let same = |other: &str| other.to_lowercase() == lower;
        if let Some(ready) = ReadyLayout::ALL.into_iter().find(|r| same(r.label())) {
            return Some(NameClash::Ready(ready));
        }
        let own = self.own.keys().find(|own| same(own))?;
        Some(NameClash::Own(own.clone()))
    }

    /// Lay the side panels out as `layout`, for this kind of document. The
    /// panels as they are now wait for the user to come back to the layout
    /// they are leaving. No-op if already chosen. `document` is the document
    /// the user was last in, which stays in front.
    pub fn choose_layout(&mut self, layout: LayoutName, document: Option<&str>) {
        let leaving = self.current_layout();
        if layout == leaving {
            return;
        }
        let shelf = self.shelved.entry(self.active).or_default();
        let incoming = shelf.remove(&layout);
        self.chosen.insert(self.active, layout);
        let focus = self.front_document(document);
        let mut outgoing = self.exchange_tree(incoming, focus);
        // Chosen again, it is to show its panels.
        outgoing.state.maximized = None;
        let shelf = self.shelved.entry(self.active).or_default();
        shelf.insert(leaving, outgoing);
    }

    /// Keep the side panels as they are now as a layout of the user's own,
    /// and make it the chosen one. One of the same name is replaced for every
    /// kind of document, and keeps its spelling. `Err` for a name that no
    /// layout of the user's can have ([`Self::name_clash`]).
    pub fn save_layout_as(&mut self, name: &str) -> Result<(), NameClash> {
        let name = match self.name_clash(name) {
            None => name.trim().to_string(),
            Some(NameClash::Own(own)) => own,
            Some(clash) => return Err(clash),
        };
        let mut tree = self.tree.clone();
        detach_documents(&mut tree);
        let layout = LayoutName::Own(name.clone());
        let leaving = self.current_layout();
        if leaving != layout {
            // The one it was made from is found as it was left, too.
            let left = ProfileLayout {
                tree: tree.clone(),
                state: DockState::default(),
                sizes: self.sizes.clone(),
            };
            let shelf = self.shelved.entry(self.active).or_default();
            shelf.insert(leaving, left);
        }
        for shelf in self.shelved.values_mut() {
            shelf.remove(&layout);
        }
        let chosen = &self.chosen;
        self.profiles
            .retain(|profile, _| chosen.get(profile) != Some(&layout));
        self.own.insert(name, tree);
        self.chosen.insert(self.active, layout);
        self.sizes.made_for = None;
        Ok(())
    }

    /// Forget a layout of the user's own. Where it was the chosen one the
    /// panels go back to the layout that kind of document has by default.
    pub fn delete_layout(&mut self, name: &str, document: Option<&str>) {
        let layout = LayoutName::Own(name.to_string());
        if self.current_layout() == layout {
            let default = LayoutName::Ready(ReadyLayout::of(self.active));
            self.choose_layout(default, document);
        }
        self.own.remove(name);
        for shelf in self.shelved.values_mut() {
            shelf.remove(&layout);
        }
        let Self {
            chosen,
            profiles,
            shelved,
            ..
        } = self;
        chosen.retain(|profile, chosen| {
            let keep = *chosen != layout;
            if !keep {
                profiles.remove(profile);
                let default = LayoutName::Ready(ReadyLayout::of(*profile));
                let shelf = shelved.get_mut(profile);
                if let Some(left) = shelf.and_then(|shelf| shelf.remove(&default)) {
                    profiles.insert(*profile, left);
                }
            }
            keep
        });
    }

    /// Reset the *active* profile to its layout as it came with the editor or
    /// was saved, keeping every document tab (with the one the user was last
    /// in, `document`, in front), the other profiles and the play settings
    /// (they only share the file, not the "layout" concept).
    pub fn reset(&mut self, document: Option<&str>) {
        let focus = self.front_document(document);
        self.exchange_tree(None, focus);
    }

    /// Every profile back to the layout it has by default, as it came with
    /// the editor. The user's own layouts stay in the menu.
    pub fn reset_all(&mut self, document: Option<&str>) {
        self.profiles.clear();
        self.shelved.clear();
        self.chosen.clear();
        self.reset(document);
    }

    /// Make `to` the active profile with `focus` (a document tab id) in
    /// front of the strip. The live tree is stored back into the outgoing
    /// profile with its strip reduced to the marker; the incoming tree
    /// (stored, or its layout's) gets every document tab — gathered from
    /// wherever they were docked — in its marker leaf. Documents that are side
    /// by side stay so: only the panels around them change with the one in
    /// work. No-op if already active.
    pub fn swap_profile(&mut self, to: LayoutProfile, focus: &str) {
        if to == self.active {
            return;
        }
        let from = std::mem::replace(&mut self.active, to);
        let incoming = self.profiles.remove(&to);
        let side_by_side = documents_node(&self.tree)
            .filter(|node| matches!(node, DockNode::Split(_)))
            .cloned();
        let outgoing = self.exchange_tree(incoming, Some(focus.to_string()));
        self.profiles.insert(from, outgoing);
        if let Some(documents) = side_by_side {
            put_side_by_side(&mut self.tree, documents, focus);
        }
    }

    /// Put `incoming`, or else the current layout as it was made, in the place
    /// of the live tree. The documents move over, with `focus` in front. Gives
    /// back what was live, with the marker in place of the strip.
    fn exchange_tree(
        &mut self,
        incoming: Option<ProfileLayout>,
        focus: Option<String>,
    ) -> ProfileLayout {
        let window = self.room.window.x;
        let ready = |tree| (tree, PanelSizes::made_for(window));
        let made = || match self.current_layout() {
            LayoutName::Ready(layout) => ready(layout.tree(window)),
            // `current_layout` names only an own layout that is there; the
            // default is the spelling of that without a panic.
            LayoutName::Own(name) => match self.own.get(&name) {
                Some(own) => (own.clone(), PanelSizes::default()),
                None => ready(default_tree(self.active, window)),
            },
        };
        let mut incoming = incoming.unwrap_or_else(|| {
            let ((tree, sizes), state) = (made(), DockState::default());
            ProfileLayout { tree, state, sizes }
        });
        let mut outgoing = ProfileLayout {
            tree: std::mem::replace(&mut self.tree, DockNode::leaf(DOCUMENTS_TAB)),
            state: std::mem::take(&mut self.state),
            sizes: std::mem::take(&mut self.sizes),
        };
        let docs = detach_documents(&mut outgoing.tree);
        // A hand-edited file may have documents in a stored tree, more than one
        // marker, or none. Without one it can't host the strip; the default
        // can.
        for tab in document_tabs(&incoming.tree) {
            incoming.tree.close_tab(&tab);
        }
        if !attach_documents(&mut incoming.tree, &docs, focus.as_deref()) {
            incoming.tree = default_tree(self.active, window);
            incoming.sizes = PanelSizes::made_for(window);
            attach_documents(&mut incoming.tree, &docs, focus.as_deref());
        }
        while incoming.tree.close_tab(DOCUMENTS_TAB) {}
        self.tree = incoming.tree;
        self.state = incoming.state;
        self.sizes = incoming.sizes;
        self.state.focused_tab = focus;
        self.fit(self.room.window, self.room.dock_h);
        outgoing
    }

    /// The document that stays in front when the tree changes: the focused
    /// one, else the one the user was last in, before a side panel got the
    /// focus.
    fn front_document(&self, last: Option<&str>) -> Option<String> {
        let focused = self.state.focused_tab.as_deref();
        let docked = |tab: &&str| is_document_id(tab) && self.tree.contains_tab(tab);
        let front = focused.filter(docked).or(last.filter(docked));
        front.map(String::from).or_else(|| self.active_document())
    }

    /// The document strip's front tab.
    pub fn active_document(&self) -> Option<String> {
        let leaf = self.tree.strip_leaf()?;
        leaf.tabs.get(leaf.active).cloned()
    }

    /// The room the document strip's row takes.
    pub fn strip_height(&self) -> f32 {
        self.state.strip_height(&self.tree, TAB_BAR_H)
    }

    /// Bring the tree back to what the rest relies on, after tabs were closed,
    /// carried off or read from a file: there is one document strip, it is
    /// empty only when no document is docked, and no leaf holds both documents
    /// and side panels.
    pub fn settle(&mut self) {
        settle_strip(&mut self.tree);
        let mut leaves = Vec::new();
        collect_leaves(&self.tree, &mut leaves);
        let mut strays = Vec::new();
        for leaf in leaves {
            let documents = leaf.strip || leaf.tabs.iter().all(|t| is_document_id(t));
            let tabs = leaf.tabs.iter();
            // A mixed leaf is a side panel's, the strip the documents'.
            strays.extend(tabs.filter(|t| is_document_id(t) != documents).cloned());
        }
        if strays.is_empty() {
            return;
        }
        // All out before the first goes back, or it would join the others.
        for tab in &strays {
            self.tree.close_tab(tab);
        }
        let focused = self.state.focused_tab.clone();
        let front = focused
            .filter(|t| is_document_id(t) && strays.contains(t))
            .or_else(|| self.active_document());
        for tab in strays {
            redock_tab(&mut self.tree, tab);
        }
        if let Some(front) = front {
            self.tree.activate_tab(&front);
        }
    }

    pub fn is_tab_open(&self, tab: &EditorTab) -> bool {
        self.tree.contains_tab(&tab_id(tab))
    }

    /// Open a tab, or activate + focus it if present. Documents join the
    /// document strip, Assets, Console and Profiler the bottom panel; other
    /// side panels go into the smallest leaf of side panels.
    pub fn open_tab(&mut self, tab: EditorTab) {
        self.open_id(tab_id(&tab));
    }

    fn open_id(&mut self, id: String) {
        redock_tab(&mut self.tree, id.as_str());
        self.tree.activate_tab(&id);
        if self.is_behind_full_size(&id) {
            self.state.maximized = None;
        }
        self.state.focused_tab = Some(id);
    }

    /// Dock a tab that is not docked, such as one returning from a float
    /// window: documents join the document strip and Assets, Console and
    /// Profiler the bottom panel; other panels go into the smallest leaf of
    /// side panels. A document is in front then, so it gets the focus too:
    /// the scene that is drawn and the document that is edited follow the
    /// focus.
    pub fn redock(&mut self, tab: String) {
        if is_document_id(&tab) {
            self.open_id(tab);
        } else {
            redock_tab(&mut self.tree, tab);
        }
    }

    /// Give the leaf of `document` the whole dock, or bring the other panels
    /// back. It gets the focus: keys must not act on a panel nobody can see.
    pub fn toggle_full_size(&mut self, document: Option<&str>) {
        if self.state.maximized.take().is_some() {
            return;
        }
        let open = |tab: &&str| is_document_id(tab) && self.tree.contains_tab(tab);
        let document = document.filter(open).map(str::to_string);
        let Some(document) = document.or_else(|| self.active_document()) else {
            return;
        };
        self.tree.activate_tab(&document);
        self.state.focused_tab = Some(document.clone());
        self.state.maximized = Some(document);
    }

    pub fn is_full_size(&self) -> bool {
        self.state.maximized.is_some()
    }

    /// True for a tab whose panel gave its room to the one with full size.
    fn is_behind_full_size(&self, tab: &str) -> bool {
        let full = self.state.maximized.as_deref();
        full.is_some_and(|full| !self.tree.share_leaf(full, tab))
    }

    /// Open a `Viewport(_)` tab in the document strip and focus it.
    pub fn open_viewport_tab(&mut self, scene_id: SceneId) {
        self.open_tab(EditorTab::Viewport(scene_id));
    }

    pub fn remove_tab(&mut self, tab: &EditorTab) -> bool {
        self.close_tab(&tab_id(tab))
    }

    /// Close a tab for good. When it was the last one of the document strip, a
    /// document docked beside it takes over the row.
    pub fn close_tab(&mut self, id: &str) -> bool {
        let closed = self.tree.close_tab(id);
        self.settle();
        closed
    }

    /// True when `tab` can be seen: in front, in a panel that is not hidden.
    pub fn is_tab_showing(&self, tab: &EditorTab) -> bool {
        let id = tab_id(tab);
        self.tree.is_tab_showing(&id) && !self.is_behind_full_size(&id)
    }

    /// Whether a picture of a scene can be seen.
    pub fn is_viewport_showing(&self) -> bool {
        let mut tabs = Vec::new();
        collect_tabs(&self.tree, &mut tabs);
        let views = tabs.iter().filter(|tab| is_scene_id(tab));
        views
            .filter_map(|tab| parse_tab(tab))
            .any(|tab| self.is_tab_showing(&tab))
    }

    /// What a panel's button does: show the panel when it cannot be seen, and
    /// put it away when it can. A bottom panel is hidden with its neighbours,
    /// so that its place in the row survives; any other panel is closed.
    pub fn toggle_panel(&mut self, tab: EditorTab) {
        if !self.is_tab_showing(&tab) {
            self.open_tab(tab);
        } else if self.is_bottom_tab(&tab) {
            self.toggle_bottom_panel();
        } else {
            self.remove_tab(&tab);
        }
    }

    /// The tabs of the bottom panel; empty when none of them is docked.
    pub fn bottom_tabs(&self) -> &[String] {
        bottom_leaf(&self.tree).map_or(&[], |leaf| &leaf.tabs)
    }

    /// True for a tab that hides together with the bottom panel.
    pub fn is_bottom_tab(&self, tab: &EditorTab) -> bool {
        self.bottom_tabs().contains(&tab_id(tab))
    }

    pub fn is_bottom_panel_showing(&self) -> bool {
        !self.is_full_size() && bottom_leaf(&self.tree).is_some_and(|leaf| !leaf.collapsed)
    }

    /// Hide the bottom panel, or show it. When there is none, its tabs open
    /// along the bottom of the window.
    pub fn toggle_bottom_panel(&mut self) {
        // It is out of sight at full size, whatever its own state is.
        let was_full_size = self.state.maximized.take().is_some();
        let Some(leaf) = bottom_leaf_mut(&mut self.tree) else {
            return split_off_bottom(&mut self.tree, bottom_panel());
        };
        leaf.collapsed = !leaf.collapsed && !was_full_size;
        // Keys must not act on a panel nobody can see.
        if leaf.collapsed {
            let hidden = |tab: &String| leaf.tabs.contains(tab);
            self.state.focused_tab = self.state.focused_tab.take().filter(|t| !hidden(t));
        }
    }

    /// The scene id of the focused viewport tab, if a viewport has focus.
    pub fn focused_viewport_id(&self) -> Option<SceneId> {
        match self.state.focused_tab.as_deref().and_then(parse_tab) {
            Some(EditorTab::Viewport(id)) => Some(id),
            _ => None,
        }
    }

    pub fn default_layout_path() -> PathBuf {
        PathBuf::from(LAYOUT_FILE)
    }

    pub fn save(&self, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        let ron_str = ron::ser::to_string_pretty(self, Default::default())?;
        // Atomic (39.8 §5.6) — the relaunch flow writes this then exits.
        crate::engine::utils::atomic_file::atomic_write(path, &ron_str)?;
        Ok(())
    }

    pub fn save_to_default(&self) -> Result<(), Box<dyn std::error::Error>> {
        if crate::engine::utils::user_files::ignored() {
            return Ok(());
        }
        self.save(&Self::default_layout_path())
    }

    /// Parse a layout file's text; a v1 file becomes the `Scene` profile
    /// with its tree, state and play settings untouched.
    pub fn from_ron(content: &str) -> Option<Self> {
        let mut layout: Self = ron::from_str(content).ok()?;
        layout.version = 2;
        // Invariants a hand-edited file may break: the active profile is
        // never also stored, and the marker never reaches the live tree.
        layout.profiles.remove(&layout.active);
        while layout.tree.close_tab(DOCUMENTS_TAB) {}
        let Self {
            tree,
            profiles,
            own,
            shelved,
            ..
        } = &mut layout;
        let stored = profiles.values_mut();
        let stored = stored.chain(shelved.values_mut().flat_map(BTreeMap::values_mut));
        let stored = stored.map(|profile| &mut profile.tree);
        std::iter::once(tree)
            .chain(stored)
            .chain(own.values_mut())
            .for_each(close_unknown_tabs);
        layout.settle();
        Some(layout)
    }

    pub fn load(path: &Path) -> Option<Self> {
        Self::from_ron(&fs::read_to_string(path).ok()?)
    }

    pub fn load_or_default() -> Self {
        if crate::engine::utils::user_files::ignored() {
            return Self::default();
        }
        Self::load(&Self::default_layout_path()).unwrap_or_default()
    }
}

/// Closes the panels the editor no longer has, which a layout file from before
/// may still name.
fn close_unknown_tabs(tree: &mut DockNode) {
    let mut tabs = Vec::new();
    collect_tabs(tree, &mut tabs);
    for tab in tabs {
        if tab != DOCUMENTS_TAB && parse_tab(&tab).is_none() {
            tree.close_tab(&tab);
        }
    }
}

/// Every leaf in traversal order.
fn collect_leaves<'a>(node: &'a DockNode, out: &mut Vec<&'a Leaf>) {
    match node {
        DockNode::Leaf(leaf) => out.push(leaf),
        DockNode::Split(s) => {
            collect_leaves(&s.first, out);
            collect_leaves(&s.second, out);
        }
    }
}

/// The `index`-th leaf in traversal order.
fn leaf_mut<'a>(node: &'a mut DockNode, index: &mut usize) -> Option<&'a mut Leaf> {
    match node {
        DockNode::Leaf(leaf) => {
            if *index == 0 {
                Some(leaf)
            } else {
                *index -= 1;
                None
            }
        }
        DockNode::Split(s) => {
            leaf_mut(&mut s.first, index).or_else(|| leaf_mut(&mut s.second, index))
        }
    }
}

/// The live tree's document strip: the leaf marked `Leaf::strip`, which
/// [`settle_strip`] keeps single.
fn strip_leaf_index(leaves: &[&Leaf]) -> Option<usize> {
    leaves.iter().position(|leaf| leaf.strip)
}

/// The leaf that [`settle_strip`] marks next: the strip while it has a
/// document; otherwise the leaf holding the most document tabs (ties → one
/// without side panels, which would have to go, then the first in traversal
/// order), so that a strip left without one beside a document, or a tree from
/// before there was a mark, gets the mark where the documents are; otherwise
/// the strip without documents. `None` when there is no mark and no document.
fn next_strip_index(leaves: &[&Leaf]) -> Option<usize> {
    let most_documents = || {
        let documents = |leaf: &Leaf| leaf.tabs.iter().filter(|t| is_document_id(t)).count();
        let counts = leaves.iter().map(|leaf| documents(leaf)).enumerate();
        // `max_by_key` takes the last of equals.
        let most = counts.filter(|(_, n)| *n > 0).rev();
        let most = most.max_by_key(|&(i, n)| (n, n == leaves[i].tabs.len()));
        most.map(|(i, _)| i)
    };
    let marked = strip_leaf_index(leaves);
    let with_document = marked.filter(|&i| leaves[i].tabs.iter().any(|t| is_document_id(t)));
    with_document.or_else(most_documents).or(marked)
}

/// Mark the document strip ([`next_strip_index`]), and only that. Another
/// leaf that is empty goes, also a strip that was left without tabs beside
/// one with documents. A tree with no document and no strip gets one.
fn settle_strip(tree: &mut DockNode) {
    fn mark(node: &mut DockNode, leaves_before_strip: &mut Option<usize>) {
        match node {
            DockNode::Leaf(leaf) => {
                leaf.strip = *leaves_before_strip == Some(0);
                *leaves_before_strip = leaves_before_strip.and_then(|n| n.checked_sub(1));
            }
            DockNode::Split(s) => {
                mark(&mut s.first, leaves_before_strip);
                mark(&mut s.second, leaves_before_strip);
            }
        }
    }
    let mut leaves = Vec::new();
    collect_leaves(tree, &mut leaves);
    let mut index = next_strip_index(&leaves);
    let found = index.is_some();
    mark(tree, &mut index);
    tree.prune_empty_leaves();
    if !found {
        let mut strip = Leaf::new(Vec::new(), 0);
        strip.strip = true;
        split_off(tree, DockNode::Leaf(strip), |panels, strip| {
            DockNode::split_h(LEFT_PANEL, panels, strip)
        });
    }
}

/// The bottom panel: the leaf holding the most of [`BOTTOM_PANELS`] (ties →
/// first in traversal order), wherever it is docked.
pub(super) fn bottom_leaf(tree: &DockNode) -> Option<&Leaf> {
    let panels = |leaf: &Leaf| leaf.tabs.iter().filter(|t| is_bottom_id(t)).count();
    let mut leaves = Vec::new();
    collect_leaves(tree, &mut leaves);
    leaves.retain(|leaf| panels(leaf) > 0);
    // `max_by_key` takes the last of equals.
    leaves.into_iter().rev().max_by_key(|leaf| panels(leaf))
}

fn bottom_leaf_mut(tree: &mut DockNode) -> Option<&mut Leaf> {
    let tab = bottom_leaf(tree)?.tabs.first()?.clone();
    tab_leaf_mut(tree, &tab)
}

/// Add one of [`BOTTOM_PANELS`] to the bottom panel, which is made when none
/// of them is docked.
fn push_bottom(tree: &mut DockNode, id: String) {
    match bottom_leaf_mut(tree) {
        Some(leaf) => {
            // At its own place in the row.
            let place = |id: &str| BOTTOM_PANELS.iter().position(|tab| tab_id(tab) == id);
            let after = |t: &String| place(t).is_some_and(|p| Some(p) > place(&id));
            let at = leaf.tabs.iter().position(after).unwrap_or(leaf.tabs.len());
            leaf.insert_active(at, id);
        }
        None => split_off_bottom(tree, DockNode::leaf(id)),
    }
}

/// Put `panel` along the bottom of the whole window.
fn split_off_bottom(tree: &mut DockNode, panel: DockNode) {
    split_off(tree, panel, |above, panel| {
        DockNode::split_v(ABOVE_BOTTOM, above, panel)
    });
}

/// Make the whole tree `split(tree, new)`, or just `new` when it is empty.
fn split_off(tree: &mut DockNode, new: DockNode, split: fn(DockNode, DockNode) -> DockNode) {
    let whole = std::mem::replace(tree, DockNode::tabs([]));
    *tree = if whole.is_disposable_leaf() {
        new
    } else {
        split(whole, new)
    };
}

/// Every document tab in the live tree: the strip's own first (in strip
/// order), then strays docked elsewhere, in traversal order.
pub fn document_tabs(tree: &DockNode) -> Vec<String> {
    let mut leaves = Vec::new();
    collect_leaves(tree, &mut leaves);
    let strip = strip_leaf_index(&leaves);
    fn docs_of(leaf: &Leaf) -> Vec<String> {
        leaf.tabs
            .iter()
            .filter(|t| is_document_id(t))
            .cloned()
            .collect()
    }
    let mut out: Vec<String> = strip.map(|i| docs_of(leaves[i])).unwrap_or_default();
    for (i, leaf) in leaves.iter().enumerate() {
        if Some(i) != strip {
            out.extend(docs_of(leaf));
        }
    }
    out
}

/// Append `id` to the document strip, making it the strip's front tab.
fn push_document(tree: &mut DockNode, id: String) {
    // One without tabs is where a carried document came from: it goes back
    // there, not to a document docked beside it.
    if tree.strip_leaf().is_none() {
        settle_strip(tree);
    }
    if let Some(leaf) = tree.strip_leaf_mut() {
        leaf.push_active(id);
    }
}

/// Add a side panel in front of the leaf with the fewest tabs, never one with
/// documents; when there is no other, it gets the right side of the window.
fn push_panel(tree: &mut DockNode, id: String) {
    let mut leaves = Vec::new();
    collect_leaves(tree, &mut leaves);
    let free = |leaf: &Leaf| !leaf.strip && !leaf.tabs.iter().any(|t| is_document_id(t));
    let free = leaves.iter().enumerate().filter(|(_, leaf)| free(leaf));
    let smallest = free.min_by_key(|(_, leaf)| leaf.tabs.len()).map(|(i, _)| i);
    match smallest.and_then(|mut i| leaf_mut(tree, &mut i)) {
        Some(leaf) => leaf.push_active(id),
        None => split_off(tree, DockNode::leaf(id), |documents, panel| {
            DockNode::split_h(1.0 - RIGHT_PANEL, documents, panel)
        }),
    }
}

/// Reduce the live tree to its stored form: the marker replaces the strip
/// and every document tab is removed (empty leaves collapse). Returns the
/// document tabs in [`document_tabs`] order.
fn detach_documents(tree: &mut DockNode) -> Vec<String> {
    settle_strip(tree);
    let docs = document_tabs(tree);
    if let Some(leaf) = tree.strip_leaf_mut() {
        leaf.tabs.push(DOCUMENTS_TAB.to_string());
    }
    for doc in &docs {
        tree.close_tab(doc);
    }
    docs
}

/// Put `docs` where the marker sits, `focus` (else the first) in front.
/// Returns false — tree untouched — if there is no marker.
fn attach_documents(tree: &mut DockNode, docs: &[String], focus: Option<&str>) -> bool {
    let Some(leaf) = tab_leaf_mut(tree, DOCUMENTS_TAB) else {
        return false;
    };
    let at = leaf
        .tabs
        .iter()
        .position(|t| t == DOCUMENTS_TAB)
        .unwrap_or(0);
    leaf.tabs.splice(at..at + 1, docs.iter().cloned());
    let focus_at = focus
        .and_then(|f| docs.iter().position(|d| d == f))
        .unwrap_or(0);
    leaf.active = at + focus_at;
    leaf.strip = true;
    true
}

/// The largest part of the tree with the strip in it and no side panel: the strip alone, or
/// the documents that are side by side.
fn documents_node(node: &DockNode) -> Option<&DockNode> {
    let mut leaves = Vec::new();
    collect_leaves(node, &mut leaves);
    strip_leaf_index(&leaves)?;
    let has_panel = |leaf: &&Leaf| leaf.tabs.iter().any(|tab| !is_document_id(tab));
    match node {
        DockNode::Split(split) if leaves.iter().any(has_panel) => {
            documents_node(&split.first).or_else(|| documents_node(&split.second))
        }
        _ => Some(node),
    }
}

/// Put `documents`, a part of another tree, in the place of the strip, which has all of them.
/// Those that are in no part of it stay in the strip. `focus` comes to the front.
fn put_side_by_side(tree: &mut DockNode, mut documents: DockNode, focus: &str) {
    let Some(strip) = tree.strip_leaf_mut() else {
        return;
    };
    let others = strip.tabs.iter().filter(|tab| !documents.contains_tab(tab));
    let others: Vec<_> = others.cloned().collect();
    if let Some(leaf) = documents.strip_leaf_mut() {
        leaf.tabs.extend(others);
    }
    fn replace(node: &mut DockNode, documents: DockNode) -> Option<DockNode> {
        match node {
            DockNode::Leaf(leaf) if leaf.strip => {
                *node = documents;
                None
            }
            DockNode::Leaf(_) => Some(documents),
            DockNode::Split(split) => {
                let left = replace(&mut split.first, documents)?;
                replace(&mut split.second, left)
            }
        }
    }
    replace(tree, documents);
    tree.activate_tab(focus);
}

/// The leaf containing `tab`.
fn tab_leaf_mut<'a>(node: &'a mut DockNode, tab: &str) -> Option<&'a mut Leaf> {
    match node {
        DockNode::Leaf(leaf) => leaf.tabs.iter().any(|t| t == tab).then_some(leaf),
        DockNode::Split(s) => {
            tab_leaf_mut(&mut s.first, tab).or_else(|| tab_leaf_mut(&mut s.second, tab))
        }
    }
}

/// Display titles for every tab in the tree; viewport tabs show their scene
/// name. `extra` covers a tab currently torn off the tree (ghost drag) so its
/// card still shows the display title. `editor_dirty` carries the tab ids of
/// per-file editors (mesh, graph, …) with unsaved changes — their dirty dot is
/// driven from the host's editor state rather than the scene registry. The
/// second return value is the set of dirty tabs, shown as a warning dot in the
/// tab strip.
/// Everything [`tab_titles`] needs besides the tree itself.
pub struct TabTitlesCtx<'a> {
    pub active_id: SceneId,
    pub active_name: &'a str,
    pub active_dirty: bool,
    pub dormant: &'a [DormantScene],
    /// A tab currently torn off the tree (ghost drag), so its card still
    /// shows a display title.
    pub extra: Option<&'a str>,
    /// Tab ids of per-file editors (mesh, graph, …) with unsaved changes.
    pub editor_dirty: &'a std::collections::HashSet<String>,
    /// Plugin panel *tab id* -> registered title. An id missing from this map
    /// is a panel no plugin registered this session; its tab keeps the id as
    /// its label, so the placeholder body has something to name.
    pub plugin_titles: &'a HashMap<String, String>,
}

pub fn tab_titles(
    tree: &DockNode,
    ctx: TabTitlesCtx<'_>,
) -> (HashMap<String, String>, std::collections::HashSet<String>) {
    let TabTitlesCtx {
        active_id,
        active_name,
        active_dirty,
        dormant,
        extra,
        editor_dirty,
        plugin_titles,
    } = ctx;
    let mut ids = Vec::new();
    tree.collect_tabs(&mut ids);
    if let Some(extra) = extra {
        ids.push(extra.to_string());
    }
    let mut dirty_set = std::collections::HashSet::new();
    let titles = ids
        .into_iter()
        .map(|id| {
            let title = match parse_tab(&id) {
                Some(EditorTab::Viewport(vid)) => {
                    let (name, dirty) = if vid == active_id {
                        (active_name, active_dirty)
                    } else {
                        dormant
                            .iter()
                            .find(|d| d.id == vid)
                            .map(|d| (d.display_name.as_str(), d.dirty))
                            .unwrap_or(("(missing)", false))
                    };
                    let name = if name.is_empty() {
                        "Untitled Scene"
                    } else {
                        name
                    };
                    if dirty {
                        dirty_set.insert(id.clone());
                    }
                    // The icon of the tab says that it is a prefab.
                    name.strip_suffix(".prefab").unwrap_or(name).to_string()
                }
                Some(EditorTab::Plugin(_)) => plugin_titles
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| id.clone()),
                Some(tab) => {
                    // Per-file editor tabs (mesh, graph) get their dirty dot
                    // from the host's editor state, keyed by tab id.
                    if editor_dirty.contains(&id) {
                        dirty_set.insert(id.clone());
                    }
                    tab.title_string()
                }
                None => id.clone(),
            };
            (id, title)
        })
        .collect();
    (titles, dirty_set)
}

/// The icon of each document tab, by the kind of its document: the name beside
/// it is the bare name of the file. `prefabs` are the scene tabs that show a
/// prefab. `extra` is a tab that is carried. Side panels have none.
pub fn tab_icons(
    tree: &DockNode,
    extra: Option<&str>,
    prefabs: &[String],
    icons: &HashMap<String, TextureId>,
) -> HashMap<String, TextureId> {
    let mut ids = Vec::new();
    tree.collect_tabs(&mut ids);
    ids.extend(extra.map(str::to_string));
    let icon_of = |id: &String| {
        let stem = match parse_tab(id)? {
            EditorTab::Viewport(_) if prefabs.contains(id) => "prefab",
            EditorTab::Viewport(_) => "scene",
            EditorTab::MeshEditor(_) => "mesh",
            EditorTab::GraphEditor(key) if key.ends_with(".animgraph") => "anim-graph",
            EditorTab::GraphEditor(_) => "graph",
            EditorTab::CurveEditor(_) => "curve",
            EditorTab::BlendSpace(_) => "blend-space",
            EditorTab::Table(_) => "table",
            EditorTab::Asset(AssetDocKind::Material, key) if key.ends_with(".matinst") => {
                "material-instance"
            }
            EditorTab::Asset(AssetDocKind::Material, _) => "material",
            EditorTab::Asset(AssetDocKind::Texture, _) => "texture",
            EditorTab::Asset(AssetDocKind::Sound, _) => "audio",
            EditorTab::Asset(AssetDocKind::Clip, _) => "animation",
            tab if is_document(&tab) => "file",
            _ => return None,
        };
        icons.get(stem).copied()
    };
    let with_icon = |id: String| Some((icon_of(&id)?, id));
    let found = ids.into_iter().filter_map(with_icon);
    found.map(|(icon, id)| (id, icon)).collect()
}

/// This frame's [`ExternalDrag`] for an in-window ghost re-drag (a tab that
/// was torn off the dock and follows the cursor until dropped).
pub fn ghost_drag(ui: &Ui, tab_id: &str) -> ExternalDrag {
    let input = &ui.ctx().input;
    ExternalDrag {
        tab_id: tab_id.to_string(),
        pointer: input.pointer_pos.unwrap_or(Pos2::new(-10_000.0, -10_000.0)),
        grab: Vec2::new(60.0, 14.0),
        released: input.pointer_released,
        force: false,
        ghost: true,
    }
}

/// "+" new-scene button drawn after the last tab of `slot`'s bar. Returns
/// true on click.
pub fn new_tab_button(ui: &mut Ui, slot: &TabBarSlot) -> bool {
    // A plain glyph, no button chrome (mockup); hover gets a quiet fill.
    let s = 26.0_f32.min(slot.bar_rect.height() - 4.0);
    let rect = Rect::from_min_size(
        Pos2::new(slot.end_x + 4.0, slot.bar_rect.center().y - s * 0.5),
        Vec2::splat(s),
    );
    let resp = ui.named(DOCK_SCOPE, |ui| {
        ui.name_next("new tab");
        ui.interact(Id::ROOT.with("dock_new_tab"), rect)
    });
    let style = ui.style();
    if resp.hovered {
        ui.painter()
            .rect_filled(rect, style.rounding.small, style.palette.hover);
    }
    let color = if resp.hovered {
        style.palette.text
    } else {
        style.palette.text_secondary
    };
    if resp.hovered {
        crusty_gui::widgets::show_tooltip_for(ui, rect, "New scene");
    }
    let font = 16.0;
    let tw = ui.painter().measure_text("+", font, None);
    ui.painter().text(
        Pos2::new(
            rect.center().x - tw.x * 0.5,
            rect.center().y - font * 1.25 * 0.5,
        ),
        "+",
        font,
        color,
        None,
    );
    resp.clicked
}

/// Button at the right end of `slot`'s tab bar — hides the leaf's tab strip
/// (restored via the corner triangle). A chevron, since the eye means an
/// entity is visible, in the Hierarchy. Returns true on click.
pub fn hide_tabs_button(ui: &mut Ui, slot: &TabBarSlot) -> bool {
    let bar = slot.bar_rect;
    let size = Vec2::new(26.0, 24.0);
    let rect = Rect::from_min_size(
        Pos2::new(bar.max.x - 4.0 - size.x, bar.center().y - size.y * 0.5),
        size,
    );
    // Don't draw over the tabs when the strip is packed, and there is nothing
    // to hide in a strip without tabs.
    let Some(anchor) = slot.anchor.as_deref() else {
        return false;
    };
    if rect.min.x < slot.end_x + 4.0 {
        return false;
    }
    // One per leaf, told apart by the leaf's first tab.
    let resp = ui.named(DOCK_SCOPE, |ui| {
        ui.named("hide tabs", |ui| {
            ui.name_next(anchor);
            ui.interact(Id::ROOT.with(("dock_hide_tabs", anchor)), rect)
        })
    });
    let style = ui.style();
    if resp.hovered {
        ui.painter()
            .rect_filled(rect, style.rounding.small, style.palette.hover);
    }
    let tint = if resp.hovered {
        style.palette.text
    } else {
        style.palette.text_secondary
    };
    // Stroked like a section's: a filled triangle opens a list.
    paint_chevron(
        ui.painter().paint_mut(),
        rect.center(),
        4.0,
        1.5,
        ChevronDirection::Up,
        tint,
    );
    if resp.hovered {
        let tip = "Hide Tabs\nThe corner at the top left brings them back.";
        crusty_gui::widgets::show_tooltip_for(ui, rect, tip);
    }
    resp.clicked
}

/// The button at the right end of the bottom panel's tab bar that hides the
/// panel, where another leaf has [`hide_tabs_button`]: an arrow down, the way
/// the panel goes. Returns true on click.
pub fn hide_panel_button(ui: &mut Ui, slot: &TabBarSlot, chord: Option<&str>) -> bool {
    let style = ui.style();
    let bar = slot.bar_rect;
    let size = Vec2::new(26.0, 24.0);
    let rect = Rect::from_min_size(
        Pos2::new(bar.max.x - 4.0 - size.x, bar.center().y - size.y * 0.5),
        size,
    );
    // Don't draw over the tabs when the strip is packed.
    if rect.min.x < slot.end_x + 4.0 {
        return false;
    }
    let id = Id::ROOT.with("dock_hide_bottom_panel");
    let resp = ui.named(DOCK_SCOPE, |ui| {
        ui.name_next("hide bottom panel");
        let resp = ui.interact(id, rect);
        ui.record(id, WidgetKind::Button, "Hide panel", rect);
        resp
    });
    if resp.hovered {
        ui.painter()
            .rect_filled(rect, style.rounding.small, style.palette.hover);
        let key = chord.map(|key| format!("  {key}")).unwrap_or_default();
        let tip = format!("Hide Panel{key}\nThe status bar brings it back.");
        crusty_gui::widgets::show_tooltip_for(ui, rect, &tip);
    }
    let tint = match resp.hovered {
        true => style.palette.text,
        false => style.palette.text_secondary,
    };
    paint_chevron(
        ui.painter().paint_mut(),
        rect.center(),
        4.0,
        1.5,
        ChevronDirection::Down,
        tint,
    );
    resp.clicked
}

/// Ordered tabs of the leaf containing `tab`, and `tab`'s index in it.
pub fn leaf_tabs(tree: &DockNode, tab: &str) -> Option<(Vec<String>, usize)> {
    match tree {
        DockNode::Leaf(leaf) => leaf
            .tabs
            .iter()
            .position(|t| t == tab)
            .map(|i| (leaf.tabs.clone(), i)),
        DockNode::Split(s) => leaf_tabs(&s.first, tab).or_else(|| leaf_tabs(&s.second, tab)),
    }
}

/// Actions committed from the tab context menu; the host applies them.
#[derive(Default)]
pub struct TabMenuActions {
    /// Hide the strip of the leaf containing this tab.
    pub hide_tabs: Option<String>,
    /// Tabs to close (each goes through the host's close/veto path).
    pub close: Vec<String>,
}

/// Right-click tab menu: the name of its tab, the close family, then Hide Tabs. `open` is this
/// frame's dock report; `target` persists the subject tab across frames.
pub fn tab_context_menu(
    ui: &mut Ui,
    open: Option<(String, Pos2)>,
    target: &mut Option<String>,
    tree: &DockNode,
    titles: &HashMap<String, String>,
) -> TabMenuActions {
    if let Some((tab, _)) = &open {
        *target = Some(tab.clone());
    }
    let mut act = TabMenuActions::default();
    let Some(tab) = target.clone() else {
        return act;
    };
    let (tabs, idx) = leaf_tabs(tree, &tab).unwrap_or((vec![tab.clone()], 0));
    let open_at = open.map(|(_, p)| p);
    // The menu belongs to its tab: `dock/tabs/console/context/Close`.
    let scope = tab.clone();
    let title = titles.get(&tab).unwrap_or(&tab);
    let is_open = ui.named_in(&tab_scope(&scope), |ui| {
        crusty_gui::widgets::context_menu_at(ui, "dock_tab_ctx", open_at, |ui| {
            // The tab can be one that is not in front: the menu says which one it closes.
            ui.name_next("Close");
            if ui.menu_item(format!("Close {title}")) {
                act.close.push(tab.clone());
            }
            let none_left = (idx == 0).then_some("No tabs to the left");
            let none_right = (idx + 1 >= tabs.len()).then_some("No tabs to the right");
            let alone = (tabs.len() <= 1).then_some("It is the only tab here");
            if ui.menu_item_blocked("Close Tabs to the Left", None, none_left) {
                act.close.extend(tabs[..idx].iter().cloned());
            }
            if ui.menu_item_blocked("Close Tabs to the Right", None, none_right) {
                act.close.extend(tabs[idx + 1..].iter().cloned());
            }
            if ui.menu_item_blocked("Close Other Tabs", None, alone) {
                act.close
                    .extend(tabs.iter().filter(|t| **t != tab).cloned());
            }
            ui.separator();
            if ui.menu_item("Hide Tabs") {
                act.hide_tabs = Some(tab.clone());
            }
        })
    });
    if !is_open {
        *target = None;
    }
    act
}

/// Every tab living in a leaf whose strip is hidden — panels use this to
/// make room for the corner triangle.
pub fn hidden_tabs(tree: &DockNode) -> std::collections::HashSet<String> {
    fn walk(node: &DockNode, out: &mut std::collections::HashSet<String>) {
        match node {
            DockNode::Leaf(leaf) => {
                if leaf.tabs_hidden {
                    out.extend(leaf.tabs.iter().cloned());
                }
            }
            DockNode::Split(s) => {
                walk(&s.first, out);
                walk(&s.second, out);
            }
        }
    }
    let mut out = std::collections::HashSet::new();
    walk(tree, &mut out);
    out
}

/// Dim placeholder body for tabs whose panel isn't ported yet.
pub fn placeholder_panel(ui: &mut Ui, text: &str) {
    let dim = ui.style().palette.text_secondary;
    Label::new(text).color(dim).show(ui);
}

/// Draws a canvas over all of its panel, `rect`: the room that a dock leaves around the
/// content of a tab looks like a second frame around it.
pub fn to_the_edges(ui: &mut Ui, rect: Rect, draw: impl FnOnce(&mut Ui)) {
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: ui.style().spacing.item,
    };
    let id = ui.alloc_id("to the edges");
    ui.run_at(rect, Direction::TopDown, id, options, draw);
}

/// Placeholder for a per-file editor tab whose document could not be loaded.
///
/// Names the asset and, when known, why: a tab that says only "not loaded"
/// leaves the user with nothing to act on, and these tabs survive a restart,
/// so the explanation has to live in the tab itself.
pub fn missing_document_panel(ui: &mut Ui, what: &str, key: &str, reason: Option<&str>) {
    let style = ui.style();
    Label::new(format!("{what} not loaded"))
        .color(style.palette.text_secondary)
        .show(ui);
    ui.add_space(style.spacing.item);
    Label::new(key).color(style.palette.text_mono).show(ui);
    if let Some(reason) = reason {
        ui.add_space(style.spacing.item);
        Label::new(reason)
            .color(super::theme::Palette::invariant_status().error)
            .show(ui);
    }
}

/// Dock a tab that is not docked, such as one returning from a float window:
/// documents join the document strip and Assets, Console and Profiler the
/// bottom panel; other panels go into the smallest leaf of side panels. The
/// focus is [`CrustyDockLayout::redock`]'s, the only way in from outside.
fn redock_tab(tree: &mut DockNode, tab: impl Into<crusty_gui::dock::TabId>) {
    let tab = tab.into();
    if tree.contains_tab(&tab) {
        return;
    }
    if is_document_id(&tab) {
        push_document(tree, tab);
    } else if is_bottom_id(&tab) {
        push_bottom(tree, tab);
    } else {
        push_panel(tree, tab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ron_of(tree: &DockNode) -> String {
        ron::to_string(tree).unwrap()
    }

    /// Scene layout with the viewport strip holding `viewport:0` + a graph.
    fn scene_with_graph() -> CrustyDockLayout {
        let mut layout = CrustyDockLayout::new();
        layout.open_tab(EditorTab::GraphEditor("graphs/a.animgraph".into()));
        layout
    }

    #[test]
    fn keys_go_to_the_panel_clicked_last() {
        const GRAPH: &str = "graph:graphs/a.animgraph";
        const SCENE: &str = "viewport:0";
        let graph = || KeyOwner::Document(GRAPH.to_string());
        for (tab, document, owner) in [
            (None, None, KeyOwner::Scene),
            (None, Some(SCENE), KeyOwner::Scene),
            (None, Some(GRAPH), graph()),
            (Some(SCENE), Some(SCENE), KeyOwner::Scene),
            (Some(GRAPH), Some(GRAPH), graph()),
            (Some("assets"), Some(SCENE), KeyOwner::Assets),
            (Some("assets"), Some(GRAPH), KeyOwner::Assets),
            (Some("hierarchy"), Some(GRAPH), KeyOwner::Scene),
            (Some("inspector"), Some(GRAPH), KeyOwner::Scene),
            (Some("graph_details"), Some(GRAPH), graph()),
            (Some("graph_details"), Some(SCENE), KeyOwner::Scene),
        ] {
            assert_eq!(key_owner(tab, document), owner, "{tab:?} on {document:?}");
        }
    }

    #[test]
    fn every_default_tree_has_one_marker() {
        for p in [
            LayoutProfile::Scene,
            LayoutProfile::AnimGraph,
            LayoutProfile::ScriptGraph,
            LayoutProfile::BlendSpace,
            LayoutProfile::Curve,
            LayoutProfile::Mesh,
        ] {
            let mut ids = Vec::new();
            default_tree(p, 0.0).collect_tabs(&mut ids);
            assert_eq!(
                ids.iter().filter(|t| *t == DOCUMENTS_TAB).count(),
                1,
                "{p:?}"
            );
        }
    }

    /// The spec's default trees (doc-layouts ticket 04): shape, order and
    /// split ratios. Change deliberately — a stored profile never re-reads
    /// these; a profile without a stored tree (fresh file, first activation
    /// after a v1 migration, Reset) does.
    #[test]
    fn graph_defaults_pin_the_spec_trees() {
        use crusty_gui::dock::SplitDirection::{self, Horizontal as H, Vertical as V};
        fn split(n: &DockNode, dir: SplitDirection, ratio: f32) -> (&DockNode, &DockNode) {
            let DockNode::Split(s) = n else {
                panic!("expected a split, got {n:?}")
            };
            assert_eq!(s.direction, dir);
            assert!(
                (s.ratio - ratio).abs() < 1e-6,
                "ratio {} != {ratio}",
                s.ratio
            );
            (&s.first, &s.second)
        }
        fn tabs(n: &DockNode) -> Vec<&str> {
            let DockNode::Leaf(l) = n else {
                panic!("expected a leaf, got {n:?}")
            };
            l.tabs.iter().map(String::as_str).collect()
        }
        let bottom = ["assets", "console"];

        // AnimGraph: Variables (18%) | docs over Assets/Console | Preview over Details (25%).
        let t = default_tree(LayoutProfile::AnimGraph, 0.0);
        let (vars, rest) = split(&t, H, 0.18);
        assert_eq!(tabs(vars), ["graph_variables"]);
        let (center, right) = split(rest, H, 0.70);
        let (docs, below) = split(center, V, 0.75);
        assert_eq!(tabs(docs), [DOCUMENTS_TAB]);
        assert_eq!(tabs(below), bottom);
        let (preview, details) = split(right, V, 0.5);
        assert_eq!(tabs(preview), ["anim_preview"]);
        assert_eq!(tabs(details), ["graph_details"]);

        // ScriptGraph: Variables (18%) | docs over Assets/Console | Details (20%).
        let t = default_tree(LayoutProfile::ScriptGraph, 0.0);
        let (vars, rest) = split(&t, H, 0.18);
        assert_eq!(tabs(vars), ["graph_variables"]);
        let (center, details) = split(rest, H, 0.75);
        let (docs, below) = split(center, V, 0.75);
        assert_eq!(tabs(docs), [DOCUMENTS_TAB]);
        assert_eq!(tabs(below), bottom);
        assert_eq!(tabs(details), ["graph_details"]);

        // Scene: Hierarchy (17%) | docs | Inspector (23%), over
        // Assets/Console/Profiler across the whole width.
        let t = default_tree(LayoutProfile::Scene, 0.0);
        let (above, below) = split(&t, V, 0.73);
        assert_eq!(tabs(below), ["assets", "console", "profiler"]);
        let (hier, rest) = split(above, H, 0.17);
        assert_eq!(tabs(hier), ["hierarchy"]);
        let (docs, inspector) = split(rest, H, 0.60 / 0.83);
        assert_eq!(tabs(docs), [DOCUMENTS_TAB]);
        assert_eq!(tabs(inspector), ["inspector"]);

        // Embedded-panel documents: docs over Assets/Console only.
        for p in [
            LayoutProfile::BlendSpace,
            LayoutProfile::Curve,
            LayoutProfile::Mesh,
        ] {
            let t = default_tree(p, 0.0);
            let (docs, below) = split(&t, V, 0.75);
            assert_eq!(tabs(docs), [DOCUMENTS_TAB]);
            assert_eq!(tabs(below), bottom);
        }
    }

    /// How wide the panel of `tab` is, or how much of the height it has.
    fn size_of(layout: &CrustyDockLayout, tab: &str, window: Vec2) -> Option<Vec2> {
        fn find(node: &DockNode, tab: &str, room: Vec2) -> Option<Vec2> {
            use crusty_gui::dock::{SplitDirection::Horizontal, SPLITTER_THICKNESS};
            let split = match node {
                DockNode::Leaf(leaf) => return leaf.tabs.iter().any(|t| t == tab).then_some(room),
                DockNode::Split(split) => split,
            };
            let half = SPLITTER_THICKNESS * 0.5;
            let across = split.direction == Horizontal;
            let whole = if across { room.x } else { room.y };
            let first = whole * split.ratio - half;
            let part = |size| match across {
                true => Vec2::new(size, room.y),
                false => Vec2::new(room.x, size),
            };
            find(&split.first, tab, part(first))
                .or_else(|| find(&split.second, tab, part(whole - first - 2.0 * half)))
        }
        find(&layout.tree, tab, window)
    }

    const DOCK_H: f32 = 806.0;

    /// The width of a panel and the height of the bottom one, in a window 900 px high.
    fn width_of(layout: &CrustyDockLayout, tab: &str) -> f32 {
        let size = size_of(layout, tab, Vec2::new(layout.room.window.x, DOCK_H));
        size.unwrap().x.round()
    }

    fn height_of(layout: &CrustyDockLayout, tab: &str) -> f32 {
        let size = size_of(layout, tab, Vec2::new(1600.0, layout.room.dock_h));
        size.unwrap().y.round()
    }

    fn fit(layout: &mut CrustyDockLayout, width: f32) {
        layout.fit(Vec2::new(width, 900.0), DOCK_H);
    }

    #[test]
    fn beside_a_document_the_bottom_panel_waits_in_the_status_bar() {
        let mut layout = CrustyDockLayout::new();
        assert!(layout.is_bottom_panel_showing());
        layout.choose_layout(DEBUG, None);
        assert!(layout.is_bottom_panel_showing());
        for (profile, tab) in [
            (LayoutProfile::Mesh, "mesh:a.mesh"),
            (LayoutProfile::AnimGraph, "graph:a.animgraph"),
            (LayoutProfile::ScriptGraph, "graph:a.graph"),
        ] {
            layout.open_id(tab.into());
            layout.swap_profile(profile, tab);
            assert!(!layout.is_bottom_panel_showing(), "{profile:?}");
            assert_eq!(layout.bottom_tabs(), ["assets", "console"]);
        }
        // Opened once it stays, also when one comes back to it.
        layout.toggle_bottom_panel();
        layout.swap_profile(LayoutProfile::Scene, "viewport:0");
        layout.swap_profile(LayoutProfile::ScriptGraph, "graph:a.graph");
        assert!(layout.is_bottom_panel_showing());
    }

    #[test]
    fn side_panels_are_as_wide_as_their_rows_in_a_window_of_common_size() {
        let mut layout = CrustyDockLayout::new();
        let sides = |layout: &CrustyDockLayout| {
            (width_of(layout, "hierarchy"), width_of(layout, "inspector"))
        };
        for width in [1280.0, 1600.0, 1200.0, 1700.0] {
            fit(&mut layout, width);
            assert_eq!(sides(&layout), (216.0, 352.0), "{width}");
        }
        for width in [1920.0, 1000.0] {
            fit(&mut layout, width);
            let (hierarchy, inspector) = sides(&layout);
            assert!((hierarchy / width - 0.17).abs() < 0.01, "{width}");
            assert!((inspector / width - 0.23).abs() < 0.01, "{width}");
        }
        // Another ready layout is made for the window at once, and again after a reset.
        fit(&mut layout, 1600.0);
        layout.open_id("graph:a.graph".into());
        layout.swap_profile(LayoutProfile::ScriptGraph, "graph:a.graph");
        assert_eq!(width_of(&layout, "graph_variables"), 216.0);
        assert_eq!(width_of(&layout, "graph_details"), 352.0);
        fit(&mut layout, 1280.0);
        layout.swap_profile(LayoutProfile::Scene, "viewport:0");
        assert_eq!(sides(&layout), (216.0, 352.0));
        layout.reset(None);
        assert_eq!(sides(&layout), (216.0, 352.0));
    }

    #[test]
    fn a_width_that_the_user_gave_stays() {
        let mut layout = CrustyDockLayout::new();
        fit(&mut layout, 1600.0);
        fn ratio(layout: &mut CrustyDockLayout) -> &mut f32 {
            let DockNode::Split(root) = &mut layout.tree else {
                panic!("the scene is over the bottom panel")
            };
            let DockNode::Split(sides) = &mut *root.first else {
                panic!("the Hierarchy is beside the rest")
            };
            &mut sides.ratio
        }
        *ratio(&mut layout) = 0.3;
        let text = ron::to_string(&layout).unwrap();
        let mut layout = CrustyDockLayout::from_ron(&text).unwrap();
        fit(&mut layout, 1280.0);
        assert_eq!(*ratio(&mut layout), 0.3);
    }

    /// A file from before says nothing of sizes. It looks as it did, in any window.
    #[test]
    fn an_older_file_keeps_its_sizes() {
        let mut old = CrustyDockLayout::new();
        old.open_tab(EditorTab::Profiler);
        let text = ron::to_string(&old).unwrap();
        let sizes = ",sizes:(made_for:Some(0.0),front:None,above:{})";
        assert!(text.contains(sizes), "{text}");
        let mut layout = CrustyDockLayout::from_ron(&text.replace(sizes, "")).unwrap();
        let before = ron_of(&layout.tree);
        for width in [1600.0, 1280.0] {
            fit(&mut layout, width);
            assert_eq!(ron_of(&layout.tree), before);
        }

        let tracked = include_str!("../../../../editor_layout_crusty.ron");
        let mut layout = CrustyDockLayout::from_ron(tracked).unwrap();
        let before = ron_of(&layout.tree);
        fit(&mut layout, 1600.0);
        assert_eq!(ron_of(&layout.tree), before);
    }

    #[test]
    fn each_bottom_panel_has_its_own_height() {
        let mut layout = CrustyDockLayout::new();
        fit(&mut layout, 1600.0);
        let lists = height_of(&layout, "assets");
        let show = |layout: &mut CrustyDockLayout, tab: EditorTab| {
            layout.open_tab(tab.clone());
            fit(layout, 1600.0);
            height_of(layout, &tab_id(&tab))
        };
        assert_eq!(show(&mut layout, EditorTab::Console), lists);
        assert_eq!(show(&mut layout, EditorTab::Profiler), 405.0);
        assert_eq!(show(&mut layout, EditorTab::AssetBrowser), lists);

        // What the user makes it is its own, also in another session.
        show(&mut layout, EditorTab::Profiler);
        let DockNode::Split(root) = &mut layout.tree else {
            panic!("the scene is over the bottom panel")
        };
        root.ratio = 0.4;
        fit(&mut layout, 1600.0);
        let made = height_of(&layout, "profiler");
        assert_eq!(show(&mut layout, EditorTab::Console), lists);
        let text = ron::to_string(&layout).unwrap();
        let mut layout = CrustyDockLayout::from_ron(&text).unwrap();
        fit(&mut layout, 1600.0);
        assert_eq!(height_of(&layout, "console"), lists);
        assert_eq!(show(&mut layout, EditorTab::Profiler), made);
    }

    #[test]
    fn the_profiler_leaves_room_in_a_low_window() {
        for (window_h, profiler) in [(720.0, 324.0), (640.0, 320.0), (560.0, 245.0)] {
            let mut layout = CrustyDockLayout::new();
            let size = Vec2::new(1280.0, window_h);
            layout.fit(size, window_h - 94.0);
            layout.open_tab(EditorTab::Profiler);
            layout.fit(size, window_h - 94.0);
            assert_eq!(height_of(&layout, "profiler"), profiler, "{window_h}");
        }
    }

    /// Beside the Console, as in the Debug layout, it has the height of its neighbour.
    #[test]
    fn a_bottom_panel_beside_another_has_no_height_of_its_own() {
        let mut layout = CrustyDockLayout::new();
        layout.choose_layout(DEBUG, None);
        fit(&mut layout, 1600.0);
        let before = height_of(&layout, "profiler");
        for tab in [EditorTab::AssetBrowser, EditorTab::Console] {
            layout.open_tab(tab);
            fit(&mut layout, 1600.0);
            assert_eq!(height_of(&layout, "profiler"), before);
        }
    }

    #[test]
    fn the_bottom_panel_hides_and_comes_back_as_it_was() {
        let mut layout = CrustyDockLayout::new();
        layout.open_tab(EditorTab::Console);
        let shown = ron_of(&layout.tree);

        layout.toggle_bottom_panel();
        assert!(!layout.is_tab_showing(&EditorTab::Console));
        assert!(layout.is_tab_open(&EditorTab::Console), "only hidden");
        assert!(layout.is_tab_showing(&EditorTab::Viewport(SceneId(0))));
        // Delete must not reach a panel nobody can see.
        assert_eq!(layout.state.focused_tab, None);

        // It is saved hidden, and a file from before has it showing.
        let text = ron::to_string(&layout).unwrap();
        let back = CrustyDockLayout::from_ron(&text).unwrap();
        assert!(!back.is_tab_showing(&EditorTab::Console));
        let older = text.replace(",collapsed:true", "");
        assert_ne!(older, text);
        let back = CrustyDockLayout::from_ron(&older).unwrap();
        assert!(back.is_tab_showing(&EditorTab::Console));

        layout.toggle_bottom_panel();
        assert_eq!(ron_of(&layout.tree), shown);
    }

    #[test]
    fn at_full_size_any_other_panel_brings_the_layout_back() {
        let mut layout = CrustyDockLayout::new();
        layout.state.focused_tab = Some("assets".to_string());
        layout.toggle_full_size(None);
        assert!(layout.is_full_size());
        assert_eq!(layout.focused_viewport_id(), Some(SceneId(0)));
        assert!(!layout.is_bottom_panel_showing());
        assert!(!layout.is_tab_showing(&EditorTab::Hierarchy));
        assert!(layout.is_tab_showing(&EditorTab::Viewport(SceneId(0))));

        layout.open_tab(EditorTab::Viewport(SceneId(1)));
        assert!(layout.is_full_size(), "a document joins the full one");
        layout.open_tab(EditorTab::Inspector);
        assert!(!layout.is_full_size());
        assert!(layout.is_tab_showing(&EditorTab::Hierarchy));

        layout.toggle_full_size(None);
        layout.toggle_bottom_panel();
        assert!(!layout.is_full_size());
        assert!(layout.is_bottom_panel_showing(), "it shows, not hides");
    }

    /// Of two documents side by side, the one that was asked for.
    #[test]
    fn full_size_goes_to_the_named_document() {
        let mut layout = CrustyDockLayout::new();
        layout.tree = DockNode::split_h(
            0.5,
            DockNode::leaf("viewport:0"),
            DockNode::tabs(["inspector".to_string(), "viewport:1".to_string()]),
        );
        layout.toggle_full_size(Some("viewport:1"));
        assert!(layout.is_tab_showing(&EditorTab::Viewport(SceneId(1))));
        assert!(!layout.is_tab_showing(&EditorTab::Viewport(SceneId(0))));
        assert_eq!(layout.focused_viewport_id(), Some(SceneId(1)));
    }

    #[test]
    fn a_layout_comes_back_with_its_panels_and_not_at_full_size() {
        let mut layout = CrustyDockLayout::new();
        layout.toggle_full_size(None);
        layout.choose_layout(DEBUG, None);
        assert!(!layout.is_full_size());
        layout.choose_layout(LEVEL, None);
        assert!(!layout.is_full_size());
    }

    /// The row of document tabs goes with the leaf it belongs to, and comes
    /// back with a document that comes back.
    #[test]
    fn the_tab_row_is_hidden_beside_a_document_with_full_size() {
        let mut layout = CrustyDockLayout::new();
        let beside = DockNode::leaf("viewport:1");
        layout.tree = DockNode::split_h(0.5, layout.tree, beside);
        layout.settle();
        layout.toggle_full_size(Some("viewport:0"));
        assert_eq!(layout.strip_height(), TAB_BAR_H);
        layout.toggle_full_size(None);
        layout.toggle_full_size(Some("viewport:1"));
        assert_eq!(layout.strip_height(), 0.0);
        layout.redock("viewport:2".into());
        assert!(!layout.is_full_size());
        assert_eq!(layout.strip_height(), TAB_BAR_H);
    }

    #[test]
    fn hiding_the_bottom_panel_leaves_the_focus_elsewhere_alone() {
        let mut layout = CrustyDockLayout::new();
        layout.state.focused_tab = Some("viewport:0".into());
        layout.toggle_bottom_panel();
        assert_eq!(layout.state.focused_tab.as_deref(), Some("viewport:0"));
    }

    #[test]
    fn a_panel_button_shows_the_panel_or_puts_it_away() {
        let mut layout = CrustyDockLayout::new();
        let showing =
            |layout: &CrustyDockLayout| BOTTOM_PANELS.map(|tab| layout.is_tab_showing(&tab));
        assert_eq!(showing(&layout), [true, false, false]);
        // Behind another tab: to the front.
        layout.toggle_panel(EditorTab::Console);
        assert_eq!(showing(&layout), [false, true, false]);
        // In front: the whole panel goes, and no tab closes.
        layout.toggle_panel(EditorTab::Console);
        assert_eq!(showing(&layout), [false; 3]);
        assert_eq!(layout.bottom_tabs(), ["assets", "console", "profiler"]);
        // Hidden: any of its buttons brings it back with that tab.
        layout.toggle_panel(EditorTab::Profiler);
        assert_eq!(showing(&layout), [false, false, true]);
        // A panel with a place of its own closes.
        layout.toggle_panel(EditorTab::Inspector);
        assert!(!layout.is_tab_open(&EditorTab::Inspector));
    }

    #[test]
    fn assets_opens_beside_the_console_and_never_over_the_hierarchy() {
        // The Scene layout before the bottom panel, as users have it saved.
        let mut layout = CrustyDockLayout::new();
        layout.tree = DockNode::split_h(
            0.20,
            DockNode::leaf("hierarchy"),
            DockNode::split_v(
                0.75,
                DockNode::leaf("viewport:0"),
                DockNode::tabs(["console".into(), "profiler".into()]),
            ),
        );
        layout.open_tab(EditorTab::AssetBrowser);
        assert_eq!(layout.bottom_tabs(), ["assets", "console", "profiler"]);

        // With none of them docked, the first one gets the full width.
        for tab in BOTTOM_PANELS {
            layout.remove_tab(&tab);
        }
        assert!(layout.bottom_tabs().is_empty());
        redock_tab(&mut layout.tree, "assets");
        let DockNode::Split(root) = &layout.tree else {
            panic!("expected a split, got {:?}", layout.tree)
        };
        assert_eq!(leaf_tabs(&root.second, "assets").unwrap().0, ["assets"]);

        // And the key brings all three back when all are closed.
        layout.remove_tab(&EditorTab::AssetBrowser);
        layout.toggle_bottom_panel();
        assert_eq!(layout.bottom_tabs(), ["assets", "console", "profiler"]);
        assert!(layout.is_tab_showing(&EditorTab::AssetBrowser));
    }

    /// A saved layout may have a Console among the scenes and a graph beside
    /// the Hierarchy. Each goes where its kind belongs, and what was in front
    /// of the scene's tabs stays there.
    #[test]
    fn documents_and_side_panels_are_taken_apart() {
        let mut layout = CrustyDockLayout::new();
        layout.tree = DockNode::split_h(
            0.3,
            DockNode::tabs(["hierarchy".into(), "graph:g.graph".into()]),
            DockNode::tabs(["console".into(), "viewport:0".into(), "viewport:1".into()]),
        );
        layout.tree.activate_tab("viewport:1");
        let mut focused = CrustyDockLayout::from_ron(&ron::to_string(&layout).unwrap()).unwrap();
        layout.settle();
        let strip = layout.tree.strip_leaf().unwrap();
        assert_eq!(strip.tabs, ["viewport:0", "viewport:1", "graph:g.graph"]);
        assert_eq!(layout.active_document().as_deref(), Some("viewport:1"));
        assert_eq!(layout.bottom_tabs(), ["console"]);
        assert_eq!(leaf_tabs(&layout.tree, "hierarchy").unwrap().0.len(), 1);
        let settled = ron_of(&layout.tree);
        layout.settle();
        assert_eq!(ron_of(&layout.tree), settled, "nothing left to do");

        // Reading a file does it too, and the focused one comes to the front.
        assert_eq!(ron_of(&focused.tree), settled);
        focused.tree = DockNode::split_h(
            0.3,
            DockNode::tabs(["hierarchy".into(), "graph:g.graph".into()]),
            DockNode::leaf("viewport:0"),
        );
        focused.state.focused_tab = Some("graph:g.graph".into());
        focused.settle();
        assert_eq!(focused.active_document().as_deref(), Some("graph:g.graph"));
        // As many documents in both: the Hierarchy keeps its place.
        let mut strip = Leaf::new(vec!["viewport:0".into(), "graph:g.graph".into()], 1);
        strip.strip = true;
        let hierarchy = DockNode::leaf("hierarchy");
        let expected = DockNode::split_h(0.3, hierarchy, DockNode::Leaf(strip));
        assert_eq!(ron_of(&focused.tree), ron_of(&expected));
    }

    /// The only scene is carried off its place and let go over nothing: it
    /// comes back to that place, not in front of the Hierarchy.
    #[test]
    fn the_strip_keeps_its_place_without_tabs() {
        let mut layout = CrustyDockLayout::new();
        layout.settle();
        let before = ron_of(&layout.tree);
        layout.tree.close_tab("viewport:0");
        layout.settle();
        assert!(layout.tree.strip_leaf().unwrap().tabs.is_empty());
        assert_eq!(layout.active_document(), None);
        redock_tab(&mut layout.tree, "viewport:0");
        assert_eq!(ron_of(&layout.tree), before);
    }

    /// With a document docked beside it, an empty strip would be a hole in
    /// the window.
    #[test]
    fn a_document_beside_an_empty_strip_becomes_the_strip() {
        let mut layout = CrustyDockLayout::new();
        let docs = tab_leaf_mut(&mut layout.tree, "viewport:0").unwrap();
        let mut strip = docs.clone();
        strip.strip = true;
        layout.tree = DockNode::split_h(
            0.5,
            DockNode::leaf("graph:g.graph"),
            DockNode::split_h(0.5, DockNode::Leaf(strip), DockNode::leaf("inspector")),
        );
        layout.settle();
        // A new document joins the strip, not the first leaf with one.
        layout.open_tab(EditorTab::CurveEditor("c.curve".into()));
        assert_eq!(
            layout.tree.strip_leaf().unwrap().tabs,
            ["viewport:0", "curve:c.curve"]
        );
        layout.tree.close_tab("curve:c.curve");
        layout.tree.close_tab("viewport:0");
        layout.settle();
        assert_eq!(layout.tree.strip_leaf().unwrap().tabs, ["graph:g.graph"]);
        let mut leaves = Vec::new();
        collect_leaves(&layout.tree, &mut leaves);
        assert_eq!(leaves.len(), 2, "the empty one is gone");
        assert_eq!(leaves.iter().filter(|leaf| leaf.strip).count(), 1);
    }

    /// Closed, the scene leaves the strip to the documents beside it. Carried
    /// off, it comes back to its own place.
    #[test]
    fn an_emptied_strip_waits_for_a_carried_scene_only() {
        let mut layout = CrustyDockLayout::new();
        let beside = DockNode::Leaf(Leaf::new(vec!["viewport:1".into(), "viewport:2".into()], 1));
        layout.tree = DockNode::split_h(0.5, layout.tree, beside);
        layout.settle();
        assert_eq!(layout.active_document().as_deref(), Some("viewport:0"));
        let before = ron_of(&layout.tree);
        layout.tree.close_tab("viewport:0");
        layout.redock("viewport:0".into());
        assert_eq!(ron_of(&layout.tree), before);
        layout.close_tab("viewport:0");
        assert_eq!(layout.active_document().as_deref(), Some("viewport:2"));
    }

    const DEBUG: LayoutName = LayoutName::Ready(ReadyLayout::Debug);
    const LEVEL: LayoutName = LayoutName::Ready(ReadyLayout::LevelDesign);

    /// Another layout keeps the documents, and each layout is found as it was
    /// left.
    #[test]
    fn a_layout_is_found_as_it_was_left() {
        let mut layout = scene_with_graph();
        assert_eq!(layout.current_layout(), LEVEL);
        layout.remove_tab(&EditorTab::Inspector);
        let left = ron_of(&layout.tree);

        layout.choose_layout(DEBUG, None);
        assert_eq!(layout.current_layout(), DEBUG);
        assert_eq!(document_tabs(&layout.tree).len(), 2);
        assert_eq!(
            layout.active_document().as_deref(),
            Some("graph:graphs/a.animgraph")
        );
        for tab in [EditorTab::Console, EditorTab::Profiler] {
            assert!(layout.is_tab_showing(&tab), "{tab:?}");
        }
        layout.remove_tab(&EditorTab::Hierarchy);

        layout.choose_layout(LEVEL, None);
        assert_eq!(ron_of(&layout.tree), left);
        layout.reset(None);
        assert!(layout.is_tab_open(&EditorTab::Inspector));
        layout.choose_layout(DEBUG, None);
        assert!(!layout.is_tab_open(&EditorTab::Hierarchy));
        layout.reset_all(None);
        assert_eq!(layout.current_layout(), LEVEL);
    }

    /// A kind of document keeps the layout chosen for it.
    #[test]
    fn a_layout_is_chosen_for_one_kind_of_document() {
        let mut layout = scene_with_graph();
        layout.choose_layout(DEBUG, None);
        layout.swap_profile(LayoutProfile::AnimGraph, "graph:graphs/a.animgraph");
        let animation = LayoutName::Ready(ReadyLayout::Animation);
        assert_eq!(layout.current_layout(), animation);
        layout.swap_profile(LayoutProfile::Scene, "viewport:0");
        assert_eq!(layout.current_layout(), DEBUG);
        assert!(layout.is_tab_open(&EditorTab::Profiler));
    }

    /// A name is free unless, in any case, a layout has it. The one of the
    /// user's own is given back as it is spelled.
    #[test]
    fn a_name_clashes_whatever_its_case() {
        let mut layout = scene_with_graph();
        assert_eq!(layout.name_clash("  "), Some(NameClash::Empty));
        let debug = Some(NameClash::Ready(ReadyLayout::Debug));
        assert_eq!(layout.name_clash(" DEBUG "), debug);
        assert_eq!(layout.name_clash("Mine"), None);
        layout.save_layout_as("Mine").unwrap();
        let mine = Some(NameClash::Own("Mine".into()));
        assert_eq!(layout.name_clash("mine"), mine);
        // Saved under it again, it is the same layout; a taken one is refused.
        layout.save_layout_as(" mine ").unwrap();
        assert_eq!(
            layout.save_layout_as("debug"),
            Err(NameClash::Ready(ReadyLayout::Debug))
        );
        layout.save_layout_as("Моето").unwrap();
        let own = Some(NameClash::Own("Моето".into()));
        assert_eq!(layout.name_clash("МОЕТО"), own);
        assert_eq!(layout.own_layouts().collect::<Vec<_>>(), ["Mine", "Моето"]);
    }

    /// The user's own layouts are in the file, without the documents that
    /// were open, and reset to what was saved.
    #[test]
    fn an_own_layout_is_kept_without_its_documents() {
        let mine = LayoutName::Own("Mine".into());
        let mut layout = scene_with_graph();
        layout.remove_tab(&EditorTab::Inspector);
        layout.save_layout_as("Mine").unwrap();
        assert_eq!(layout.current_layout(), mine);

        let mut layout = CrustyDockLayout::from_ron(&ron::to_string(&layout).unwrap()).unwrap();
        assert_eq!(layout.current_layout(), mine);
        assert!(document_tabs(&layout.own["Mine"]).is_empty());
        layout.remove_tab(&EditorTab::Hierarchy);
        layout.reset(None);
        assert!(layout.is_tab_open(&EditorTab::Hierarchy));
        assert!(!layout.is_tab_open(&EditorTab::Inspector));

        // The layout it was made from is as it was left, too.
        layout.choose_layout(LEVEL, None);
        assert!(!layout.is_tab_open(&EditorTab::Inspector));
        layout.reset(None);
        assert!(layout.is_tab_open(&EditorTab::Inspector));
    }

    /// After a click in a side panel the document the user was in stays in
    /// front, also when it was docked beside the strip.
    #[test]
    fn the_last_document_stays_in_front_of_another_layout() {
        let graph = "graph:graphs/a.animgraph";
        type Change = fn(&mut CrustyDockLayout, Option<&str>);
        let changes: [Change; 4] = [
            |layout, document| layout.choose_layout(DEBUG, document),
            |layout, document| layout.reset(document),
            |layout, document| layout.reset_all(document),
            |layout, document| {
                layout.save_layout_as("Mine").unwrap();
                layout.delete_layout("Mine", document);
            },
        ];
        for change in changes {
            let mut layout = CrustyDockLayout::new();
            let beside = DockNode::leaf(graph);
            layout.tree = DockNode::split_h(0.5, layout.tree, beside);
            layout.settle();
            assert_eq!(layout.active_document().as_deref(), Some("viewport:0"));
            layout.state.focused_tab = Some("assets".into());
            change(&mut layout, Some(graph));
            assert_eq!(layout.active_document().as_deref(), Some(graph));
            assert_eq!(layout.state.focused_tab.as_deref(), Some(graph));
        }
    }

    /// Ready-made and own layouts on the shelf survive the file, and so does a
    /// file from before there were any.
    #[test]
    fn shelved_layouts_are_in_the_file() {
        let mut layout = scene_with_graph();
        layout.save_layout_as("Mine").unwrap();
        layout.remove_tab(&EditorTab::Hierarchy);
        layout.choose_layout(DEBUG, None);
        layout.remove_tab(&EditorTab::Inspector);
        layout.choose_layout(LEVEL, None);
        let text = ron::ser::to_string_pretty(&layout, Default::default()).unwrap();
        let mut layout = CrustyDockLayout::from_ron(&text).unwrap();
        layout.choose_layout(DEBUG, None);
        assert!(!layout.is_tab_open(&EditorTab::Inspector));
        layout.choose_layout(LayoutName::Own("Mine".into()), None);
        assert!(!layout.is_tab_open(&EditorTab::Hierarchy));

        let text = ron::to_string(&CrustyDockLayout::new()).unwrap();
        let old = text.replace(",chosen:{},own:{},shelved:{}", "");
        assert_ne!(old, text);
        let mut layout = CrustyDockLayout::from_ron(&old).unwrap();
        assert_eq!(layout.current_layout(), LEVEL);
        layout.choose_layout(DEBUG, None);
        assert!(layout.is_tab_open(&EditorTab::Profiler));
    }

    /// A stored tree that was edited by hand: documents and a second marker.
    #[test]
    fn a_stored_layout_brings_no_documents() {
        let mut layout = scene_with_graph();
        let docs = document_tabs(&layout.tree);
        let stored = DockNode::split_h(
            0.5,
            DockNode::tabs([DOCUMENTS_TAB, "viewport:0"].map(String::from)),
            DockNode::split_h(
                0.5,
                DockNode::leaf(DOCUMENTS_TAB),
                DockNode::leaf("console"),
            ),
        );
        layout.own.insert("Mine".into(), stored);
        layout.choose_layout(LayoutName::Own("Mine".into()), None);
        layout.settle();
        assert_eq!(document_tabs(&layout.tree), docs);
        assert!(!layout.tree.contains_tab(DOCUMENTS_TAB));
        assert!(layout.is_tab_open(&EditorTab::Console));
    }

    /// The Console and the Profiler are in view, and hiding the bottom panel
    /// leaves the Profiler: it is not the leaf with the most bottom panels.
    #[test]
    fn the_profiler_stays_when_the_debug_layout_hides_its_bottom_panel() {
        let mut layout = CrustyDockLayout::new();
        layout.choose_layout(DEBUG, None);
        layout.toggle_bottom_panel();
        assert!(!layout.is_tab_showing(&EditorTab::Console));
        assert!(layout.is_tab_showing(&EditorTab::Profiler));
        layout.toggle_bottom_panel();
        assert!(layout.is_tab_showing(&EditorTab::Console));
    }

    /// Where a layout that is replaced or deleted was chosen for another kind
    /// of document, that kind gets the new one, or its default as it was left.
    #[test]
    fn other_kinds_of_document_follow_a_replaced_or_deleted_layout() {
        let graph = "graph:graphs/a.animgraph";
        let mut layout = scene_with_graph();
        layout.save_layout_as("Mine").unwrap();
        layout.swap_profile(LayoutProfile::AnimGraph, graph);
        layout.remove_tab(&EditorTab::AnimPreview);
        layout.choose_layout(LayoutName::Own("Mine".into()), None);
        layout.swap_profile(LayoutProfile::Scene, "viewport:0");
        layout.remove_tab(&EditorTab::Hierarchy);
        layout.save_layout_as("Mine").unwrap();
        layout.swap_profile(LayoutProfile::AnimGraph, graph);
        assert!(!layout.is_tab_open(&EditorTab::Hierarchy));

        layout.swap_profile(LayoutProfile::Scene, "viewport:0");
        layout.delete_layout("Mine", None);
        layout.swap_profile(LayoutProfile::AnimGraph, graph);
        assert!(layout.is_tab_open(&EditorTab::GraphVariables));
        assert!(!layout.is_tab_open(&EditorTab::AnimPreview));
    }

    /// Wherever the deleted layout was chosen, the default one is back.
    #[test]
    fn a_deleted_layout_is_gone_from_every_kind_of_document() {
        let mut layout = scene_with_graph();
        layout.save_layout_as("Mine").unwrap();
        layout.swap_profile(LayoutProfile::AnimGraph, "graph:graphs/a.animgraph");
        layout.choose_layout(LayoutName::Own("Mine".into()), None);
        assert!(layout.is_tab_open(&EditorTab::Hierarchy));
        layout.delete_layout("Mine", None);
        assert!(layout.own.is_empty());
        assert!(layout.is_tab_open(&EditorTab::AnimPreview));
        layout.swap_profile(LayoutProfile::Scene, "viewport:0");
        assert_eq!(layout.current_layout(), LEVEL);
        assert!(!ron::to_string(&layout).unwrap().contains("Mine"));
    }

    /// Several bottom tabs among the documents leave them together.
    #[test]
    fn a_bottom_panel_docked_with_the_scene_is_taken_out_whole() {
        let mut layout = CrustyDockLayout::new();
        let tabs = ["viewport:0", "assets", "console"].map(String::from);
        layout.tree = DockNode::tabs(tabs);
        layout.settle();
        assert_eq!(layout.tree.strip_leaf().unwrap().tabs, ["viewport:0"]);
        assert_eq!(layout.bottom_tabs(), ["assets", "console"]);
        layout.toggle_bottom_panel();
        assert!(layout.is_tab_showing(&EditorTab::Viewport(SceneId(0))));
    }

    /// What a hand-edited file may hold: two marks, and leaves with no tabs.
    #[test]
    fn there_is_one_strip_and_no_other_empty_leaf() {
        let leaf = |tabs: &[&str], strip| {
            let mut leaf = Leaf::new(tabs.iter().map(|t| t.to_string()).collect(), 0);
            leaf.strip = strip;
            DockNode::Leaf(leaf)
        };
        let mut layout = CrustyDockLayout::new();
        layout.tree = DockNode::split_h(
            0.5,
            DockNode::split_h(0.5, leaf(&[], true), leaf(&["viewport:0"], true)),
            DockNode::split_h(0.5, leaf(&["graph:g.graph"], true), leaf(&[], false)),
        );
        layout.settle();
        let mut leaves = Vec::new();
        collect_leaves(&layout.tree, &mut leaves);
        let found: Vec<_> = leaves.iter().map(|l| (l.tabs.len(), l.strip)).collect();
        assert_eq!(found, [(1, true), (1, false)]);

        layout.tree = DockNode::tabs([]);
        layout.settle();
        assert!(layout.tree.strip_leaf().unwrap().tabs.is_empty());

        // A mark on side panels, in a file edited by hand, does not move them.
        let tree = |panels, documents| {
            DockNode::split_h(
                0.3,
                leaf(&["hierarchy"], panels),
                leaf(&["viewport:0"], documents),
            )
        };
        layout.tree = tree(true, false);
        layout.settle();
        assert_eq!(ron_of(&layout.tree), ron_of(&tree(false, true)));
    }

    #[test]
    fn a_side_panel_never_opens_among_the_documents() {
        let mut layout = CrustyDockLayout::new();
        for tab in BOTTOM_PANELS {
            layout.remove_tab(&tab);
        }
        layout.remove_tab(&EditorTab::Hierarchy);
        layout.open_tab(EditorTab::Hierarchy);
        assert_eq!(
            leaf_tabs(&layout.tree, "hierarchy").unwrap().0,
            ["inspector", "hierarchy"]
        );
        layout.remove_tab(&EditorTab::Hierarchy);
        layout.remove_tab(&EditorTab::Inspector);
        // Only the scene is left.
        layout.open_tab(EditorTab::Inspector);
        assert_eq!(
            leaf_tabs(&layout.tree, "inspector").unwrap().0,
            ["inspector"]
        );
        assert_eq!(layout.tree.strip_leaf().unwrap().tabs, ["viewport:0"]);
    }

    #[test]
    fn a_tab_joins_only_its_own_kind() {
        for (carried, first_tab, joins) in [
            ("graph:g.graph", Some("viewport:0"), true),
            ("graph:g.graph", None, true),
            ("graph:g.graph", Some("inspector"), false),
            ("console", Some("inspector"), true),
            ("console", Some("viewport:0"), false),
            ("console", None, false),
        ] {
            assert_eq!(
                can_join(carried, first_tab),
                joins,
                "{carried} {first_tab:?}"
            );
        }
    }

    #[test]
    fn the_bottom_panel_shows_with_another_panel_in_front_too() {
        let mut layout = CrustyDockLayout::new();
        layout.tree = DockNode::tabs(["console".into(), "hierarchy".into()]);
        tab_leaf_mut(&mut layout.tree, "hierarchy").unwrap().active = 1;
        assert!(layout.is_bottom_panel_showing());
        layout.toggle_bottom_panel();
        assert!(!layout.is_bottom_panel_showing());
    }

    #[test]
    fn open_tab_puts_documents_in_the_strip() {
        let layout = scene_with_graph();
        let (tabs, _) = leaf_tabs(&layout.tree, "viewport:0").unwrap();
        assert_eq!(tabs, ["viewport:0", "graph:graphs/a.animgraph"]);
        assert_eq!(
            layout.active_document().as_deref(),
            Some("graph:graphs/a.animgraph")
        );
        assert_eq!(
            layout.state.focused_tab.as_deref(),
            Some("graph:graphs/a.animgraph")
        );
    }

    #[test]
    fn swap_round_trips_both_profiles_and_never_renders_the_marker() {
        let mut layout = scene_with_graph();
        let graph = "graph:graphs/a.animgraph";
        // Baseline with the viewport in front: the swap back focuses it.
        layout.tree.activate_tab("viewport:0");
        let scene_tree = ron_of(&layout.tree);

        layout.swap_profile(LayoutProfile::AnimGraph, graph);
        assert_eq!(layout.active, LayoutProfile::AnimGraph);
        assert!(!layout.tree.contains_tab(DOCUMENTS_TAB));
        assert!(layout.profiles[&LayoutProfile::Scene]
            .tree
            .contains_tab(DOCUMENTS_TAB));
        assert!(!layout.profiles.contains_key(&LayoutProfile::AnimGraph));
        assert!(layout.tree.contains_tab("graph_variables"));
        assert!(layout.tree.contains_tab("anim_preview"));
        assert!(!layout.tree.contains_tab("hierarchy"));
        // Both documents came along, the focused one in front.
        let (tabs, idx) = leaf_tabs(&layout.tree, graph).unwrap();
        assert_eq!(tabs, ["viewport:0", graph]);
        assert_eq!(idx, 1);
        assert_eq!(layout.active_document().as_deref(), Some(graph));
        assert_eq!(layout.state.focused_tab.as_deref(), Some(graph));
        let anim_tree = ron_of(&layout.tree);

        // Stored profiles hold no document tabs.
        assert!(document_tabs(&layout.profiles[&LayoutProfile::Scene].tree).is_empty());

        layout.swap_profile(LayoutProfile::Scene, "viewport:0");
        assert_eq!(layout.active, LayoutProfile::Scene);
        assert!(!layout.tree.contains_tab(DOCUMENTS_TAB));
        assert!(!layout.profiles.contains_key(&LayoutProfile::Scene));
        // Same tree as before, splits and all.
        assert_eq!(ron_of(&layout.tree), scene_tree);

        layout.swap_profile(LayoutProfile::AnimGraph, graph);
        assert_eq!(ron_of(&layout.tree), anim_tree);
    }

    #[test]
    fn swap_gathers_documents_docked_in_other_leaves() {
        let mut layout = scene_with_graph();
        // Dock a curve next to the Inspector, a mesh next to Hierarchy.
        tab_leaf_mut(&mut layout.tree, "inspector")
            .unwrap()
            .tabs
            .push("curve:c.curve".into());
        tab_leaf_mut(&mut layout.tree, "hierarchy")
            .unwrap()
            .tabs
            .push("mesh:m.glb".into());
        assert_eq!(
            document_tabs(&layout.tree),
            [
                "viewport:0",
                "graph:graphs/a.animgraph",
                "mesh:m.glb",
                "curve:c.curve"
            ]
        );

        layout.swap_profile(LayoutProfile::Curve, "curve:c.curve");
        let (tabs, idx) = leaf_tabs(&layout.tree, "curve:c.curve").unwrap();
        assert_eq!(
            tabs,
            [
                "viewport:0",
                "graph:graphs/a.animgraph",
                "mesh:m.glb",
                "curve:c.curve"
            ]
        );
        assert_eq!(idx, 3);
        // The stray leaves kept their panels and lost only the documents.
        let scene = &layout.profiles[&LayoutProfile::Scene].tree;
        assert_eq!(leaf_tabs(scene, "inspector").unwrap().0, ["inspector"]);
        assert_eq!(leaf_tabs(scene, "hierarchy").unwrap().0, ["hierarchy"]);
        assert_eq!(leaf_tabs(scene, DOCUMENTS_TAB).unwrap().0, [DOCUMENTS_TAB]);
    }

    #[test]
    fn documents_side_by_side_stay_so_when_the_panels_change() {
        let mut layout = scene_with_graph();
        let graph = "graph:graphs/a.animgraph";
        layout.swap_profile(LayoutProfile::AnimGraph, graph);
        // The graph beside the scene, and a curve among the side panels.
        layout.tree.close_tab(graph);
        let strip = layout.tree.strip_leaf_mut().unwrap();
        let mut beside = DockNode::Leaf(strip.clone());
        if let DockNode::Leaf(leaf) = &mut beside {
            leaf.tabs.push("material:a.material".into());
        }
        put_side_by_side(
            &mut layout.tree,
            DockNode::split_h(0.4, beside, DockNode::leaf(graph)),
            graph,
        );
        tab_leaf_mut(&mut layout.tree, "graph_details")
            .unwrap()
            .tabs
            .push("curve:c.curve".into());

        layout.swap_profile(LayoutProfile::Scene, "viewport:0");
        let (tabs, front) = leaf_tabs(&layout.tree, "viewport:0").unwrap();
        assert_eq!(
            tabs,
            ["viewport:0", "material:a.material", "curve:c.curve"],
            "the curve was in no part of it"
        );
        assert_eq!(front, 0);
        assert_eq!(leaf_tabs(&layout.tree, graph).unwrap().0, [graph]);
        assert!(layout.is_tab_open(&EditorTab::Hierarchy));
        let Some(DockNode::Split(split)) = documents_node(&layout.tree) else {
            panic!("they are not side by side");
        };
        assert_eq!(split.ratio, 0.4);

        // And back, with each of them in the tree once.
        layout.swap_profile(LayoutProfile::AnimGraph, graph);
        assert_eq!(document_tabs(&layout.tree).len(), 4);
        assert_eq!(leaf_tabs(&layout.tree, graph).unwrap().0, [graph]);
        assert!(layout.is_tab_open(&EditorTab::GraphDetails));
    }

    #[test]
    fn stored_profile_without_marker_falls_back_to_default() {
        let mut layout = scene_with_graph();
        layout.profiles.insert(
            LayoutProfile::Mesh,
            ProfileLayout {
                tree: DockNode::leaf("console"),
                state: DockState::default(),
                sizes: PanelSizes::default(),
            },
        );
        layout.swap_profile(LayoutProfile::Mesh, "viewport:0");
        assert_eq!(ron_of(&layout.tree), {
            let mut t = default_tree(LayoutProfile::Mesh, 0.0);
            attach_documents(
                &mut t,
                &["viewport:0".into(), "graph:graphs/a.animgraph".into()],
                Some("viewport:0"),
            );
            ron_of(&t)
        });
    }

    #[test]
    fn reset_keeps_documents_and_other_profiles() {
        let mut layout = scene_with_graph();
        layout.swap_profile(LayoutProfile::AnimGraph, "graph:graphs/a.animgraph");
        layout.tree.close_tab("graph_details");
        layout.reset(None);
        assert!(layout.tree.contains_tab("graph_details"));
        assert_eq!(
            document_tabs(&layout.tree),
            ["viewport:0", "graph:graphs/a.animgraph"]
        );
        assert!(layout.profiles.contains_key(&LayoutProfile::Scene));
        layout.reset_all(None);
        assert!(layout.profiles.is_empty());
        assert_eq!(layout.active, LayoutProfile::AnimGraph);
    }

    #[test]
    fn v1_file_loads_as_the_scene_profile_verbatim() {
        #[derive(Serialize)]
        struct V1 {
            tree: DockNode,
            state: DockState,
            play_settings: PlaySettings,
        }
        let mut tree = DockNode::split_h(
            0.3,
            DockNode::tabs(["hierarchy".into(), "inspector".into()]),
            DockNode::tabs(["viewport:0".into(), "graph:g.graph".into()]),
        );
        tree.activate_tab("graph:g.graph");
        let play_settings = PlaySettings {
            player_count: 3,
            ..PlaySettings::default()
        };
        let mut state = DockState::default();
        state.focused_tab = Some("graph:g.graph".into());
        let text = ron::to_string(&V1 {
            tree: tree.clone(),
            state,
            play_settings: play_settings.clone(),
        })
        .unwrap();
        assert!(!text.contains("version"));

        let layout = CrustyDockLayout::from_ron(&text).unwrap();
        assert_eq!(layout.version, 2);
        assert_eq!(layout.active, LayoutProfile::Scene);
        assert!(layout.profiles.is_empty());
        // As it was, but for the mark on the document strip.
        tab_leaf_mut(&mut tree, "viewport:0").unwrap().strip = true;
        assert_eq!(ron_of(&layout.tree), ron_of(&tree));
        assert_eq!(layout.state.focused_tab.as_deref(), Some("graph:g.graph"));
        assert_eq!(layout.play_settings, play_settings);
    }

    #[test]
    fn v2_file_round_trips_and_drops_a_stray_marker() {
        let mut layout = scene_with_graph();
        layout.swap_profile(LayoutProfile::AnimGraph, "graph:graphs/a.animgraph");
        let text = ron::ser::to_string_pretty(&layout, Default::default()).unwrap();
        let back = CrustyDockLayout::from_ron(&text).unwrap();
        assert_eq!(back.version, 2);
        assert_eq!(back.active, LayoutProfile::AnimGraph);
        assert_eq!(ron_of(&back.tree), ron_of(&layout.tree));
        assert_eq!(
            ron_of(&back.profiles[&LayoutProfile::Scene].tree),
            ron_of(&layout.profiles[&LayoutProfile::Scene].tree)
        );

        // A marker that leaked into the live tree is dropped on load.
        layout.tree.add_tab(DOCUMENTS_TAB);
        let text = ron::to_string(&layout).unwrap();
        let back = CrustyDockLayout::from_ron(&text).unwrap();
        assert!(!back.tree.contains_tab(DOCUMENTS_TAB));
    }

    /// Input Settings was a panel once.
    #[test]
    fn a_panel_that_is_gone_leaves_the_layouts() {
        let with = |tab: &str| DockNode::tabs([tab, "input_settings"].map(String::from));
        let mut layout = CrustyDockLayout::new();
        layout.tree.add_tab("input_settings");
        let stored = ProfileLayout {
            tree: with(DOCUMENTS_TAB),
            state: DockState::default(),
            sizes: PanelSizes::default(),
        };
        layout.profiles.insert(LayoutProfile::Curve, stored);
        layout.own.insert("Mine".into(), with("hierarchy"));

        let text = ron::to_string(&layout).unwrap();
        let back = CrustyDockLayout::from_ron(&text).unwrap();
        assert!(!ron::to_string(&back).unwrap().contains("input_settings"));
        assert!(back.profiles[&LayoutProfile::Curve]
            .tree
            .contains_tab(DOCUMENTS_TAB));
        assert!(back.own["Mine"].contains_tab("hierarchy"));
    }

    #[test]
    fn profiles_of_tabs() {
        let d = |t: &EditorTab| profile_of(t, None);
        assert_eq!(
            d(&EditorTab::Viewport(SceneId(1))),
            Some(LayoutProfile::Scene)
        );
        assert_eq!(
            d(&EditorTab::MeshEditor("m".into())),
            Some(LayoutProfile::Mesh)
        );
        assert_eq!(
            d(&EditorTab::CurveEditor("c".into())),
            Some(LayoutProfile::Curve)
        );
        assert_eq!(
            d(&EditorTab::BlendSpace("b".into())),
            Some(LayoutProfile::BlendSpace)
        );
        assert_eq!(
            d(&EditorTab::GraphEditor("g".into())),
            Some(LayoutProfile::ScriptGraph)
        );
        assert_eq!(
            profile_of(
                &EditorTab::GraphEditor("g".into()),
                Some(GraphDomain::Animation)
            ),
            Some(LayoutProfile::AnimGraph)
        );
        for side in [
            EditorTab::Hierarchy,
            EditorTab::Inspector,
            EditorTab::GraphDetails,
            EditorTab::AnimPreview,
            EditorTab::Plugin("p".into()),
        ] {
            assert_eq!(d(&side), None, "{side:?}");
            assert!(!is_document(&side));
        }
    }

    #[test]
    fn per_file_tab_ids_round_trip() {
        for tab in [
            EditorTab::CurveEditor("curves/a.curve".into()),
            EditorTab::BlendSpace("blendspaces/locomotion.blendspace".into()),
            EditorTab::GraphEditor("graphs/x.animgraph".into()),
            EditorTab::Asset(AssetDocKind::Material, "materials/a.material".into()),
        ] {
            assert_eq!(parse_tab(&tab_id(&tab)), Some(tab));
        }
        assert_eq!(
            tab_id(&EditorTab::BlendSpace("b/l.blendspace".into())),
            "blendspace:b/l.blendspace"
        );
    }
}
