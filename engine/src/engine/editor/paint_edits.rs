//! What the ground of a scene is painted with, as the scene has it. It is edited, undone and
//! saved with its objects, as the heights are. The weights of a sector are only read once
//! somebody paints there.

use base64::prelude::{Engine, BASE64_STANDARD};
use game_shared::hash::fnv1a_64;
use game_shared::paint::{
    Far, Paint, PaintChange, PaintList, PaintMaterial, PaintedSector, Texel, Weights, BASE, LAYERS,
    PAINT_LIST_VERSION, SECTOR_METRES, SIDE,
};
use game_shared::painting::{PaintStroke, Painting};
use game_shared::terrain::Terrain;
use game_shared::world_manifest::SectorEntry;
use glam::{DVec2, IVec2};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::sync::Arc;
use uuid::Uuid;

use super::commands::Command;
use super::document::SceneDocument;
use super::sculpt_mode::material_name;
use crate::engine::assets::asset_source;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::collision::{paint_list_rel, scene_name};
use crate::engine::world::paint::PaintSource;

/// Before each line in the copy of a scene. RON reads over it.
pub(super) const LINE: &str = "// paint ";
/// How wide one picture of a material is on ground that nobody has painted.
const PLAIN_METRES: f32 = 64.0;

#[derive(Debug, Default, Clone)]
struct Painted {
    /// Empty as long as nothing was read.
    materials: Vec<PaintMaterial>,
    weights: Paint,
}

/// A sector in the list of the last save.
#[derive(Debug, Clone)]
struct File {
    entry: PaintedSector,
    /// How many materials the list had. The file has none after those.
    layers: usize,
}

#[derive(Debug)]
struct Going {
    stroke: PaintStroke,
    before: Paint,
}

#[derive(Debug)]
pub struct PaintEdits {
    /// Its path, by which its files are called.
    scene: String,
    now: Painted,
    /// As in the files.
    saved: Painted,
    files: HashMap<IVec2, File>,
    /// The sectors that the world had when they were read, row by row.
    places: BTreeSet<(i32, i32)>,
    /// Whether there is a list on disk.
    has_list: bool,
    /// Why it cannot be painted.
    refused: Option<String>,
    /// While the mouse button is down.
    stroke: Option<Going>,
    /// The materials from before somebody began to drag a size.
    resized: Option<Vec<PaintMaterial>>,
    /// The view was not told of what is in `now`.
    is_new: bool,
    read: fn(&str) -> io::Result<Vec<u8>>,
}

impl Default for PaintEdits {
    fn default() -> Self {
        Self {
            scene: String::new(),
            now: Painted::default(),
            saved: Painted::default(),
            files: HashMap::new(),
            places: BTreeSet::new(),
            has_list: false,
            refused: None,
            stroke: None,
            resized: None,
            is_new: false,
            read: asset_source::read_bytes,
        }
    }
}

/// What a save has to write, and then to remove.
pub struct PaintSave {
    pub files: Vec<(String, Vec<u8>)>,
    /// Those of sectors on which nothing is painted any more. Nothing depends on them.
    pub gone: Vec<String>,
    list: PaintList,
}

