//! What the ground of a world is painted with: up to four materials, and how much of each is at
//! every metre. Each sector has a file with all of its weights, and one for far away. Collision
//! knows nothing of it.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use glam::IVec2;
use serde::{Deserialize, Serialize};

use crate::hash::fnv1a_64;
use crate::terrain::{differing_edge, holders};
use crate::world_manifest::is_below_the_root;

/// The version of the list that is supported.
pub const PAINT_LIST_VERSION: u32 = 1;
/// The most materials that a world can have.
pub const LAYERS: usize = 4;
/// Along one side of a sector, which has a texel for each.
pub const SECTOR_METRES: i32 = 256;
/// The texels along one side, those of both edges included, as with heights.
pub const SIDE: usize = SECTOR_METRES as usize + 1;
/// How wide one picture of a material can be on the ground, in metres.
pub const METRES: std::ops::RangeInclusive<f32> = 0.25..=1024.0;

/// How much of each material is there. Together 255.
pub type Texel = [u8; LAYERS];
/// The ground that nobody has painted: all of it is the first material.
pub const BASE: Texel = [255, 0, 0, 0];

/// Beside the manifest of a world, in a file of its own: it changes with each stroke that is
/// saved, and neither the server nor the collision has to know. Without one, each sector has the
/// material of its heights.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaintList {
    pub version: u32,
    /// The first one is where nothing is painted.
    pub materials: Vec<PaintMaterial>,
    /// Those that have something else than the first material.
    pub sectors: Vec<PaintedSector>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaintMaterial {
    /// Content-relative.
    pub material: String,
    /// How wide one picture of it is on the ground.
    pub metres: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaintedSector {
    /// `terrain::sector_of` its cells.
    pub coord: [i32; 2],
    /// Content-relative path of its [`Weights`].
    pub weights: String,
    /// The same of its [`Far`] ones.
    pub far: String,
    /// `fnv1a_64` of the file of weights: one that is painted over makes this another list.
    pub hash: u64,
}

impl content_format::Content for PaintList {
    const KIND: &'static str = "paint list";
}

impl PaintList {
    /// What is wrong with it, without a look into other files.
    pub fn check(&self) -> Result<(), String> {
        if self.version != PAINT_LIST_VERSION {
            let version = self.version;
            return Err(format!(
                "paint list v{version} != supported v{PAINT_LIST_VERSION}"
            ));
        }
        let count = self.materials.len();
        if !(1..=LAYERS).contains(&count) {
            return Err(format!("{count} materials and not 1 to {LAYERS}"));
        }
        // Windows does not tell capital letters apart.
        let mut known = HashSet::new();
        for PaintMaterial { material, metres } in &self.materials {
            if !is_below_the_root(material) {
                return Err(format!("'{material}' is no path below `content`"));
            }
            if !known.insert(material.to_uppercase()) {
                return Err(format!("'{material}' is there twice"));
            }
            if !METRES.contains(metres) {
                return Err(format!("'{material}' cannot be {metres} m wide"));
            }
        }
        let (mut places, mut files) = (HashSet::new(), HashSet::new());
        for sector in &self.sectors {
            for (path, kind) in [(&sector.weights, ".weights"), (&sector.far, ".far")] {
                if !path.ends_with(kind) || !is_below_the_root(path) {
                    return Err(format!(
                        "'{path}' is no path of a {kind} file below `content`"
                    ));
                }
                if !files.insert(path.to_uppercase()) {
                    return Err(format!("'{path}' is there twice"));
                }
            }
            if !places.insert(sector.coord) {
                return Err(format!("sector {:?} is there twice", sector.coord));
            }
        }
        Ok(())
    }

    /// The weights of one of its sectors, from what is in their file.
    pub fn weights(&self, sector: &PaintedSector, file: &[u8]) -> Result<Weights, String> {
        if fnv1a_64(file) != sector.hash {
            return Err("it is not the file that the list was saved with".into());
        }
        let weights = Weights::read(file)?;
        let mut others = weights
            .0
            .iter()
            .flat_map(|texel| &texel[self.materials.len()..]);
        match others.any(|weight| *weight > 0) {
            true => Err("it is painted with a material that the list does not have".into()),
            false => Ok(weights),
        }
    }
}

/// Of one sector: [`SIDE`] rows of as many texels, X first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weights(Vec<Texel>);

impl Default for Weights {
    fn default() -> Self {
        Self(vec![BASE; SIDE * SIDE])
    }
}

/// How many times the texels of a sector can be made half as many along each side.
pub const LEVELS: usize = SECTOR_METRES.ilog2() as usize + 1;
/// The first level that is in the file for far away.
pub const FIRST_FAR: usize = 2;

/// The texels along one side of a level. The first one has them all.
pub const fn side_of(level: usize) -> usize {
    (SECTOR_METRES as usize >> level) + 1
}

/// How many texels these levels have together.
const fn texels(mut level: usize, end: usize) -> usize {
    let mut count = 0;
    while level < end {
        count += side_of(level) * side_of(level);
        level += 1;
    }
    count
}

impl Weights {
    /// `texel` gives the one at a place in the sector, from 0 to 256 each way.
    pub fn new(mut texel: impl FnMut(i32, i32) -> Texel) -> Self {
        let row = 0..=SECTOR_METRES;
        let places = row.clone().flat_map(|y| row.clone().map(move |x| (x, y)));
        Self(places.map(|(x, y)| texel(x, y)).collect())
    }

    /// [`SIDE`] rows of as many, X first.
    pub fn texels(&self) -> &[Texel] {
        &self.0
    }

    pub fn texel(&self, at: IVec2) -> Texel {
        self.0[index(at)]
    }

    /// Whether nothing is painted on it.
    pub fn is_base(&self) -> bool {
        self.0.iter().all(|texel| *texel == BASE)
    }

    /// The next coarser level, and the ones after it, for those who look from far away.
    pub fn coarser(&self) -> impl Iterator<Item = Vec<Texel>> + '_ {
        let mut last: Option<Vec<Texel>> = None;
        (1..LEVELS).map(move |level| {
            let made = halved(last.as_deref().unwrap_or(&self.0), side_of(level - 1));
            last.insert(made).clone()
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        to_bytes(*b"RWGT", &self.0)
    }

    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let texels = read(*b"RWGT", bytes, SIDE * SIDE, "weights")?;
        if let Some(at) = texels.iter().position(|texel| !is_whole(texel)) {
            let (x, y, texel) = (at % SIDE, at / SIDE, texels[at]);
            return Err(format!("the weights at {x}, {y} are {texel:?}, not 255"));
        }
        Ok(Self(texels))
    }
}

fn index(at: IVec2) -> usize {
    at.y as usize * SIDE + at.x as usize
}

fn is_whole(texel: &Texel) -> bool {
    texel.iter().map(|it| u32::from(*it)).sum::<u32>() == 255
}

/// Every second texel each way, with half of what is beside it. On an edge only what is on the
/// edge counts, and a corner stays: so both sectors get the same there.
fn halved(texels: &[Texel], side: usize) -> Vec<Texel> {
    let new = side / 2 + 1;
    let beside = |at: usize| match at == 0 || at + 1 == side {
        true => [(at, 4), (at, 0), (at, 0)],
        false => [(at, 2), (at - 1, 1), (at + 1, 1)],
    };
    let places = (0..new * new).map(|i| (i % new * 2, i / new * 2));
    let made = places.map(|(x, y)| {
        let mut sums = [0u32; LAYERS];
        for (y, by_y) in beside(y) {
            for (x, by_x) in beside(x) {
                for (sum, weight) in sums.iter_mut().zip(texels[y * side + x]) {
                    *sum += by_y * by_x * u32::from(weight);
                }
            }
        }
        rounded(sums, 4)
    });
    made.collect()
}

/// To whole weights of 255 together. `parts` are that many times 2 to the `bits`. What is left
/// goes to those that lost the most, the first of them first.
pub(crate) fn rounded(parts: [u32; LAYERS], bits: u32) -> Texel {
    let mut texel = parts.map(|part| part >> bits);
    let lost = parts.map(|part| part & ((1 << bits) - 1));
    let mut order: [usize; LAYERS] = std::array::from_fn(|layer| layer);
    order.sort_by_key(|layer| std::cmp::Reverse(lost[*layer]));
    let left = 255 - texel.iter().sum::<u32>();
    for layer in order.into_iter().take(left as usize) {
        texel[layer] += 1;
    }
    texel.map(|weight| weight as u8)
}

/// The coarser levels of a sector's weights, from the one with a texel for each 4 m to the one
/// that has only the corners. The client has those of the whole world.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Far(Vec<Texel>);

/// How many texels it has.
pub const FAR_TEXELS: usize = texels(FIRST_FAR, LEVELS);

impl Far {
    pub fn of(weights: &Weights) -> Self {
        let levels = weights.coarser().skip(FIRST_FAR - 1);
        Self(levels.flatten().collect())
    }

    /// One level after the other, each row by row.
    pub fn texels(&self) -> &[Texel] {
        &self.0
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        to_bytes(*b"RWGF", &self.0)
    }

    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        Ok(Self(read(*b"RWGF", bytes, FAR_TEXELS, "far weights")?))
    }
}

