//! Lists to choose from where a node names something the project already
//! knows: a bone of the skeleton, a clip, a curve, a prefab. The value on
//! disk stays the plain text it always was.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::style::Style;
use crusty_gui::widgets::{Checkbox, ComboBox, ScrollArea, SelectableValue, TextEdit};

use super::asset_browser::{AssetFilter, AssetRegistry};
use super::blend_space_preview::bones_cover;
use super::graph_editor::GraphEditorState;
use crate::engine::animation::graph::plan::{compile_anim_graph_with, AnimGraphLoader};
use crate::engine::animation::graph::plan::{
    ANIM_IK_CHAIN_TYPE_ID, ANIM_PLAY_ONCE_TYPE_ID, CLIP_PROP, GRAPH_PROP, IK_BONES_PROP,
    IK_PELVIS_PROP, SPACE_PROP,
};
use crate::engine::animation::graph::{AnimAssetLoader, DiskAnimAssets, ANIM_PIPE_LAYER_TYPE_ID};
use crate::engine::assets::model_loader::BoneData;
use crate::engine::node_graph::std_nodes::SPAWN_PREFAB;
use crate::engine::node_graph::{PropValue, CURVE_PROP, TIMELINE_TYPE_ID};

/// The open list, at UI scale 1.
const LIST_W: f32 = 240.0;
const LIST_H: f32 = 280.0;
/// How far a bone moves in under its parent, and how deep that goes: a finger
/// must not run out of the list.
const INDENT: f32 = 10.0;
const MAX_INDENTS: usize = 8;
/// How often the files that were read are looked at for a newer version.
const LOOK_AGAIN: Duration = Duration::from_secs(1);

/// What the project offers a node, put on the state by the host every frame.
#[derive(Debug, Default, PartialEq)]
pub struct GraphLibrary {
    /// The editor's icons, by file stem.
    pub icons: HashMap<String, TextureId>,
    /// Content-relative paths a node may name, sorted, by their ending.
    pub files: HashMap<String, Vec<String>>,
}

impl GraphLibrary {
    /// File endings a node can name.
    pub const FILE_KINDS: [&str; 5] = ["anim", "animgraph", "blendspace", "curve", "prefab"];

    pub fn icon(&self, stem: &str) -> Option<TextureId> {
        self.icons.get(stem).copied()
    }

    fn of_kind(&self, ending: &str) -> &[String] {
        self.files.get(ending).map_or(&[], Vec::as_slice)
    }
}

/// One bone of the skeleton a graph plays on.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphBone {
    pub name: String,
    pub parent: Option<usize>,
    /// Where it is in the model while nothing moves it.
    pub at: [f32; 3],
}

/// Hands every open graph the project's files and icons, and an animation
/// graph the bones it plays on. Lives as long as the editor.
#[derive(Default)]
pub struct GraphLists {
    library: Arc<GraphLibrary>,
    /// Every `.mesh` of the project.
    meshes: Vec<String>,
    /// The revision of the asset registry the lists were made at.
    listed: Option<u64>,
    /// Per open animation graph: its revision, and its bones then.
    graphs: HashMap<String, (u64, Arc<Vec<GraphBone>>)>,
    /// The bones of every `.mesh` and `.anim` read so far; none for a file
    /// without, or one that could not be read.
    read: HashMap<String, FileBones>,
    rewritten: Vec<String>,
    looked: Option<Instant>,
}

/// What was in a file, and when that was written.
struct FileBones {
    written: Option<SystemTime>,
    bones: Arc<Vec<GraphBone>>,
}

/// Where the lists get what is in the files: the disk, or a test.
struct Source<'a> {
    assets: &'a dyn AnimAssetLoader,
    graphs: &'a dyn AnimGraphLoader,
    written: &'a dyn Fn(&str) -> Option<SystemTime>,
}

impl GraphLists {
    /// Put the lists on the open graphs. Called once a frame.
    pub fn give(
        &mut self,
        graphs: &mut HashMap<String, GraphEditorState>,
        icons: &HashMap<String, TextureId>,
        registry: &AssetRegistry,
    ) {
        if graphs.is_empty() {
            *self = Self::default();
            return;
        }
        let assets_changed = self.listed != Some(registry.revision());
        if assets_changed || self.library.icons.len() != icons.len() {
            self.list(icons, registry);
        }
        let root = Path::new("content");
        let disk = DiskAnimAssets {
            content_root: root.into(),
        };
        let source = Source {
            assets: &disk,
            graphs: &disk,
            written: &|file| root.join(file).metadata().ok()?.modified().ok(),
        };
        // A file that is written again tells nobody.
        if self.looked.is_none_or(|at| at.elapsed() > LOOK_AGAIN) {
            self.looked = Some(Instant::now());
            self.forget_rewritten(&source);
        }
        self.graphs.retain(|path, _| graphs.contains_key(path));
        for state in graphs.values_mut() {
            self.give_to(state, &source);
        }
    }

