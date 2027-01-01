//! Blend space editor per-document state (Task 41.5 ticket 04).
//!
//! Holds one open `.blendspace` document, its doc-local undo/redo stack
//! (saved-cursor dirty rule, like the curve and graph editors), the compiled
//! [`BlendSpace`] the canvas draws from, and the session state the panel
//! needs (selection, in-flight field edits). The drawing layer is
//! `blend_space_editor_crusty`.
//!
//! Every edit is one undo entry with a verb-object label; a field that
//! commits the value it already had records nothing.

use super::asset_docs::facts::Users;
use crate::engine::assets::asset_source::{content_key, AssetFiles};
use crate::engine::assets::mesh_import::read_anim;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::time::Instant;

use super::blend_space_preview::{preview_input, BlendSpacePreview};
use super::edit_stack::{EditStack, ReversibleEdit};
use crate::engine::animation::blend_space::{
    parse_blend_space, serialize_blend_space, BlendAxis, BlendSample, BlendSpace, BlendSpaceDoc,
};
use crate::engine::animation::graph::AnimAssetLoader;

/// A reversible document edit. Whole-struct before/after for axes and
/// samples: the structs are tiny and one variant then covers every field.
#[derive(Debug, Clone, PartialEq)]
pub enum BlendSpaceEdit {
    SetAxisCount {
        from: u32,
        to: u32,
    },
    SetAxis {
        axis: usize,
        from: BlendAxis,
        to: BlendAxis,
        label: String,
    },
    SetSmoothing {
        from: f32,
        to: f32,
    },
    AddSample {
        index: usize,
        sample: BlendSample,
    },
    RemoveSample {
        index: usize,
        sample: BlendSample,
    },
    SetSample {
        index: usize,
        from: BlendSample,
        to: BlendSample,
        label: String,
    },
    SetPreviewMesh {
        from: String,
        to: String,
    },
}

impl ReversibleEdit for BlendSpaceEdit {
    type Doc = BlendSpaceDoc;

    fn apply(&self, doc: &mut BlendSpaceDoc) {
        match self {
            Self::SetAxisCount { to, .. } => doc.axis_count = *to,
            Self::SetPreviewMesh { to, .. } => doc.preview_mesh = to.clone(),
            Self::SetAxis { axis, to, .. } => {
                if let Some(a) = doc.axes.get_mut(*axis) {
                    *a = to.clone();
                }
            }
            Self::SetSmoothing { to, .. } => doc.input_smoothing = *to,
            Self::AddSample { index, sample } => {
                if *index <= doc.samples.len() {
                    doc.samples.insert(*index, sample.clone());
                }
            }
            Self::RemoveSample { index, .. } => {
                if *index < doc.samples.len() {
                    doc.samples.remove(*index);
                }
            }
            Self::SetSample { index, to, .. } => {
                if let Some(s) = doc.samples.get_mut(*index) {
                    *s = to.clone();
                }
            }
        }
    }

    fn revert(&self, doc: &mut BlendSpaceDoc) {
        match self {
            Self::SetAxisCount { from, to } => Self::SetAxisCount {
                from: *to,
                to: *from,
            }
            .apply(doc),
            Self::SetAxis {
                axis,
                from,
                to,
                label,
            } => Self::SetAxis {
                axis: *axis,
                from: to.clone(),
                to: from.clone(),
                label: label.clone(),
            }
            .apply(doc),
            Self::SetSmoothing { from, to } => Self::SetSmoothing {
                from: *to,
                to: *from,
            }
            .apply(doc),
            Self::SetPreviewMesh { from, .. } => doc.preview_mesh = from.clone(),
            Self::AddSample { index, sample } => Self::RemoveSample {
                index: *index,
                sample: sample.clone(),
            }
            .apply(doc),
            Self::RemoveSample { index, sample } => Self::AddSample {
                index: *index,
                sample: sample.clone(),
            }
            .apply(doc),
            Self::SetSample {
                index,
                from,
                to,
                label,
            } => Self::SetSample {
                index: *index,
                from: to.clone(),
                to: from.clone(),
                label: label.clone(),
            }
            .apply(doc),
        }
    }

    fn description(&self) -> String {
        match self {
            Self::SetAxisCount { to, .. } => {
                if *to >= 2 { "Two Axes" } else { "One Axis" }.to_string()
            }
            Self::SetAxis { label, .. } | Self::SetSample { label, .. } => label.clone(),
            Self::SetSmoothing { .. } => "Set Smoothing".into(),
            Self::SetPreviewMesh { .. } => "Set Preview Mesh".into(),
            Self::AddSample { .. } => "Add Sample".into(),
            Self::RemoveSample { .. } => "Delete Sample".into(),
        }
    }
}

pub type BlendSpaceEditStack = EditStack<BlendSpaceEdit>;

/// An editable field in the details column. Keys the in-flight text buffer
/// and drag start so a field commits once, at the end of the gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    AxisName(usize),
    AxisParam(usize),
    AxisMin(usize),
    AxisMax(usize),
    AxisGrid(usize),
    SampleX(usize),
    SampleY(usize),
    SampleRate(usize),
    Smoothing,
}

/// A canvas right-click the panel turns into a context menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasMenu {
    /// Screen anchor on the frame it opened (`None` afterwards — the menu
    /// widget remembers its own placement).
    pub open_at: Option<[f32; 2]>,
    /// Where on the axes the click landed.
    pub at: [f32; 2],
    /// The sample under the click, if any.
    pub sample: Option<usize>,
    /// Grid snapping as the modifiers had it when the menu opened (Shift
    /// bypasses), so the choice is not read off a later frame's keyboard.
    pub snap: bool,
}

/// A sample that was just added: the list of clips is open for it. Nothing is recorded
/// until a clip is chosen or the list is left, so that Esc takes it back without a trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fresh {
    pub index: usize,
    /// The panel has opened the list of clips for it.
    pub is_open: bool,
}

/// What the preview plays while a sample has no clip: the other samples.
struct Played {
    doc: BlendSpaceDoc,
    compiled: Result<BlendSpace, String>,
    /// Where each of its samples is in the document.
    index: Vec<usize>,
}

/// A number of a sample by which the list can be in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    X,
    Y,
    Rate,
}