/// Little-endian: four letters, the version, how many layers a texel has, and the texels.
fn to_bytes(magic: [u8; 4], texels: &[Texel]) -> Vec<u8> {
    let head = [PAINT_LIST_VERSION, LAYERS as u32].map(u32::to_le_bytes);
    [&magic, head.as_flattened(), texels.as_flattened()].concat()
}

fn read(magic: [u8; 4], bytes: &[u8], count: usize, what: &str) -> Result<Vec<Texel>, String> {
    const SHORT: &str = "it ends too early";
    let (found, rest) = bytes.split_first_chunk::<4>().ok_or(SHORT)?;
    if *found != magic {
        return Err(format!("it is no file of {what}"));
    }
    let (version, rest) = rest.split_first_chunk().ok_or(SHORT)?;
    let version = u32::from_le_bytes(*version);
    if version != PAINT_LIST_VERSION {
        return Err(format!("version {version} is not {PAINT_LIST_VERSION}"));
    }
    let (layers, rest) = rest.split_first_chunk().ok_or(SHORT)?;
    let layers = u32::from_le_bytes(*layers);
    if layers != LAYERS as u32 {
        return Err(format!("{layers} layers and not {LAYERS}"));
    }
    let (texels, left) = rest.as_chunks::<LAYERS>();
    if texels.len() != count || !left.is_empty() {
        let (size, wanted) = (rest.len(), count * LAYERS);
        return Err(format!("{size} bytes of {what} and not {wanted}"));
    }
    Ok(texels.to_vec())
}