    /// The files the lists are made of that were written again since the last
    /// call. For the host, which has the same files on the GPU and on screen.
    pub fn take_rewritten(&mut self) -> Vec<String> {
        std::mem::take(&mut self.rewritten)
    }

    /// Find the skeletons again: a graph or a blend space, which another graph
    /// may be made of, was saved.
    pub fn forget_skeletons(&mut self) {
        self.graphs.clear();
    }

    fn list(&mut self, icons: &HashMap<String, TextureId>, registry: &AssetRegistry) {
        let mut files: HashMap<String, Vec<String>> = HashMap::new();
        let mut meshes = Vec::new();
        for asset in registry.query(&AssetFilter::default()) {
            let path = asset.path.to_string_lossy().replace('\\', "/");
            match path.rsplit_once('.').map(|(_, ending)| ending) {
                Some("mesh") => meshes.push(path),
                Some(ending) if GraphLibrary::FILE_KINDS.contains(&ending) => {
                    files.entry(ending.to_string()).or_default().push(path);
                }
                _ => {}
            }
        }
        files.values_mut().for_each(|of_kind| of_kind.sort());
        meshes.sort();
        self.library = Arc::new(GraphLibrary {
            icons: icons.clone(),
            files,
        });
        self.meshes = meshes;
        self.listed = Some(registry.revision());
        self.graphs.clear();
    }

    fn forget_rewritten(&mut self, source: &Source) {
        let is_old = |file: &String, seen: &mut FileBones| (source.written)(file) != seen.written;
        let old = self.read.extract_if(is_old).map(|(file, _)| file);
        let before = self.rewritten.len();
        self.rewritten.extend(old);
        if self.rewritten.len() != before {
            self.graphs.clear();
        }
    }

    fn give_to(&mut self, state: &mut GraphEditorState, source: &Source) {
        state.library = self.library.clone();
        if !state.domain.is_animation() {
            return;
        }
        let known = self.graphs.get(&state.path);
        state.bones = match known.filter(|(at, _)| *at == state.revision) {
            Some((_, bones)) => bones.clone(),
            None => {
                let bones = self.skeleton(state, source);
                let known = (state.revision, bones.clone());
                self.graphs.insert(state.path.clone(), known);
                bones
            }
        };
    }

    /// The bones of the graph's own mesh; else of the first mesh its clips
    /// fit on, or of any mesh with bones while it names no clip.
    ///
    /// The mesh the Preview panel finds, but not from there: that one waits
    /// for a graph without errors, and a graph that still lacks its bones has
    /// one.
    fn skeleton(&mut self, state: &GraphEditorState, source: &Source) -> Arc<Vec<GraphBone>> {
        let own = state.preview_mesh();
        if !own.is_empty() {
            return self.bones_in(&own, source);
        }
        let mut wanted: Vec<String> = Vec::new();
        for clip in clips_of(state, source.graphs) {
            let bones = self.bones_in(&clip, source);
            wanted.extend(bones.iter().map(|b| b.name.clone()));
        }
        wanted.sort();
        wanted.dedup();
        for mesh in self.meshes.clone() {
            let bones = self.bones_in(&mesh, source);
            let names: Vec<String> = bones.iter().map(|b| b.name.clone()).collect();
            if !names.is_empty() && (wanted.is_empty() || bones_cover(&names, &wanted)) {
                return bones;
            }
        }
        Arc::default()
    }

    fn bones_in(&mut self, file: &str, source: &Source) -> Arc<Vec<GraphBone>> {
        if let Some(seen) = self.read.get(file) {
            return seen.bones.clone();
        }
        // Asked before the file is read: written meanwhile, it is read again.
        let written = (source.written)(file);
        let bones = Arc::new(if file.ends_with(".mesh") {
            let bones = source.assets.load_skeleton(file).unwrap_or_default();
            let bone = |b: BoneData| GraphBone {
                at: b.inverse_bind_matrix.inverse().w_axis.truncate().into(),
                name: b.name,
                parent: b.parent_index,
            };
            bones.into_iter().map(bone).collect()
        } else {
            let clips = source.assets.load_clips(file);
            let names = clips.map(|set| set.bone_names).unwrap_or_default();
            let bone = |name| GraphBone {
                name,
                parent: None,
                at: [0.0; 3],
            };
            names.into_iter().map(bone).collect::<Vec<_>>()
        });
        let seen = FileBones {
            written,
            bones: bones.clone(),
        };
        self.read.insert(file.to_string(), seen);
        bones
    }
}

