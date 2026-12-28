//! Lists to choose from where a node names something the project already
//! knows: a bone of the skeleton, a clip, a curve, a prefab. The value on
//! disk stays the plain text it always was.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::style::Style;
use crusty_gui::widgets::{Checkbox, ComboBox, ScrollArea, SelectableValue, TextEdit};

use super::blend_space_preview::bones_cover;
use super::graph_editor::GraphEditorState;
use crate::engine::animation::graph::plan::{
    ANIM_IK_CHAIN_TYPE_ID, ANIM_PLAY_ONCE_TYPE_ID, CLIP_PROP, GRAPH_PROP, IK_BONES_PROP,
    IK_PELVIS_PROP, SPACE_PROP,
};
use crate::engine::animation::graph::{AnimAssetLoader, DiskAnimAssets, ANIM_PIPE_LAYER_TYPE_ID};
use crate::engine::node_graph::std_nodes::SPAWN_PREFAB;
use crate::engine::node_graph::{PropValue, CURVE_PROP};

/// The open list, at UI scale 1.
const LIST_W: f32 = 240.0;
const LIST_H: f32 = 280.0;
/// How far a bone moves in under its parent, and how deep that goes: a finger
/// must not run out of the list.
const INDENT: f32 = 10.0;
const MAX_INDENTS: usize = 8;

/// What the project offers a node, put on the state by the host every frame.
#[derive(Debug, Default, PartialEq)]
pub struct GraphLibrary {
    /// The editor's icons, by file stem.
    pub icons: HashMap<String, TextureId>,
    /// Content-relative paths a node may name, sorted.
    pub files: Vec<String>,
}

impl GraphLibrary {
    /// File endings a node can name.
    pub const FILE_KINDS: [&str; 5] = ["anim", "animgraph", "blendspace", "curve", "prefab"];

    pub fn icon(&self, stem: &str) -> Option<TextureId> {
        self.icons.get(stem).copied()
    }

    fn of_kind<'a>(&'a self, ending: &'a str) -> impl Iterator<Item = &'a str> {
        self.files
            .iter()
            .map(String::as_str)
            .filter(move |f| f.rsplit_once('.').is_some_and(|(_, e)| e == ending))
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
    /// Per graph: what its skeleton was chosen by, and its bones.
    graphs: HashMap<String, (SkeletonKey, Arc<Vec<GraphBone>>)>,
    /// The bones of every mesh read so far; empty for one without.
    meshes: HashMap<String, Arc<Vec<GraphBone>>>,
}

/// What decides on the skeleton of a graph.
#[derive(PartialEq)]
struct SkeletonKey {
    /// The Preview Mesh of the graph, or empty.
    mesh: String,
    clips: BTreeSet<String>,
    meshes: usize,
}

impl GraphLists {
    /// The files and icons there are now. Called once a frame.
    pub fn refresh(&mut self, icons: &HashMap<String, TextureId>, mut files: Vec<String>) {
        files.sort();
        if self.library.files != files || self.library.icons.len() != icons.len() {
            self.library = Arc::new(GraphLibrary {
                icons: icons.clone(),
                files,
            });
        }
    }

    /// Put the lists on an open graph.
    pub fn give(&mut self, state: &mut GraphEditorState, mesh_assets: &[String]) {
        let loader = DiskAnimAssets {
            content_root: "content".into(),
        };
        self.give_with(state, mesh_assets, &loader);
    }

    fn give_with(
        &mut self,
        state: &mut GraphEditorState,
        mesh_assets: &[String],
        assets: &dyn AnimAssetLoader,
    ) {
        state.library = self.library.clone();
        if !state.domain.is_animation() {
            return;
        }
        let key = SkeletonKey {
            mesh: state.preview_mesh(),
            clips: clips_of(state),
            meshes: mesh_assets.len(),
        };
        let known = self.graphs.get(&state.path).filter(|(k, _)| *k == key);
        state.bones = match known {
            Some((_, bones)) => bones.clone(),
            None => {
                let bones = self.skeleton(&key, mesh_assets, assets);
                self.graphs.insert(state.path.clone(), (key, bones.clone()));
                bones
            }
        };
    }

    /// The bones of the graph's own mesh; else of the first mesh its clips
    /// fit on, or of any mesh with bones while it names no clip.
    ///
    /// Not the skeleton of the Preview panel: that one waits for a graph
    /// without errors, and a graph that still lacks its bones has one.
    fn skeleton(
        &mut self,
        key: &SkeletonKey,
        mesh_assets: &[String],
        assets: &dyn AnimAssetLoader,
    ) -> Arc<Vec<GraphBone>> {
        if !key.mesh.is_empty() {
            return self.mesh_bones(&key.mesh, assets);
        }
        let mut wanted: Vec<String> = key
            .clips
            .iter()
            .filter_map(|clip| assets.load_clips(clip))
            .flat_map(|set| set.bone_names)
            .collect();
        wanted.sort();
        wanted.dedup();
        for mesh in mesh_assets {
            let bones = self.mesh_bones(mesh, assets);
            let names: Vec<String> = bones.iter().map(|b| b.name.clone()).collect();
            if !names.is_empty() && bones_cover(&names, &wanted) {
                return bones;
            }
        }
        Arc::default()
    }

