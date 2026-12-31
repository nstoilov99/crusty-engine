//! The heights of a scene's world as the scene has them. They are edited, undone and saved with
//! its objects. The files have those of the last save, and the view shows them a few frames later.

use base64::prelude::{Engine, BASE64_STANDARD};
use game_shared::sculpt::{Sculpt, Stroke};
use game_shared::terrain::{HeightChange, Sector, Terrain, SCULPTED, SECTOR_SQUARES};
use game_shared::world_manifest::SectorEntry;
use glam::{DVec2, IVec2};
use uuid::Uuid;

use super::commands::Command;
use super::document::SceneDocument;

/// Before each sector in the copy of a scene. RON reads over it.
const LINE: &str = "// ground ";

#[derive(Debug, Default)]
pub struct GroundEdits {
    now: Terrain,
    /// As in the files.
    saved: Terrain,
    /// While the mouse button is down.
    stroke: Option<Stroke>,
    /// The view was not told of those of `now`.
    is_new: bool,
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
        files.others_than(&self.saved).next().is_some()
    }

    /// The files of the world were read, again maybe, and have these heights. What is not saved
    /// stays, if `sectors`, the list of the world, still has its place. Gives what to tell the
    /// user when somebody else changed such a sector.
    pub fn loaded(&mut self, files: &Terrain, sectors: &[SectorEntry]) -> Option<&'static str> {
        let unsaved = self.now.others_than(&self.saved);
        let unsaved: Vec<_> = unsaved.map(|(at, it)| (at, it.clone())).collect();
        let is_other = |at: IVec2| files.sector(at) != self.saved.sector(at);
        let was_changed = unsaved.iter().any(|(at, _)| is_other(*at));
        let count = unsaved.len();
        let is_listed = |at: IVec2| sectors.iter().any(|it| IVec2::from(it.coord) == at);
        let unsaved: Vec<_> = (unsaved.into_iter())
            .filter(|(at, _)| is_listed(*at))
            .collect();
        let are_gone = unsaved.len() < count;
        self.saved = files.clone();
        self.now = files.clone();
        self.lay_over(unsaved);
        if are_gone {
            return Some("has fewer sectors on disk; your unsaved edits there are gone");
        }
        was_changed.then_some("changed on disk; keeping your unsaved edits")
    }

    /// Puts these in place of the same sectors. Those beside them take over their edges, or
    /// there would be a crack.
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
            let entry = sectors.iter().find(|it| IVec2::from(it.coord) == at);
            let path = &entry
                .ok_or("the world of the scene is not loaded, so its ground has no files")?
                .heights;
            let folder = path.rfind('/').map_or("", |end| &path[..=end]);
            let mark = (format!("{folder}{SCULPTED}"), Vec::new());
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

    /// The unsaved ones, to be put after the text of the scene in its copy.
    pub fn to_text(&self) -> String {
        let line = |(at, sector): (IVec2, &Sector)| {
            let bytes = BASE64_STANDARD.encode(sector.to_bytes());
            format!("\n{LINE}{} {} {bytes}", at.x, at.y)
        };
        self.now.others_than(&self.saved).map(line).collect()
    }

    /// Takes back what [`to_text`](Self::to_text) made, after [`loaded`](Self::loaded).
    pub fn restore(&mut self, text: &str) -> Result<(), String> {
        let sector = |line: &str| {
            let [x, y, bytes] = line.split(' ').collect::<Vec<_>>()[..] else {
                return Err("a line is cut off".to_string());
            };
            let number = |text: &str| text.parse::<i32>().map_err(|e| e.to_string());
            let at = IVec2::new(number(x)?, number(y)?);
            let bytes = BASE64_STANDARD.decode(bytes).map_err(|e| e.to_string())?;
            if self.now.sector(at).is_none() {
                return Err(format!("the world has no sector {at} now"));
            }
            Ok((at, Sector::read(&bytes)?))
        };
        // The scene itself may have such a text.
        let lines = text.lines().rev().map_while(|line| line.strip_prefix(LINE));
        let sectors: Result<Vec<_>, String> = lines.map(sector).collect();
        self.lay_over(sectors.map_err(|e| format!("its ground: {e}"))?);
        Ok(())
    }

    pub fn is_sculpting(&self) -> bool {
        self.stroke.is_some()
    }

    /// Where the mouse finds its places: on the ground of the stroke's start while one goes on.
    pub fn under_the_mouse(&self) -> &Terrain {
        self.stroke.as_ref().map_or(&self.now, Stroke::before)
    }

    pub fn begin_stroke(&mut self, sculpt: Sculpt) {
        self.stroke = Some(Stroke::new(sculpt, &self.now));
    }

    /// To a place in metres, or off the ground.
    pub fn move_stroke(&mut self, to: Option<DVec2>) {
        let Some(stroke) = &mut self.stroke else {
            return;
        };
        match to {
            Some(to) => self.is_new |= stroke.go_to(&mut self.now, to),
            None => stroke.lift(),
        }
    }

    /// What it did, for the undo history. Nothing if all is as before it.
    pub fn end_stroke(&mut self) -> Option<SculptCommand> {
        let change = self.stroke.take()?.change(&self.now);
        (!change.is_empty()).then_some(SculptCommand(change))
    }

    /// The ground is as before it.
    pub fn cancel_stroke(&mut self) {
        if let Some(stroke) = self.stroke.take() {
            self.now = stroke.before().clone();
            self.is_new = true;
        }
    }
}