/// What is known of the weights of a sector.
#[derive(Debug, Clone, PartialEq)]
enum Slot {
    /// Nothing is painted on it.
    Base,
    /// It has a file that nobody has read yet.
    Unread,
    Read(Arc<Weights>),
}

/// The weights of a world, of which not all have to be read. Copies share what is the same.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Paint {
    /// Of all sectors of the world, painted or not, row by row.
    sectors: BTreeMap<(i32, i32), Slot>,
}

impl Paint {
    /// Of a world with these sectors, on which nothing is painted.
    pub fn new(sectors: impl IntoIterator<Item = IVec2>) -> Self {
        let sectors = sectors.into_iter().map(|at| ((at.y, at.x), Slot::Base));
        Self {
            sectors: sectors.collect(),
        }
    }

    /// The sector has a file, which is read once it is needed. False if there is no such sector.
    pub fn set_unread(&mut self, at: IVec2) -> bool {
        self.put(at, Slot::Unread)
    }

    pub fn insert(&mut self, at: IVec2, weights: Weights) -> bool {
        let slot = match weights.is_base() {
            true => Slot::Base,
            false => Slot::Read(Arc::new(weights)),
        };
        self.put(at, slot)
    }

    fn put(&mut self, at: IVec2, slot: Slot) -> bool {
        let known = self.sectors.get_mut(&(at.y, at.x));
        known.map(|known| *known = slot).is_some()
    }