/// The samples of `doc` in the order of `sort`, the largest first where it says so. Each is
/// its place in the document, which is its number less one: that stays. Two with one value
/// stay as they are in the document.
pub fn sorted_rows(doc: &BlendSpaceDoc, sort: Option<(SortBy, bool)>) -> Vec<usize> {
    let mut rows: Vec<usize> = (0..doc.samples.len()).collect();
    // A line has no second axis to go by.
    let sort = sort.filter(|(by, _)| *by != SortBy::Y || doc.is_2d());
    if let Some((by, is_down)) = sort {
        let value = |at: &usize| {
            let sample = &doc.samples[*at];
            match by {
                SortBy::X => sample.x,
                SortBy::Y => sample.y,
                SortBy::Rate => sample.rate_scale,
            }
        };
        rows.sort_by(|a, b| {
            let order = value(a).total_cmp(&value(b));
            if is_down {
                order.reverse()
            } else {
                order
            }
        });
    }
    rows
}

/// What a numeric field did this frame (see [`BlendSpaceEditorState::numeric_event`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FieldEvent {
    None,
    /// Mid-scrub: show the value, do not record it.
    Live(f32),
    /// The gesture ended (release, Enter, click-away): one undo entry.
    Commit {
        from: f32,
        to: f32,
    },
}

pub struct BlendSpaceEditorState {
    /// Content-relative path — the tab key and the cache key.
    pub path: String,
    pub doc: BlendSpaceDoc,
    pub dirty: bool,
    pub stack: BlendSpaceEditStack,
    /// The current document compiled, or why it cannot be. Refreshed after
    /// every doc change; the canvas draws triangles from `Ok`.
    pub compiled: Result<BlendSpace, String>,
    /// Set while a sample has no clip, which the preview leaves out.
    played: Option<Played>,
    /// The sample that waits for its clip.
    pub fresh: Option<Fresh>,
    /// Selected sample index (session state; ticket 05 drives it from the canvas).
    pub selection: Option<usize>,
    /// Preview input point in axis units (session state; ticket 05).
    pub preview_point: Option<[f32; 2]>,
    /// A canvas sample drag in flight: the index and its pre-drag value
    /// (ticket 05). The doc updates live; one entry lands on release.
    pub drag: Option<(usize, BlendSample)>,
    /// A drag of the preview point in flight.
    pub preview_drag: bool,
    pub marker_offset: f32,
    /// Sample under the pointer this frame (the hover label).
    pub hovered: Option<usize>,
    /// Details is drawn after the plot. Carry its hover over to the next paint.
    pub row_hover: Option<usize>,
    /// The sample whose list of clips is to open: the warning beside Save was clicked.
    pub wants_clip: Option<usize>,
    /// How high the user made that table, while the tab is open.
    pub table_height: Option<f32>,
    /// The sample that was chosen on the line or the map: its row comes into view.
    pub reveal: Option<usize>,
    /// The heading of the list that was clicked, and whether the largest is first.
    pub sort: Option<(SortBy, bool)>,
    /// The rows as they were last put in order, see [`rows`](Self::rows).
    order: Vec<usize>,
    /// The files that have the blend space in them, and the frame in which they were
    /// last listed.
    pub used_by: Users,
    /// Of the file as it was read or written last, in bytes.
    pub file_size: u64,
    /// Right-click menu pending/open: screen anchor, doc coords, the sample
    /// under the click if any.
    pub menu: Option<CanvasMenu>,
    /// The panel drew this tab this frame; the host takes it to decide which
    /// tabs' preview points may drive an entity.
    pub shown: bool,
    /// Display name of the entity the host is driving from `preview_point`
    /// (`None` = nothing bound). Written by the host after the UI.
    pub preview_bound: Option<String>,
    /// The text field being typed into and its buffer — committed on
    /// Enter/click-away, never per keystroke.
    pub field_text: Option<(Field, String)>,
    /// A numeric scrub in flight: the field and its pre-drag value.
    pub field_drag: Option<(Field, f32)>,
    /// Clip names per `.anim` path, loaded lazily for the Clip-name dropdown.
    /// A container that fails to load is cached as empty (no dropdown).
    clip_names: HashMap<String, Vec<String>>,
    /// What the list of parameters offers, while it is open.
    pub parameters: Option<BTreeSet<String>>,
    /// When this editor last wrote the file — the hot-reload echo guard.
    pub last_saved_at: Option<Instant>,
    /// Transient status line (save failures, undo/redo labels).
    pub toast: Option<(String, Instant)>,
    /// The embedded 3D preview (ticket 08): skeleton, clock, pose, and the
    /// host-filled render target.
    pub preview: BlendSpacePreview,
    /// The document changed since the preview last rebuilt its plan.
    preview_stale: bool,
    /// The meshes there were then: more are found while the project is imported.
    preview_meshes: Vec<String>,
    /// When the preview last advanced — the frame clock.
    preview_last_frame: Option<Instant>,
}

impl BlendSpaceEditorState {
    /// Load a `.blendspace` from disk. `content_rel` is the tab/cache key.
    pub fn open(abs_path: &Path, content_rel: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(abs_path)
            .map_err(|e| format!("{}: {e}", abs_path.display()))?;
        let mut state = Self::from_doc(parse_blend_space(&text)?, content_rel);
        state.file_size = text.len() as u64;
        Ok(state)
    }

    pub fn from_doc(doc: BlendSpaceDoc, content_rel: &str) -> Self {
        let compiled = BlendSpace::compile(&doc);
        let played = played(&doc);
        Self {
            path: content_rel.to_string(),
            doc,
            dirty: false,
            stack: BlendSpaceEditStack::new(),
            compiled,
            played,
            fresh: None,
            selection: None,
            preview_point: None,
            drag: None,
            preview_drag: false,
            marker_offset: 0.0,
            hovered: None,
            row_hover: None,
            wants_clip: None,
            table_height: None,
            reveal: None,
            sort: None,
            order: Vec::new(),
            used_by: Users::default(),
            file_size: 0,
            menu: None,
            shown: false,
            preview_bound: None,
            field_text: None,
            field_drag: None,
            clip_names: HashMap::new(),
            parameters: None,
            last_saved_at: None,
            toast: None,
            preview: BlendSpacePreview::default(),
            preview_stale: true,
            preview_meshes: Vec::new(),
            preview_last_frame: None,
        }
    }

    /// What a save would write now.
    pub fn text(&self) -> Result<String, String> {
        serialize_blend_space(&self.doc)
    }

    /// The document is not what its file has.
    pub fn mark_unsaved(&mut self) {
        self.stack.mark_unsaved();
        self.dirty = true;
    }

    // ── embedded preview (ticket 08) ─────────────────────────────────────