impl PaintEdits {
    /// The list of the scene was read, again maybe, or is not there. `ground` and `sectors` are
    /// those of its world. What is not saved stays. Gives what to tell the user if somebody else
    /// changed that.
    pub fn loaded(
        &mut self,
        scene: &str,
        list: Result<Option<&PaintList>, String>,
        ground: &Terrain,
        sectors: &[SectorEntry],
    ) -> Vec<&'static str> {
        self.scene = scene.to_string();
        let on_disk = list.and_then(|list| OnDisk::new(list, ground, sectors));
        match on_disk {
            // One that cannot be read now is looked for again before a save.
            Ok(on_disk) => self.take_over(on_disk).unwrap_or_else(|told| vec![told.0]),
            Err(why) => {
                self.refused = Some(why);
                Vec::new()
            }
        }
    }

    /// The same before a save. If it is not sure that all fits together on disk, all stays as it
    /// is.
    pub fn read_again(
        &mut self,
        list: Result<Option<&PaintList>, String>,
        ground: &Terrain,
        sectors: &[SectorEntry],
    ) -> Result<Vec<&'static str>, String> {
        let on_disk = list.and_then(|list| OnDisk::new(list, ground, sectors))?;
        self.take_over(on_disk).map_err(|why| why.1)
    }

    /// An error has what to tell the user, and why nothing can be saved. Nothing has changed
    /// then.
    fn take_over(&mut self, on_disk: OnDisk) -> Result<Vec<&'static str>, (&'static str, String)> {
        // It is a good one, whether it can be taken over or not.
        self.refused = None;
        let OnDisk {
            has_list,
            materials,
            mut entries,
            mut places,
        } = on_disk;
        let has_other_materials = materials != self.saved.materials;
        if has_other_materials && self.is_unsaved() && materials != self.now.materials {
            return Err((MATERIALS, MATERIALS.into()));
        }
        let unsaved: Vec<_> = self.now.weights.others_than(&self.saved.weights).collect();
        let mut others: BTreeSet<(i32, i32)> = BTreeSet::new();
        for at in entries.keys().chain(self.files.keys()) {
            let old = self.files.get(at).map(|file| &file.entry);
            if old != entries.get(at) {
                others.insert((at.y, at.x));
            }
        }
        let is_other = |at: IVec2| others.contains(&(at.y, at.x));
        // The world does not have them any more. What their files had stays, for an undo.
        let is_gone = |at: &IVec2| !places.contains(&(at.y, at.x));
        let gone: Vec<_> = unsaved.iter().copied().filter(is_gone).collect();
        let own_places = places.clone();
        places.extend(unsaved.iter().map(|at| (at.y, at.x)));
        // Those whose edges have to fit to what is not saved.
        let around: BTreeSet<_> = unsaved.iter().flat_map(|at| around(*at)).collect();
        let is_new = |at: &(i32, i32)| own_places.contains(at) && !self.places.contains(at);
        let mut beside = around.iter();
        let is_beside = beside.any(|at| is_other(IVec2::new(at.1, at.0)) || is_new(at));

        let layers = materials.len();
        let mut saved = Paint::new(places.iter().map(|(y, x)| IVec2::new(*x, *y)));
        for (y, x) in &places {
            let at = IVec2::new(*x, *y);
            if !is_other(at) || gone.contains(&at) {
                saved.take_from(&self.saved.weights, at);
                continue;
            }
            let Some(entry) = entries.get(&at) else {
                continue;
            };
            saved.set_unread(at);
            if is_beside && around.contains(&(at.y, at.x)) {
                let weights = self.read_file(entry, &materials);
                saved.insert(at, weights.map_err(|why| (CHANGED, why))?);
            }
        }
        let mut now = saved.clone();
        if is_beside {
            // Others may be there that were not read, and are beside one that is.
            for (y, x) in &around {
                let at = IVec2::new(*x, *y);
                if let Some(entry) = entries.get(&at).filter(|_| saved.is_unread(at)) {
                    let weights = self.read_file(entry, &materials);
                    saved.insert(at, weights.map_err(|why| (CHANGED, why))?);
                    now.take_from(&saved, at);
                }
            }
        }
        for at in &unsaved {
            now.take_from(&self.now.weights, *at);
        }
        if is_beside {
            // Its own ones: the sector beside it may not have been read here.
            let own = |at: &IVec2| {
                let (weights, corner) = (self.now.weights.sector(*at), *at * SECTOR_METRES);
                let texel = move |it| weights.map_or(BASE, |weights| weights.texel(it - corner));
                edges(*at).map(move |it| (it, texel(it)))
            };
            // One that is gone would take away what somebody did to the others since.
            let there = unsaved.iter().filter(|at| !gone.contains(at));
            let edges: Vec<(IVec2, Texel)> = there.flat_map(own).collect();
            now.set(&edges);
            now.forget_base(edges.iter().map(|(at, _)| *at));
        }
        // What somebody else painted means the materials on disk.
        let own = self.now.materials.iter().map(|it| &it.material);
        let own: Vec<_> = own.map(Some).chain([None; LAYERS]).collect();
        let is_same = |(layer, it): (usize, &PaintMaterial)| own[layer] == Some(&it.material);
        let mut is_replaced = false;
        if !has_other_materials && !materials.iter().enumerate().all(is_same) {
            let new = entries.iter().filter(|(at, _)| is_other(**at));
            for (_, entry) in new.filter(|(at, _)| !unsaved.contains(at)) {
                let weights = self.read_file(entry, &materials);
                let used = weights.map_err(|why| (CHANGED, why))?.layers();
                if is_any(used, moved_layers(&materials, &self.now.materials)) {
                    return Err((MOVED, MOVED.into()));
                }
                for (layer, material) in materials.iter().enumerate().filter(|it| used[it.0]) {
                    if own[layer].is_none() {
                        return Err((LACKING, LACKING.into()));
                    }
                    is_replaced |= own[layer] != Some(&material.material);
                }
            }
        }

        let was_changed = unsaved.iter().any(|at| is_other(*at));
        self.is_new = true;
        let files = std::mem::take(&mut self.files);
        let stays = |at: &IVec2| !is_other(*at) || gone.contains(at);
        self.files = files.into_iter().filter(|(at, _)| stays(at)).collect();
        (self.has_list, self.places) = (has_list, own_places);
        entries.retain(|at, _| !self.files.contains_key(at));
        let new = entries.into_iter();
        self.files
            .extend(new.map(|(at, entry)| (at, File { entry, layers })));
        if has_other_materials {
            // Without anything unsaved they are the new ones here, too.
            if self.now.materials == self.saved.materials {
                self.now.materials = materials.clone();
            }
            self.saved.materials = materials;
        }
        self.saved.weights = saved;
        self.now.weights = now;
        let told = [
            (was_changed, CHANGED),
            (is_replaced, REPLACED),
            (!gone.is_empty(), GONE),
        ];
        Ok(told
            .into_iter()
            .filter_map(|(is, what)| is.then_some(what))
            .collect())
    }

    /// Whether a save or another program changed the list since it was read.
    pub fn is_other_than(&self, list: Option<&PaintList>) -> bool {
        let Some(list) = list else {
            return !self.files.is_empty();
        };
        let is_known = |it: &PaintedSector| {
            let file = self.files.get(&IVec2::from(it.coord));
            file.is_some_and(|file| file.entry == *it)
        };
        list.materials != self.saved.materials
            || list.sectors.len() != self.files.len()
            || !list.sectors.iter().all(is_known)
    }

    fn read_file(
        &self,
        entry: &PaintedSector,
        materials: &[PaintMaterial],
    ) -> Result<Weights, String> {
        let list = list_of(materials);
        let bytes = (self.read)(&entry.weights).map_err(|e| e.to_string());
        let weights = bytes.and_then(|bytes| list.weights(entry, &bytes));
        weights.map_err(|e| format!("{}: {e}", entry.weights))
    }

    /// Reads the weights of these sectors, all or none.
    fn read(&mut self, sectors: Vec<IVec2>) -> Result<(), String> {
        let mut all = Vec::new();
        for at in sectors {
            if let Some(file) = self.files.get(&at) {
                all.push((at, self.read_file(&file.entry, &self.saved.materials)?));
            }
        }
        for (at, weights) in all {
            self.saved.weights.insert(at, weights);
            self.now.weights.take_from(&self.saved.weights, at);
        }
        Ok(())
    }

    /// Why it cannot be painted, if it cannot.
    pub fn check(&self) -> Result<(), String> {
        match &self.refused {
            Some(why) => Err(why.clone()),
            None if self.now.materials.is_empty() => Err("this scene has no ground".into()),
            None => Ok(()),
        }
    }

    /// The first one is where nothing is painted.
    pub fn materials(&self) -> &[PaintMaterial] {
        &self.now.materials
    }

    pub fn is_unsaved(&self) -> bool {
        let mut others = self.now.weights.others_than(&self.saved.weights);
        self.now.materials != self.saved.materials || others.next().is_some()
    }

    /// Whether the ground is drawn with its materials. A world without a list is drawn with
    /// those of the heights, which look the same.
    pub fn is_painted(&self) -> bool {
        self.has_list || self.is_unsaved()
    }

    /// What the view is to have, if it was not told: the materials, and what is painted.
    pub fn take_new(&mut self) -> Option<(Vec<PaintMaterial>, HashMap<IVec2, PaintSource>)> {
        if !std::mem::take(&mut self.is_new) || self.check().is_err() {
            return None;
        }
        let weights = &self.now.weights;
        let files = self.files.iter().filter(|(at, _)| weights.is_unread(**at));
        let files = files.map(|(at, file)| (*at, PaintSource::File(file.entry.clone())));
        let painted = weights.painted();
        let painted = painted.map(|(at, weights)| (at, PaintSource::Edited(weights.clone())));
        let sectors = files.chain(painted).collect();
        Some((self.now.materials.clone(), sectors))
    }

    /// What the stroke does that goes on.
    pub fn painting(&self) -> Option<Painting> {
        self.stroke.as_ref().map(|it| it.stroke.painting())
    }

    pub fn begin_stroke(&mut self, painting: Painting) {
        self.stroke = Some(Going {
            stroke: PaintStroke::new(painting),
            before: self.now.weights.clone(),
        });
    }

    /// To a place in metres, or off the ground. Whether the brush came down on the way. An error
    /// is why it could not: the stroke is over then, and did nothing.
    pub fn move_stroke(&mut self, to: Option<DVec2>) -> Result<bool, String> {
        let Some(going) = &mut self.stroke else {
            return Ok(false);
        };
        let Some(to) = to else {
            going.stroke.lift();
            return Ok(false);
        };
        let places = going.stroke.go_to(to);
        self.press(places)
    }

    /// The brush comes down where it is.
    pub fn press_again(&mut self) -> Result<(), String> {
        let at = self.stroke.as_ref().and_then(|it| it.stroke.at());
        self.press(at.into_iter().collect()).map(|_| ())
    }

    fn press(&mut self, places: Vec<IVec2>) -> Result<bool, String> {
        let Some(mut going) = self.stroke.take() else {
            return Ok(false);
        };
        for at in &places {
            let radius = going.stroke.painting().brush.radius;
            let unread = self.now.weights.unread_under(*at, radius);
            if let Err(why) = self.read(unread) {
                self.stroke = Some(going);
                self.cancel_stroke();
                return Err(why);
            }
            going.stroke.press(&mut self.now.weights, *at);
        }
        self.stroke = Some(going);
        self.is_new |= !places.is_empty();
        Ok(!places.is_empty())
    }

    /// What it did, for the undo history. Nothing if all is as before it.
    pub fn end_stroke(&mut self) -> Option<PaintCommand> {
        let change = self.stroke.take()?.stroke.end(&mut self.now.weights);
        self.has_changed();
        let materials = self.now.materials.iter().zip(change.layers());
        let materials = materials.map(|(it, is_used)| is_used.then(|| it.material.clone()));
        (!change.is_empty()).then(|| PaintCommand {
            materials: materials.collect(),
            change,
            did_all: true,
        })
    }

    /// The ground is as before it.
    pub fn cancel_stroke(&mut self) {
        if let Some(going) = self.stroke.take() {
            self.now.weights = going.before;
            self.is_new = true;
        }
    }

    /// One picture of a material is as wide as this from now on. A step of the history begins
    /// with the first one, and ends with [`Self::end_resize`].
    pub fn resize(&mut self, layer: usize, metres: f32) {
        let before = self.now.materials.clone();
        if let Some(material) = self.now.materials.get_mut(layer) {
            material.metres = metres;
            self.resized.get_or_insert(before);
            self.is_new = true;
        }
    }

    pub fn end_resize(&mut self) -> Option<MaterialsCommand> {
        let before = self.resized.take()?;
        let after = self.now.materials.clone();
        (before != after).then_some(MaterialsCommand { before, after })
    }

    /// One more, or another one in place of a layer. It is a step of the history.
    pub fn with_material(&self, layer: usize, path: &str) -> Result<MaterialsCommand, String> {
        let before = self.now.materials.clone();
        let mut after = before.clone();
        if AssetType::from_path(path.as_ref()) != AssetType::Material {
            return Err(format!("{path} is no material"));
        }
        // Windows does not tell capital letters apart.
        let is_same = |it: &PaintMaterial| it.material.to_uppercase() == path.to_uppercase();
        if before.iter().any(is_same) {
            return Err(format!("{path} is there already"));
        }
        match after.get_mut(layer) {
            Some(material) => material.material = path.to_string(),
            None => after.push(PaintMaterial {
                material: path.to_string(),
                metres: before.last().map_or(PLAIN_METRES, |it| it.metres),
            }),
        }
        Ok(MaterialsCommand { before, after })
    }

    /// The material of a layer is to go, with all that is painted with it. It is a step of the
    /// history. The first one stays: it is where nothing is painted.
    pub fn without_material(&self, layer: usize) -> Result<RemoveMaterialCommand, String> {
        let before = self.now.materials.clone();
        if layer == 0 {
            return Err("the first material is the ground where nothing is painted".into());
        }
        let gone = before.get(layer).ok_or("there is no such material")?;
        let what = format!("Remove Ground Material {}", material_name(&gone.material));
        Ok(RemoveMaterialCommand {
            layer,
            before,
            what,
            sectors: Vec::new(),
            did_all: true,
        })
    }

    /// Reads all that can have something from the number `layer` on, and `others`.
    fn read_from(&mut self, layer: usize, others: &[SectorWithout]) -> Result<(), String> {
        let is_other = |at: &IVec2| others.iter().any(|it| it.at == *at);
        let files = self.files.iter();
        let files = files.filter(|(at, file)| file.layers > layer || is_other(at));
        let unread = files.filter(|(at, _)| self.now.weights.is_unread(**at));
        self.read(unread.map(|(at, _)| *at).collect())
    }

    /// Whether the materials are these, and nothing else goes on that is about them.
    fn check_materials(&self, wanted: &[PaintMaterial]) -> Result<(), String> {
        self.check()?;
        if self.stroke.is_some() || self.resized.is_some() {
            return Err("the ground is being painted".into());
        }
        match self.now.materials == wanted {
            true => Ok(()),
            false => Err(MATERIALS.into()),
        }
    }

    /// All of it or, with an error, nothing.
    fn take_out(&mut self, step: &mut RemoveMaterialCommand) -> Result<(), String> {
        self.check_materials(&step.before)?;
        self.read_from(step.layer, &[])?;
        let painted = self.now.weights.painted();
        let painted = painted.filter(|(_, weights)| weights.uses_from(step.layer));
        let sectors = painted.map(|(at, old)| SectorWithout {
            at,
            old: old.clone(),
            new: Arc::new(old.without(step.layer)),
        });
        step.sectors = sectors.collect();
        for SectorWithout { at, new, .. } in &step.sectors {
            self.now.weights.insert(*at, (**new).clone());
        }
        self.now.materials = step.after();
        step.did_all = true;
        self.has_changed();
        Ok(())
    }

    /// The same. What somebody else painted since stays, with the numbers from before.
    fn put_back(&mut self, step: &mut RemoveMaterialCommand) -> Result<(), String> {
        self.check_materials(&step.after())?;
        self.read_from(step.layer, &step.sectors)?;
        let known: BTreeSet<_> = step.sectors.iter().map(|it| (it.at.y, it.at.x)).collect();
        let painted = self.now.weights.painted();
        let others = painted.filter(|(at, weights)| {
            !known.contains(&(at.y, at.x)) && weights.uses_from(step.layer)
        });
        let others = others.map(|(at, weights)| (at, weights.with_gap(step.layer)));
        let mut all: Vec<(IVec2, Weights)> = others.collect();
        step.did_all = true;
        for SectorWithout { at, old, new } in &step.sectors {
            let now = self.now.weights.sector(*at).cloned().unwrap_or_default();
            let (weights, is_all) = now.put_back(step.layer, old, new);
            step.did_all &= is_all;
            all.push((*at, weights));
        }
        for (at, weights) in all {
            // The world may have lost it.
            step.did_all &= self.now.weights.insert(at, weights);
        }
        self.now.materials = step.before.clone();
        self.has_changed();
        Ok(())
    }

    /// Whether some of a material after the first `count` is in `weights`, or in a file that
    /// is not read there.
    fn is_painted_after(&self, count: usize, weights: &Paint) -> Result<bool, String> {
        if count >= self.now.materials.len().max(self.saved.materials.len()) {
            return Ok(false);
        }
        let files = self.files.iter().filter(|(_, file)| file.layers > count);
        for (_, file) in files.filter(|(at, _)| weights.is_unread(**at)) {
            let weights = self.read_file(&file.entry, &self.saved.materials)?;
            if weights.layers()[count..].contains(&true) {
                return Ok(true);
            }
        }
        Ok(weights.uses_more_than(count))
    }

    fn set_materials(
        &mut self,
        from: &[PaintMaterial],
        to: &[PaintMaterial],
    ) -> Result<(), String> {
        self.check()?;
        if self.now.materials != from && self.now.materials != to {
            return Err(MATERIALS.into());
        }
        if self.is_painted_after(to.len(), &self.now.weights)? {
            return Err("the ground is painted with this material".into());
        }
        self.now.materials = to.to_vec();
        self.is_new = true;
        Ok(())
    }

    /// Sectors that are as saved again are the saved ones, as with the heights.
    fn has_changed(&mut self) {
        self.now.weights.share(&self.saved.weights);
        // One that the world lost was only there for what was not saved of it.
        let unsaved = self.now.weights.others_than(&self.saved.weights);
        let unsaved: BTreeSet<_> = unsaved.map(|at| (at.y, at.x)).collect();
        let stays = |at: IVec2| [&self.places, &unsaved].map(|it| it.contains(&(at.y, at.x)));
        let stays = |at: IVec2| stays(at).contains(&true);
        self.now.weights.retain(stays);
        self.saved.weights.retain(stays);
        self.files.retain(|at, _| stays(*at));
        self.is_new = true;
    }

    /// Does a stroke again, or takes it back. Whether that was all of it.
    fn change(&mut self, step: &PaintCommand, is_undone: bool) -> Result<bool, String> {
        self.check()?;
        let PaintCommand {
            change, materials, ..
        } = step;
        for (layer, material) in materials.iter().enumerate() {
            let now = self.now.materials.get(layer).map(|it| &it.material);
            if material.is_some() && material.as_ref() != now {
                return Err("the ground does not have the material of it any more".into());
            }
        }
        self.read(change.unread(&self.now.weights))?;
        let weights = &mut self.now.weights;
        let did_all = match is_undone {
            true => change.revert(weights),
            false => change.apply(weights),
        };
        self.has_changed();
        Ok(did_all)
    }

    /// `None` if all is saved. `sectors` is the list of the world.
    pub fn files_to_save(&self, sectors: &[SectorEntry]) -> Result<Option<PaintSave>, String> {
        if !self.is_unsaved() {
            return Ok(None);
        }
        self.check()?;
        let name = scene_name(&self.scene).ok_or("the scene has no name")?;
        let path = paint_list_rel(&self.scene).ok_or("the scene has no name")?;
        let entries = self.files.iter().map(|(at, file)| (*at, &file.entry));
        let mut entries: HashMap<IVec2, PaintedSector> =
            entries.map(|(at, entry)| (at, entry.clone())).collect();
        let (mut files, mut gone) = (Vec::new(), Vec::new());
        for at in self.now.weights.others_than(&self.saved.weights) {
            if !sectors.iter().any(|it| IVec2::from(it.coord) == at) {
                return Err(GONE.into());
            }
            let Some(weights) = self.now.weights.sector(at) else {
                let old = entries.remove(&at).into_iter();
                gone.extend(old.flat_map(|it| [it.weights, it.far]));
                continue;
            };
            let bytes = weights.to_bytes();
            let entry = PaintedSector::new(&name, at.into(), fnv1a_64(&bytes));
            files.push((entry.weights.clone(), bytes));
            files.push((entry.far.clone(), Far::of(weights).to_bytes()));
            entries.insert(at, entry);
        }
        let mut list = list_of(&self.now.materials);
        list.sectors = entries.into_values().collect();
        list.sectors.sort_by_key(|it| (it.coord[1], it.coord[0]));
        list.check(&name)?;
        // The same on Windows, where it would have other line ends.
        let pretty = ron::ser::PrettyConfig::default().new_line("\n".to_string());
        let text = ron::ser::to_string_pretty(&list, pretty).map_err(|e| e.to_string())?;
        files.push((path, text.into_bytes()));
        Ok(Some(PaintSave { files, gone, list }))
    }

    /// It is in the files, or will be.
    pub fn mark_saved(&mut self, save: &PaintSave) {
        let layers = save.list.materials.len();
        let old = std::mem::take(&mut self.files);
        for entry in &save.list.sectors {
            let at = entry.coord.into();
            let layers = match old.get(&at) {
                Some(old) if old.entry == *entry => old.layers,
                _ => layers,
            };
            let entry = entry.clone();
            self.files.insert(at, File { entry, layers });
        }
        self.saved = self.now.clone();
        self.has_list = true;
    }

    /// What is not saved, to be put after the text of the scene in its copy: the materials, and
    /// of each sector the weights that its file does not have. With each is a hash of what the
    /// files had.
    pub fn to_text(&self) -> String {
        if !self.is_unsaved() {
            return String::new();
        }
        let line = |at: IVec2| {
            let (now, saved) = (&self.now.weights, &self.saved.weights);
            let (now, saved_weights) = (now.sector(at), saved.sector(at));
            let base = Weights::default();
            let [now, saved] = [now, saved_weights].map(|it| it.map_or(&base, |it| &**it));
            let runs = BASE64_STANDARD.encode(runs(now.texels(), saved.texels()));
            format!("\n{LINE}{} {} {:x} {runs}", at.x, at.y, self.file_hash(at))
        };
        let materials = ron::to_string(&self.now.materials).unwrap_or_default();
        let materials = BASE64_STANDARD.encode(materials);
        let saved = hash_of(&self.saved.materials);
        let sectors = self.now.weights.others_than(&self.saved.weights).map(line);
        format!("\n{LINE}{saved:x} {materials}") + &sectors.collect::<String>()
    }

    fn file_hash(&self, at: IVec2) -> u64 {
        self.files.get(&at).map_or(0, |file| file.entry.hash)
    }

    /// Lays a copy over what the files have. Gives what to tell the user if they are others than
    /// when it was made.
    pub fn restore(&mut self, copy: CopiedPaint) -> Result<Option<&'static str>, String> {
        let Some(materials) = copy.materials else {
            return Ok(None);
        };
        self.check()?;
        let same = hash_of(&self.saved.materials) == materials.saved;
        if !same && self.saved.materials != materials.now {
            return Err(MATERIALS.into());
        }
        let around: BTreeSet<_> = copy.sectors.iter().flat_map(|it| around(it.at)).collect();
        let around = around.into_iter().map(|(y, x)| IVec2::new(x, y));
        let unread = around.filter(|at| self.now.weights.is_unread(*at));
        self.read(unread.collect())?;
        // The copy has each place that had some of a material with another number now. One that
        // it does not have was painted since, and means what the files mean.
        let is_other = |it: &&CopiedSector| self.file_hash(it.at) != it.saved;
        let moved = moved_layers(&self.saved.materials, &materials.now);
        if let Some(first) = moved.iter().position(|it| *it) {
            let same = copy.sectors.iter().filter(|it| !is_other(it));
            let same: HashSet<IVec2> = same.map(|it| it.at).collect();
            let places = copy.sectors.iter().flat_map(|it| &it.texels);
            let places: HashSet<IVec2> = places.map(|(at, _)| *at).collect();
            let files = self.files.iter().filter(|(_, file)| file.layers > first);
            for (at, file) in files.filter(|(at, _)| !same.contains(at)) {
                let weights = self.read_file(&file.entry, &self.saved.materials)?;
                let mut theirs = weights.texels().iter().enumerate();
                if theirs.any(|(i, texel)| {
                    let is_kept = || places.contains(&(*at * SECTOR_METRES + place_of(i)));
                    is_any(texel.map(|it| it > 0), moved) && !is_kept()
                }) {
                    return Err(MOVED.into());
                }
            }
        }
        let was_changed = copy.sectors.iter().any(|it| is_other(&it));
        let mut weights = self.now.weights.clone();
        for sector in copy.sectors {
            weights.set(&sector.texels);
            weights.forget_base(sector.texels.iter().map(|(at, _)| *at));
        }
        if self.is_painted_after(materials.now.len(), &weights)? {
            return Err(LACKING.into());
        }
        self.now = Painted {
            materials: materials.now,
            weights,
        };
        self.has_changed();
        Ok(was_changed.then_some(CHANGED))
    }
}