    /// Those that have to be read before a brush of this radius comes down at a place, both in
    /// centimetres, and before the texels a bit farther are looked at.
    pub fn unread_under(&self, at: IVec2, radius: u32) -> Vec<IVec2> {
        let reach = IVec2::splat(radius as i32 / 100 + FARTHEST_MEAN + 2);
        let at = at.div_euclid(IVec2::splat(100));
        let size = IVec2::splat(SECTOR_METRES);
        let (first, last) = ((at - reach).div_euclid(size), (at + reach).div_euclid(size));
        let unread = self
            .sectors
            .iter()
            .filter(|(_, slot)| **slot == Slot::Unread);
        let places = unread.map(|((y, x), _)| IVec2::new(*x, *y));
        places
            .filter(|at| at.cmpge(first).all() && at.cmple(last).all())
            .collect()
    }

    /// The weights of a sector that has some and is read.
    pub fn sector(&self, at: IVec2) -> Option<&Arc<Weights>> {
        match self.sectors.get(&(at.y, at.x)) {
            Some(Slot::Read(weights)) => Some(weights),
            _ => None,
        }
    }

    /// Those that have weights and are read, row by row.
    pub fn painted(&self) -> impl Iterator<Item = (IVec2, &Arc<Weights>)> {
        self.sectors.iter().filter_map(|((y, x), slot)| match slot {
            Slot::Read(weights) => Some((IVec2::new(*x, *y), weights)),
            _ => None,
        })
    }

    /// The texel at a place, in metres. `None` beside the world, and where nothing is read.
    pub fn texel(&self, at: IVec2) -> Option<Texel> {
        self.all(at).next()
    }