    /// One frame of the preview: rebuild its plan if the document changed,
    /// then advance by the wall-clock frame time (capped so a stall does
    /// not leap). `mesh_assets` feeds the auto-pick.
    pub fn tick_preview(&mut self, mesh_assets: &[String]) {
        let now = crate::engine::utils::clock::now();
        let dt = self
            .preview_last_frame
            .map(|t| now.duration_since(t).as_secs_f32().min(0.1))
            .unwrap_or(0.0);
        self.preview_last_frame = Some(now);
        let loader = AssetFiles::game();
        self.tick_preview_with(&loader, mesh_assets, dt);
    }

    /// [`Self::tick_preview`] with an explicit loader and step (tests).
    pub fn tick_preview_with(
        &mut self,
        loader: &dyn AnimAssetLoader,
        mesh_assets: &[String],
        dt: f32,
    ) {
        if self.preview_stale || self.preview_meshes != mesh_assets {
            let (doc, compiled) = match &self.played {
                Some(played) => (&played.doc, &played.compiled),
                None => (&self.doc, &self.compiled),
            };
            self.preview.rebuild(doc, compiled, mesh_assets, loader);
            self.preview_stale = false;
            self.preview_meshes = mesh_assets.to_vec();
        }
        let input = self.preview_input();
        self.preview.advance(dt, input);
    }

    /// The input the preview plays at: where it was put, else where it rests.
    pub fn preview_input(&self) -> [f32; 2] {
        self.preview_point.unwrap_or_else(|| self.rest_point())
    }

    /// Where the preview is before anybody moved it: at 0 of each axis, or at the place
    /// nearest to that which the samples reach. So the first look has a blend to show.
    fn rest_point(&self) -> [f32; 2] {
        let zero = preview_input(&self.doc, None);
        let Ok(space) = &self.compiled else {
            return zero;
        };
        let mut at = [0.0, zero[1]];
        let axes = self.doc.active_axes().len();
        for (i, weight) in space.weights(zero).as_slice() {
            let point = space.points()[*i];
            for axis in 0..axes {
                at[axis] += weight * point[axis];
            }
        }
        at
    }

    /// Choose the preview mesh (empty = auto); one "Set Preview Mesh" entry.
    pub fn set_preview_mesh(&mut self, to: String) {
        let from = std::mem::replace(&mut self.doc.preview_mesh, to.clone());
        if from != to {
            self.commit(BlendSpaceEdit::SetPreviewMesh { from, to });
        }
    }

    fn recompile(&mut self) {
        self.compiled = BlendSpace::compile(&self.doc);
        self.played = played(&self.doc);
        self.preview_stale = true;
    }

    /// What is wrong with the samples, in the words and the numbers of the panel.
    pub fn problem(&self) -> Option<String> {
        if self.doc.samples.is_empty() {
            return None;
        }
        match (&self.compiled, self.same_place()) {
            (Ok(_), _) => None,
            (Err(_), Some(which)) => Some(format!("{which}. Move one of them.")),
            (Err(why), None) => Some(why.clone()),
        }
    }

    /// "Samples 2 and 3 are at the same place", where that is on a map: no triangle can be
    /// made of them.
    fn same_place(&self) -> Option<String> {
        let at = |sample: &BlendSample| (sample.x.to_bits(), sample.y.to_bits());
        let samples = self.doc.is_2d().then_some(&self.doc.samples)?;
        samples.iter().enumerate().find_map(|(second, sample)| {
            let first = samples[..second]
                .iter()
                .position(|it| at(it) == at(sample))?;
            let (first, second) = (first + 1, second + 1);
            Some(format!(
                "Samples {first} and {second} are at the same place"
            ))
        })
    }

    /// Why it cannot be saved, in a few words: they are beside Save.
    pub fn save_blocked(&self) -> Option<String> {
        if self.doc.active_axes().iter().any(|a| a.min >= a.max) {
            return Some("Maximum must be greater than minimum".into());
        }
        if self.doc.samples.is_empty() {
            return Some("The blend space has no samples".into());
        }
        if let Some((first, missing)) = self.missing_clips() {
            return Some(match missing {
                1 => format!("Sample {} needs a clip", first + 1),
                _ => format!("{missing} samples need a clip"),
            });
        }
        let fix = || "Fix the samples in the blend space".to_string();
        let is_wrong = self.compiled.is_err();
        is_wrong.then(|| self.same_place().unwrap_or_else(fix))
    }

    /// The first sample without a clip and how many there are, where that is the reason
    /// beside Save.
    pub fn missing_clips(&self) -> Option<(usize, usize)> {
        let is_wrong = self.doc.active_axes().iter().any(|a| a.min >= a.max);
        let samples = &self.doc.samples;
        let first = samples.iter().position(|s| s.clip.is_empty())?;
        let missing = samples.iter().filter(|s| s.clip.is_empty()).count();
        (!is_wrong).then_some((first, missing))
    }

    /// A click on a heading of the list: the smallest first, then the largest, then the
    /// order of the file again.
    pub fn sort_by(&mut self, by: SortBy) {
        self.sort = match self.sort {
            Some((now, false)) if now == by => Some((by, true)),
            Some((now, true)) if now == by => None,
            _ => Some((by, false)),
        };
    }

    /// The rows of the list, see [`sorted_rows`]. `holds`: somebody drags or types, and no
    /// row leaves the pointer or the caret for that.
    pub fn rows(&mut self, holds: bool) -> Vec<usize> {
        if !holds || self.order.len() != self.doc.samples.len() {
            self.order = sorted_rows(&self.doc, self.sort);
        }
        self.order.clone()
    }

    /// Goes to the first sample without a clip, and opens its list.
    pub fn show_missing_clip(&mut self) {
        if let Some((first, _)) = self.missing_clips() {
            self.selection = Some(first);
            self.reveal = Some(first);
            self.wants_clip = Some(first);
        }
    }

    /// Write the doc back to disk, clearing dirty. Cache invalidation is the
    /// host's job (it owns the resources).
    pub fn save(&mut self, abs_path: &Path) -> Result<(), String> {
        self.settle_fresh();
        self.field_text = None;
        self.field_drag = None;
        if let Some(reason) = self.save_blocked() {
            return Err(reason);
        }
        let text = serialize_blend_space(&self.doc)?;
        crate::engine::utils::atomic_file::atomic_write(abs_path, &text)
            .map_err(|e| format!("{}: {e}", abs_path.display()))?;
        self.file_size = text.len() as u64;
        self.stack.mark_saved();
        self.dirty = false;
        self.last_saved_at = Some(crate::engine::utils::clock::now());
        Ok(())
    }