/// What the user is told of the paint of a scene.
const CHANGED: &str = "was painted by somebody else on disk; keeping your unsaved paint, which a \
                       save writes over it";
/// Why a save or an edit is refused, too.
const GONE: &str = "has fewer sectors on disk; your unsaved paint there cannot be saved now";
const LACKING: &str =
    "is painted on disk with a material that you took away; add that again to save";
const MOVED: &str =
    "was painted by somebody else since you removed a material; undo that to take their paint in";
const REPLACED: &str =
    "was painted by somebody else with a material that you replaced; it has yours \
                        there now";
const MATERIALS: &str = "has other paint materials on disk now than the ones you painted with";

/// Which numbers mean a material on disk that has another number in `own`, or stand for one in
/// `own` that has another number on disk.
fn moved_layers(on_disk: &[PaintMaterial], own: &[PaintMaterial]) -> [bool; LAYERS] {
    let place = |list: &[PaintMaterial], wanted: Option<&PaintMaterial>| {
        let wanted = wanted?;
        list.iter().position(|it| it.material == wanted.material)
    };
    std::array::from_fn(|layer| {
        let [there, here] = [
            place(own, on_disk.get(layer)),
            place(on_disk, own.get(layer)),
        ];
        [there, here].iter().flatten().any(|it| *it != layer)
    })
}