/// Every clip file the graph plays, those of the graphs and blend spaces in
/// it too. While it has an error that stops it: every clip its nodes name.
fn clips_of(state: &GraphEditorState, graphs: &dyn AnimGraphLoader) -> BTreeSet<String> {
    if let Ok(made) = compile_anim_graph_with(&state.doc, &state.path, graphs) {
        let clips = made.plan.clip_refs();
        return clips.into_iter().map(str::to_string).collect();
    }
    let inner = state.doc.regions.values().flat_map(|r| r.nodes.iter());
    state
        .doc
        .nodes
        .iter()
        .chain(inner)
        .filter_map(|n| match n.properties.get(CLIP_PROP)? {
            PropValue::Str(path) | PropValue::Asset(path) => Some(path.trim().to_string()),
            _ => None,
        })
        .filter(|path| !path.is_empty())
        .collect()
}

/// A bone's name without what the export put in front of all of them
/// (`mixamorig:LeftFoot` is "LeftFoot").
pub fn bone_label(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// What a field picks from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// A file with this ending.
    File(&'static str),
    /// One bone.
    Bone,
    /// Any number of bones. Each one stands for all that hang under it.
    Bones,
    /// The last bone of an arm or a leg; the two above it come along.
    Limb,
    /// The bone that limb starts at, and the one it bends at.
    LimbStart,
    LimbBend,
}

impl Pick {
    /// The list for the text property `slug` of a node of type `type_id`.
    /// `look_at` is an IK that turns one bone instead of bending a limb.
    pub fn of(type_id: &str, slug: &str, look_at: bool) -> Option<Self> {
        // An input of a script node can have any name, also one of these.
        let is_anim = type_id.starts_with("anim_");
        Some(match (type_id, slug) {
            (_, CLIP_PROP) if is_anim => Self::File("anim"),
            (_, SPACE_PROP) if is_anim => Self::File("blendspace"),
            (_, GRAPH_PROP) if is_anim => Self::File("animgraph"),
            (TIMELINE_TYPE_ID, CURVE_PROP) => Self::File("curve"),
            (SPAWN_PREFAB, "path") => Self::File("prefab"),
            (ANIM_IK_CHAIN_TYPE_ID, IK_BONES_PROP) if look_at => Self::Bone,
            (ANIM_IK_CHAIN_TYPE_ID, IK_BONES_PROP) => Self::Limb,
            (ANIM_IK_CHAIN_TYPE_ID, IK_PELVIS_PROP) => Self::Bone,
            (ANIM_PIPE_LAYER_TYPE_ID | ANIM_PLAY_ONCE_TYPE_ID, IK_BONES_PROP) => Self::Bones,
            _ => return None,
        })
    }

    /// Whether `value` is a limb of the skeleton `bones` with more than one
    /// bone for this part.
    pub fn is_possible(self, bones: &[GraphBone], value: &str) -> bool {
        limb_parts(bones, value, self).len() > 1
    }

    /// The icon in front of the value: what kind of thing it names.
    pub fn icon(self) -> &'static str {
        match self {
            Self::File("anim") => "node-clip",
            Self::File("blendspace") => "blend-space",
            Self::File("animgraph") => "node-machine",
            Self::File("curve") => "curve",
            Self::File("prefab") => "prefab",
            Self::File(_) => "file",
            _ => "skeleton",
        }
    }

    /// The value as the closed field shows it.
    pub fn shown(self, value: &str) -> String {
        match self {
            Self::File(_) => stem(value).to_string(),
            Self::Bone | Self::Limb => bone_label(names(value).last().unwrap_or("")).to_string(),
            Self::LimbStart => bone_label(names(value).next().unwrap_or("")).to_string(),
            Self::LimbBend => bone_label(names(value).nth(1).unwrap_or("")).to_string(),
            Self::Bones => {
                let mut all = names(value);
                let first = bone_label(all.next().unwrap_or("")).to_string();
                match all.count() {
                    0 => first,
                    more => format!("{first} +{more}"),
                }
            }
        }
    }
}

fn stem(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}

/// The names in a comma-separated value.
pub(super) fn names(value: &str) -> impl Iterator<Item = &str> {
    value.split(',').map(str::trim).filter(|n| !n.is_empty())
}

/// Whether one of the bones above `at` is chosen, so that `at` comes along.
pub(super) fn covered(bones: &[GraphBone], chosen: &[bool], at: usize) -> bool {
    above(bones, at).any(|up| chosen[up])
}

/// The value after bone `at` is ticked or unticked: the chosen bones in the
/// order of the skeleton. Ticking a bone drops the ones under it, which it
/// already stands for. A name the skeleton does not have stays, at the end: it
/// is for the author to remove.
fn toggle_bone(bones: &[GraphBone], value: &str, at: usize) -> String {
    let mut chosen: Vec<bool> = bones
        .iter()
        .map(|b| names(value).any(|n| n == b.name))
        .collect();
    chosen[at] = !chosen[at];
    let kept = (0..bones.len())
        .filter(|&i| chosen[i] && !covered(bones, &chosen, i))
        .map(|i| bones[i].name.as_str());
    kept.chain(unknown_names(bones, value))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The names in `value` that no bone has: the skeleton was changed, or it is
/// another one.
fn unknown_names<'a>(bones: &[GraphBone], value: &'a str) -> Vec<&'a str> {
    names(value)
        .filter(|n| !bones.iter().any(|b| b.name == *n))
        .collect()
}