    /// Record an already-applied edit and refresh dirty + the compiled space.
    pub fn commit(&mut self, edit: BlendSpaceEdit) {
        self.stack.record(edit);
        self.after_change();
    }

    pub fn undo(&mut self) {
        self.settle_fresh();
        self.field_text = None;
        self.field_drag = None;
        if let Some(d) = self.stack.undo(&mut self.doc) {
            self.toast(format!("Undone: {d}"));
        }
        self.after_change();
    }

    pub fn redo(&mut self) {
        self.settle_fresh();
        self.field_text = None;
        self.field_drag = None;
        if let Some(d) = self.stack.redo(&mut self.doc) {
            self.toast(format!("Redone: {d}"));
        }
        self.after_change();
    }

    fn after_change(&mut self) {
        self.dirty = self.stack.is_dirty();
        self.recompile();
        let n = self.doc.samples.len();
        if self.selection.is_some_and(|i| i >= n) {
            self.selection = None;
        }
        if self.drag.as_ref().is_some_and(|(i, _)| *i >= n) {
            self.drag = None;
        }
        if self.fresh.is_some_and(|fresh| fresh.index >= n) {
            self.fresh = None;
        }
    }

    // ── canvas gestures (ticket 05) ──────────────────────────────────────

    /// Clamp `p` to the axis ranges and, when `snap`, round it to the grid
    /// (step = axis range / `grid_divisions`). One-axis spaces leave `y`
    /// alone.
    pub fn snap_point(&self, p: [f32; 2], snap: bool) -> [f32; 2] {
        let mut out = p;
        for (k, a) in self.doc.active_axes().iter().enumerate() {
            let (lo, hi) = (a.min.min(a.max), a.min.max(a.max));
            let mut v = p[k].clamp(lo, hi);
            if snap && a.grid_divisions > 0 && hi > lo {
                let step = (hi - lo) / a.grid_divisions as f32;
                v = (lo + ((v - lo) / step).round() * step).clamp(lo, hi);
            }
            out[k] = v;
        }
        out
    }

    /// Start moving sample `index` (selects it).
    pub fn begin_drag(&mut self, index: usize) {
        let Some(from) = self.doc.samples.get(index).cloned() else {
            return;
        };
        self.selection = Some(index);
        self.drag = Some((index, from));
    }

    /// Move the dragged sample to `p` (snapped unless bypassed). Live: the
    /// document changes and recompiles, nothing is recorded yet.
    pub fn drag_to(&mut self, p: [f32; 2], snap: bool) {
        let Some((index, _)) = self.drag else { return };
        let p = self.snap_point(p, snap);
        let two_d = self.doc.is_2d();
        let Some(sm) = self.doc.samples.get_mut(index) else {
            return;
        };
        if sm.x == p[0] && (!two_d || sm.y == p[1]) {
            return;
        }
        sm.x = p[0];
        if two_d {
            sm.y = p[1];
        }
        self.recompile();
    }

    /// Release: one "Move Sample" entry from the pre-drag value (nothing
    /// when it never moved).
    pub fn end_drag(&mut self) {
        if let Some((index, from)) = self.drag.take() {
            self.record_sample(index, from, "Move Sample");
        }
    }

    /// Escape: put the sample back where the drag found it.
    pub fn cancel_drag(&mut self) {
        if let Some((index, from)) = self.drag.take() {
            if let Some(sm) = self.doc.samples.get_mut(index) {
                *sm = from;
            }
            self.recompile();
        }
    }

    /// Avoid covering a sample when the preview is already on it. Use the
    /// widest free interval on the same line, preferring the lower one on ties.
    pub fn add_at_preview(&mut self, mut p: [f32; 2]) {
        let axis = &self.doc.axes[0];
        let mut xs: Vec<_> = self
            .doc
            .samples
            .iter()
            .filter(|s| !self.doc.is_2d() || s.y == p[1])
            .map(|s| s.x)
            .filter(|&x| x >= axis.min && x <= axis.max)
            .collect();
        if xs.contains(&p[0]) {
            xs.extend([axis.min, axis.max]);
            xs.sort_by(f32::total_cmp);
            let mut gap = 0.0;
            for ends in xs.windows(2) {
                if ends[1] - ends[0] > gap {
                    gap = ends[1] - ends[0];
                    p[0] = ends[0] + gap * 0.5;
                }
            }
        }
        self.begin_sample_at(p, false);
    }

    /// A sample at `p` that waits for its clip: the panel opens the list of clips for it.
    /// It is in the document, and recorded by [`Self::settle_fresh`].
    pub fn begin_sample_at(&mut self, p: [f32; 2], snap: bool) -> usize {
        self.settle_fresh();
        let index = self.doc.samples.len();
        self.doc.samples.push(self.new_sample(p, snap));
        self.recompile();
        self.selection = Some(index);
        self.fresh = Some(Fresh {
            index,
            is_open: false,
        });
        index
    }

    /// The new sample stays: one "Add Sample" entry, with the clip if it has one by now.
    /// Its list of clips has closed, so the list of samples goes to it.
    pub fn settle_fresh(&mut self) {
        let Some(Fresh { index, .. }) = self.fresh.take() else {
            return;
        };
        if let Some(sample) = self.doc.samples.get(index).cloned() {
            self.commit(BlendSpaceEdit::AddSample { index, sample });
            self.reveal = Some(index);
        }
    }

    /// Esc in the list of clips: the new sample goes, and nothing was recorded.
    pub fn take_back_fresh(&mut self) {
        let Some(Fresh { index, .. }) = self.fresh.take() else {
            return;
        };
        if index < self.doc.samples.len() {
            self.doc.samples.remove(index);
        }
        self.selection = None;
        self.recompile();
    }

    /// Another clip for the sample. For the new one that is the end of adding it.
    pub fn set_clip(&mut self, index: usize, clip: String) {
        let Some(sample) = self.doc.samples.get(index).cloned() else {
            return;
        };
        let to = BlendSample {
            clip,
            clip_name: None,
            ..sample
        };
        if self.fresh.is_some_and(|fresh| fresh.index == index) {
            self.doc.samples[index] = to;
            self.recompile();
            self.settle_fresh();
        } else {
            self.set_sample(index, to, "Set sample clip");
        }
    }

    fn new_sample(&self, p: [f32; 2], snap: bool) -> BlendSample {
        let p = self.snap_point(p, snap);
        let y = if self.doc.is_2d() {
            p[1]
        } else {
            (self.doc.axes[1].min + self.doc.axes[1].max) * 0.5
        };
        BlendSample::new(p[0], y, "")
    }