    /// That of each sector that has the place.
    fn all(&self, at: IVec2) -> impl Iterator<Item = Texel> + '_ {
        holders(at, SECTOR_METRES).filter_map(|(sector, place)| {
            match self.sectors.get(&(sector.y, sector.x))? {
                Slot::Base => Some(BASE),
                Slot::Unread => None,
                Slot::Read(weights) => Some(weights.texel(place)),
            }
        })
    }

    /// In every sector that has the place, so that no line comes of it. One that had nothing
    /// painted on it gets its weights. Sectors that are not read stay as they are.
    pub fn set(&mut self, texels: &[(IVec2, Texel)]) {
        debug_assert!(texels.iter().all(|(_, texel)| is_whole(texel)));
        let places = || texels.iter().map(|(at, _)| *at);
        let Some((least, most)) = places()
            .map(|at| (at, at))
            .reduce(|(least, most), (at, _)| (least.min(at), most.max(at)))
        else {
            return;
        };
        let size = IVec2::splat(SECTOR_METRES);
        let (first, last) = ((least - 1).div_euclid(size), most.div_euclid(size));
        // A sector after the other: a large brush has a hundred thousand places.
        for ((y, x), slot) in self
            .sectors
            .range_mut((first.y, i32::MIN)..=(last.y, i32::MAX))
        {
            if !(first.x..=last.x).contains(x) || *slot == Slot::Unread {
                continue;
            }
            let from = IVec2::new(*x, *y) * SECTOR_METRES;
            for (at, texel) in texels {
                let place = *at - from;
                if place.min_element() < 0 || place.max_element() > SECTOR_METRES {
                    continue;
                }
                if let Slot::Base = slot {
                    if *texel == BASE {
                        continue;
                    }
                    *slot = Slot::Read(Arc::default());
                }
                if let Slot::Read(weights) = slot {
                    // Whoever shares it goes on doing so if nothing changes.
                    if weights.texel(place) != *texel {
                        Arc::make_mut(weights).0[index(place)] = *texel;
                    }
                }
            }
        }
    }

    /// Those of these sectors on which nothing is painted any more are as if nothing ever was.
    pub(crate) fn forget_base(&mut self, places: impl IntoIterator<Item = IVec2>) {
        let holders = places.into_iter().flat_map(|at| holders(at, SECTOR_METRES));
        let sectors: HashSet<IVec2> = holders.map(|(sector, _)| sector).collect();
        for at in sectors {
            if self.sector(at).is_some_and(|weights| weights.is_base()) {
                self.put(at, Slot::Base);
            }
        }
    }

    /// The sectors that have other weights than in `before`. One that is not read in either is
    /// taken for the same.
    pub fn others_than<'a>(&'a self, before: &'a Self) -> impl Iterator<Item = IVec2> + 'a {
        let other = self.sectors.iter().filter(|(at, slot)| {
            let same = match (before.sectors.get(at), slot) {
                (Some(Slot::Read(old)), Slot::Read(new)) => Arc::ptr_eq(old, new) || old == new,
                (Some(Slot::Unread), _) | (_, Slot::Unread) => true,
                (old, new) => old.unwrap_or(&Slot::Base) == *new,
            };
            !same
        });
        other.map(|((y, x), _)| IVec2::new(*x, *y))
    }

    /// An error if two sectors have other weights at a place that both have: one would see a
    /// line there. Those that are not read are left out.
    pub fn check_edges(&self) -> Result<(), String> {
        let all = self.sectors.iter();
        let known = all.filter(|(_, slot)| **slot != Slot::Unread);
        let known = known.map(|((y, x), _)| IVec2::new(*x, *y));
        let texel = |sector: IVec2, place| match self.sectors.get(&(sector.y, sector.x))? {
            Slot::Base => Some(BASE),
            Slot::Unread => None,
            Slot::Read(weights) => Some(weights.texel(place)),
        };
        match differing_edge(known, SECTOR_METRES, texel) {
            None => Ok(()),
            Some(it) => Err(format!(
                "sector {} has the weights {:?} at {}, and sector {} has {:?}",
                it.sector, it.here, it.at, it.other, it.there
            )),
        }
    }
}

/// How many texels around a place its mean can go.
pub(crate) const FARTHEST_MEAN: i32 = 16;

/// Weights that became others: a stroke of the brush, to undo it and to do it again.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct PaintChange(
    /// Row by row, each place with its weights before and after.
    Vec<(IVec2, (Texel, Texel))>,
);

impl PaintChange {
    /// These places as they are now, with what they were in `before`.
    pub(crate) fn new(places: Vec<IVec2>, before: &Paint, now: &Paint) -> Self {
        let both = |at| Some((at, (before.texel(at)?, now.texel(at)?)));
        let all = places.into_iter().filter_map(both);
        let mut others: Vec<_> = all.filter(|(_, (old, new))| old != new).collect();
        others.sort_unstable_by_key(|(at, _)| (at.y, at.x));
        Self(others)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn places(&self) -> impl Iterator<Item = IVec2> + '_ {
        self.0.iter().map(|(at, _)| *at)
    }

    /// Leaves out the places that something else has changed since, and says whether there was
    /// none.
    pub fn apply(&self, paint: &mut Paint) -> bool {
        self.set(paint, |(_, new)| new)
    }

    /// The same.
    pub fn revert(&self, paint: &mut Paint) -> bool {
        self.set(paint, |(old, _)| old)
    }