/// `value` without `gone`.
fn without(value: &str, gone: &str) -> String {
    let kept: Vec<&str> = names(value).filter(|n| *n != gone).collect();
    kept.join(", ")
}

/// The limb that ends at bone `at`, from the top: thigh, shin, foot. `None`
/// for a bone with fewer than two above it. The bones a rig has only to twist
/// the skin do not bend, so they are passed over.
fn limb(bones: &[GraphBone], at: usize) -> Option<String> {
    let twists = |i: &usize| {
        let name = bones[*i].name.to_lowercase();
        name.contains("twist") || name.contains("roll")
    };
    let real: Vec<usize> = above(bones, at).filter(|i| !twists(i)).take(2).collect();
    let near: Vec<usize> = above(bones, at).take(2).collect();
    let up = if real.len() == 2 { real } else { near };
    let [mid, root] = up[..] else {
        return None;
    };
    Some(joined([root, mid, at].map(|i| bones[i].name.as_str())))
}

/// The bones a limb may start at, or bend at, from the top; each with the
/// whole value it makes.
fn limb_parts(bones: &[GraphBone], value: &str, pick: Pick) -> Vec<(usize, String)> {
    let parts: Vec<&str> = names(value).collect();
    let [start, bend, end] = parts[..] else {
        return Vec::new();
    };
    let Some(end_at) = bones.iter().position(|b| b.name == end) else {
        return Vec::new();
    };
    let up: Vec<usize> = above(bones, end_at).collect();
    let spot = |name: &str| up.iter().position(|i| bones[*i].name == name);
    let choices = match pick {
        Pick::LimbStart => &up[spot(bend).map_or(1, |i| i + 1).min(up.len())..],
        _ => &up[..spot(start).unwrap_or(up.len().saturating_sub(1))],
    };
    let row = |&i: &usize| {
        let name = bones[i].name.as_str();
        let value = match pick {
            Pick::LimbStart => joined([name, bend, end]),
            _ => joined([start, name, end]),
        };
        (i, value)
    };
    choices.iter().rev().map(row).collect()
}

fn joined(limb: [&str; 3]) -> String {
    limb.join(", ")
}

/// The bones above `at`, the nearest first.
fn above(bones: &[GraphBone], at: usize) -> impl Iterator<Item = usize> + '_ {
    let up = move |i: usize| bones[i].parent.filter(|p| *p < bones.len());
    // A broken file could name a loop of parents.
    std::iter::successors(up(at), move |i| up(*i)).take(bones.len())
}

/// The bones as a tree is read: each one, then all that hang under it. A file
/// may list them layer by layer, legs between the parts of the spine.
fn tree_order(bones: &[GraphBone]) -> Vec<usize> {
    let mut under = vec![Vec::new(); bones.len()];
    let mut next = Vec::new();
    for (i, bone) in bones.iter().enumerate() {
        match bone.parent.filter(|p| *p < bones.len()) {
            Some(p) => under[p].push(i),
            None => next.push(i),
        }
    }
    next.reverse();
    let mut order = Vec::with_capacity(bones.len());
    while let Some(i) = next.pop() {
        order.push(i);
        next.extend(under[i].iter().rev());
    }
    order
}

/// How deep a bone hangs, for the indent of its row.
fn depth(bones: &[GraphBone], at: usize) -> usize {
    above(bones, at).take(MAX_INDENTS).count()
}

/// What a picker is drawn with.
pub struct PickField<'a> {
    pub pick: Pick,
    pub value: &'a str,
    /// Shown while nothing is chosen: what that means, or what to choose.
    pub empty: &'a str,
    pub library: &'a GraphLibrary,
    pub bones: &'a [GraphBone],
    /// Room for the caller's own button, before the arrow.
    pub inert_end: f32,
    /// The style of the open list: the field may be scaled with the canvas,
    /// but a list is read at one size.
    pub list_style: &'a Style,
}

