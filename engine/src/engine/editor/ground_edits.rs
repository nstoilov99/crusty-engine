//! The heights of a scene's world as the scene has them. They are edited, undone and saved with
//! its objects. The files have those of the last save, and the view shows them a few frames later.

use base64::prelude::{Engine, BASE64_STANDARD};
use game_shared::hash::fnv1a_64;
use game_shared::sculpt::{Sculpt, Stroke};
use game_shared::terrain::{HeightChange, Sector, Terrain, SCULPTED, SECTOR_SQUARES};
use game_shared::world_manifest::SectorEntry;
use glam::{DVec2, IVec2};
use std::collections::HashSet;
use std::io;
use uuid::Uuid;

use super::commands::Command;
use super::document::SceneDocument;
use super::paint_edits;

/// Before each sector in the copy of a scene. RON reads over it.
pub(super) const LINE: &str = "// ground ";
/// Between the text of a scene and its ground, in the copy of one whose file has its objects.
pub(super) const OBJECTS_ARE_SAVED: &str = "// its objects are saved";

#[derive(Debug, Default)]
pub struct GroundEdits {
    now: Terrain,
    /// As in the files.
    saved: Terrain,
    /// While the mouse button is down.
    stroke: Option<Stroke>,
    /// The view was not told of those of `now`.
    is_new: bool,
    /// Another open scene that has unsaved ground in the same files. Two could not both be saved.
    taken_by: Option<String>,
}

impl GroundEdits {
    pub fn heights(&self) -> &Terrain {
        &self.now
    }

    /// Those that the view is to have, if it was not told.
    pub fn take_new(&mut self) -> Option<Terrain> {
        std::mem::take(&mut self.is_new).then(|| self.now.clone())
    }

    pub fn is_unsaved(&self) -> bool {
        self.now.others_than(&self.saved).next().is_some()
    }

    /// Whether a save or another program changed the files since they were read.
    pub fn is_other_than(&self, files: &Terrain) -> bool {
        !files.is_same(&self.saved)
    }