    fn set(&self, paint: &mut Paint, wanted: impl Fn((Texel, Texel)) -> Texel) -> bool {
        let is_known = |(at, (old, new)): &(IVec2, (Texel, Texel))| {
            let mut all = paint.all(*at).peekable();
            all.peek().is_some() && all.all(|texel| texel == *old || texel == *new)
        };
        let known = self.0.iter().filter(|it| is_known(it));
        let texels: Vec<_> = known.map(|(at, both)| (*at, wanted(*both))).collect();
        paint.set(&texels);
        paint.forget_base(texels.iter().map(|(at, _)| *at));
        texels.len() == self.0.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another one at every place of the world.
    fn texel_at(at: IVec2) -> Texel {
        let part = |step: IVec2, most: i32| (at.dot(step)).rem_euclid(most) as u8;
        let [a, b, c] = [
            part(IVec2::new(3, 7), 86),
            part(IVec2::new(5, -2), 80),
            part(IVec2::new(-1, 4), 70),
        ];
        [255 - a - b - c, a, b, c]
    }

    fn weights(sector: IVec2) -> Weights {
        Weights::new(|x, y| texel_at(sector * SECTOR_METRES + IVec2::new(x, y)))
    }

    const FOUR: [IVec2; 4] = [IVec2::NEG_ONE, IVec2::NEG_Y, IVec2::NEG_X, IVec2::ZERO];

    fn painted() -> Paint {
        let mut paint = Paint::new(FOUR);
        for at in FOUR {
            assert!(paint.insert(at, weights(at)));
        }
        paint
    }

    #[test]
    fn a_file_gives_back_what_went_into_it_and_no_other_is_read() {
        let weights = weights(IVec2::new(3, -2));
        let bytes = weights.to_bytes();
        assert_eq!(bytes.len(), 12 + 257 * 257 * 4);
        assert_eq!(Weights::read(&bytes), Ok(weights.clone()));
        let far = Far::of(&weights);
        assert_eq!(Far::read(&far.to_bytes()), Ok(far.clone()));
        assert_eq!(far.texels().len(), 5722);

        let other = |at: usize, with: &[u8]| {
            let mut bytes = bytes.clone();
            bytes[at..at + with.len()].copy_from_slice(with);
            Weights::read(&bytes).expect_err("another file")
        };
        assert!(other(0, b"RHGT").contains("no file of weights"));
        assert!(other(4, &[2]).contains("version 2"));
        assert!(other(8, &[8]).contains("8 layers"));
        let last = other(bytes.len() - 4, &[255, 1, 0, 0]);
        assert!(last.contains("at 256, 256"), "{last}");
        for wrong in [
            &bytes[..3],
            &bytes[..11],
            &bytes[..bytes.len() - 1],
            &far.to_bytes(),
        ] {
            assert!(Weights::read(wrong).is_err());
        }
        assert!(Far::read(&bytes).is_err());
    }

    /// What one sees far away has no line between two sectors.
    #[test]
    fn all_levels_agree_along_the_edges() {
        let levels = |at| {
            let weights = weights(at);
            weights.coarser().collect::<Vec<_>>()
        };
        let [own, right, up] = [IVec2::ZERO, IVec2::X, IVec2::Y].map(levels);
        assert_eq!(own.len(), LEVELS - 1);
        for (level, texels) in (1..).zip(&own) {
            let side = side_of(level);
            assert_eq!(texels.len(), side * side);
            assert!(texels.iter().all(is_whole));
            for i in 0..side {
                assert_eq!(
                    texels[i * side + side - 1],
                    right[level - 1][i * side],
                    "{level}"
                );
                assert_eq!(texels[(side - 1) * side + i], up[level - 1][i], "{level}");
            }
        }
        // The corners are those of the full weights.
        let corner = |x, y| texel_at(IVec2::new(x, y) * SECTOR_METRES);
        assert_eq!(
            own[LEVELS - 2],
            [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)]
        );
    }