impl PickField<'_> {
    /// Whether the value has as many bones as the field asks for. An IK that
    /// was changed from one kind to the other still has those of before.
    fn is_whole(&self) -> bool {
        let wanted = if self.pick == Pick::Limb { 3 } else { 1 };
        names(self.value).count() == wanted
    }

    /// Whether there is anything to pick from. Without it the caller shows a
    /// plain text field.
    pub fn has_options(&self) -> bool {
        match self.pick {
            Pick::File(ending) => !self.library.of_kind(ending).is_empty(),
            Pick::Bone | Pick::Bones | Pick::Limb => !self.bones.is_empty(),
            part => !limb_parts(self.bones, self.value, part).is_empty(),
        }
    }

    /// Draw the field over `cell`; the new value when one was picked.
    pub fn show(&self, ui: &mut Ui, cell: Rect, id: Id) -> Option<String> {
        let search_id = id.with("search");
        let shown = if self.value.trim().is_empty() {
            self.empty.to_string()
        } else {
            self.pick.shown(self.value)
        };
        let st = self.list_style;
        let s = (st.metrics.row_height / 22.0).max(0.1);
        let width = (LIST_W * s).max(cell.width());
        let field_style = ui.style();
        let mut combo = ComboBox::new("graph_pick")
            .selected_text(shown)
            .width(cell.width())
            .height(cell.height())
            .popup_width(width)
            .max_popup_height((LIST_H + 60.0) * s)
            .inert_end(self.inert_end);
        if let Some(icon) = self.library.icon(self.pick.icon()) {
            combo = combo.icon(icon, field_style.palette.text_secondary);
        }
        let (mut picked, mut open) = (None, false);
        combo.show_ui(ui, |ui| {
            open = true;
            ui.ctx_mut().style = *st;
            picked = self.list(ui, search_id, width - 8.0, s);
            ui.ctx_mut().style = field_style;
        });
        if !open {
            // The next time the list opens, it starts with an empty search.
            ui.ctx_mut().memory.data_remove::<String>(search_id);
        }
        picked
    }

    fn list(&self, ui: &mut Ui, search_id: Id, width: f32, s: f32) -> Option<String> {
        let typed = ui.ctx_mut().memory.data_remove::<String>(search_id);
        let opened = typed.is_none();
        let mut search = typed.unwrap_or_default();
        ui.name_next("search");
        TextEdit::new(&mut search)
            .hint("Search")
            .width(width)
            .height(self.list_style.metrics.control_height)
            .tight()
            .request_focus(opened)
            .show(ui);
        let wanted = search.trim().to_lowercase();
        ui.ctx_mut().memory.data_insert(search_id, search);
        let mut picked = None;
        ScrollArea::new(LIST_H * s)
            .inset(0.0)
            .spacing(1.0)
            .show(ui, |ui| {
                picked = match self.pick {
                    Pick::File(ending) => self.files(ui, ending, &wanted),
                    Pick::Bones => self.bone_boxes(ui, &wanted, s),
                    Pick::Bone | Pick::Limb => self.bone_rows(ui, &wanted, s),
                    part => self.part_rows(ui, part, &wanted),
                };
            });
        picked
    }

    fn files(&self, ui: &mut Ui, ending: &str, wanted: &str) -> Option<String> {
        let files = self.library.of_kind(ending);
        let mut of_name: HashMap<&str, usize> = HashMap::new();
        for path in files {
            *of_name.entry(stem(path)).or_default() += 1;
        }
        let mut picked = None;
        for path in files.iter().filter(|f| f.to_lowercase().contains(wanted)) {
            // Two files of one name are told apart by their folder.
            let twin = of_name[stem(path)] > 1;
            let label = if twin { path.as_str() } else { stem(path) };
            let mut chosen = path.as_str() == self.value;
            if SelectableValue::new(&mut chosen, true, label)
                .show(ui)
                .clicked
            {
                picked = Some(path.to_string());
            }
        }
        picked
    }

    /// One bone, or the end of a limb: a click chooses it and closes the list.
    fn bone_rows(&self, ui: &mut Ui, wanted: &str, s: f32) -> Option<String> {
        let current = names(self.value).last().unwrap_or("");
        // The end of a limb chosen again leaves the start and the bend alone.
        let is_whole = self.is_whole();
        let mut picked = None;
        for i in tree_order(self.bones) {
            let bone = &self.bones[i];
            let value = match self.pick {
                Pick::Limb => limb(self.bones, i),
                _ => Some(bone.name.clone()),
            };
            let Some(value) = value.filter(|_| self.wants(bone, wanted)) else {
                continue;
            };
            self.indented(ui, i, wanted, s, |ui| {
                let is_current = bone.name == current;
                let mut chosen = is_current;
                if SelectableValue::new(&mut chosen, true, bone_label(&bone.name))
                    .show(ui)
                    .clicked
                    && !(is_current && is_whole)
                {
                    picked = Some(value);
                }
            });
        }
        picked
    }

    /// The bones between the body and the end of the limb, from the top.
    fn part_rows(&self, ui: &mut Ui, part: Pick, wanted: &str) -> Option<String> {
        let mut picked = None;
        for (i, value) in limb_parts(self.bones, self.value, part) {
            let bone = &self.bones[i];
            let mut chosen = part.shown(self.value) == bone_label(&bone.name);
            if self.wants(bone, wanted)
                && SelectableValue::new(&mut chosen, true, bone_label(&bone.name))
                    .show(ui)
                    .clicked
            {
                picked = Some(value);
            }
        }
        picked
    }

    /// Any number of bones: a box for each, and the list stays open.
    fn bone_boxes(&self, ui: &mut Ui, wanted: &str, s: f32) -> Option<String> {
        let chosen: Vec<bool> = self
            .bones
            .iter()
            .map(|b| names(self.value).any(|n| n == b.name))
            .collect();
        let mut picked = None;
        // First what the skeleton does not have: it is nowhere in the tree,
        // and the graph has an error until it is taken out.
        for (row, name) in unknown_names(self.bones, self.value).iter().enumerate() {
            let label = bone_label(name);
            if !label.to_lowercase().contains(wanted) {
                continue;
            }
            let mut on = true;
            ui.name_next(&format!("missing {}", row + 1));
            Checkbox::new(&mut on, format!("{label} (missing)")).show(ui);
            if !on {
                picked = Some(without(self.value, name));
            }
        }
        for i in tree_order(self.bones) {
            let bone = &self.bones[i];
            if !self.wants(bone, wanted) {
                continue;
            }
            let along = !chosen[i] && covered(self.bones, &chosen, i);
            self.indented(ui, i, wanted, s, |ui| {
                // One that comes along is ticked too, and cannot be taken out.
                let mut on = chosen[i] || along;
                Checkbox::new(&mut on, bone_label(&bone.name))
                    .enabled(!along)
                    .show(ui);
                if !along && on != chosen[i] {
                    picked = Some(toggle_bone(self.bones, self.value, i));
                }
            });
        }
        picked
    }

    fn wants(&self, bone: &GraphBone, wanted: &str) -> bool {
        bone_label(&bone.name).to_lowercase().contains(wanted)
    }

    /// A row moved in as deep as its bone hangs; a search shows a flat list.
    fn indented(&self, ui: &mut Ui, at: usize, wanted: &str, s: f32, row: impl FnOnce(&mut Ui)) {
        // The first limb ends two bones down: its row starts at the edge too.
        let deep = match self.pick {
            _ if !wanted.is_empty() => 0,
            Pick::Limb => depth(self.bones, at).saturating_sub(2),
            _ => depth(self.bones, at),
        };
        ui.horizontal(|ui| {
            if deep > 0 {
                ui.allocate(Vec2::new(deep as f32 * INDENT * s, 1.0));
            }
            row(ui);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::animation::graph::runner::ClipSet;
    use crate::engine::animation::graph::{anim_node_registry, new_animgraph_doc};
    use crate::engine::editor::graph_editor::GraphDomain;
    use crate::engine::node_graph::GraphDoc;

    /// hips ─ spine ─ chest ─ arm ─ forearm ─ hand, and hips ─ leg.
    fn skeleton() -> Vec<GraphBone> {
        [
            ("rig:Hips", None),
            ("rig:Spine", Some(0)),
            ("rig:Chest", Some(1)),
            ("rig:Arm", Some(2)),
            ("rig:ForeArm", Some(3)),
            ("rig:Hand", Some(4)),
            ("rig:Leg", Some(0)),
        ]
        .map(|(name, parent)| GraphBone {
            name: name.to_string(),
            parent,
            at: [0.0; 3],
        })
        .to_vec()
    }

    #[test]
    fn a_ticked_bone_stands_for_the_ones_under_it() {
        let bones = skeleton();
        let one = toggle_bone(&bones, "", 5);
        assert_eq!(one, "rig:Hand");
        // The leg comes after the hand, whatever order they are ticked in.
        let two = toggle_bone(&bones, "rig:Leg", 5);
        assert_eq!(two, "rig:Hand, rig:Leg");
        // The chest takes the hand along.
        assert_eq!(toggle_bone(&bones, &two, 2), "rig:Chest, rig:Leg");
        assert_eq!(toggle_bone(&bones, "rig:Hand", 5), "");
    }

    #[test]
    fn the_list_reads_as_a_tree_whatever_the_order_in_the_file() {
        let mut bones = skeleton();
        // The leg right after the spine, as an exporter that goes layer by
        // layer writes it.
        bones.swap(2, 6);
        bones[3].parent = Some(6);
        let names: Vec<_> = tree_order(&bones)
            .into_iter()
            .map(|i| bone_label(&bones[i].name))
            .collect();
        let tree = ["Hips", "Spine", "Chest", "Arm", "ForeArm", "Hand", "Leg"];
        assert_eq!(names, tree);
    }

    #[test]
    fn a_bone_the_skeleton_lacks_stays() {
        assert_eq!(toggle_bone(&skeleton(), "gone", 6), "rig:Leg, gone");
    }

    #[test]
    fn a_limb_is_three_bones_from_the_top() {
        let bones = skeleton();
        assert_eq!(
            limb(&bones, 5).as_deref(),
            Some("rig:Arm, rig:ForeArm, rig:Hand")
        );
        assert_eq!(limb(&bones, 1), None, "only one bone above the spine");
    }

    #[test]
    fn a_limb_passes_over_twist_bones_and_can_be_changed() {
        let names = ["Hips", "Thigh", "Thigh_Twist", "Shin", "ShinRoll", "Foot"];
        let bones: Vec<GraphBone> = names
            .iter()
            .enumerate()
            .map(|(i, name)| GraphBone {
                name: name.to_string(),
                parent: i.checked_sub(1),
                at: [0.0; 3],
            })
            .collect();
        let value = limb(&bones, 5).expect("two bones above");
        assert_eq!(value, "Thigh, Shin, Foot");
        // From the top, and never a bone on the wrong side of another.
        let starts = limb_parts(&bones, &value, Pick::LimbStart);
        let of = |i, value: &str| (i, value.to_string());
        assert_eq!(
            starts,
            [
                of(0, "Hips, Shin, Foot"),
                of(1, "Thigh, Shin, Foot"),
                of(2, "Thigh_Twist, Shin, Foot"),
            ]
        );
        let bends = limb_parts(&bones, &value, Pick::LimbBend);
        assert_eq!(
            bends,
            [
                of(2, "Thigh, Thigh_Twist, Foot"),
                of(3, "Thigh, Shin, Foot"),
                of(4, "Thigh, ShinRoll, Foot"),
            ]
        );
        assert!(Pick::LimbStart.is_possible(&bones, &value));
        assert!(!Pick::LimbStart.is_possible(&bones, "Foot"));
        assert!(!Pick::LimbStart.is_possible(&bones, "Thigh, Shin, gone"));
    }

    #[test]
    fn a_bone_the_skeleton_lost_can_be_taken_out() {
        let bones = skeleton();
        let value = "rig:Tail, rig:Hand, rig:Wing";
        assert_eq!(unknown_names(&bones, value), ["rig:Tail", "rig:Wing"]);
        assert_eq!(without(value, "rig:Tail"), "rig:Hand, rig:Wing");
        assert_eq!(without("rig:Tail", "rig:Tail"), "");
    }

    #[test]
    fn the_end_of_an_old_limb_is_not_yet_the_one_bone_to_turn() {
        let library = GraphLibrary::default();
        let style = Style::default();
        let is_whole = |pick, value| {
            let field = PickField {
                pick,
                value,
                empty: "",
                library: &library,
                bones: &[],
                inert_end: 0.0,
                list_style: &style,
            };
            field.is_whole()
        };
        let limb = "rig:Arm, rig:ForeArm, rig:Hand";
        assert!(is_whole(Pick::Limb, limb) && !is_whole(Pick::Bone, limb));
        assert!(is_whole(Pick::Bone, "rig:Hand") && !is_whole(Pick::Limb, "rig:Hand"));
        assert_eq!(Pick::Bone.shown(limb), "Hand");
    }

    // ---- the skeleton of a graph -------------------------------------------

    /// Files in memory: the bones of each, and a count of what was read.
    #[derive(Default)]
    struct Files {
        bones: std::cell::RefCell<HashMap<&'static str, (u64, Vec<&'static str>)>>,
        reads: std::cell::Cell<usize>,
        nested: Option<GraphDoc>,
    }

    impl Files {
        fn put(&self, file: &'static str, version: u64, bones: &[&'static str]) {
            let bones = (version, bones.to_vec());
            self.bones.borrow_mut().insert(file, bones);
        }

        fn names(&self, file: &str) -> Option<Vec<String>> {
            self.reads.set(self.reads.get() + 1);
            let files = self.bones.borrow();
            let (_, names) = files.get(file)?;
            Some(names.iter().map(|n| n.to_string()).collect())
        }

        fn written(&self, file: &str) -> Option<SystemTime> {
            let version = self.bones.borrow().get(file)?.0;
            Some(SystemTime::UNIX_EPOCH + Duration::from_secs(version))
        }

        fn source<'a>(&'a self, written: &'a dyn Fn(&str) -> Option<SystemTime>) -> Source<'a> {
            Source {
                assets: self,
                graphs: self,
                written,
            }
        }

        /// The names of the bones `state` gets.
        fn give(&self, lists: &mut GraphLists, state: &mut GraphEditorState) -> Vec<String> {
            let written = |file: &str| self.written(file);
            let source = self.source(&written);
            lists.forget_rewritten(&source);
            lists.give_to(state, &source);
            state.bones.iter().map(|b| b.name.clone()).collect()
        }
    }

    impl AnimAssetLoader for Files {
        fn load_graph(&self, _: &str) -> Option<GraphDoc> {
            None
        }
        fn load_clips(&self, file: &str) -> Option<ClipSet> {
            let bone_names = self.names(file)?;
            let clips = Vec::new();
            Some(ClipSet { bone_names, clips })
        }
        fn load_skeleton(&self, file: &str) -> Option<Vec<BoneData>> {
            let bone = |name| BoneData {
                name,
                parent_index: None,
                inverse_bind_matrix: glam::Mat4::IDENTITY,
            };
            Some(self.names(file)?.into_iter().map(bone).collect())
        }
    }

    impl AnimGraphLoader for Files {
        fn graph(&self, _: &str) -> Option<GraphDoc> {
            self.nested.clone()
        }
    }

    /// A graph with one state, which has `prop` set to `file`.
    fn graph_with(prop: &str, file: &str) -> GraphDoc {
        let mut doc = new_animgraph_doc();
        let state = doc.node_mut(1).expect("a new graph has a state");
        let file = PropValue::Asset(file.into());
        state.properties.insert(prop.into(), file);
        doc
    }

    fn open(doc: GraphDoc) -> GraphEditorState {
        let registry = anim_node_registry();
        let path = "graphs/t.animgraph".into();
        GraphEditorState::from_doc(path, doc, GraphDomain::Animation, &registry)
    }

    fn lists() -> GraphLists {
        GraphLists {
            meshes: ["a.mesh", "b.mesh", "c.mesh"].map(String::from).into(),
            ..Default::default()
        }
    }

    fn files() -> Files {
        let files = Files::default();
        files.put("a.mesh", 1, &[]);
        files.put("b.mesh", 1, &["wheel"]);
        files.put("c.mesh", 1, &["hips", "leg"]);
        files.put("walk.anim", 1, &["leg"]);
        files
    }

    #[test]
    fn a_graph_without_clips_gets_the_first_mesh_with_bones() {
        let (files, mut lists) = (files(), lists());
        let mut state = open(new_animgraph_doc());
        assert_eq!(files.give(&mut lists, &mut state), ["wheel"]);
        assert_eq!(files.reads.get(), 2, "the mesh after it is not read");
        files.give(&mut lists, &mut state);
        assert_eq!(files.reads.get(), 2, "and nothing twice");
    }

    #[test]
    fn a_clip_decides_on_the_mesh_also_from_inside_another_graph() {
        let mut lists = lists();
        let mut files = files();
        let mut state = open(graph_with(CLIP_PROP, "walk.anim"));
        assert_eq!(files.give(&mut lists, &mut state), ["hips", "leg"]);

        files.nested = Some(graph_with(CLIP_PROP, "walk.anim"));
        let mut state = open(graph_with(GRAPH_PROP, "graphs/inner.animgraph"));
        lists.forget_skeletons();
        assert_eq!(files.give(&mut lists, &mut state), ["hips", "leg"]);
    }

    #[test]
    fn a_file_that_is_written_again_is_read_again() {
        let (files, mut lists) = (files(), lists());
        let mut state = open(graph_with(CLIP_PROP, "run.anim"));
        // The clip is not there yet: any mesh with bones will do.
        assert_eq!(files.give(&mut lists, &mut state), ["wheel"]);
        files.put("run.anim", 1, &["leg"]);
        assert_eq!(files.give(&mut lists, &mut state), ["hips", "leg"]);
        // The host is told, which shows the files too.
        assert_eq!(lists.take_rewritten(), ["run.anim"]);
        files.put("c.mesh", 2, &["hips", "leg", "foot"]);
        assert_eq!(files.give(&mut lists, &mut state), ["hips", "leg", "foot"]);
    }

    #[test]
    fn a_closed_field_shows_short_names() {
        assert_eq!(Pick::File("anim").shown("anims/hero/Walk.anim"), "Walk");
        assert_eq!(Pick::Limb.shown("rig:Arm, rig:ForeArm, rig:Hand"), "Hand");
        assert_eq!(Pick::Bones.shown("rig:Chest, rig:Leg"), "Chest +1");
        assert_eq!(Pick::Bone.shown("rig:Head"), "Head");
    }

    #[test]
    fn an_input_of_a_script_node_is_text_whatever_its_name() {
        for slug in [CLIP_PROP, SPACE_PROP, GRAPH_PROP, CURVE_PROP] {
            assert_eq!(Pick::of("subgraph", slug, false), None, "{slug}");
        }
        let clip = Pick::of("anim_state", CLIP_PROP, false);
        assert_eq!(clip, Some(Pick::File("anim")));
        let curve = Pick::of(TIMELINE_TYPE_ID, CURVE_PROP, false);
        assert_eq!(curve, Some(Pick::File("curve")));
    }
}