    fn mesh_bones(&mut self, mesh: &str, assets: &dyn AnimAssetLoader) -> Arc<Vec<GraphBone>> {
        let bones = self.meshes.entry(mesh.to_string()).or_insert_with(|| {
            let bones = assets.load_skeleton(mesh).unwrap_or_default();
            Arc::new(
                bones
                    .into_iter()
                    .map(|b| GraphBone {
                        at: b.inverse_bind_matrix.inverse().w_axis.truncate().into(),
                        name: b.name,
                        parent: b.parent_index,
                    })
                    .collect(),
            )
        });
        bones.clone()
    }
}

/// Every clip file the graph names, in its states and in its pipeline.
fn clips_of(state: &GraphEditorState) -> BTreeSet<String> {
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
}

impl Pick {
    /// The list for the text property `slug` of a node of type `type_id`.
    /// `look_at` is an IK that turns one bone instead of bending a limb.
    pub fn of(type_id: &str, slug: &str, look_at: bool) -> Option<Self> {
        Some(match (type_id, slug) {
            (_, CLIP_PROP) => Self::File("anim"),
            (_, SPACE_PROP) => Self::File("blendspace"),
            (_, GRAPH_PROP) => Self::File("animgraph"),
            (_, CURVE_PROP) => Self::File("curve"),
            (SPAWN_PREFAB, "path") => Self::File("prefab"),
            (ANIM_IK_CHAIN_TYPE_ID, IK_BONES_PROP) if look_at => Self::Bone,
            (ANIM_IK_CHAIN_TYPE_ID, IK_BONES_PROP) => Self::Limb,
            (ANIM_IK_CHAIN_TYPE_ID, IK_PELVIS_PROP) => Self::Bone,
            (ANIM_PIPE_LAYER_TYPE_ID | ANIM_PLAY_ONCE_TYPE_ID, IK_BONES_PROP) => Self::Bones,
            _ => return None,
        })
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
            Self::Bone | Self::Bones | Self::Limb => "skeleton",
        }
    }

    /// The value as the closed field shows it.
    pub fn shown(self, value: &str) -> String {
        match self {
            Self::File(_) => stem(value).to_string(),
            Self::Bone => bone_label(value.trim()).to_string(),
            Self::Limb => bone_label(names(value).last().unwrap_or("")).to_string(),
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
    let mut up = bones[at].parent;
    // A broken file could name a loop of parents.
    for _ in 0..bones.len() {
        match up.filter(|p| *p < bones.len()) {
            Some(p) if chosen[p] => return true,
            Some(p) => up = bones[p].parent,
            None => return false,
        }
    }
    false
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
    let unknown = names(value).filter(|n| !bones.iter().any(|b| b.name == *n));
    kept.chain(unknown).collect::<Vec<_>>().join(", ")
}

/// The limb that ends at bone `at`, from the top: thigh, shin, foot. `None`
/// for a bone with fewer than two above it.
fn limb(bones: &[GraphBone], at: usize) -> Option<String> {
    let mid = bones[at].parent?;
    let root = bones.get(mid)?.parent?;
    let names = [root, mid, at].map(|i| bones.get(i).map(|b| b.name.as_str()));
    Some(names.into_iter().collect::<Option<Vec<_>>>()?.join(", "))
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
    let mut depth = 0;
    let mut up = bones[at].parent;
    while let Some(p) = up.filter(|p| *p < bones.len() && depth < MAX_INDENTS) {
        depth += 1;
        up = bones[p].parent;
    }
    depth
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
    /// Whether there is anything to pick from. Without it the caller shows a
    /// plain text field.
    pub fn has_options(&self) -> bool {
        match self.pick {
            Pick::File(ending) => self.library.of_kind(ending).next().is_some(),
            Pick::Bone | Pick::Bones | Pick::Limb => !self.bones.is_empty(),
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
                };
            });
        picked
    }

    fn files(&self, ui: &mut Ui, ending: &str, wanted: &str) -> Option<String> {
        let files: Vec<&str> = self.library.of_kind(ending).collect();
        let mut picked = None;
        for path in files.iter().filter(|f| f.to_lowercase().contains(wanted)) {
            let twin = files.iter().filter(|f| stem(f) == stem(path)).count() > 1;
            // Two files of one name are told apart by their folder.
            let label = if twin { *path } else { stem(path) };
            let mut chosen = *path == self.value;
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
                let mut chosen = bone.name == current;
                if SelectableValue::new(&mut chosen, true, bone_label(&bone.name))
                    .show(ui)
                    .clicked
                {
                    picked = Some(value);
                }
            });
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
    fn a_closed_field_shows_short_names() {
        assert_eq!(Pick::File("anim").shown("anims/hero/Walk.anim"), "Walk");
        assert_eq!(Pick::Limb.shown("rig:Arm, rig:ForeArm, rig:Hand"), "Hand");
        assert_eq!(Pick::Bones.shown("rig:Chest, rig:Leg"), "Chest +1");
        assert_eq!(Pick::Bone.shown("rig:Head"), "Head");
    }
}