    #[test]
    fn a_coarse_level_has_the_mean_of_what_is_there() {
        assert!(Weights::default()
            .coarser()
            .flatten()
            .all(|texel| texel == BASE));
        // A path 1 m wide and a wide one, and the edge between them.
        let path = Weights::new(|x, _| {
            if x == 40 || x > 100 {
                [0, 255, 0, 0]
            } else {
                BASE
            }
        });
        let first = path.coarser().next().expect("one");
        let row = &first[side_of(1) * 9..][..side_of(1)];
        assert_eq!((row[19], row[20], row[21]), (BASE, [128, 127, 0, 0], BASE));
        assert_eq!(
            (row[49], row[50], row[51]),
            (BASE, [191, 64, 0, 0], [0, 255, 0, 0])
        );
    }

    #[test]
    fn weights_that_do_not_go_with_the_list_are_refused() {
        let weights = weights(IVec2::ZERO);
        let file = weights.to_bytes();
        let sector = PaintedSector {
            coord: [0, 0],
            weights: "a.weights".into(),
            far: "a.far".into(),
            hash: fnv1a_64(&file),
        };
        let of = |count: usize| PaintMaterial {
            material: format!("{count}.material"),
            metres: 2.0,
        };
        let mut list = PaintList {
            version: PAINT_LIST_VERSION,
            materials: (0..4).map(of).collect(),
            sectors: vec![],
        };
        assert_eq!(list.weights(&sector, &file), Ok(weights));
        let error = list.weights(&sector, &file[1..]).expect_err("another file");
        assert!(error.contains("saved with"), "{error}");
        list.materials.pop();
        let error = list.weights(&sector, &file).expect_err("three materials");
        assert!(error.contains("does not have"), "{error}");
    }

    #[test]
    fn what_is_left_goes_to_those_that_lost_the_most() {
        assert_eq!(rounded([255 << 4, 0, 0, 0], 4), BASE);
        assert_eq!(rounded([1020; 4], 4), [64, 64, 64, 63]);
        assert_eq!(rounded([1016, 1021, 1021, 1022], 4), [63, 64, 64, 64]);
    }

    #[test]
    fn a_place_on_an_edge_is_the_same_in_all_its_sectors() {
        let mut paint = painted();
        assert_eq!(paint.check_edges(), Ok(()));
        let new = [1, 2, 3, 249];
        let places = [(0, 0), (0, 9), (-9, 0), (7, 7), (256, 256), (257, 0)].map(IVec2::from);
        paint.set(&places.map(|at| (at, new)));
        assert_eq!(paint.check_edges(), Ok(()));
        for at in &places[..5] {
            assert_eq!(paint.texel(*at), Some(new), "{at}");
        }
        assert_eq!(paint.texel(places[5]), None, "beside the world");

        // One that is another in one of them alone.
        let mut wrong = weights(IVec2::ZERO);
        wrong.0[index(IVec2::new(0, 77))] = new;
        let mut paint = painted();
        paint.insert(IVec2::ZERO, wrong);
        let error = paint.check_edges().expect_err("a line");
        assert!(error.contains("[0, 77]"), "{error}");
        // Beside one without paint, too.
        let mut paint = Paint::new(FOUR);
        paint.insert(
            IVec2::ZERO,
            Weights::new(|x, _| if x == 0 { new } else { BASE }),
        );
        assert!(paint.check_edges().is_err());
    }