    /// Append a sample at `p` (snapped unless bypassed) and select it; the
    /// clip is picked afterwards in the details column.
    pub fn add_sample_at(&mut self, p: [f32; 2], snap: bool) -> usize {
        self.settle_fresh();
        let sample = self.new_sample(p, snap);
        let index = self.doc.samples.len();
        self.doc.samples.push(sample.clone());
        self.commit(BlendSpaceEdit::AddSample { index, sample });
        self.selection = Some(index);
        index
    }

    /// Place the preview point, clamped to the axis ranges.
    pub fn set_preview(&mut self, p: [f32; 2]) {
        self.preview_point = Some(self.snap_point(p, false));
    }

    pub fn clear_preview(&mut self) {
        self.preview_point = None;
        self.preview_drag = false;
    }

    /// The samples the preview blends and their weights (document indices), empty without
    /// a compiled space.
    pub fn preview_weights(&self) -> Vec<(usize, f32)> {
        let p = self.preview_input();
        match (&self.played, &self.compiled) {
            (Some(played), _) => {
                let weights = played.compiled.as_ref().map(|space| space.weights(p));
                let weights = weights.map(|it| it.as_slice().to_vec()).unwrap_or_default();
                let place = |(at, weight): (usize, f32)| (played.index[at], weight);
                weights.into_iter().map(place).collect()
            }
            (None, Ok(space)) => space.weights(p).as_slice().to_vec(),
            (None, Err(_)) => Vec::new(),
        }
    }