    /// The files of the world were read, again maybe, and have these heights. `sectors` is the
    /// list of the world: a sector stays as it was known if its file cannot be read now. What is
    /// not saved stays, also if the list does not have it any more: a later one can, or an undo
    /// takes it back. Gives what to tell the user if somebody else changed that.
    pub fn loaded(&mut self, files: &Terrain, sectors: &[SectorEntry]) -> Vec<&'static str> {
        let places: HashSet<IVec2> = sectors.iter().map(|it| it.coord.into()).collect();
        let unsaved = self.now.others_than(&self.saved);
        let unsaved: Vec<_> = unsaved.map(|(at, it)| (at, it.clone())).collect();
        let is_unsaved = |at: IVec2| unsaved.iter().any(|(it, _)| *it == at);
        let is_gone = unsaved.iter().any(|(at, _)| !places.contains(at));
        let mut files = files.clone();
        for (at, sector) in self.saved.sectors() {
            let stays = places.contains(&at) || is_unsaved(at);
            if files.sector(at).is_none() && stays {
                files.insert(at, sector.clone());
            }
        }
        let is_other = |at: IVec2| files.sector(at) != self.saved.sector(at);
        let was_changed = unsaved.iter().any(|(at, _)| is_other(*at));
        self.saved = files.clone();
        self.now = files;
        self.lay_over(unsaved);
        let gone = is_gone.then_some(GONE);
        was_changed
            .then_some(CHANGED)
            .into_iter()
            .chain(gone)
            .collect()
    }

    /// The same before a save, of those files alone that it may write and those beside them:
    /// their edges are to match on disk. If that is not sure, all stays as it is. One that the
    /// world does not have any more goes, unless it is to be saved.
    pub fn read_again(
        &mut self,
        sectors: &[SectorEntry],
        mut read: impl FnMut(&str) -> io::Result<Vec<u8>>,
    ) -> Result<Vec<&'static str>, String> {
        let unsaved = self.now.others_than(&self.saved);
        let around = |(at, _)| (0..9).map(move |i| at + IVec2::new(i % 3 - 1, i / 3 - 1));
        let around: HashSet<IVec2> = unsaved.flat_map(around).collect();
        let mut files = self.saved.clone();
        for at in around {
            let entry = entry_at(sectors, at).map(|it| &it.heights);
            let (now, saved) = (self.now.sector(at), self.saved.sector(at));
            let known = saved.or(now).is_some();
            let file = entry.map(|path| (path, read(path)));
            match (file, known) {
                (None, false) | (Some((_, Err(_))), false) => {}
                (None, true) if now == saved => files.remove(at),
                (Some((path, Ok(bytes))), true) => {
                    let sector = Sector::read(&bytes).map_err(|e| format!("{path}: {e}"))?;
                    files.insert(at, sector);
                }
                // The copy of a scene had it.
                (Some((_, Err(error))), true)
                    if saved.is_none() && error.kind() == io::ErrorKind::NotFound => {}
                (Some((path, Err(error))), true) => return Err(format!("{path}: {error}")),
                (None, true) | (Some((_, Ok(_))), false) => return Err(OTHERS.into()),
            }
        }
        Ok(self.loaded(&files, sectors))
    }

    /// Puts the heights of these in place of those of the same sectors. Those beside them take
    /// over their edges, or there would be a crack.
    fn lay_over(&mut self, sectors: Vec<(IVec2, Sector)>) {
        self.is_new = true;
        let mut edges = Vec::new();
        for (at, sector) in &sectors {
            for i in 0..=SECTOR_SQUARES {
                let last = SECTOR_SQUARES;
                for place in [(i, 0), (i, last), (0, i), (last, i)].map(IVec2::from) {
                    edges.push((*at * SECTOR_SQUARES + place, sector.height(place)));
                }
            }
        }
        for (at, sector) in sectors {
            let sector = match self.now.sector(at) {
                Some(file) => sector.with_material(file.material()),
                None => sector,
            };
            self.now.insert(at, sector);
        }
        for (at, height) in edges {
            self.now.set(at, height);
        }
    }

    /// What a save has to write, with the paths of `sectors`, the list of the world: those that
    /// are not as in their files, and the mark that no generator may write over them.
    pub fn files_to_save(&self, sectors: &[SectorEntry]) -> Result<Vec<(String, Vec<u8>)>, String> {
        let mut files = Vec::new();
        for (at, sector) in self.now.others_than(&self.saved) {
            let path = &entry_at(sectors, at).ok_or(OTHERS)?.heights;
            let mark = (mark_beside(path), Vec::new());
            if !files.contains(&mark) {
                files.push(mark);
            }
            files.push((path.clone(), sector.to_bytes()));
        }
        Ok(files)
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.now.clone();
    }

    /// The unsaved ones, to be put after the text of the scene in its copy. Each has the hash
    /// of what its file had.
    pub fn to_text(&self) -> String {
        let line = |(at, sector): (IVec2, &Sector)| {
            let bytes = BASE64_STANDARD.encode(sector.to_bytes());
            let saved = hash(self.saved.sector(at));
            format!("\n{LINE}{} {} {saved:x} {bytes}", at.x, at.y)
        };
        self.now.others_than(&self.saved).map(line).collect()
    }

    /// Lays a copy over the ground of the files. Gives what to tell the user if they are others
    /// than when it was made.
    pub fn restore(&mut self, copy: CopiedGround) -> Option<&'static str> {
        let is_other = |it: &CopiedSector| hash(self.saved.sector(it.at)) != it.saved;
        let was_changed = copy.0.iter().any(is_other);
        self.lay_over(copy.0.into_iter().map(|it| (it.at, it.sector)).collect());
        was_changed.then_some(CHANGED)
    }

    /// What the stroke does that goes on.
    pub fn sculpting(&self) -> Option<Sculpt> {
        self.stroke.as_ref().map(Stroke::sculpt)
    }

    pub fn is_sculpting(&self) -> bool {
        self.stroke.is_some()
    }

    /// Where the mouse finds its places: on the ground of the stroke's start while one goes on.
    pub fn under_the_mouse(&self) -> &Terrain {
        self.stroke.as_ref().map_or(&self.now, Stroke::before)
    }

    /// To be told before each edit, an undo and a redo as well.
    pub fn set_taken_by(&mut self, scene: Option<String>) {
        self.taken_by = scene;
    }

    /// Why it cannot change now.
    pub fn check_free(&self) -> Result<(), String> {
        let taken = self.taken_by.as_ref();
        taken.map_or(Ok(()), |scene| {
            Err(format!("save {scene} first, it changes the same ground"))
        })
    }

    pub fn begin_stroke(&mut self, sculpt: Sculpt) {
        self.stroke = Some(Stroke::new(sculpt, &self.now));
    }

    /// To a place in metres, or off the ground. Whether the brush came down on the way.
    pub fn move_stroke(&mut self, to: Option<DVec2>) -> bool {
        let Some(stroke) = &mut self.stroke else {
            return false;
        };
        let came_down = match to {
            Some(to) => stroke.go_to(&mut self.now, to),
            None => {
                stroke.lift();
                false
            }
        };
        self.is_new |= came_down;
        came_down
    }

    /// The brush comes down where it is.
    pub fn press_again(&mut self) {
        if let Some(stroke) = &mut self.stroke {
            self.is_new |= stroke.press_again(&mut self.now);
        }
    }

    /// What it did, for the undo history. Nothing if all is as before it.
    pub fn end_stroke(&mut self) -> Option<SculptCommand> {
        let change = self.stroke.take()?.change(&self.now);
        (!change.is_empty()).then_some(SculptCommand {
            change,
            did_all: true,
        })
    }

    /// Sectors that are as saved again are the saved ones: what asks each frame whether there
    /// is something to save has nothing to compare then.
    fn has_changed(&mut self) {
        self.now.share(&self.saved);
        self.is_new = true;
    }

    /// The ground is as before it.
    pub fn cancel_stroke(&mut self) {
        if let Some(stroke) = self.stroke.take() {
            self.now = stroke.before().clone();
            self.is_new = true;
        }
    }
}

