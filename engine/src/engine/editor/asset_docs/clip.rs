//! What is open in the tab of an animation: its clips, the markers on them with their history,
//! and the moment that is shown. A marker tells a graph that this moment has come.
//! `clip_crusty` draws it, `clip_preview` has the character.

use std::time::Instant;

use super::clip_preview::ClipPreview;
use super::timeline::Seen;
use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::assets::import::{self, asset_label};
use crate::engine::assets::model_loader::{AnimEventMarker, RawAnimationClip};
use crate::engine::editor::edit_stack::{EditStack, ReversibleEdit};
use crate::engine::utils::clock;

/// What Mixamo calls every clip.
const NO_NAME: &str = "mixamo.com";
/// The name of a new marker, until the user types another one.
const NEW_MARKER: &str = "New marker";

/// What a step does, and to which marker if it can go on for some frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MarkerChange {
    Add,
    Delete,
    Move(usize),
    Rename(usize),
}

pub struct MarkerEdit {
    clip: usize,
    what: MarkerChange,
    before: Vec<AnimEventMarker>,
    after: Vec<AnimEventMarker>,
}

impl ReversibleEdit for MarkerEdit {
    type Doc = Vec<RawAnimationClip>;

    fn apply(&self, clips: &mut Self::Doc) {
        clips[self.clip].events = self.after.clone();
    }

    fn revert(&self, clips: &mut Self::Doc) {
        clips[self.clip].events = self.before.clone();
    }

    fn description(&self) -> String {
        match self.what {
            MarkerChange::Add => "Add Marker",
            MarkerChange::Delete => "Delete Marker",
            MarkerChange::Move(_) => "Move Marker",
            MarkerChange::Rename(_) => "Rename Marker",
        }
        .into()
    }
}

/// A flag under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grab {
    pub marker: usize,
    /// Where the button went down.
    pub from: f32,
    /// From the pole of the flag to there.
    pub offset: f32,
    /// A click alone moves nothing.
    pub moves: bool,
}

pub struct ClipDoc {
    /// Of the `.anim` or of the source, below the content folder.
    pub path: String,
    files: AssetFiles,
    bones: Vec<String>,
    /// Never empty.
    clips: Vec<RawAnimationClip>,
    /// The name and the markers of each clip as they are in the file, which can have other
    /// clips by now.
    saved: Vec<(String, Vec<AnimEventMarker>)>,
    shown: usize,
    stack: EditStack<MarkerEdit>,
    /// Goes on until the button is up or the field is left.
    open_step: Option<MarkerChange>,
    selected: Option<usize>,
    /// The one whose name is to be typed next: it is new.
    pub to_name: Option<usize>,
    /// The row of the selected one is to come into sight.
    pub reveals: bool,
    pub grab: Option<Grab>,
    pub seen: Seen,
    /// The second that is shown.
    pub now: f32,
    pub is_playing: bool,
    pub is_looped: bool,
    /// Where the menu of the timeline was opened, in seconds.
    pub menu_at: f32,
    last_frame: Option<Instant>,
    pub preview: ClipPreview,
    /// The tab was drawn, so it wants a picture.
    pub is_drawn: bool,
    /// The pointer is over the timeline and not over the character: keys and hints are for that.
    pub is_over_line: bool,
    /// Another program changed the markers, and here are changes that are not saved.
    pub changed_on_disk: bool,
    /// The file changed and cannot be read any more.
    pub problem: Option<String>,
}

impl ClipDoc {
    pub fn open(files: AssetFiles, path: &str) -> Result<Self, String> {
        let (bones, clips) = read(&files, path)?;
        Ok(Self {
            path: path.into(),
            files,
            bones,
            saved: saved_of(&clips),
            clips,
            shown: 0,
            stack: EditStack::new(),
            open_step: None,
            selected: None,
            to_name: None,
            reveals: false,
            grab: None,
            seen: Seen::default(),
            now: 0.0,
            is_playing: true,
            is_looped: true,
            menu_at: 0.0,
            last_frame: None,
            preview: ClipPreview::default(),
            is_drawn: false,
            is_over_line: false,
            changed_on_disk: false,
            problem: None,
        })
    }