fn is_any(used: [bool; LAYERS], of: [bool; LAYERS]) -> bool {
    used.iter().zip(of).any(|(used, is_it)| *used && is_it)
}

/// The list of a scene as it is on disk, or as it would be if there were one.
struct OnDisk {
    has_list: bool,
    materials: Vec<PaintMaterial>,
    entries: HashMap<IVec2, PaintedSector>,
    /// The sectors of the world, row by row.
    places: BTreeSet<(i32, i32)>,
}

impl OnDisk {
    fn new(
        list: Option<&PaintList>,
        ground: &Terrain,
        sectors: &[SectorEntry],
    ) -> Result<Self, String> {
        let materials = match list {
            Some(list) => list.materials.clone(),
            None => {
                let mut all = ground.sectors().map(|(_, sector)| sector.material());
                let first = all.next().ok_or("this scene has no ground")?;
                if all.any(|it| it != first) {
                    return Err("its parts have different materials".into());
                }
                vec![PaintMaterial {
                    material: first.to_string(),
                    metres: PLAIN_METRES,
                }]
            }
        };
        let entries = list.into_iter().flat_map(|list| &list.sectors);
        Ok(Self {
            has_list: list.is_some(),
            materials,
            entries: entries.map(|it| (it.coord.into(), it.clone())).collect(),
            places: sectors
                .iter()
                .map(|it| (it.coord[1], it.coord[0]))
                .collect(),
        })
    }
}

fn list_of(materials: &[PaintMaterial]) -> PaintList {
    PaintList {
        version: PAINT_LIST_VERSION,
        materials: materials.to_vec(),
        sectors: Vec::new(),
    }
}

/// A sector and the eight around it, by row and column.
fn around(at: IVec2) -> impl Iterator<Item = (i32, i32)> {
    (0..9).map(move |i| (at.y + i / 3 - 1, at.x + i % 3 - 1))
}

/// The places along the edges of a sector, in metres.
fn edges(at: IVec2) -> impl Iterator<Item = IVec2> {
    let last = SECTOR_METRES;
    let places = (0..=last).flat_map(move |i| [(i, 0), (i, last), (0, i), (last, i)]);
    places.map(move |place| at * SECTOR_METRES + IVec2::from(place))
}

fn hash_of(materials: &[PaintMaterial]) -> u64 {
    let text = ron::to_string(materials).unwrap_or_default();
    fnv1a_64(text.as_bytes())
}

/// The texels that are not as in `saved`: where some begin, how many there are, and those.
fn runs(now: &[Texel], saved: &[Texel]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut at = 0;
    while at < now.len() {
        let other = (at..now.len()).take_while(|i| now[*i] != saved[*i]).count();
        if other > 0 {
            let head = [at as u32, other as u32].map(u32::to_le_bytes);
            bytes.extend_from_slice(head.as_flattened());
            bytes.extend_from_slice(now[at..at + other].as_flattened());
        }
        at += other.max(1);
    }
    bytes
}

/// Where a texel is in its sector, in metres.
fn place_of(texel: usize) -> IVec2 {
    IVec2::new((texel % SIDE) as i32, (texel / SIDE) as i32)
}

/// The places of [`runs`] in the world.
fn read_runs(sector: IVec2, mut bytes: &[u8]) -> Result<Vec<(IVec2, Texel)>, String> {
    const CUT: &str = "a sector is cut off";
    let mut texels = Vec::new();
    while !bytes.is_empty() {
        let (head, rest) = bytes.split_first_chunk::<8>().ok_or(CUT)?;
        let [start, count] = [&head[..4], &head[4..]].map(|it| {
            it.iter()
                .rev()
                .fold(0, |sum, byte| sum << 8 | *byte as usize)
        });
        let run = rest.get(..count * 4).ok_or(CUT)?;
        if start + count > SIDE * SIDE {
            return Err("a sector has too many places".into());
        }
        for (i, texel) in (start..).zip(run.as_chunks::<4>().0) {
            if texel.iter().map(|it| u32::from(*it)).sum::<u32>() != 255 {
                return Err(format!("the weights {texel:?} are not 255"));
            }
            texels.push((sector * SECTOR_METRES + place_of(i), *texel));
        }
        bytes = &rest[count * 4..];
    }
    Ok(texels)
}

struct CopiedMaterials {
    /// The hash of those of the files when the copy was made.
    saved: u64,
    now: Vec<PaintMaterial>,
}

struct CopiedSector {
    at: IVec2,
    /// The hash of its file when the copy was made.
    saved: u64,
    texels: Vec<(IVec2, Texel)>,
}

/// The paint in the copy of a scene.
#[derive(Default)]
pub struct CopiedPaint {
    materials: Option<CopiedMaterials>,
    sectors: Vec<CopiedSector>,
}

impl CopiedPaint {
    /// From the lines that [`PaintEdits::to_text`] made, which are the last ones of `text`.
    pub fn read(text: &str) -> Result<Self, String> {
        // The scene itself may have such a text.
        let lines = text.lines().rev().map_while(|line| line.strip_prefix(LINE));
        let mut copy = Self::default();
        for line in lines {
            copy.read_line(line)
                .map_err(|e| format!("its paint: {e}"))?;
        }
        if copy.materials.is_none() && !copy.sectors.is_empty() {
            return Err("its paint: the materials are cut off".into());
        }
        let count = copy.materials.as_ref().map_or(0, |it| it.now.len());
        let texels = copy.sectors.iter().flat_map(|it| &it.texels);
        let mut others = texels.flat_map(|(_, texel)| texel.iter().skip(count));
        if others.any(|weight| *weight > 0) {
            return Err("its paint: a material is missing".into());
        }
        Ok(copy)
    }

    fn read_line(&mut self, line: &str) -> Result<(), String> {
        let number = |text: &str| text.parse::<i32>().map_err(|e| e.to_string());
        let hash = |text: &str| u64::from_str_radix(text, 16).map_err(|e| e.to_string());
        let bytes = |text: &str| BASE64_STANDARD.decode(text).map_err(|e| e.to_string());
        match line.split(' ').collect::<Vec<_>>()[..] {
            [saved, materials] if self.materials.is_none() => {
                let now: Vec<PaintMaterial> =
                    ron::de::from_bytes(&bytes(materials)?).map_err(|e| e.to_string())?;
                let saved = hash(saved)?;
                self.materials = Some(CopiedMaterials { saved, now });
            }
            [x, y, saved, runs] => {
                let at = IVec2::new(number(x)?, number(y)?);
                self.sectors.push(CopiedSector {
                    at,
                    saved: hash(saved)?,
                    texels: read_runs(at, &bytes(runs)?)?,
                });
            }
            _ => return Err("a line is cut off".into()),
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.materials.is_none()
    }

    /// Whether a world with these sectors can have all of it.
    pub fn check(&self, sectors: &[SectorEntry]) -> Result<(), String> {
        let is_there = |it: &CopiedSector| {
            let mut coords = sectors.iter().map(|it| IVec2::from(it.coord));
            coords.any(|at| at == it.at)
        };
        let all = self.sectors.iter().all(is_there);
        all.then_some(()).ok_or(GONE.into())
    }
}

/// `did_all`: whether nothing else had changed the ground since.
pub struct PaintCommand {
    /// Those that the ground has to have for it. The others may have become other ones.
    materials: Vec<Option<String>>,
    change: PaintChange,
    did_all: bool,
}

impl Command for PaintCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.did_all = doc.roots.paint_mut().change(self, false)?;
        Ok(Vec::new())
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.did_all = doc.roots.paint_mut().change(self, true)?;
        Ok(Vec::new())
    }

    fn did_all(&self) -> bool {
        self.did_all
    }

    fn is_of_ground(&self) -> bool {
        true
    }

    fn description(&self) -> &str {
        "Paint Ground"
    }
}

/// The materials of the ground became others, or one more, or other sizes.
#[derive(Debug)]
pub struct MaterialsCommand {
    before: Vec<PaintMaterial>,
    after: Vec<PaintMaterial>,
}