    /// `true` while a canvas gesture owns the pointer.
    pub fn gesture_in_flight(&self) -> bool {
        self.drag.is_some() || self.preview_drag
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), crate::engine::utils::clock::now()));
    }

    // ── document edits (apply + one undo entry each) ─────────────────────

    /// Flip 1D ↔ 2D. Only `axis_count` changes: `y` stays on every sample.
    pub fn set_axis_count(&mut self, to: u32) {
        let to = to.clamp(1, 2);
        let from = self.doc.axis_count;
        if from == to {
            return;
        }
        self.doc.axis_count = to;
        self.commit(BlendSpaceEdit::SetAxisCount { from, to });
    }

    /// Replace axis `axis` with `to` under `label` ("Set Axis Name", ...).
    pub fn set_axis(&mut self, axis: usize, to: BlendAxis, label: &str) {
        let Some(from) = self.doc.axes.get(axis).cloned() else {
            return;
        };
        if from == to {
            return;
        }
        self.doc.axes[axis] = to;
        self.record_axis(axis, from, label);
    }

    /// The doc already holds the new axis; record the entry against `from`.
    pub fn record_axis(&mut self, axis: usize, from: BlendAxis, label: &str) {
        let Some(to) = self.doc.axes.get(axis).cloned() else {
            return;
        };
        if from == to {
            return;
        }
        self.commit(BlendSpaceEdit::SetAxis {
            axis,
            from,
            to,
            label: label.into(),
        });
    }

    pub fn set_smoothing(&mut self, to: f32) {
        let from = self.doc.input_smoothing;
        self.doc.input_smoothing = to;
        self.record_smoothing(from);
    }

    pub fn record_smoothing(&mut self, from: f32) {
        let to = self.doc.input_smoothing;
        if from != to {
            self.commit(BlendSpaceEdit::SetSmoothing { from, to });
        }
    }

    /// Append a sample at the axis midpoint (both axes, so a later 2D flip
    /// finds it centred). Returns its index.
    #[cfg(test)]
    pub fn add_sample(&mut self) -> usize {
        let mid = |a: &BlendAxis| (a.min + a.max) * 0.5;
        self.add_sample_at([mid(&self.doc.axes[0]), mid(&self.doc.axes[1])], false)
    }

    pub fn remove_sample(&mut self, index: usize) {
        if self.fresh.is_some_and(|fresh| fresh.index == index) {
            return self.take_back_fresh();
        }
        self.settle_fresh();
        if index >= self.doc.samples.len() {
            return;
        }
        let sample = self.doc.samples.remove(index);
        self.commit(BlendSpaceEdit::RemoveSample { index, sample });
    }

    pub fn delete_selection(&mut self) {
        if let Some(i) = self.selection.take() {
            self.remove_sample(i);
        }
    }

    pub fn set_sample(&mut self, index: usize, to: BlendSample, label: &str) {
        let Some(from) = self.doc.samples.get(index).cloned() else {
            return;
        };
        if from == to {
            return;
        }
        self.doc.samples[index] = to;
        self.record_sample(index, from, label);
    }

    /// The doc already holds the new sample; record the entry against `from`.
    pub fn record_sample(&mut self, index: usize, from: BlendSample, label: &str) {
        let Some(to) = self.doc.samples.get(index).cloned() else {
            return;
        };
        if from == to {
            return;
        }
        self.commit(BlendSpaceEdit::SetSample {
            index,
            from,
            to,
            label: label.into(),
        });
    }

    // ── field gestures (panel helpers, pixel-free) ───────────────────────

    /// Fold one frame of a numeric widget into a gesture. `before`/`after`
    /// are the value going in and coming out of the widget, `pressed` whether
    /// the widget is being scrubbed. A scrub reports `Live` until release,
    /// then one `Commit` from the pre-drag value; a typed or stepped value
    /// commits at once.
    pub fn numeric_event(
        &mut self,
        field: Field,
        before: f32,
        after: f32,
        pressed: bool,
    ) -> FieldEvent {
        let active = self.field_drag.filter(|(f, _)| *f == field).map(|(_, v)| v);
        if pressed {
            if after != before && active.is_none() {
                self.field_drag = Some((field, before));
            }
            return if after != before {
                FieldEvent::Live(after)
            } else {
                FieldEvent::None
            };
        }
        if let Some(from) = active {
            self.field_drag = None;
            return if from != after {
                FieldEvent::Commit { from, to: after }
            } else {
                FieldEvent::None
            };
        }
        if after != before {
            FieldEvent::Commit {
                from: before,
                to: after,
            }
        } else {
            FieldEvent::None
        }
    }

    /// The buffer a text field should show this frame: the live one while it
    /// is being typed into, else the document value.
    pub fn text_buffer(&self, field: Field, current: &str) -> String {
        match &self.field_text {
            Some((f, b)) if *f == field => b.clone(),
            _ => current.to_string(),
        }
    }

    /// Fold one frame of a text widget into a gesture. Holds the buffer while
    /// focused; returns the new value once on Enter or click-away (Escape
    /// drops it), and nothing when it equals `current`.
    pub fn text_event(
        &mut self,
        field: Field,
        current: &str,
        buf: String,
        focused: bool,
        submitted: bool,
        cancelled: bool,
    ) -> Option<String> {
        let was_active = self.field_text.as_ref().is_some_and(|(f, _)| *f == field);
        if focused && !submitted && !cancelled {
            self.field_text = Some((field, buf));
            return None;
        }
        if was_active {
            self.field_text = None;
        }
        if (was_active || submitted) && !cancelled && buf != current {
            Some(buf)
        } else {
            None
        }
    }

    /// Clip names inside the container at content-relative `clip`, loaded on
    /// first ask. Empty when the file is missing or unreadable.
    pub fn clip_names(&mut self, clip: &str) -> &[String] {
        if !self.clip_names.contains_key(clip) {
            let clips = read_anim(&AssetFiles::game(), clip).map(|(_, clips)| clips);
            let names = clips.unwrap_or_default().into_iter().map(|c| c.name);
            let names = names.collect();
            self.clip_names.insert(clip.to_string(), names);
        }
        self.clip_names.get(clip).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Forget what was read from the clips and models in `changed`, by their
    /// `content_key`.
    pub fn forget_files(&mut self, changed: &BTreeSet<String>) {
        let is_other = |clip: &String| changed.contains(&content_key(clip));
        self.clip_names.retain(|clip, _| !is_other(clip));
        self.preview_stale |= self.preview.forget_files(changed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> BlendSpaceEditorState {
        let mut doc = BlendSpaceDoc::default();
        doc.samples
            .push(BlendSample::new(0.0, 0.0, "anims/idle.anim"));
        doc.samples
            .push(BlendSample::new(1.0, 0.5, "anims/run.anim"));
        BlendSpaceEditorState::from_doc(doc, "blendspaces/t.blendspace")
    }

    #[test]
    fn a_heading_puts_the_rows_in_order_and_the_samples_keep_their_places() {
        let mut s = state();
        s.doc
            .samples
            .push(BlendSample::new(0.4, 0.0, "anims/walk.anim"));
        s.doc.samples[0].rate_scale = 2.0;
        assert_eq!(s.rows(false), [0, 1, 2]);
        s.sort_by(SortBy::X);
        assert_eq!(s.rows(false), [0, 2, 1]);
        s.sort_by(SortBy::X);
        assert_eq!(s.rows(false), [1, 2, 0]);
        // The third click is the order of the file again.
        s.sort_by(SortBy::X);
        assert_eq!((s.sort, s.rows(false)), (None, vec![0, 1, 2]));
        s.sort_by(SortBy::Rate);
        assert_eq!(
            s.rows(false),
            [1, 2, 0],
            "two of one rate stay as in the file"
        );
        // A line has no second axis.
        s.sort = Some((SortBy::Y, true));
        assert_eq!(s.rows(false), [0, 1, 2]);
        // While somebody types no row leaves the caret, and a new sample is there at once.
        s.sort = Some((SortBy::X, false));
        assert_eq!(s.rows(false), [0, 2, 1]);
        s.doc.samples[0].x = 9.0;
        assert_eq!(s.rows(true), [0, 2, 1]);
        assert_eq!(s.rows(false), [2, 1, 0]);
        s.doc
            .samples
            .push(BlendSample::new(0.1, 0.0, "anims/walk.anim"));
        assert_eq!(s.rows(true), [3, 2, 1, 0]);
    }

    #[test]
    fn edits_mark_dirty_and_undo_redo_restore_exactly() {
        let mut s = state();
        let clean = s.doc.clone();
        assert!(!s.dirty);

        let mut axis = s.doc.axes[0].clone();
        axis.name = "Velocity".into();
        s.set_axis(0, axis, "Set Axis Name");
        s.set_smoothing(0.25);
        let i = s.add_sample();
        assert_eq!(s.doc.samples[i].x, 0.5, "appended at the axis midpoint");
        let mut moved = s.doc.samples[0].clone();
        moved.x = 0.3;
        s.set_sample(0, moved, "Move Sample");
        s.remove_sample(1);
        assert!(s.dirty);
        assert_eq!(s.stack.undo_len(), 5);
        assert_eq!(s.stack.undo_description().as_deref(), Some("Delete Sample"));
        let edited = s.doc.clone();

        for _ in 0..5 {
            s.undo();
        }
        assert_eq!(s.doc, clean);
        assert!(!s.dirty, "walked back to the save point");
        for _ in 0..5 {
            s.redo();
        }
        assert_eq!(s.doc, edited);
        assert!(s.dirty);
    }

    #[test]
    fn same_value_records_nothing() {
        let mut s = state();
        let axis = s.doc.axes[0].clone();
        s.set_axis(0, axis, "Set Axis Name");
        s.set_smoothing(0.0);
        let same = s.doc.samples[0].clone();
        s.set_sample(0, same, "Move Sample");
        assert!(!s.stack.can_undo());
        assert!(!s.dirty);
    }

    #[test]
    fn axis_toggle_preserves_y() {
        let mut s = state();
        s.set_axis_count(2);
        assert!(s.doc.is_2d());
        assert_eq!(s.doc.samples[1].y, 0.5);
        s.set_axis_count(1);
        assert!(!s.doc.is_2d());
        assert_eq!(s.doc.samples[1].y, 0.5, "hidden, not lost");
        assert_eq!(s.stack.undo_description().as_deref(), Some("One Axis"));
        s.set_axis_count(1);
        assert_eq!(s.stack.undo_len(), 2, "a no-op flip records nothing");
    }

    #[test]
    fn compiled_tracks_the_document() {
        let mut s = state();
        assert!(s.compiled.is_ok());
        s.remove_sample(1);
        s.remove_sample(0);
        assert_eq!(
            s.compiled.as_ref().err().map(String::as_str),
            Some("no samples")
        );
        s.undo();
        assert!(s.compiled.is_ok());
    }

    #[test]
    fn save_round_trips_and_clears_dirty() {
        let dir = std::env::temp_dir().join(format!("blend_space_editor_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let path = dir.join("t.blendspace");

        let mut s = state();
        s.set_axis_count(2);
        let sample = s.add_sample();
        assert!(s.save(&path).is_err());
        assert!(!path.exists());
        let mut with_clip = s.doc.samples[sample].clone();
        with_clip.clip = "anims/walk.anim".into();
        s.set_sample(sample, with_clip, "Set sample clip");
        assert!(s.dirty);
        s.save(&path).expect("save");
        assert!(!s.dirty);
        assert!(s.last_saved_at.is_some());

        let reopened = BlendSpaceEditorState::open(&path, "t.blendspace").expect("open");
        assert_eq!(reopened.doc, s.doc);

        // Undo past the save point is dirty again; redo back to it is clean.
        s.undo();
        assert!(s.dirty);
        s.redo();
        assert!(!s.dirty);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn numeric_gesture_is_one_commit_from_the_pre_drag_value() {
        let mut s = state();
        let f = Field::SampleX(0);
        assert_eq!(s.numeric_event(f, 0.0, 0.0, true), FieldEvent::None);
        assert_eq!(s.numeric_event(f, 0.0, 0.1, true), FieldEvent::Live(0.1));
        assert_eq!(s.numeric_event(f, 0.1, 0.4, true), FieldEvent::Live(0.4));
        assert_eq!(
            s.numeric_event(f, 0.4, 0.4, false),
            FieldEvent::Commit { from: 0.0, to: 0.4 }
        );
        // A typed value commits at once.
        assert_eq!(
            s.numeric_event(f, 0.4, 2.0, false),
            FieldEvent::Commit { from: 0.4, to: 2.0 }
        );
        // A scrub that returns to where it started records nothing.
        assert_eq!(s.numeric_event(f, 2.0, 2.5, true), FieldEvent::Live(2.5));
        assert_eq!(s.numeric_event(f, 2.5, 2.0, true), FieldEvent::Live(2.0));
        assert_eq!(s.numeric_event(f, 2.0, 2.0, false), FieldEvent::None);
    }

    #[test]
    fn text_gesture_commits_on_end_edit_only() {
        let mut s = state();
        let f = Field::AxisName(0);
        assert_eq!(
            s.text_event(f, "Speed", "Sp".into(), true, false, false),
            None
        );
        assert_eq!(s.text_buffer(f, "Speed"), "Sp");
        assert_eq!(
            s.text_event(f, "Speed", "Spe".into(), true, false, false),
            None
        );
        // Click-away commits.
        assert_eq!(
            s.text_event(f, "Speed", "Spe".into(), false, false, false),
            Some("Spe".into())
        );
        assert_eq!(s.text_buffer(f, "Spe"), "Spe");
        // Escape drops.
        assert_eq!(
            s.text_event(f, "Spe", "Sx".into(), true, false, false),
            None
        );
        assert_eq!(
            s.text_event(f, "Spe", "Sx".into(), false, false, true),
            None
        );
        // Enter commits; unchanged text is not an edit.
        assert_eq!(
            s.text_event(f, "Spe", "Spe".into(), true, true, false),
            None
        );
        assert_eq!(
            s.text_event(f, "Spe", "Run".into(), true, true, false),
            Some("Run".into())
        );
    }
}

/// The samples that have a clip, if one has none.
fn played(doc: &BlendSpaceDoc) -> Option<Played> {
    let has_clip = |at: &usize| !doc.samples[*at].clip.is_empty();
    let index: Vec<usize> = (0..doc.samples.len()).filter(has_clip).collect();
    if index.len() == doc.samples.len() {
        return None;
    }
    let doc = BlendSpaceDoc {
        samples: index.iter().map(|at| doc.samples[*at].clone()).collect(),
        ..doc.clone()
    };
    Some(Played {
        compiled: BlendSpace::compile(&doc),
        doc,
        index,
    })
}

/// Which entity a blend space tab previews on: the first selected entity
/// that has an animation runtime, else the first runtime whose plan
/// references this blend space. `runtimes` is `(entity bits, references
/// this space)` in world order; `selected` is the scene selection.
pub fn resolve_blend_space_bind(selected: &[u64], runtimes: &[(u64, bool)]) -> Option<u64> {
    selected
        .iter()
        .copied()
        .find(|s| runtimes.iter().any(|(id, _)| id == s))
        .or_else(|| runtimes.iter().find(|(_, refs)| *refs).map(|(id, _)| *id))
}

#[cfg(test)]
mod canvas_tests {
    use super::*;

    fn state() -> BlendSpaceEditorState {
        let mut doc = BlendSpaceDoc::default();
        doc.axis_count = 2;
        doc.axes[0] = BlendAxis::new("Speed", 0.0, 6.0);
        doc.axes[0].grid_divisions = 6;
        doc.axes[1] = BlendAxis::new("Direction", -1.0, 1.0);
        doc.axes[1].grid_divisions = 4;
        doc.samples.push(BlendSample::new(0.0, 0.0, "a.anim"));
        doc.samples.push(BlendSample::new(6.0, -1.0, "b.anim"));
        doc.samples.push(BlendSample::new(6.0, 1.0, "c.anim"));
        BlendSpaceEditorState::from_doc(doc, "blendspaces/t.blendspace")
    }

    #[test]
    fn drag_commits_one_snapped_move_on_release() {
        let mut s = state();
        s.begin_drag(0);
        assert_eq!(s.selection, Some(0));
        s.drag_to([1.3, 0.2], true);
        s.drag_to([2.6, 0.4], true);
        assert_eq!(
            (s.doc.samples[0].x, s.doc.samples[0].y),
            (3.0, 0.5),
            "snapped live"
        );
        assert!(!s.stack.can_undo(), "nothing recorded mid-drag");
        s.end_drag();
        assert_eq!(s.stack.undo_len(), 1);
        assert_eq!(s.stack.undo_description().as_deref(), Some("Move Sample"));
        s.undo();
        assert_eq!((s.doc.samples[0].x, s.doc.samples[0].y), (0.0, 0.0));

        // Shift bypasses the grid but still clamps to the axes; Escape restores.
        s.begin_drag(1);
        s.drag_to([7.0, -0.37], false);
        assert_eq!((s.doc.samples[1].x, s.doc.samples[1].y), (6.0, -0.37));
        s.cancel_drag();
        assert_eq!((s.doc.samples[1].x, s.doc.samples[1].y), (6.0, -1.0));
        assert_eq!(s.stack.undo_len(), 0);
    }

    #[test]
    fn one_axis_drag_keeps_y() {
        let mut s = state();
        s.doc.axis_count = 1;
        s.begin_drag(2);
        s.drag_to([2.0, 0.0], true);
        assert_eq!((s.doc.samples[2].x, s.doc.samples[2].y), (2.0, 1.0));
    }

    #[test]
    fn toolbar_adds_at_the_preview_or_in_a_gap() {
        let mut s = state();
        s.add_at_preview([0.0, 0.0]);
        assert_eq!(s.doc.samples[3].x, 3.0);
        s.add_at_preview([4.5, 0.0]);
        assert_eq!(s.doc.samples[4].x, 4.5);
        s.add_at_preview([3.0, 0.0]);
        assert_eq!(s.doc.samples[5].x, 1.5);
    }

    #[test]
    fn add_sample_here_lands_on_the_click_selected() {
        let mut s = state();
        let i = s.add_sample_at([2.6, 0.3], true);
        assert_eq!(i, 3);
        assert_eq!(s.selection, Some(3));
        assert_eq!((s.doc.samples[3].x, s.doc.samples[3].y), (3.0, 0.5));
        assert_eq!(s.stack.undo_description().as_deref(), Some("Add Sample"));
        let j = s.add_sample_at([2.6, 0.3], false);
        assert_eq!((s.doc.samples[j].x, s.doc.samples[j].y), (2.6, 0.3));
        s.undo();
        s.undo();
        assert_eq!(s.doc.samples.len(), 3);
    }

    #[test]
    fn a_new_sample_is_recorded_once_and_esc_leaves_nothing() {
        let mut s = state();
        let i = s.begin_sample_at([2.6, 0.3], true);
        assert_eq!(s.fresh.map(|fresh| fresh.index), Some(i));
        assert_eq!(s.selection, Some(i));
        assert!(!s.dirty && !s.stack.can_undo(), "it waits for its clip");
        s.take_back_fresh();
        assert_eq!(s.doc.samples.len(), 3);
        assert!(!s.dirty && !s.stack.can_undo() && s.fresh.is_none());

        let i = s.begin_sample_at([2.6, 0.3], true);
        s.set_clip(i, "d.anim".into());
        assert!(s.fresh.is_none() && s.dirty);
        assert_eq!(
            s.stack.undo_len(),
            1,
            "the sample and its clip are one step"
        );
        assert_eq!(s.stack.undo_description().as_deref(), Some("Add Sample"));
        s.undo();
        assert_eq!(s.doc.samples.len(), 3);
        s.redo();
        assert_eq!(s.doc.samples[3].clip, "d.anim");

        assert_eq!(s.reveal, Some(i), "the list of samples goes to it");

        // Left without a clip, by a click elsewhere or the next edit: it stays, as one step.
        let j = s.begin_sample_at([1.0, 0.0], true);
        s.remove_sample(0);
        assert!(s.fresh.is_none());
        assert_eq!(s.stack.undo_len(), 3);
        assert!(s.doc.samples[j - 1].clip.is_empty());
    }

    #[test]
    fn a_sample_without_a_clip_leaves_the_preview_as_it_was() {
        let mut s = state();
        s.set_preview([4.0, 0.0]);
        let before = s.preview_weights();
        s.begin_sample_at([3.0, 0.0], true);
        assert_eq!(s.preview_weights(), before, "the new sample is not blended");
        s.take_back_fresh();
        assert_eq!(s.preview_weights(), before);
    }

    #[test]
    fn the_reason_beside_save_names_the_sample() {
        let mut s = state();
        assert_eq!(s.save_blocked(), None);
        s.doc.samples[1].clip.clear();
        let why = s.save_blocked();
        assert_eq!(why.as_deref(), Some("Sample 2 needs a clip"));
        s.doc.samples[0].clip.clear();
        let why = s.save_blocked();
        assert_eq!(why.as_deref(), Some("2 samples need a clip"));
        s.show_missing_clip();
        assert_eq!((s.selection, s.wants_clip), (Some(0), Some(0)));
        s.doc.samples.clear();
        s.recompile();
        let why = s.save_blocked();
        assert_eq!(why.as_deref(), Some("The blend space has no samples"));
    }

    #[test]
    fn two_samples_at_one_place_are_named() {
        let mut s = state();
        assert_eq!(s.problem(), None);
        s.add_sample_at([6.0, 1.0], true);
        let problem = s.problem().expect("a problem");
        assert!(
            problem.starts_with("Samples 3 and 4 are at the same place"),
            "{problem}"
        );
    }

    #[test]
    fn preview_point_clamps_and_reports_the_compiled_weights() {
        let mut s = state();
        s.set_preview([9.0, -3.0]);
        assert_eq!(s.preview_point, Some([6.0, -1.0]));
        s.set_preview([4.0, 0.0]);
        let ws = s.preview_weights();
        let expect = s.compiled.as_ref().expect("compiled").weights([4.0, 0.0]);
        assert_eq!(ws, expect.as_slice().to_vec());
        assert!((ws.iter().map(|w| w.1).sum::<f32>() - 1.0).abs() < 1e-5);
        // Nobody moved it: it rests at 0, where the first sample is, and says so.
        s.clear_preview();
        assert_eq!(s.preview_input(), [0.0, 0.0]);
        assert_eq!(s.preview_weights(), [(0, 1.0)]);
    }

    #[test]
    fn the_preview_rests_at_zero_or_where_the_samples_are_nearest_to_it() {
        // 0 is out of the range of the first axis, and no sample is at its low end.
        let mut s = state();
        s.doc.axes[0] = BlendAxis::new("Speed", 2.0, 6.0);
        for (sample, x) in s.doc.samples.iter_mut().zip([4.0, 6.0, 6.0]) {
            sample.x = x;
        }
        s.recompile();
        assert_eq!(s.preview_input(), [4.0, 0.0]);
        assert_eq!(s.preview_weights(), [(0, 1.0)]);
        // One axis: the other value of a sample is not in it.
        s.doc.axis_count = 1;
        s.doc.samples[0].y = 0.5;
        s.recompile();
        assert_eq!(s.preview_input(), [4.0, 0.0]);
        // Nothing to blend: 0, or the end of the range that is nearest to it.
        s.doc.samples.clear();
        s.recompile();
        assert_eq!(s.preview_input(), [2.0, 0.0]);
    }

    #[test]
    fn binding_prefers_a_selected_runtime_then_the_first_referencing_plan() {
        let rts = [(1, false), (2, true), (3, true)];
        assert_eq!(
            resolve_blend_space_bind(&[1], &rts),
            Some(1),
            "selected runtime wins even without a reference"
        );
        assert_eq!(resolve_blend_space_bind(&[9, 3], &rts), Some(3));
        assert_eq!(
            resolve_blend_space_bind(&[9], &rts),
            Some(2),
            "first plan that references the space"
        );
        assert_eq!(resolve_blend_space_bind(&[], &[(1, false)]), None);
    }
}