    /// With the markers of a [copy](Self::text) that were not saved.
    pub fn restore(files: AssetFiles, path: &str, text: &str) -> Result<Self, String> {
        let mut doc = Self::open(files, path)?;
        let copy: Vec<(String, Vec<AnimEventMarker>)> =
            ron::from_str(text).map_err(|e| e.to_string())?;
        let names = copy.iter().map(|(name, _)| name);
        if !names.eq(doc.clips.iter().map(|clip| &clip.name)) {
            return Err("the file has other clips now".into());
        }
        for (clip, (_, events)) in doc.clips.iter_mut().zip(copy) {
            clip.events = events;
        }
        Ok(doc)
    }

    /// The name and the markers of each clip, for a copy.
    pub fn text(&self) -> Result<String, String> {
        let clips = self.clips.iter();
        let clips: Vec<_> = clips.map(|clip| (&clip.name, &clip.events)).collect();
        ron::to_string(&clips).map_err(|e| e.to_string())
    }

    pub fn stack(&self) -> &EditStack<MarkerEdit> {
        &self.stack
    }

    /// Whether the markers are others than in the file, however they came to be so.
    pub fn is_dirty(&self) -> bool {
        let names = self.clips.iter().map(|clip| &clip.name);
        let in_file: Vec<&[AnimEventMarker]> = match names.eq(self.saved.iter().map(|it| &it.0)) {
            true => self.saved.iter().map(|it| &*it.1).collect(),
            // Each by its name: a clip that the file has lost has no markers there.
            false => {
                let saved = |clip: &RawAnimationClip| {
                    let saved = self.saved.iter().find(|it| it.0 == clip.name);
                    saved.map_or(&[][..], |it| &it.1)
                };
                self.clips.iter().map(saved).collect()
            }
        };
        let now = self.clips.iter().map(|clip| &*clip.events);
        !now.eq(in_file)
    }

    /// Writes the `.anim`, or the `.import` file of the source.
    pub fn save(&mut self) -> Result<(), String> {
        self.end_step();
        import::save_events(&self.files, &self.path, &self.bones, &self.clips)
            .map_err(|e| e.to_string())?;
        self.saved = saved_of(&self.clips);
        self.stack.mark_saved();
        self.changed_on_disk = false;
        Ok(())
    }

    /// The names that graphs know the clips by.
    pub fn assets(&self) -> Vec<String> {
        if !import::is_source(&self.path) {
            return vec![self.path.clone()];
        }
        let clips = self.clips.iter();
        let names = clips.map(|clip| import::clip_asset(&self.path, &clip.name));
        names.collect()
    }

    pub fn undo(&mut self) {
        self.step(|stack, clips| stack.undo(clips));
    }

    pub fn redo(&mut self) {
        self.step(|stack, clips| stack.redo(clips));
    }

    fn step(
        &mut self,
        go: impl FnOnce(&mut EditStack<MarkerEdit>, &mut Vec<RawAnimationClip>) -> Option<String>,
    ) {
        self.end_step();
        let before = markers_of(&self.clips);
        go(&mut self.stack, &mut self.clips);
        // The step may be one of a clip that is not shown.
        let mut both = self.clips.iter().zip(&before);
        if let Some(changed) = both.position(|(clip, before)| clip.events != *before) {
            self.show_clip(changed);
        }
        if before[self.shown].len() != self.markers().len() {
            self.select(None);
        }
    }

    pub fn clip(&self) -> &RawAnimationClip {
        &self.clips[self.shown]
    }

    pub fn shown(&self) -> usize {
        self.shown
    }