pub struct SculptCommand(HeightChange);

impl Command for SculptCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let ground = doc.roots.ground_mut();
        self.0.apply(&mut ground.now);
        ground.is_new = true;
        Ok(Vec::new())
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let ground = doc.roots.ground_mut();
        self.0.revert(&mut ground.now);
        ground.is_new = true;
        Ok(Vec::new())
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
        };
        BESIDE.map(entry).into()
    }

    fn opened() -> GroundEdits {
        let mut ground = GroundEdits::default();
        assert_eq!(ground.loaded(&flat(0.0), &list()), None);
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
        assert_eq!(ground.loaded(&flat(0.0), &list()), None);
        assert_eq!(ground.heights(), &raised);

        // Another program wrote over both files. Only the one beside it is taken.
        assert!(ground.is_other_than(&flat(3.0)));
        let what = ground.loaded(&flat(3.0), &list()).expect("a word");
        assert!(what.contains("keeping"), "{what}");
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
        let mut one = Terrain::default();
        one.insert(IVec2::X, flat(3.0).sector(IVec2::X).expect("there").clone());
        assert!(ground.loaded(&one, &list()).is_some());
        assert_eq!(
            ground.heights().sector(IVec2::ZERO),
            raised.sector(IVec2::ZERO)
        );
        let what = ground.loaded(&one, &list()[1..]).expect("a word");
        assert!(what.contains("gone"), "{what}");
        assert_eq!(ground.heights().sector(IVec2::ZERO), None);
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

        let mut restored = opened();
        restored.restore(&scene).expect("as it was written");
        assert_eq!(restored.heights(), ground.heights());
        assert_eq!(restored.take_new().as_ref(), Some(ground.heights()));
        assert!(restored.is_unsaved());

        // One of its two sectors is lost: no crack comes of it.
        let (rest, _) = scene.rsplit_once('\n').expect("lines");
        let mut half = opened();
        half.restore(rest).expect("one sector");
        assert_eq!(half.heights().check_edges(), Ok(()));
        assert_ne!(half.heights(), &flat(0.0));

        for (bad, why) in [
            (&scene[..scene.len() - 9], "its ground"),
            (&scene.replace("ground 1 0", "ground 1"), "cut off"),
            (&scene.replace("ground 1 0", "ground 7 0"), "no sector"),
        ] {
            let mut ground = opened();
            let error = ground.restore(bad).expect_err(why);
            assert!(error.contains(why), "{error}");
            assert!(!ground.is_unsaved(), "nothing of it is used");
        }
    }
}