/// What the user is told of the ground of a scene.
const CHANGED: &str = "changed on disk; keeping your unsaved edits, which a save writes over it";
const GONE: &str = "has fewer sectors on disk; your unsaved edits there cannot be saved now";
/// Why a save or a restore of the ground is refused.
const OTHERS: &str = "on disk the world has other sectors now than the ones that were changed";

/// The file beside the heights of a world that keeps generators from writing over it.
pub fn mark_beside(heights: &str) -> String {
    let folder = heights.rfind('/').map_or("", |end| &heights[..=end]);
    format!("{folder}{SCULPTED}")
}

fn entry_at(sectors: &[SectorEntry], at: IVec2) -> Option<&SectorEntry> {
    sectors.iter().find(|it| IVec2::from(it.coord) == at)
}

/// Of no file: that of no bytes.
fn hash(sector: Option<&Sector>) -> u64 {
    fnv1a_64(&sector.map(Sector::to_bytes).unwrap_or_default())
}

struct CopiedSector {
    at: IVec2,
    /// The hash of its file when the copy was made.
    saved: u64,
    sector: Sector,
}

/// The ground in the copy of a scene.
pub struct CopiedGround(Vec<CopiedSector>);

impl CopiedGround {
    /// From the lines that [`GroundEdits::to_text`] made.
    pub fn read(text: &str) -> Result<Self, String> {
        let sector = |line: &str| {
            let [x, y, saved, bytes] = line.split(' ').collect::<Vec<_>>()[..] else {
                return Err("a line is cut off".to_string());
            };
            let number = |text: &str| text.parse::<i32>().map_err(|e| e.to_string());
            let bytes = BASE64_STANDARD.decode(bytes).map_err(|e| e.to_string())?;
            Ok(CopiedSector {
                at: IVec2::new(number(x)?, number(y)?),
                saved: u64::from_str_radix(saved, 16).map_err(|e| e.to_string())?,
                sector: Sector::read(&bytes)?,
            })
        };
        // The scene itself may have such a text.
        let lines = text.lines().rev();
        let lines = lines.skip_while(|line| line.starts_with(paint_edits::LINE));
        let lines = lines.map_while(|line| line.strip_prefix(LINE));
        let sectors: Result<_, String> = lines.map(sector).collect();
        Ok(Self(sectors.map_err(|e| format!("its ground: {e}"))?))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether a world with these sectors can have all of it.
    pub fn check(&self, sectors: &[SectorEntry]) -> Result<(), String> {
        let is_there = |it: &CopiedSector| entry_at(sectors, it.at).is_some();
        self.0
            .iter()
            .all(is_there)
            .then_some(())
            .ok_or(OTHERS.into())
    }
}

/// `did_all`: whether nothing else had changed the ground since.
pub struct SculptCommand {
    change: HeightChange,
    did_all: bool,
}

impl Command for SculptCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let ground = doc.roots.ground_mut();
        ground.check_free()?;
        self.did_all = self.change.apply(&mut ground.now);
        ground.has_changed();
        Ok(Vec::new())
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let ground = doc.roots.ground_mut();
        ground.check_free()?;
        self.did_all = self.change.revert(&mut ground.now);
        ground.has_changed();
        Ok(Vec::new())
    }

    fn did_all(&self) -> bool {
        self.did_all
    }

    fn is_of_ground(&self) -> bool {
        true
    }

    fn description(&self) -> &str {
        "Sculpt Ground"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::assets::asset_source::AssetFiles;
    use crate::engine::ecs::ComponentRegistry;
    use crate::engine::editor::commands::CommandHistory;
    use crate::engine::editor::document::Roots;
    use game_shared::brush::Brush;
    use game_shared::sculpt::Tool;

    const BESIDE: [IVec2; 2] = [IVec2::ZERO, IVec2::X];
    const RAISE: Sculpt = Sculpt {
        tool: Tool::Raise,
        brush: Brush {
            radius: 1_000,
            falloff: 0.5,
        },
        strength: 1.0,
    };
    /// Of the first sector alone, and of the edge that both have.
    const INSIDE: DVec2 = DVec2::new(100.0, 100.0);
    const EDGE: DVec2 = DVec2::new(256.0, 100.0);

    fn flat(height: f32) -> Terrain {
        let mut terrain = Terrain::default();
        for at in BESIDE {
            terrain.insert(at, Sector::new("a.material", |_, _| height));
        }
        terrain
    }

    fn list() -> Vec<SectorEntry> {
        let entry = |at: IVec2| SectorEntry {
            coord: at.into(),
            heights: format!("terrain/a/{}.heights", at.x),
            props: None,
        };
        BESIDE.map(entry).into()
    }

    fn opened() -> GroundEdits {
        let mut ground = GroundEdits::default();
        assert_eq!(ground.loaded(&flat(0.0), &list()), [""; 0]);
        assert!(!ground.is_unsaved());
        ground
    }

    fn stroke(ground: &mut GroundEdits, at: DVec2) -> SculptCommand {
        ground.begin_stroke(RAISE);
        ground.move_stroke(Some(at));
        ground.end_stroke().expect("it did something")
    }

    fn paths(ground: &GroundEdits) -> Vec<String> {
        let files = ground.files_to_save(&list()).expect("all are listed");
        files.into_iter().map(|(path, _)| path).collect()
    }

    #[test]
    fn a_stroke_is_one_step_that_is_undone_and_saved_with_the_scene() {
        let registry = ComponentRegistry::engine();
        let (mut world, mut roots) = (hecs::World::new(), Roots::default());
        roots.ground_mut().loaded(&flat(0.0), &list());
        roots.ground_mut().take_new();
        let mut doc = SceneDocument {
            world: &mut world,
            roots: &mut roots,
            registry: &registry,
            files: &AssetFiles::game(),
            path: "",
        };
        let mut history = CommandHistory::default();
        let command = stroke(doc.roots.ground_mut(), INSIDE);
        let raised = doc.roots.ground().heights().clone();
        assert_eq!(doc.roots.ground_mut().take_new().as_ref(), Some(&raised));
        assert!(raised.ground_at(INSIDE.as_vec2()) > Some(0.4));

        history.execute(Box::new(command), &mut doc).expect("done");
        assert_eq!(
            doc.roots.ground().heights(),
            &raised,
            "it is not done twice"
        );
        assert!(history.is_dirty());
        assert_eq!(
            paths(doc.roots.ground()),
            ["terrain/a/sculpted", "terrain/a/0.heights"]
        );

        history.undo(&mut doc).expect("undone").expect("a step");
        assert_eq!(doc.roots.ground_mut().take_new(), Some(flat(0.0)));
        assert!(!doc.roots.ground().is_unsaved());
        assert_eq!(paths(doc.roots.ground()), [""; 0]);
        let ground = doc.roots.ground();
        let left = ground.now.sectors_since(&ground.saved).count();
        assert_eq!(left, 0, "each frame would compare them");

        history.redo(&mut doc).expect("done").expect("a step");
        assert_eq!(doc.roots.ground_mut().take_new(), Some(raised));
        doc.roots.ground_mut().mark_saved();
        assert_eq!(paths(doc.roots.ground()), [""; 0]);
        history.undo(&mut doc).expect("undone").expect("a step");
        assert!(doc.roots.ground().is_unsaved(), "the file has the hill");
    }

    #[test]
    fn a_stroke_that_is_taken_back_leaves_nothing() {
        let mut ground = opened();
        ground.begin_stroke(RAISE);
        ground.move_stroke(Some(INSIDE));
        ground.take_new();
        assert!(ground.is_unsaved() && ground.is_sculpting());
        assert_eq!(ground.under_the_mouse(), &flat(0.0));
        ground.cancel_stroke();
        assert_eq!(ground.take_new(), Some(flat(0.0)));
        assert!(!ground.is_sculpting() && ground.end_stroke().is_none());

        // Beside all ground.
        ground.begin_stroke(RAISE);
        ground.move_stroke(Some(DVec2::splat(-5_000.0)));
        assert!(ground.end_stroke().is_none());
    }

    #[test]
    fn both_files_of_an_edge_are_saved() {
        let mut ground = opened();
        stroke(&mut ground, EDGE);
        let all = [
            "terrain/a/sculpted",
            "terrain/a/0.heights",
            "terrain/a/1.heights",
        ];
        assert_eq!(paths(&ground), all);
        let files = ground.files_to_save(&list()).expect("all are listed");
        let read = |i: usize| Sector::read(&files[i].1).expect("a sector");
        assert!(files[0].1.is_empty());
        assert_eq!(Some(&read(1)), ground.heights().sector(IVec2::ZERO));
        assert_eq!(Some(&read(2)), ground.heights().sector(IVec2::X));
        // Its world could not be loaded.
        assert!(ground.files_to_save(&[]).is_err());
    }

    /// After a cook, or when the tab comes to the front again.
    #[test]
    fn what_is_not_saved_stays_when_the_files_are_read_again() {
        let mut ground = opened();
        stroke(&mut ground, INSIDE);
        let raised = ground.heights().clone();
        assert!(!ground.is_other_than(&flat(0.0)));
        assert_eq!(ground.loaded(&flat(0.0), &list()), [""; 0]);
        assert_eq!(ground.heights(), &raised);

        // Another program wrote over both files. Only the one beside it is taken.
        assert!(ground.is_other_than(&flat(3.0)));
        let told = ground.loaded(&flat(3.0), &list());
        assert!(told.len() == 1 && told[0].contains("keeping"), "{told:?}");
        // It is known now.
        assert_eq!(ground.loaded(&flat(3.0), &list()), [""; 0]);
        assert_eq!(
            ground.heights().sector(IVec2::ZERO),
            raised.sector(IVec2::ZERO)
        );
        assert_eq!(ground.heights().check_edges(), Ok(()));
        let beside = ground.heights().ground_at(EDGE.as_vec2() + 50.0);
        assert_eq!(beside, Some(3.0));
        // Its edge follows, so its file is another now, too.
        assert_eq!(paths(&ground).len(), 3);

        // One file cannot be read, and then the world has no such sector any more.
        let one = only(&flat(3.0), IVec2::X);
        assert_eq!(ground.loaded(&one, &list()), [""; 0]);
        assert_eq!(
            ground.heights().sector(IVec2::ZERO),
            raised.sector(IVec2::ZERO)
        );
        let told = ground.loaded(&one, &list()[1..]);
        assert!(told.len() == 1 && told[0].contains("fewer"), "{told:?}");
        assert_eq!(
            ground.heights().sector(IVec2::ZERO),
            raised.sector(IVec2::ZERO)
        );
        let error = ground.files_to_save(&list()[1..]).expect_err("no file");
        assert!(error.contains("other sectors"), "{error}");
        // It has it again.
        assert_eq!(ground.loaded(&flat(3.0), &list()), [""; 0]);
        assert_eq!(paths(&ground).len(), 3);
        // Nothing keeps a sector without unsaved edits.
        let mut ground = opened();
        assert_eq!(ground.loaded(&one, &list()[1..]), [""; 0]);
        assert_eq!(ground.heights(), &one);
    }

    /// Only the heights are edited here.
    #[test]
    fn unsaved_heights_get_the_material_of_the_file() {
        let mut ground = opened();
        stroke(&mut ground, INSIDE);
        let mut files = flat(0.0);
        files.insert(IVec2::ZERO, Sector::new("b.material", |_, _| 0.0));
        ground.loaded(&files, &list());
        let sector = ground.heights().sector(IVec2::ZERO).expect("there");
        assert_eq!(sector.material(), "b.material");
        assert!(ground.heights().ground_at(INSIDE.as_vec2()) > Some(0.4));
    }

    fn only(terrain: &Terrain, at: IVec2) -> Terrain {
        let mut one = Terrain::default();
        one.insert(at, terrain.sector(at).expect("there").clone());
        one
    }

    #[test]
    fn a_saved_sector_stays_while_its_file_cannot_be_read() {
        let mut ground = opened();
        ground.loaded(&only(&flat(0.0), IVec2::ZERO), &list());
        assert_eq!(ground.heights(), &flat(0.0));
        assert!(!ground.is_unsaved());
        stroke(&mut ground, EDGE);
        assert_eq!(ground.heights().check_edges(), Ok(()));
        assert_eq!(paths(&ground).len(), 3, "no crack on disk");
    }

    /// The history then takes the scene for unsaved, as it is not what was saved.
    #[test]
    fn an_undo_leaves_out_what_another_program_changed() {
        let registry = ComponentRegistry::engine();
        let (mut world, mut roots) = (hecs::World::new(), Roots::default());
        roots.ground_mut().loaded(&flat(0.0), &list());
        let mut doc = SceneDocument {
            world: &mut world,
            roots: &mut roots,
            registry: &registry,
            files: &AssetFiles::game(),
            path: "",
        };
        let mut history = CommandHistory::default();
        history.mark_saved();
        let command = stroke(doc.roots.ground_mut(), INSIDE);
        history.execute(Box::new(command), &mut doc).expect("done");
        doc.roots.ground_mut().loaded(&flat(3.0), &list());
        doc.roots.ground_mut().mark_saved();
        doc.roots.ground_mut().loaded(&flat(5.0), &list());

        history.undo(&mut doc).expect("undone").expect("a step");
        assert_eq!(doc.roots.ground().heights(), &flat(5.0));
        assert!(!doc.roots.ground().is_unsaved());
        assert!(history.is_dirty(), "it did not lead back to the start");
    }

    /// Another program wrote the sector beside an unsaved one, and nobody noticed yet.
    #[test]
    fn a_save_makes_no_crack_beside_what_another_program_wrote() {
        let on_disk = flat(3.0);
        let read = |path: &str| {
            let at = list().into_iter().find(|it| it.heights == path);
            let at = at.expect("a file of the world").coord.into();
            Ok(on_disk.sector(at).expect("there").to_bytes())
        };
        let mut ground = opened();
        assert_eq!(ground.read_again(&list(), read), Ok(vec![]));
        assert_eq!(ground.heights(), &flat(0.0), "nothing is to be saved");

        stroke(&mut ground, INSIDE);
        let raised = ground.heights().clone();
        let told = ground.read_again(&list(), read).expect("all are there");
        assert!(told.len() == 1 && told[0].contains("keeping"), "{told:?}");
        let sector = |ground: &GroundEdits| ground.heights().sector(IVec2::ZERO).cloned();
        assert_eq!(sector(&ground).as_ref(), raised.sector(IVec2::ZERO));
        assert_eq!(ground.heights().check_edges(), Ok(()));
        assert_eq!(paths(&ground).len(), 3, "the edge of the other one, too");

        // Nothing changes if one of them cannot be read, or if the world has others now.
        let files = |more: Option<IVec2>, without: Option<IVec2>| {
            let mut list = list();
            list.retain(|it| Some(IVec2::from(it.coord)) != without);
            list.extend(more.map(|at| SectorEntry {
                coord: at.into(),
                heights: "terrain/a/1.heights".into(),
                props: None,
            }));
            list
        };
        let bad = |path: &str| match path.ends_with("1.heights") {
            true => Err(io::Error::other("locked")),
            false => read(path),
        };
        type Read<'a> = &'a dyn Fn(&str) -> io::Result<Vec<u8>>;
        let cases: [(_, Read, _); 3] = [
            (list(), &bad, "1.heights: locked"),
            (files(None, Some(IVec2::ZERO)), &read, "other sectors"),
            (files(Some(IVec2::Y), None), &read, "other sectors"),
        ];
        for (sectors, read, why) in cases {
            let mut ground = opened();
            stroke(&mut ground, INSIDE);
            let error = ground.read_again(&sectors, read).expect_err(why);
            assert!(error.contains(why), "{error}");
            assert_eq!(ground.heights(), &raised);
            assert_eq!(paths(&ground).len(), 2);
        }
        // It has no changes, so it can go.
        let mut ground = opened();
        stroke(&mut ground, INSIDE);
        let without = files(None, Some(IVec2::X));
        assert_eq!(
            ground.read_again(&without, read).map(|told| told.len()),
            Ok(1)
        );
        assert_eq!(ground.heights(), &only(&raised, IVec2::ZERO));

        // One of a copy whose file is not there is made, but not if nobody knows what it has.
        for (kind, is_made) in [
            (io::ErrorKind::NotFound, true),
            (io::ErrorKind::PermissionDenied, false),
        ] {
            let mut ground = GroundEdits::default();
            ground.loaded(&only(&flat(0.0), IVec2::X), &list());
            let mut before = opened();
            stroke(&mut before, INSIDE);
            ground.restore(CopiedGround::read(&before.to_text()).expect("a copy"));
            let read = |path: &str| match path.ends_with("0.heights") {
                true => Err(kind.into()),
                false => Ok(flat(0.0).sector(IVec2::X).expect("there").to_bytes()),
            };
            assert_eq!(ground.read_again(&list(), read).is_ok(), is_made);
            assert_eq!(ground.heights(), &raised);
        }

        // One beside it was never there and still cannot be read.
        let sectors = files(Some(IVec2::Y), None);
        let read = |path: &str| match path.ends_with("0.heights") {
            true => read(path),
            false => Err(io::Error::other("no")),
        };
        let mut one = GroundEdits::default();
        one.loaded(&only(&flat(0.0), IVec2::ZERO), &sectors);
        stroke(&mut one, INSIDE);
        assert_eq!(one.read_again(&sectors, read).map(|told| told.len()), Ok(1));
    }

    #[test]
    fn the_copy_of_a_scene_brings_its_ground_back() {
        let mut ground = opened();
        assert_eq!(ground.to_text(), "");
        stroke(&mut ground, EDGE);
        let scene = format!("(\n1,\n// ground 0 0 of the scene\n){}", ground.to_text());
        assert_eq!(
            ron::from_str::<(i32,)>(&scene),
            Ok((1,)),
            "RON reads over it"
        );

        let restore = |ground: &mut GroundEdits, text: &str| {
            ground.restore(CopiedGround::read(text).expect("as it was written"))
        };
        let mut restored = opened();
        assert_eq!(restore(&mut restored, &scene), None);
        assert_eq!(restored.heights(), ground.heights());
        assert_eq!(restored.take_new().as_ref(), Some(ground.heights()));
        assert!(restored.is_unsaved());

        // One of its two sectors is lost: no crack comes of it.
        let (rest, _) = scene.rsplit_once('\n').expect("lines");
        let mut half = opened();
        assert_eq!(restore(&mut half, rest), None);
        assert_eq!(half.heights().check_edges(), Ok(()));
        assert_ne!(half.heights(), &flat(0.0));

        // Since the crash the files became others, or one sector went.
        let mut other = GroundEdits::default();
        other.loaded(&flat(3.0), &list());
        let told = restore(&mut other, &scene);
        assert!(told.is_some_and(|it| it.contains("keeping")), "{told:?}");
        assert_eq!(other.heights(), ground.heights());
        let copy = CopiedGround::read(&scene).expect("as it was written");
        assert_eq!(copy.check(&list()), Ok(()));
        assert!(copy.check(&list()[..1]).is_err());

        assert!(CopiedGround::read("(\n1,\n)").is_ok_and(|it| it.is_empty()));
        for (bad, why) in [
            (&scene[..scene.len() - 9], "its ground"),
            (&scene.replace("ground 1 0", "ground 1"), "cut off"),
        ] {
            let error = CopiedGround::read(bad).err().expect(why);
            assert!(error.contains(why), "{error}");
        }
    }
}