impl Command for MaterialsCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let paint = doc.roots.paint_mut();
        paint.set_materials(&self.before, &self.after)?;
        Ok(Vec::new())
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let paint = doc.roots.paint_mut();
        paint.set_materials(&self.after, &self.before)?;
        Ok(Vec::new())
    }

    fn is_of_ground(&self) -> bool {
        true
    }

    fn description(&self) -> &str {
        match self.before.len() == self.after.len() {
            true => "Change Ground Material",
            false => "Add Ground Material",
        }
    }
}

/// What the removal of a material made of a sector.
struct SectorWithout {
    at: IVec2,
    old: Arc<Weights>,
    new: Arc<Weights>,
}

/// A material of the ground went, and what was painted with it.
pub struct RemoveMaterialCommand {
    layer: usize,
    before: Vec<PaintMaterial>,
    what: String,
    /// Those that had some of it, or of one after it.
    sectors: Vec<SectorWithout>,
    did_all: bool,
}

impl RemoveMaterialCommand {
    fn after(&self) -> Vec<PaintMaterial> {
        let mut after = self.before.clone();
        after.remove(self.layer);
        after
    }
}

impl Command for RemoveMaterialCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        doc.roots.paint_mut().take_out(self)?;
        Ok(Vec::new())
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        doc.roots.paint_mut().put_back(self)?;
        Ok(Vec::new())
    }

    fn did_all(&self) -> bool {
        self.did_all
    }

    fn is_of_ground(&self) -> bool {
        true
    }

    fn description(&self) -> &str {
        &self.what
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
    use game_shared::painting::PaintTool;
    use game_shared::terrain::Sector;
    use std::cell::RefCell;

    const SCENE: &str = "scenes/a/b.scene";
    const LIST: &str = "world/a/b.paint.ron";
    /// Of the first sector alone, and of the edge that it has with the second one.
    const INSIDE: DVec2 = DVec2::new(100.0, 100.0);
    const EDGE: DVec2 = DVec2::new(256.0, 100.0);
    const THIRD: DVec2 = DVec2::new(612.0, 100.0);

    thread_local! {
        /// The files by their paths. One without bytes cannot be read.
        static DISK: RefCell<HashMap<String, Vec<u8>>> = RefCell::default();
    }

    fn read(path: &str) -> io::Result<Vec<u8>> {
        let file = DISK.with_borrow(|disk| disk.get(path).cloned());
        let file = file.ok_or(io::ErrorKind::NotFound)?;
        match file.is_empty() {
            true => Err(io::ErrorKind::PermissionDenied.into()),
            false => Ok(file),
        }
    }

    fn write(files: Vec<(String, Vec<u8>)>) {
        DISK.with_borrow_mut(|disk| disk.extend(files));
    }

    /// Three sectors in a row.
    fn sectors() -> Vec<SectorEntry> {
        let entry = |x: i32| SectorEntry {
            coord: [x, 0],
            heights: format!("terrain/a/{x}.heights"),
            props: None,
        };
        (0..3).map(entry).collect()
    }

    fn ground() -> Terrain {
        let mut terrain = Terrain::default();
        for x in 0..3 {
            terrain.insert(IVec2::new(x, 0), Sector::new("a.material", |_, _| 0.0));
        }
        terrain
    }

    fn list_on_disk() -> Option<PaintList> {
        let bytes = read(LIST).ok()?;
        Some(ron::de::from_bytes(&bytes).expect("a list"))
    }

    fn load(paint: &mut PaintEdits) -> Vec<&'static str> {
        paint.read = read;
        paint.loaded(SCENE, Ok(list_on_disk().as_ref()), &ground(), &sectors())
    }

    fn opened() -> PaintEdits {
        let mut paint = PaintEdits::default();
        assert_eq!(load(&mut paint), [""; 0]);
        assert_eq!(paint.check(), Ok(()));
        assert!(!paint.is_unsaved());
        paint
    }

    fn add(paint: &mut PaintEdits, path: &str) -> MaterialsCommand {
        let count = paint.materials().len();
        let command = paint.with_material(count, path).expect("a new one");
        paint
            .set_materials(&command.before, &command.after)
            .expect("it can");
        command
    }

    fn begin(paint: &mut PaintEdits, layer: usize, at: DVec2) -> Result<bool, String> {
        paint.begin_stroke(Painting {
            tool: PaintTool::Paint,
            layer,
            brush: Brush {
                radius: 1_000,
                falloff: 0.0,
            },
            strength: 1.0,
        });
        paint.move_stroke(Some(at))
    }

    fn stroke_of(paint: &mut PaintEdits, layer: usize, at: DVec2) -> Option<PaintCommand> {
        begin(paint, layer, at).expect("all is read");
        (0..30).for_each(|_| paint.press_again().expect("all is read"));
        paint.end_stroke()
    }

    fn stroke(paint: &mut PaintEdits, at: DVec2) -> PaintCommand {
        stroke_of(paint, 1, at).expect("it did something")
    }

    fn texel(paint: &PaintEdits, at: DVec2) -> Option<Texel> {
        paint.now.weights.texel(at.as_ivec2())
    }

    /// Into the files, as the editor does.
    fn save(paint: &mut PaintEdits) -> Vec<String> {
        let list = list_on_disk();
        let told = paint.read_again(Ok(list.as_ref()), &ground(), &sectors());
        assert_eq!(told, Ok(vec![]));
        let save = paint.files_to_save(&sectors()).expect("it can be saved");
        let save = save.expect("something is not saved");
        write(save.files.clone());
        paint.mark_saved(&save);
        for gone in &save.gone {
            DISK.with_borrow_mut(|disk| disk.remove(gone));
        }
        assert!(!paint.is_unsaved());
        save.files.into_iter().map(|(path, _)| path).collect()
    }

    /// A world on disk with two materials, and paint in the first and the third sector.
    fn painted() -> PaintEdits {
        let mut paint = opened();
        add(&mut paint, "b.material");
        stroke(&mut paint, INSIDE);
        stroke(&mut paint, THIRD);
        save(&mut paint);
        opened()
    }

    const GREEN: Texel = [0, 255, 0, 0];

    #[test]
    fn a_stroke_is_one_step_that_is_undone_and_saved_with_the_scene() {
        let registry = ComponentRegistry::engine();
        let (mut world, mut roots) = (hecs::World::new(), Roots::default());
        *roots.paint_mut() = opened();
        let mut doc = SceneDocument {
            world: &mut world,
            roots: &mut roots,
            registry: &registry,
            files: &AssetFiles::game(),
            path: "",
        };
        let mut history = CommandHistory::default();
        let paint = doc.roots.paint_mut();
        assert_eq!(paint.materials()[0].material, "a.material");
        assert!(paint.with_material(1, "A.material").is_err());
        assert!(paint.with_material(1, "a.mesh").is_err());
        let command = paint.with_material(1, "b.material").expect("a new one");
        history.execute(Box::new(command), &mut doc).expect("done");
        assert!(doc.roots.has_unsaved_ground());
        let command = stroke(doc.roots.paint_mut(), EDGE);
        history.execute(Box::new(command), &mut doc).expect("done");
        let paint = doc.roots.paint_mut();
        assert_eq!(texel(paint, EDGE), Some(GREEN));
        assert_eq!(paint.now.weights.check_edges(), Ok(()));

        assert!(paint.is_painted());
        let files = save(paint);
        let both = ["0_0.weights", "0_0.far", "1_0.weights", "1_0.far"];
        let mut all: Vec<_> = both.iter().map(|it| format!("paint/a/b/{it}")).collect();
        all.push(LIST.into());
        assert_eq!(files, all);
        let mut again = opened();
        assert!(again.is_painted());
        assert_eq!(again.materials(), paint.materials());
        again.read(vec![IVec2::ZERO, IVec2::X]).expect("the files");
        assert_eq!(again.now.weights, paint.now.weights);

        // Nothing is painted any more, and the files go with the next save.
        history.undo(&mut doc).expect("undone").expect("a step");
        let paint = doc.roots.paint_mut();
        assert_eq!(texel(paint, EDGE), Some(BASE));
        assert_eq!(save(paint), [LIST]);
        assert_eq!(DISK.with_borrow(HashMap::len), 1);
        history.undo(&mut doc).expect("undone").expect("a step");
        assert_eq!(doc.roots.paint().materials().len(), 1);
        for _ in 0..2 {
            history.redo(&mut doc).expect("done again").expect("a step");
        }
        assert_eq!(texel(doc.roots.paint(), EDGE), Some(GREEN));
    }

    /// Of the objects.
    struct Other;

    impl Command for Other {
        fn apply(&mut self, _: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
            Ok(Vec::new())
        }

        fn revert(&mut self, _: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
            Ok(Vec::new())
        }

        fn description(&self) -> &str {
            "Other"
        }
    }

    #[test]
    fn the_file_of_the_scene_is_right_as_long_as_only_the_ground_changed() {
        let registry = ComponentRegistry::engine();
        let (mut world, mut roots) = (hecs::World::new(), Roots::default());
        *roots.paint_mut() = opened();
        let mut doc = SceneDocument {
            world: &mut world,
            roots: &mut roots,
            registry: &registry,
            files: &AssetFiles::game(),
            path: "",
        };
        let mut history = CommandHistory::default();
        assert!(history.has_saved_objects());
        for path in ["b.material", "c.material"] {
            let paint = doc.roots.paint();
            let command = paint.with_material(paint.materials().len(), path);
            let command = Box::new(command.expect("a new one"));
            history.execute(command, &mut doc).expect("done");
            assert!(history.is_dirty() && history.has_saved_objects());
        }
        history.execute(Box::new(Other), &mut doc).expect("done");
        assert!(!history.has_saved_objects());
        history.undo(&mut doc).expect("undone");
        assert!(history.has_saved_objects());
        history.mark_saved();
        history.redo(&mut doc).expect("done again");
        assert!(!history.has_saved_objects());
        // Back over what was saved, and to before the two materials.
        for _ in 0..3 {
            history.undo(&mut doc).expect("undone");
            assert!(history.has_saved_objects());
        }
        assert!(history.is_dirty());
        // What was saved is on no way that the history has.
        history.set_max_history(1);
        for path in ["d.material", "e.material"] {
            let command = doc.roots.paint().with_material(0, path);
            let command = Box::new(command.expect("another one"));
            history.execute(command, &mut doc).expect("done");
            assert!(history.has_saved_objects());
        }
        history.mark_unsaved();
        assert!(!history.has_saved_objects());
    }

    #[test]
    fn a_sector_is_read_when_the_brush_comes_there_and_only_then() {
        let mut paint = painted();
        assert_eq!(texel(&paint, INSIDE), None);
        let (_, sectors) = paint.take_new().expect("it was read");
        assert!(sectors
            .values()
            .all(|it| matches!(it, PaintSource::File(_))));
        assert_eq!(sectors.len(), 2);
        stroke_of(&mut paint, 0, INSIDE + 5.0).expect("over a part of it");
        assert_eq!(texel(&paint, INSIDE), Some(BASE));
        assert_eq!(texel(&paint, INSIDE - 5.0), Some(GREEN), "of the file");
        assert_eq!(texel(&paint, THIRD), None);

        // A stroke that comes to one that cannot be read does nothing at all.
        let before = paint.now.weights.clone();
        write(vec![("paint/a/b/2_0.weights".into(), Vec::new())]);
        assert_eq!(begin(&mut paint, 1, EDGE), Ok(true));
        let why = paint.move_stroke(Some(THIRD)).expect_err("no file");
        assert!(why.contains("2_0.weights"), "{why}");
        assert!(paint.painting().is_none() && paint.end_stroke().is_none());
        assert_eq!(paint.now.weights, before);
    }

    #[test]
    fn a_save_takes_over_what_somebody_else_painted() {
        let mut other = painted();
        let (mut paint, mut early) = (opened(), opened());
        stroke(&mut other, THIRD + 30.0);
        stroke(&mut other, EDGE);
        // Beside what the other one painted, and without the edge.
        stroke(&mut paint, INSIDE + 40.0);
        save(&mut other);
        // The files are not those of the list that is known here.
        let why = begin(&mut early, 1, INSIDE).expect_err("others");
        assert!(why.contains("0_0.weights"), "{why}");
        let list = list_on_disk();
        assert!(paint.is_other_than(list.as_ref()));
        let told = paint.read_again(Ok(list.as_ref()), &ground(), &sectors());
        let told = told.expect("all can be read");
        assert!(told.len() == 1 && told[0].contains("keeping"), "{told:?}");
        assert!(!paint.is_other_than(list.as_ref()));
        assert_eq!(paint.now.weights.check_edges(), Ok(()));
        assert_eq!(texel(&paint, INSIDE + 40.0), Some(GREEN));
        // What the other one has on the edge went with it.
        assert_eq!(texel(&paint, EDGE), Some(BASE));
        assert_eq!(texel(&paint, EDGE + 5.0), Some(GREEN));
        save(&mut paint);
        let mut both = opened();
        let all = (0..3).map(|x| IVec2::new(x, 0)).collect();
        both.read(all).expect("the files");
        assert_eq!(both.now.weights.check_edges(), Ok(()));
        assert_eq!(texel(&both, THIRD + 30.0), Some(GREEN), "of the other one");

        // If one of them cannot be read, nothing is saved, and nothing is lost.
        let mut paint = opened();
        stroke(&mut paint, INSIDE - 40.0);
        let before = paint.now.weights.clone();
        stroke(&mut other, EDGE + 40.0);
        let list = list_on_disk();
        let told = other.read_again(Ok(list.as_ref()), &ground(), &sectors());
        assert!(told.is_ok(), "{told:?}");
        save(&mut other);
        write(vec![("paint/a/b/1_0.weights".into(), Vec::new())]);
        let list = list_on_disk();
        let error = paint.read_again(Ok(list.as_ref()), &ground(), &sectors());
        assert!(error.is_err_and(|e| e.contains("1_0.weights")));
        assert_eq!(paint.now.weights, before);
        assert!(paint.is_unsaved());
    }

    #[test]
    fn what_is_not_saved_keeps_its_edge_beside_one_that_was_not_read() {
        let mut paint = opened();
        add(&mut paint, "b.material");
        stroke(&mut paint, INSIDE);
        stroke(&mut paint, EDGE + 100.0);
        save(&mut paint);
        let (mut paint, mut other) = (opened(), opened());
        stroke(&mut paint, INSIDE + 40.0);
        stroke(&mut other, EDGE);
        save(&mut other);
        assert!(paint.now.weights.is_unread(IVec2::X));
        let list = list_on_disk();
        let told = paint.read_again(Ok(list.as_ref()), &ground(), &sectors());
        assert_eq!(told, Ok(vec![CHANGED]));
        assert_eq!(texel(&paint, EDGE), Some(BASE));
        assert_eq!(paint.now.weights.check_edges(), Ok(()));
        save(&mut paint);
        let mut both = opened();
        both.read(vec![IVec2::ZERO, IVec2::X]).expect("the files");
        assert_eq!(both.now.weights.check_edges(), Ok(()));
    }

    #[test]
    fn a_material_that_somebody_else_painted_with_does_not_go() {
        let mut paint = opened();
        let command = add(&mut paint, "b.material");
        save(&mut paint);
        paint
            .set_materials(&command.after, &command.before)
            .expect("nobody uses it");
        let mut other = opened();
        stroke(&mut other, INSIDE);
        save(&mut other);
        assert_eq!(load(&mut paint), [LACKING]);
        let list = list_on_disk();
        let told = paint.read_again(Ok(list.as_ref()), &ground(), &sectors());
        assert_eq!(told, Err(LACKING.into()));

        // With another one in its place it goes on, and says so.
        add(&mut paint, "c.material");
        let told = paint.read_again(Ok(list.as_ref()), &ground(), &sectors());
        assert_eq!(told, Ok(vec![REPLACED]));
        paint.now.materials.pop();

        // Nor does it with the copy from a crash.
        let copy = format!("()\n{}", paint.to_text());
        let copy = CopiedPaint::read(&copy).expect("as it was written");
        let mut restored = opened();
        assert_eq!(restored.restore(copy), Err(LACKING.into()));
        assert!(!restored.is_unsaved() && restored.materials().len() == 2);

        paint
            .set_materials(&command.before, &command.after)
            .expect("it can");
        assert_eq!(load(&mut paint), [""; 0]);
        assert!(!paint.is_unsaved());
        assert!(paint.now.weights.is_unread(IVec2::ZERO));

        // A copy without one that nobody painted with can be had, whatever the list has.
        let command = add(&mut paint, "c.material");
        save(&mut paint);
        paint
            .set_materials(&command.after, &command.before)
            .expect("nobody uses it");
        let copy = format!("()\n{}", paint.to_text());
        let copy = CopiedPaint::read(&copy).expect("as it was written");
        let mut restored = opened();
        assert_eq!(restored.restore(copy), Ok(None));
        assert_eq!(restored.materials().len(), 2);
    }

    #[test]
    fn a_sector_that_comes_or_goes_leaves_no_line_in_the_paint() {
        let two = &sectors()[..2];
        let mut paint = PaintEdits {
            read,
            ..Default::default()
        };
        paint.loaded(SCENE, Ok(None), &ground(), two);
        add(&mut paint, "b.material");
        // Up to the end of the world, which goes on there by now.
        let end = DVec2::new(512.0, 100.0);
        let step = stroke(&mut paint, end);
        paint
            .read_again(Ok(None), &ground(), &sectors())
            .expect("a good one");
        assert_eq!(texel(&paint, end), Some(GREEN));
        assert_eq!(paint.now.weights.check_edges(), Ok(()));
        assert_eq!(paint.change(&step, true), Ok(true));
        stroke(&mut paint, end);
        save(&mut paint);

        // One goes, and somebody takes the paint from what was its edge: that stays so.
        let mut paint = opened();
        let step = stroke(&mut paint, THIRD);
        let mut list = list_on_disk().expect("a list");
        list.sectors.clear();
        paint
            .read_again(Ok(Some(&list)), &ground(), two)
            .expect("a good one");
        let second = paint.now.weights.sector(IVec2::X);
        assert!(second.is_none(), "it has the paint of the one that is gone");
        assert_eq!(paint.change(&step, true), Ok(true));
        assert!(!paint.is_unsaved());
    }

    #[test]
    fn paint_on_a_sector_that_the_world_lost_can_be_undone() {
        let mut paint = painted();
        let step = stroke(&mut paint, THIRD + 30.0);
        let mut list = list_on_disk().expect("a list");
        list.sectors.retain(|it| it.coord != [2, 0]);
        let two = &sectors()[..2];
        for _ in 0..2 {
            let told = paint.read_again(Ok(Some(&list)), &ground(), two);
            assert_eq!(told, Ok(vec![CHANGED, GONE]));
            assert_eq!(paint.files_to_save(two).err(), Some(GONE.into()));
        }
        assert_eq!(paint.change(&step, true), Ok(true));
        assert!(!paint.is_unsaved());
        assert_eq!(paint.files.len(), 1);
        // Nobody paints there any more.
        stroke(&mut paint, DVec2::new(512.0, 100.0));
        let told = paint.read_again(Ok(Some(&list)), &ground(), two);
        assert_eq!(told, Ok(vec![]));
        assert!(paint.files_to_save(two).is_ok());
    }

    #[test]
    fn a_stroke_is_not_done_again_with_another_material() {
        let mut paint = painted();
        let step = stroke(&mut paint, INSIDE + 40.0);
        assert_eq!(paint.change(&step, true), Ok(true));
        let mut list = list_on_disk().expect("a list");
        list.materials[1].metres = 3.0;
        paint.loaded(SCENE, Ok(Some(&list)), &ground(), &sectors());
        assert_eq!(
            paint.change(&step, false),
            Ok(true),
            "its size is no matter"
        );
        assert_eq!(paint.change(&step, true), Ok(true));
        list.materials[1].material = "c.material".into();
        paint.loaded(SCENE, Ok(Some(&list)), &ground(), &sectors());
        assert_eq!(paint.materials()[1].material, "c.material");
        assert!(paint.change(&step, false).is_err());
    }

    #[test]
    fn a_copy_in_which_a_sector_was_erased_leaves_no_file() {
        let mut paint = painted();
        let mut erased = paint.now.weights.clone();
        paint.read(vec![IVec2::ZERO]).expect("the file");
        erased.insert(IVec2::ZERO, Weights::default());
        paint.now.weights = erased;
        let copy = format!("()\n{}", paint.to_text());
        let copy = CopiedPaint::read(&copy).expect("as it was written");
        let mut restored = opened();
        assert_eq!(restored.restore(copy), Ok(None));
        assert_eq!(save(&mut restored), [LIST]);
        assert!(read("paint/a/b/0_0.weights").is_err());
    }

    #[test]
    fn other_materials_on_disk_are_taken_unless_something_is_not_saved() {
        let mut other = painted();
        let mut paint = opened();
        let mut unsaved = opened();
        stroke(&mut unsaved, INSIDE + 30.0);
        add(&mut other, "c.material");
        save(&mut other);
        assert_eq!(load(&mut paint), [""; 0]);
        assert_eq!(paint.materials().len(), 3);

        assert_eq!(load(&mut unsaved), [MATERIALS]);
        assert_eq!(unsaved.materials().len(), 2);
        let list = list_on_disk();
        let error = unsaved.read_again(Ok(list.as_ref()), &ground(), &sectors());
        assert_eq!(error, Err(MATERIALS.into()));
        // The same ones here are none.
        add(&mut unsaved, "c.material");
        save(&mut unsaved);
    }

    #[test]
    fn a_material_goes_only_if_nothing_is_painted_with_it() {
        let mut paint = opened();
        let command = add(&mut paint, "b.material");
        let without = |paint: &mut PaintEdits| paint.set_materials(&command.after, &command.before);
        let step = stroke(&mut paint, INSIDE);
        assert!(without(&mut paint).is_err_and(|e| e.contains("painted with")));
        assert_eq!(paint.change(&step, true), Ok(true));
        assert_eq!(without(&mut paint), Ok(()));
        // A stroke with it cannot be done again.
        assert!(paint.change(&step, false).is_err());

        // Nobody has read the files, so they can have it.
        let mut paint = painted();
        assert!(without(&mut paint).is_err());

        paint.resize(1, 3.0);
        paint.resize(1, 4.0);
        let command = paint.end_resize().expect("a step");
        assert_eq!(command.before[1].metres, PLAIN_METRES);
        assert_eq!(command.after[1].metres, 4.0);
        assert!(paint.end_resize().is_none());
    }

    #[test]
    fn a_world_without_one_material_or_with_a_bad_list_is_refused() {
        let mut two = ground();
        two.insert(IVec2::X, Sector::new("b.material", |_, _| 0.0));
        let mut paint = PaintEdits::default();
        assert!(paint.check().is_err());
        let mut late = opened();
        add(&mut late, "b.material");
        let told = late.read_again(Ok(None), &two, &sectors());
        assert!(told.is_err_and(|e| e.contains("different materials")));
        paint.loaded(SCENE, Ok(None), &two, &sectors());
        assert!(paint
            .check()
            .is_err_and(|e| e.contains("different materials")));
        paint.loaded(SCENE, Err("a bad list".into()), &ground(), &sectors());
        assert_eq!(paint.check(), Err("a bad list".into()));
        assert!(paint.take_new().is_none());
        load(&mut paint);
        assert_eq!(paint.check(), Ok(()));
        // A list that somebody repaired is seen by a save alone, too.
        paint.loaded(SCENE, Err("a bad list".into()), &ground(), &sectors());
        paint
            .read_again(Ok(None), &ground(), &sectors())
            .expect("a good one");
        assert_eq!(paint.check(), Ok(()));
    }

    #[test]
    fn the_copy_of_a_scene_brings_its_paint_back() {
        let mut paint = painted();
        assert_eq!(paint.to_text(), "");
        stroke(&mut paint, EDGE);
        add(&mut paint, "c.material");
        stroke_of(&mut paint, 2, INSIDE).expect("something");
        let scene = format!("(\n1,\n// paint of the scene\n){}", paint.to_text());
        assert_eq!(
            ron::from_str::<(i32,)>(&scene),
            Ok((1,)),
            "RON reads over it"
        );
        // Only what is not in the files.
        assert!(scene.len() < 20_000, "{} bytes", scene.len());

        let copy = || CopiedPaint::read(&scene).expect("as it was written");
        assert_eq!(copy().check(&sectors()), Ok(()));
        assert!(copy().check(&sectors()[..1]).is_err());
        let mut restored = opened();
        assert_eq!(restored.restore(copy()), Ok(None));
        assert_eq!(restored.materials(), paint.materials());
        assert!(restored.is_unsaved());
        for at in [INSIDE, EDGE, EDGE + 7.0, INSIDE - 8.0] {
            assert_eq!(texel(&restored, at), texel(&paint, at), "{at}");
        }
        assert_eq!(restored.now.weights.check_edges(), Ok(()));

        // Since the crash one of the files became another, or the materials did.
        let mut other = opened();
        stroke(&mut other, INSIDE + 60.0);
        save(&mut other);
        let mut restored = opened();
        assert_eq!(restored.restore(copy()), Ok(Some(CHANGED)));
        assert_eq!(texel(&restored, INSIDE + 60.0), Some(GREEN), "it stays");
        assert_eq!(texel(&restored, INSIDE), texel(&paint, INSIDE));
        add(&mut other, "d.material");
        save(&mut other);
        assert_eq!(opened().restore(copy()), Err(MATERIALS.into()));

        assert!(CopiedPaint::read("(\n1,\n)").is_ok_and(|it| it.is_empty()));
        let lines: Vec<&str> = scene.lines().collect();
        let last = lines.len() - 1;
        for bad in [
            scene[..scene.len() - 9].to_string(),
            [&lines[..4], &lines[5..]].concat().join("\n"),
            [&lines[..last], &["// paint 1 0 0"]].concat().join("\n"),
        ] {
            let error = CopiedPaint::read(&bad).err().expect("a bad copy");
            assert!(error.contains("its paint"), "{error}");
        }
    }

    /// The one with the number `layer` goes, with what was painted with it.
    fn remove(paint: &mut PaintEdits, layer: usize) -> RemoveMaterialCommand {
        let mut command = paint.without_material(layer).expect("it can go");
        paint.take_out(&mut command).expect("all is read");
        command
    }

    /// A world on disk with three materials. The second one is in the first sector alone, the
    /// third one on the edge of the first two, over some of the second one, and in the third.
    fn three() -> PaintEdits {
        let mut paint = opened();
        add(&mut paint, "b.material");
        add(&mut paint, "c.material");
        stroke_of(&mut paint, 1, INSIDE).expect("something");
        stroke_of(&mut paint, 2, INSIDE + 8.0).expect("something");
        stroke_of(&mut paint, 2, EDGE).expect("something");
        stroke_of(&mut paint, 2, THIRD).expect("something");
        save(&mut paint);
        opened()
    }

    /// All that is painted, once it is read.
    fn all_weights(paint: &mut PaintEdits) -> Vec<Weights> {
        let sectors: Vec<_> = (0..3).map(|x| IVec2::new(x, 0)).collect();
        let unread = sectors
            .iter()
            .filter(|at| paint.now.weights.is_unread(**at));
        paint
            .read(unread.copied().collect())
            .expect("the files are there");
        let of = |at: &IVec2| paint.now.weights.sector(*at).map(|it| (**it).clone());
        sectors
            .iter()
            .map(|at| of(at).unwrap_or_default())
            .collect()
    }

    fn names(paint: &PaintEdits) -> Vec<&str> {
        paint.materials().iter().map(|it| &*it.material).collect()
    }

    const BLUE: Texel = [0, 0, 255, 0];
    /// Of the first stroke, away from the others.
    const LEFT: DVec2 = DVec2::new(92.0, 100.0);

    #[test]
    fn a_material_goes_with_its_paint_and_an_undo_brings_all_back() {
        let before = all_weights(&mut three());
        let files = DISK.with_borrow(HashMap::clone);
        let mut paint = opened();
        assert_eq!(texel(&paint, INSIDE), None, "nobody read it");
        let left = LEFT.as_ivec2();
        assert_eq!(before[0].texel(left), GREEN);
        let mut command = remove(&mut paint, 1);
        assert_eq!(names(&paint), ["a.material", "c.material"]);
        // Where there was nothing else the first one is, and the third one is the second now.
        assert_eq!(texel(&paint, LEFT), Some(BASE));
        assert_eq!(texel(&paint, INSIDE + 8.0), Some(GREEN));
        assert_eq!(texel(&paint, THIRD), Some(GREEN));
        assert_eq!(paint.now.weights.check_edges(), Ok(()));
        assert!(paint.is_unsaved());
        let without = all_weights(&mut paint);

        paint.put_back(&mut command).expect("undone");
        assert!(command.did_all);
        assert_eq!(names(&paint), ["a.material", "b.material", "c.material"]);
        assert_eq!(all_weights(&mut paint), before);
        assert!(!paint.is_unsaved(), "it is as in the files");

        paint.take_out(&mut command).expect("done again");
        assert_eq!(all_weights(&mut paint), without);
        save(&mut paint);
        assert_eq!(all_weights(&mut opened()), without);
        assert_eq!(names(&opened()), ["a.material", "c.material"]);

        // Also of what was saved without it: the files are those from before, byte for byte.
        paint.put_back(&mut command).expect("undone");
        save(&mut paint);
        assert_eq!(DISK.with_borrow(HashMap::clone), files);
    }

    /// As much of each other one as was there beside it, and never a place without any.
    #[test]
    fn what_was_beside_a_material_takes_its_place() {
        let mut paint = opened();
        add(&mut paint, "b.material");
        add(&mut paint, "c.material");
        for (at, texel) in [(10, [100, 55, 100, 0]), (12, [0, 200, 55, 0])] {
            paint.now.weights.set(&[(IVec2::splat(at), texel)]);
        }
        let mut last = paint.without_material(2).expect("it can go");
        paint.take_out(&mut last).expect("done");
        assert_eq!(
            paint.now.weights.texel(IVec2::splat(10)),
            Some([165, 90, 0, 0])
        );
        paint.put_back(&mut last).expect("undone");
        remove(&mut paint, 1);
        let weights = &paint.now.weights;
        assert_eq!(weights.texel(IVec2::splat(10)), Some([128, 127, 0, 0]));
        assert_eq!(weights.texel(IVec2::splat(12)), Some(GREEN));
        assert_eq!(weights.texel(IVec2::splat(14)), Some(BASE));
    }

    #[test]
    fn the_first_material_stays_and_so_does_one_whose_paint_cannot_be_read() {
        let mut paint = three();
        assert!(paint.without_material(0).is_err());
        assert!(paint.without_material(3).is_err());
        let file = "paint/a/b/2_0.weights".to_string();
        let bytes = DISK.with_borrow_mut(|disk| disk.insert(file.clone(), Vec::new()));
        let mut command = paint.without_material(1).expect("it can go");
        assert!(paint.take_out(&mut command).is_err());
        assert_eq!(paint.materials().len(), 3);
        assert!(!paint.is_unsaved(), "nothing of it was done");
        write(vec![(file, bytes.expect("it was there"))]);
        paint.take_out(&mut command).expect("done");

        // Not in the middle of something else.
        let mut paint = opened();
        let mut command = paint.without_material(1).expect("it can go");
        begin(&mut paint, 1, INSIDE).expect("all is read");
        assert!(paint.take_out(&mut command).is_err());
        paint.cancel_stroke();
        paint.resize(1, 3.0);
        assert!(paint.take_out(&mut command).is_err());
        paint.end_resize();
        // It has another size than when it was asked for.
        assert!(paint.take_out(&mut command).is_err());
        assert_eq!(paint.materials().len(), 3);
    }

    /// Its numbers are those without the material, and mean others after the undo.
    #[test]
    fn an_undo_leaves_what_somebody_else_painted_since() {
        let before = all_weights(&mut three());
        let mut paint = opened();
        let mut command = remove(&mut paint, 1);
        save(&mut paint);
        let mut other = opened();
        stroke(&mut other, THIRD + 60.0);
        stroke(&mut other, INSIDE + 60.0);
        save(&mut other);
        assert_eq!(load(&mut paint), [""; 0]);
        paint.put_back(&mut command).expect("undone");
        all_weights(&mut paint);
        assert_eq!(texel(&paint, THIRD + 60.0), Some(BLUE), "still the third");
        assert_eq!(texel(&paint, INSIDE + 60.0), Some(BLUE));
        assert_eq!(texel(&paint, LEFT), Some(GREEN), "it is back");
        assert_eq!(
            texel(&paint, THIRD),
            Some(before[2].texel(IVec2::new(100, 100)))
        );
        assert_eq!(paint.now.weights.check_edges(), Ok(()));
        save(&mut paint);
    }

    /// The same materials, and paint of both in the first sector alone.
    fn three_in_one_sector() {
        DISK.with_borrow_mut(HashMap::clear);
        let mut paint = opened();
        add(&mut paint, "b.material");
        add(&mut paint, "c.material");
        stroke_of(&mut paint, 1, INSIDE).expect("something");
        stroke_of(&mut paint, 2, INSIDE + 8.0).expect("something");
        save(&mut paint);
    }

    /// What it means by the second material is not what this one means now.
    #[test]
    fn paint_of_somebody_else_does_not_become_another_material() {
        for layer in [1, 2] {
            three_in_one_sector();
            let (mut paint, mut other) = (opened(), opened());
            let mut command = remove(&mut paint, 1);
            // A sector that is not saved here either: this one keeps its own, and is told.
            stroke_of(&mut other, layer, INSIDE + 40.0).expect("something");
            save(&mut other);
            let list = list_on_disk();
            let told = paint.read_again(Ok(list.as_ref()), &ground(), &sectors());
            assert_eq!(told, Ok(vec![CHANGED]));
            assert_eq!(texel(&paint, INSIDE + 8.0), Some(GREEN));

            // One that this one would only take over.
            stroke_of(&mut other, layer, THIRD).expect("something");
            save(&mut other);
            let list = list_on_disk();
            let told = paint.read_again(Ok(list.as_ref()), &ground(), &sectors());
            assert_eq!(told, Err(MOVED.into()), "{layer}");
            assert_eq!(load(&mut paint), [MOVED]);
            // An undo solves it, as the text says.
            paint.put_back(&mut command).expect("undone");
            let told = paint.read_again(Ok(list.as_ref()), &ground(), &sectors());
            assert!(told.is_ok());
            all_weights(&mut paint);
            let wanted = [GREEN, BLUE][layer - 1];
            assert_eq!(texel(&paint, THIRD), Some(wanted));
        }
    }

    #[test]
    fn a_copy_after_a_crash_has_the_paint_without_the_material() {
        let copy_of = |paint: &mut PaintEdits| {
            let text = format!("()\n{}", paint.to_text());
            CopiedPaint::read(&text).expect("as it was written")
        };
        let mut paint = three();
        remove(&mut paint, 1);
        let mut restored = opened();
        assert_eq!(restored.restore(copy_of(&mut paint)), Ok(None));
        assert_eq!(names(&restored), ["a.material", "c.material"]);
        assert_eq!(all_weights(&mut restored), all_weights(&mut paint));

        // Somebody painted a sector since that the copy does not have.
        for layer in [1, 2] {
            three_in_one_sector();
            let (mut paint, mut other) = (opened(), opened());
            remove(&mut paint, 1);
            let copy = copy_of(&mut paint);
            stroke_of(&mut other, layer, THIRD).expect("something");
            save(&mut other);
            let mut restored = opened();
            assert_eq!(restored.restore(copy), Err(MOVED.into()), "{layer}");
            assert!(!restored.is_unsaved() && restored.materials().len() == 3);
        }

        // Or a place that it does not have, in a sector that it has.
        for (layer, at, wanted) in [
            (1, INSIDE + 40.0, Err(MOVED.into())),
            (2, INSIDE + 40.0, Err(MOVED.into())),
            (1, INSIDE, Ok(Some(CHANGED))),
            (2, INSIDE, Ok(Some(CHANGED))),
        ] {
            three_in_one_sector();
            let (mut paint, mut other) = (opened(), opened());
            remove(&mut paint, 1);
            let copy = copy_of(&mut paint);
            stroke_of(&mut other, layer, at).expect("something");
            save(&mut other);
            assert_eq!(opened().restore(copy), wanted, "{layer} at {at}");
        }
    }

    /// The steps before it are about its numbers, and are only undone after it is.
    #[test]
    fn strokes_and_the_material_they_used_are_undone_one_after_another() {
        let registry = ComponentRegistry::engine();
        let (mut world, mut roots) = (hecs::World::new(), Roots::default());
        *roots.paint_mut() = three();
        let mut doc = SceneDocument {
            world: &mut world,
            roots: &mut roots,
            registry: &registry,
            files: &AssetFiles::game(),
            path: "",
        };
        let mut history = CommandHistory::default();
        let before = all_weights(doc.roots.paint_mut());
        let step = stroke_of(doc.roots.paint_mut(), 2, INSIDE - 40.0).expect("something");
        history.execute(Box::new(step), &mut doc).expect("done");
        let command = doc.roots.paint_mut().without_material(1).expect("it can");
        assert_eq!(command.description(), "Remove Ground Material b");
        history.execute(Box::new(command), &mut doc).expect("done");
        let step = stroke_of(doc.roots.paint_mut(), 1, INSIDE + 40.0).expect("something");
        history.execute(Box::new(step), &mut doc).expect("done");
        let after = all_weights(doc.roots.paint_mut());
        for _ in 0..3 {
            history.undo(&mut doc).expect("undone").expect("a step");
        }
        assert_eq!(all_weights(doc.roots.paint_mut()), before);
        assert!(!doc.roots.paint().is_unsaved());
        for _ in 0..3 {
            history.redo(&mut doc).expect("done again").expect("a step");
        }
        assert_eq!(all_weights(doc.roots.paint_mut()), after);
    }
}