    #[test]
    fn only_sectors_with_paint_have_weights() {
        let mut paint = Paint::new(FOUR);
        let nothing = paint.clone();
        paint.set(&[(IVec2::new(5, 5), BASE), (IVec2::new(0, 5), BASE)]);
        assert_eq!(paint, nothing);
        let old = paint.clone();
        paint.set(&[(IVec2::new(0, 5), [0, 0, 255, 0])]);
        let others: Vec<_> = paint.others_than(&old).collect();
        assert_eq!(
            others,
            [IVec2::NEG_X, IVec2::ZERO],
            "both that have the edge"
        );
        assert_eq!(paint.painted().count(), 2);
        let change = PaintChange::new(vec![IVec2::new(0, 5)], &old, &paint);
        assert!(change.revert(&mut paint));
        assert_eq!(paint, nothing);
        assert!(change.apply(&mut paint));
        assert_eq!(paint.painted().count(), 2);
        assert!(!paint.insert(IVec2::X, weights(IVec2::X)), "no such sector");
    }

    #[test]
    fn a_change_leaves_out_what_somebody_else_painted_since() {
        let before = painted();
        let mut paint = before.clone();
        let places = [IVec2::new(0, 5), IVec2::new(9, 9)];
        paint.set(&places.map(|at| (at, BASE)));
        let change = PaintChange::new(places.to_vec(), &before, &paint);
        paint.set(&[(places[0], [0, 0, 0, 255])]);
        assert!(!change.revert(&mut paint));
        assert_eq!(paint.texel(places[0]), Some([0, 0, 0, 255]));
        assert_eq!(paint.texel(places[1]), before.texel(places[1]));
    }

    #[test]
    fn what_is_not_read_is_asked_for_and_stays_as_it_is() {
        let mut paint = Paint::new(FOUR);
        assert!(paint.set_unread(IVec2::ZERO) && paint.set_unread(IVec2::NEG_ONE));
        let under = |x, y, radius| paint.unread_under(IVec2::new(x, y), radius);
        assert_eq!(under(5_000, 5_000, 1_000), [IVec2::ZERO]);
        assert_eq!(under(0, 0, 100), [IVec2::NEG_ONE, IVec2::ZERO]);
        assert_eq!(under(-10_000, 10_000, 1_000), []);
        assert_eq!(paint.texel(IVec2::new(5, 5)), None);
        let before = paint.clone();
        paint.set(&[(IVec2::new(5, 5), [0, 255, 0, 0])]);
        assert_eq!(paint, before);
        assert_eq!(paint.check_edges(), Ok(()));
    }

    #[test]
    fn a_list_with_a_mistake_is_refused() {
        let material = |path: &str, metres| PaintMaterial {
            material: path.into(),
            metres,
        };
        let sector = |coord, name: &str| PaintedSector {
            coord,
            weights: format!("paint/a/{name}.weights"),
            far: format!("paint/a/{name}.far"),
            hash: 7,
        };
        let good = PaintList {
            version: PAINT_LIST_VERSION,
            materials: vec![material("a.material", 64.0), material("b.material", 2.0)],
            sectors: vec![sector([0, 0], "0_0"), sector([1, 0], "1_0")],
        };
        assert_eq!(good.check(), Ok(()));
        let with = |change: &dyn Fn(&mut PaintList)| {
            let mut list = good.clone();
            change(&mut list);
            list.check().expect_err("a mistake")
        };
        assert!(with(&|it| it.version = 2).contains("v2"));
        assert!(with(&|it| it.materials.clear()).contains("0 materials"));
        assert!(with(&|it| it.materials[1].material = "A.material".into()).contains("twice"));
        assert!(with(&|it| it.materials[1].material = "../a.material".into()).contains("below"));
        for metres in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(with(&|it| it.materials[0].metres = metres).contains("wide"));
        }
        assert!(with(&|it| it.sectors[1].coord = [0, 0]).contains("twice"));
        assert!(with(&|it| it.sectors[1].weights = "paint/A/0_0.weights".into()).contains("twice"));
        assert!(with(&|it| it.sectors[1].far = "paint/a/1_0.weights".into()).contains(".far"));
        let many = |it: &mut PaintList| {
            let more = (0..4).map(|i| material(&format!("{i}.material"), 64.0));
            it.materials.extend(more);
        };
        assert!(with(&many).contains("6 materials"));
    }
}