    pub fn show_clip(&mut self, clip: usize) {
        if clip == self.shown || clip >= self.clips.len() {
            return;
        }
        self.end_step();
        self.shown = clip;
        self.now = 0.0;
        self.seen = Seen::default();
        self.select(None);
    }

    /// What to call each clip.
    pub fn names(&self) -> Vec<&str> {
        let file = asset_label(&self.path);
        let names = self.clips.iter().map(|clip| match clip.name.trim() {
            "" | NO_NAME => file,
            name => name,
        });
        names.collect()
    }

    pub fn length(&self) -> f32 {
        self.clip().duration_seconds
    }

    /// How many bones the clip moves.
    pub fn count_moved(&self) -> usize {
        self.clip().channels.len()
    }

    pub fn markers(&self) -> &[AnimEventMarker] {
        &self.clip().events
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn select(&mut self, marker: Option<usize>) {
        self.selected = marker;
        self.to_name = None;
        self.grab = None;
    }

    /// Selects a marker, and shows its moment.
    pub fn go_to(&mut self, marker: usize) {
        let Some(time) = self.markers().get(marker).map(|it| it.time_seconds) else {
            return;
        };
        self.reveals |= self.selected != Some(marker);
        self.selected = Some(marker);
        self.scrub(time);
    }

    /// Selects the marker that is made. Its name waits to be typed.
    pub fn add_marker(&mut self, time: f32) {
        self.end_step();
        let time = self.inside(time);
        let at = self
            .markers()
            .partition_point(|marker| marker.time_seconds <= time);
        let marker = AnimEventMarker {
            time_seconds: time,
            name: self.free_name(),
        };
        self.edit(MarkerChange::Add, |markers| markers.insert(at, marker));
        self.select(None);
        self.go_to(at);
        self.to_name = Some(at);
    }

    /// `New marker`, `New marker 2` and so on: two of the same name cannot be told apart.
    fn free_name(&self) -> String {
        let is_free = |name: &String| self.markers().iter().all(|it| it.name != *name);
        let more = (2..).map(|count| format!("{NEW_MARKER} {count}"));
        let mut names = std::iter::once(NEW_MARKER.to_string()).chain(more);
        names.find(is_free).unwrap_or_default()
    }

    pub fn delete_marker(&mut self, marker: usize) {
        self.end_step();
        if marker >= self.markers().len() {
            return;
        }
        self.edit(MarkerChange::Delete, |markers| {
            markers.remove(marker);
        });
        self.select(None);
    }

    pub fn move_marker(&mut self, marker: usize, time: f32) {
        let time = self.inside(time);
        self.edit(MarkerChange::Move(marker), |markers| {
            if let Some(marker) = markers.get_mut(marker) {
                marker.time_seconds = time;
            }
        });
    }

    pub fn rename_marker(&mut self, marker: usize, name: String) {
        self.edit(MarkerChange::Rename(marker), |markers| {
            if let Some(marker) = markers.get_mut(marker) {
                marker.name = name;
            }
        });
    }

    /// The name that is being typed is not wanted: it is the one from before again.
    pub fn cancel_rename(&mut self, marker: usize) {
        if self.open_step == Some(MarkerChange::Rename(marker)) {
            self.undo();
        }
    }

    /// In whole milliseconds, which is finer than any pointer.
    fn inside(&self, time: f32) -> f32 {
        ((time * 1000.0).round() / 1000.0).clamp(0.0, self.length())
    }

    fn edit(&mut self, what: MarkerChange, change: impl FnOnce(&mut Vec<AnimEventMarker>)) {
        let markers = &mut self.clips[self.shown].events;
        let before = markers.clone();
        change(markers);
        if *markers == before {
            return;
        }
        let after = markers.clone();
        if self.open_step == Some(what) {
            if let Some(edit) = self.stack.last_unsaved() {
                edit.after = after;
                return;
            }
        }
        let clip = self.shown;
        self.stack.record(MarkerEdit {
            clip,
            what,
            before,
            after,
        });
        let goes_on = matches!(what, MarkerChange::Move(_) | MarkerChange::Rename(_));
        self.open_step = goes_on.then_some(what);
    }

    /// The drag or the typing is over. Only now the markers go in the order of their times:
    /// the one that is dragged keeps its number until then.
    pub fn end_step(&mut self) {
        self.grab = None;
        if !matches!(self.open_step.take(), Some(MarkerChange::Move(_))) {
            return;
        }
        let markers = &mut self.clips[self.shown].events;
        let mut order: Vec<usize> = (0..markers.len()).collect();
        order.sort_by(|a, b| {
            let time = |at: usize| markers[at].time_seconds;
            time(*a).total_cmp(&time(*b))
        });
        *markers = order.iter().map(|at| markers[*at].clone()).collect();
        let selected = self.selected;
        self.selected = selected.and_then(|it| order.iter().position(|at| *at == it));
        if let Some(edit) = self.stack.last_unsaved() {
            edit.after = markers.clone();
        }
    }

    pub fn play_or_pause(&mut self) {
        self.is_playing = !self.is_playing;
        // At the end there is nothing left to see.
        if self.is_playing && self.now >= self.length() {
            self.now = 0.0;
        }
    }

    /// Shows this moment, and stays there.
    pub fn scrub(&mut self, to: f32) {
        self.is_playing = false;
        self.now = to.clamp(0.0, self.length());
    }

    /// Goes on, and poses a character from the project.
    pub fn tick(&mut self, meshes: (u64, impl FnOnce() -> Vec<String>)) {
        let now = clock::now();
        let last = self.last_frame.replace(now);
        let passed = last.map_or(0.0, |last| now.duration_since(last).as_secs_f32());
        // After a pause of the tab it goes on from where it was.
        self.go_on(passed.min(0.1));
        let (path, bones) = (&self.path, &self.bones);
        self.preview
            .update(path, bones, &self.clips, meshes, &self.files);
        self.preview.pose(self.shown, self.now);
    }

    fn go_on(&mut self, seconds: f32) {
        if !self.is_playing {
            return;
        }
        let length = self.length();
        self.now += seconds;
        if self.now >= length {
            if self.is_looped && length > 0.0 {
                self.now %= length;
            } else {
                self.now = length;
                self.is_playing = false;
            }
        }
        self.seen.follow(self.now, length);
    }

    /// Some files are others now, maybe this one or that of the character.
    pub fn files_changed(&mut self, is_changed: impl Fn(&str) -> bool) {
        if self.preview.mesh.as_deref().is_some_and(&is_changed) {
            self.preview.forget();
        }
        if is_changed(&self.path) || self.assets().iter().any(|asset| is_changed(asset)) {
            self.file_changed();
        }
    }

    fn file_changed(&mut self) {
        let (bones, mut clips) = match read(&self.files, &self.path) {
            Ok(new) => new,
            Err(why) => {
                let why = format!("The file changed and cannot be read: {why}");
                self.problem = Some(why);
                return;
            }
        };
        self.problem = None;
        let has_same_names = clips
            .iter()
            .map(|clip| &clip.name)
            .eq(self.clips.iter().map(|clip| &clip.name));
        let is_same = has_same_names && saved_of(&clips) == self.saved;
        if !is_same && self.is_dirty() {
            self.saved = saved_of(&clips);
            self.changed_on_disk = true;
            return;
        }
        if is_same {
            // Only the movement is another one: what is done here stays, with its history.
            for (new, old) in clips.iter_mut().zip(&self.clips) {
                new.events = old.events.clone();
            }
            (self.bones, self.clips) = (bones, clips);
        } else {
            self.take(bones, clips);
        }
        self.preview.forget();
        self.now = self.now.min(self.length());
    }

    /// Instead of what is not saved here.
    pub fn read_again(&mut self) -> Result<(), String> {
        let (bones, clips) = read(&self.files, &self.path)?;
        self.take(bones, clips);
        self.preview.forget();
        Ok(())
    }

    fn take(&mut self, bones: Vec<String>, clips: Vec<RawAnimationClip>) {
        (self.saved, self.bones) = (saved_of(&clips), bones);
        self.clips = clips;
        self.shown = self.shown.min(self.clips.len() - 1);
        self.stack = EditStack::new();
        self.open_step = None;
        self.changed_on_disk = false;
        self.select(None);
    }
}

fn read(files: &AssetFiles, path: &str) -> Result<(Vec<String>, Vec<RawAnimationClip>), String> {
    let (bones, clips) = import::read_clips(files, path).map_err(|e| e.to_string())?;
    match clips.is_empty() {
        true => Err("there is no animation in it".into()),
        false => Ok((bones, clips)),
    }
}

fn markers_of(clips: &[RawAnimationClip]) -> Vec<Vec<AnimEventMarker>> {
    clips.iter().map(|clip| clip.events.clone()).collect()
}

fn saved_of(clips: &[RawAnimationClip]) -> Vec<(String, Vec<AnimEventMarker>)> {
    let clips = clips.iter();
    clips
        .map(|clip| (clip.name.clone(), clip.events.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::assets::mesh_import::{read_anim, write_anim_binary};
    use std::path::PathBuf;

    /// Goes with the test.
    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write(folder: &Folder, clips: &[(&str, &[(f32, &str)])]) {
        let clips: Vec<_> = clips
            .iter()
            .map(|(name, events)| RawAnimationClip {
                name: name.to_string(),
                duration_seconds: 1.0,
                channels: vec![],
                events: events.iter().map(|(at, name)| marker(*at, name)).collect(),
            })
            .collect();
        write_anim_binary(&folder.0.join("a.anim"), &clips, &["root".into()]).expect("written");
    }

    fn marker(time_seconds: f32, name: &str) -> AnimEventMarker {
        AnimEventMarker {
            time_seconds,
            name: name.into(),
        }
    }

    fn of(name: &str, clips: &[(&str, &[(f32, &str)])]) -> (Folder, ClipDoc) {
        let folder = format!("clip_doc_{name}_{}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(folder));
        std::fs::create_dir_all(&folder.0).expect("a folder");
        write(&folder, clips);
        let doc = ClipDoc::open(AssetFiles::in_folder(&folder.0), "a.anim").expect("opened");
        (folder, doc)
    }

    fn names(doc: &ClipDoc) -> Vec<&str> {
        doc.markers().iter().map(|it| it.name.as_str()).collect()
    }

    #[test]
    fn a_drag_past_another_marker_is_one_step() {
        let (_folder, mut doc) = of("drag", &[("Walk", &[(0.2, "left"), (0.6, "right")])]);
        doc.go_to(0);
        for time in [0.3, 0.5, 0.7, 0.9] {
            doc.move_marker(0, time);
        }
        assert_eq!(names(&doc), ["left", "right"], "not while it is dragged");
        doc.end_step();
        assert_eq!(names(&doc), ["right", "left"]);
        assert_eq!(doc.selected(), Some(1), "it is still the same one");
        assert_eq!(doc.stack().undo_len(), 1);
        doc.undo();
        assert_eq!(doc.markers()[0], marker(0.2, "left"));
        assert!(!doc.is_dirty());
        doc.redo();
        assert_eq!(doc.markers()[1], marker(0.9, "left"));
    }

    #[test]
    fn undo_clears_marker() {
        let (_folder, mut doc) = of("selection", &[("Walk", &[(0.2, "A"), (0.6, "B")])]);
        doc.add_marker(0.4);
        doc.undo();
        assert_eq!(doc.selected(), None);
        doc.go_to(1);
        doc.redo();
        assert_eq!(doc.selected(), None);
    }

    #[test]
    fn markers_are_added_named_and_deleted() {
        let (_folder, mut doc) = of("add", &[("Walk", &[(0.2, "left"), (0.6, "right")])]);
        doc.add_marker(0.4);
        assert_eq!((names(&doc)[1], doc.selected()), (NEW_MARKER, Some(1)));
        assert_eq!((doc.now, doc.is_playing), (0.4, false), "it is shown");
        for name in ["j", "ju", "jump"] {
            doc.rename_marker(1, name.into());
        }
        doc.end_step();
        assert_eq!(doc.stack().undo_len(), 2, "all of the typing is one step");
        doc.delete_marker(0);
        assert_eq!(names(&doc), ["jump", "right"]);
        doc.undo();
        doc.undo();
        assert_eq!(names(&doc), ["left", NEW_MARKER, "right"]);
        doc.undo();
        assert!(!doc.is_dirty());
    }

    #[test]
    fn new_markers_have_names_of_their_own_and_wait_for_another() {
        let (_folder, mut doc) = of("names_of_new", &[("Walk", &[(0.2, "left")])]);
        doc.add_marker(0.4);
        assert_eq!((doc.to_name.take(), doc.reveals), (Some(1), true));
        doc.add_marker(0.6);
        assert_eq!(names(&doc), ["left", "New marker", "New marker 2"]);
        doc.delete_marker(2);
        assert_eq!(doc.to_name, None);
        doc.delete_marker(1);
        assert!(!doc.is_dirty(), "the markers are those of the file again");
    }

    #[test]
    fn a_marker_stays_inside_the_clip() {
        let (_folder, mut doc) = of("inside", &[("Walk", &[(0.2, "left")])]);
        doc.move_marker(0, 7.0);
        assert_eq!(doc.markers()[0].time_seconds, 1.0);
        doc.move_marker(0, -1.0);
        assert_eq!(doc.markers()[0].time_seconds, 0.0);
        doc.add_marker(9.0);
        assert_eq!(doc.markers()[1].time_seconds, 1.0);
    }

    #[test]
    fn a_name_that_is_not_wanted_goes_back() {
        let (_folder, mut doc) = of("cancel", &[("Walk", &[(0.2, "left")])]);
        doc.rename_marker(0, "le".into());
        doc.rename_marker(0, "let".into());
        doc.cancel_rename(0);
        assert_eq!(doc.markers()[0].name, "left");
        // Nothing is being typed: a step from before stays.
        doc.rename_marker(0, "right".into());
        doc.end_step();
        doc.cancel_rename(0);
        assert_eq!(doc.markers()[0].name, "right");
    }

    #[test]
    fn undo_shows_the_clip_that_it_changes() {
        let clips: [(&str, &[(f32, &str)]); 2] = [("Walk", &[(0.2, "left")]), ("Run", &[])];
        let (_folder, mut doc) = of("clips", &clips);
        doc.show_clip(1);
        doc.add_marker(0.5);
        doc.show_clip(0);
        doc.undo();
        assert_eq!((doc.shown(), doc.markers().len()), (1, 0));
    }

    #[test]
    fn a_save_writes_the_markers_in_order() {
        let (folder, mut doc) = of("save", &[("Walk", &[(0.6, "right")])]);
        doc.add_marker(0.8);
        doc.move_marker(1, 0.1);
        doc.save().expect("saved");
        assert!(!doc.is_dirty());
        let files = AssetFiles::in_folder(&folder.0);
        let (_, clips) = read_anim(&files, "a.anim").expect("read");
        let written = [marker(0.1, NEW_MARKER), marker(0.6, "right")];
        assert_eq!(clips[0].events, written);
        // The watcher of the files tells of it, too.
        doc.files_changed(|path| path == "a.anim");
        assert!(doc.stack().can_undo(), "the history is still there");
    }

    #[test]
    fn a_file_that_changed_does_not_take_unsaved_work() {
        let (folder, mut doc) = of("changed", &[("Walk", &[(0.6, "right")])]);
        doc.rename_marker(0, "mine".into());
        write(&folder, &[("Walk", &[(0.1, "theirs")])]);
        doc.files_changed(|path| path == "a.anim");
        assert!(doc.changed_on_disk);
        assert_eq!(names(&doc), ["mine"]);
        doc.read_again().expect("read");
        assert_eq!((names(&doc), doc.is_dirty()), (vec!["theirs"], false));
        // Without unsaved work nobody has to be asked.
        write(&folder, &[("Walk", &[(0.1, "again")])]);
        doc.files_changed(|path| path == "a.anim");
        assert_eq!(names(&doc), ["again"]);
    }

    /// The tab has M for a new marker, and here it is the key of the user for Undo.
    #[test]
    fn a_key_does_only_what_the_user_chose() {
        use crate::engine::editor::asset_docs::{asset_doc_panel, AssetDocCtx, AssetDocument};
        use crate::engine::editor::inspector_panel::InspectorPanel;
        use crate::engine::editor::keymap::{Action, Chord, Context, Keymap};
        use crate::engine::editor::panel_input_tests::{Keyed, Screen};
        use crusty_gui::context::Ui;
        use crusty_gui::input::{Key, Modifiers};
        let (_folder, mut doc) = of("keys", &[("Walk", &[])]);
        doc.add_marker(0.2);
        doc.add_marker(0.6);
        let keys = [
            (Action::SAVE, Chord::plain(Key::Delete)),
            (Action::UNDO, Chord::plain(Key::Char('m'))),
            (Action::DELETE, Chord::plain(Key::F(8))),
        ];
        let tab = Keyed::new(AssetDocument::Clip(Box::new(doc)), &keys);
        let Some(mut screen) = Screen::new(tab, |ui, rect, tab, assets| {
            let panel = |ui: &mut Ui, doc: &mut AssetDocument, _: &Keymap| {
                let ctx = AssetDocCtx {
                    doc,
                    texture: None,
                    assets,
                    inspector: &mut InspectorPanel::new(),
                    icons: &Default::default(),
                    used_by: None,
                    focused: true,
                };
                asset_doc_panel(ui, rect, ctx)
            };
            tab.show(ui, Context::Global, panel, AssetDocument::edit);
        }) else {
            return;
        };
        // The name of a new marker has the keys.
        screen.ctx.clear_focus();
        screen.frame(vec![]);
        for (key, left, saves) in [
            (Key::Delete, 2, 1),
            (Key::F(8), 1, 1),
            (Key::Char('m'), 2, 1),
            (Key::Char('m'), 1, 1),
        ] {
            screen.key(key, Modifiers::empty());
            let AssetDocument::Clip(doc) = &screen.state.doc else {
                unreachable!()
            };
            assert_eq!(doc.markers().len(), left, "{key:?}");
            assert_eq!(screen.state.saves, saves, "{key:?}");
        }
    }

    /// Another model took the place of the file, and its animation has another name.
    #[test]
    fn markers_of_a_clip_that_is_gone_stay_unsaved() {
        let folder = format!("clip_doc_gone_{}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(folder));
        // Beside it is the cache.
        let content = folder.0.join("content");
        std::fs::create_dir_all(&content).expect("a folder");
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/../content/Defeated.fbx");
        std::fs::copy(source, content.join("a.fbx")).expect("copied");
        let files = AssetFiles::in_folder(&content);
        import::record_clips(&files, "a.fbx").expect("recorded");
        let mut doc = ClipDoc::open(files, "a.fbx").expect("opened");
        doc.add_marker(0.5);

        let path = content.join("a.fbx.import");
        let other = std::fs::read_to_string(&path).expect("there");
        let other = other.replace("name: \"a\"", "name: \"Run\"");
        std::fs::write(&path, &other).expect("written");
        doc.files_changed(|path| path == "a.fbx");
        let error = doc.save().expect_err("there is no place for it");
        assert!(error.contains("no clip 'a'"), "{error}");
        assert!(doc.is_dirty() && doc.changed_on_disk);
        assert_eq!(std::fs::read_to_string(&path).expect("there"), other);
        // Without them there is nothing to lose.
        doc.delete_marker(0);
        doc.save().expect("saved");
    }

    /// Nobody takes a clip out of the `.import` file whose source has lost it.
    #[test]
    fn markers_of_a_clip_that_only_the_settings_still_have_stay_unsaved() {
        let folder = format!("clip_doc_settings_{}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(folder));
        let content = folder.0.join("content");
        std::fs::create_dir_all(&content).expect("a folder");
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/../content/Defeated.fbx");
        std::fs::copy(source, content.join("a.fbx")).expect("copied");
        let files = AssetFiles::in_folder(&content);
        import::record_clips(&files, "a.fbx").expect("recorded");
        let mut doc = ClipDoc::open(files, "a.fbx").expect("opened");
        doc.add_marker(0.5);

        let path = content.join("a.fbx.import");
        let other = std::fs::read_to_string(&path).expect("there");
        let other = other.replace("source: \"mixamo.com\"", "source: \"Gone\"");
        std::fs::write(&path, &other).expect("written");
        let error = doc.save().expect_err("there is no place for it");
        assert!(error.contains("no clip 'a'"), "{error}");
        assert!(doc.is_dirty());
    }

    /// The new file has as many clips, and by their places the same markers.
    #[test]
    fn a_marker_on_a_clip_that_is_gone_is_not_taken_for_a_saved_one() {
        let step: &[(f32, &str)] = &[(0.0, "Step")];
        let (folder, mut doc) = of("replaced", &[("B", step), ("C", &[])]);
        doc.delete_marker(0);
        doc.show_clip(1);
        doc.add_marker(0.0);
        doc.rename_marker(0, "Step".into());
        write(&folder, &[("A", &[]), ("B", step)]);
        for _ in 0..2 {
            doc.files_changed(|path| path == "a.anim");
            assert!(doc.is_dirty() && doc.changed_on_disk);
            assert_eq!((doc.names(), names(&doc)), (vec!["B", "C"], vec!["Step"]));
        }
        doc.read_again().expect("read");
        assert_eq!((doc.names(), doc.is_dirty()), (vec!["A", "B"], false));
    }

    #[test]
    fn unsaved_work_comes_back_from_its_copy() {
        let (folder, mut doc) = of("copy", &[("Walk", &[(0.6, "right")])]);
        doc.add_marker(0.2);
        let text = doc.text().expect("a copy");
        let files = AssetFiles::in_folder(&folder.0);
        let copy = ClipDoc::restore(files.clone(), "a.anim", &text).expect("restored");
        assert_eq!((names(&copy), copy.is_dirty()), (names(&doc), true));
        write(&folder, &[("Run", &[])]);
        assert!(ClipDoc::restore(files, "a.anim", &text).is_err());
    }

    #[test]
    fn it_starts_again_or_stops_at_the_end() {
        let (_folder, mut doc) = of("play", &[("Walk", &[])]);
        doc.go_on(0.75);
        doc.go_on(0.5);
        assert_eq!((doc.now, doc.is_playing), (0.25, true));
        doc.is_looped = false;
        doc.go_on(2.0);
        assert_eq!((doc.now, doc.is_playing), (1.0, false));
        doc.play_or_pause();
        assert_eq!((doc.now, doc.is_playing), (0.0, true));
    }

    #[test]
    fn a_clip_without_a_name_has_that_of_its_file() {
        let (_folder, doc) = of("names", &[("mixamo.com", &[]), ("Run", &[])]);
        assert_eq!(doc.names(), ["a", "Run"]);
    }
}
