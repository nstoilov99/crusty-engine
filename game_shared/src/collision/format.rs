//! `.ccol` collision chunk format: writer + validating reader + manifest.
//!
//! Little-endian, explicitly serialized field-by-field (never struct memcpy),
//! 16-byte-aligned sections, every count/offset validated at load.
//!
//! Layout:
//! - Header: magic `RCOL`, format version (u32), cooker version hash (u32),
//!   flags (u32, reserved = 0), chunk coord (i32 x2), local AABB (f32 x6),
//!   section count (u32), section table entries (id, offset, size — u32 x3).
//! - Sections, each starting at a 16-byte-aligned file offset: triangles, heights or both.
//!
//! Version 2 is version 1 with heights. A cell without them is still written as version 1,
//! byte for byte as before. A reader of version 1 would skip the heights and have no
//! ground, so it has to refuse the file.
//!
//! Raw geometry is the durable format; parry BVHs are rebuilt at load.
//! Unknown section ids are skipped (forward compat); an unknown format version
//! is rejected. Cooker hash is informational — chunk-set compatibility is
//! enforced via manifest content hashes.

use glam::IVec2;
use serde::{Deserialize, Serialize};

use super::heights::{is_in_reach, HEIGHTS};
use crate::hash::fnv1a_64;

pub const MAGIC: [u8; 4] = *b"RCOL";
/// The version of a cell of triangles alone.
pub const TRIANGLES_VERSION: u32 = 1;
/// The version of a cell with heights, whether it has triangles or not.
pub const HEIGHTS_VERSION: u32 = 2;

pub const SECTION_TRIMESH: u32 = 1;
pub const SECTION_HEIGHTS: u32 = 2;
pub const SECTION_ALIGN: usize = 16;

/// Sane maximums — a chunk beyond these is corrupt or a cooker bug.
pub const MAX_VERTICES: u32 = 1 << 22;
pub const MAX_TRIANGLES: u32 = 1 << 22;
pub const MAX_SECTIONS: u32 = 64;

#[derive(Debug, Clone, PartialEq)]
pub struct ChunkData {
    pub coord: IVec2,
    /// Chunk-local AABB: (min xyz, max xyz).
    pub local_aabb: ([f32; 3], [f32; 3]),
    /// This, `heights` or both. One without triangles counts as none.
    pub trimesh: Option<TriMeshSection>,
    pub heights: Option<HeightSection>,
}

impl TriMeshSection {
    fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }
}

/// The ground of the cell, whose triangles follow from it ([`super::heights`]).
#[derive(Debug, Clone, PartialEq)]
pub struct HeightSection {
    /// The flags of all its triangles.
    pub flags: u32,
    /// [`HEIGHTS`] rows of as many, X first.
    pub heights: Box<[f32; HEIGHTS * HEIGHTS]>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TriMeshSection {
    /// Chunk-local positions (Z-up).
    pub vertices: Vec<[f32; 3]>,
    pub indices: Vec<[u32; 3]>,
    /// Stable per-triangle id: hash of source-entity GUID + source triangle
    /// index. Same length as `indices`.
    pub triangle_ids: Vec<u64>,
    /// Material id in low 16 bits; rest reserved. Same length as `indices`.
    pub triangle_flags: Vec<u32>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FormatError {
    BadMagic,
    UnsupportedVersion(u32),
    Truncated,
    Misaligned {
        section: u32,
        offset: u32,
    },
    SectionOutOfBounds {
        section: u32,
    },
    TooLarge(&'static str),
    CountMismatch(&'static str),
    IndexOutOfRange {
        triangle: usize,
    },
    NonFiniteFloat(&'static str),
    NoGeometry,
    /// A cell with heights so far out that [`ground_id`](super::heights::ground_id) has no
    /// ids for it.
    OutOfReach(IVec2),
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for FormatError {}

// ---------------------------------------------------------------- writing

/// Fails for a cell with neither triangles nor heights, and for heights
/// [out of reach](FormatError::OutOfReach).
pub fn write_chunk(chunk: &ChunkData, cooker_hash: u32) -> Result<Vec<u8>, FormatError> {
    let mut sections = Vec::new();
    let mut version = TRIANGLES_VERSION;
    if let Some(trimesh) = chunk.trimesh.as_ref().filter(|it| !it.is_empty()) {
        sections.push((SECTION_TRIMESH, encode_trimesh(trimesh)));
    }
    if let Some(ground) = &chunk.heights {
        check_reach(chunk.coord)?;
        sections.push((SECTION_HEIGHTS, encode_heights(ground)));
        version = HEIGHTS_VERSION;
    }
    if sections.is_empty() {
        return Err(FormatError::NoGeometry);
    }

    let header_len = 4 + 4 + 4 + 4 + 8 + 24 + 4 + sections.len() * 12;
    let payload: usize = sections.iter().map(|(_, s)| s.len() + SECTION_ALIGN).sum();
    let mut out = Vec::with_capacity(header_len + payload);

    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&cooker_hash.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // flags (reserved)
    out.extend_from_slice(&chunk.coord.x.to_le_bytes());
    out.extend_from_slice(&chunk.coord.y.to_le_bytes());
    for v in chunk.local_aabb.0.iter().chain(chunk.local_aabb.1.iter()) {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&(sections.len() as u32).to_le_bytes());

    // Section table: offsets computed after 16-byte alignment.
    let mut offset = header_len;
    for (id, payload) in &sections {
        offset = align_up(offset, SECTION_ALIGN);
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        offset += payload.len();
    }
    for (_, payload) in &sections {
        while !out.len().is_multiple_of(SECTION_ALIGN) {
            out.push(0);
        }
        out.extend_from_slice(payload);
    }
    Ok(out)
}

fn encode_trimesh(m: &TriMeshSection) -> Vec<u8> {
    assert_eq!(m.indices.len(), m.triangle_ids.len());
    assert_eq!(m.indices.len(), m.triangle_flags.len());
    let mut out = Vec::with_capacity(8 + m.vertices.len() * 12 + m.indices.len() * 24);
    out.extend_from_slice(&(m.vertices.len() as u32).to_le_bytes());
    out.extend_from_slice(&(m.indices.len() as u32).to_le_bytes());
    for v in &m.vertices {
        for c in v {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    for tri in &m.indices {
        for i in tri {
            out.extend_from_slice(&i.to_le_bytes());
        }
    }
    for id in &m.triangle_ids {
        out.extend_from_slice(&id.to_le_bytes());
    }
    for fl in &m.triangle_flags {
        out.extend_from_slice(&fl.to_le_bytes());
    }
    out
}

fn check_reach(coord: IVec2) -> Result<(), FormatError> {
    match is_in_reach(coord) {
        true => Ok(()),
        false => Err(FormatError::OutOfReach(coord)),
    }
}

fn encode_heights(ground: &HeightSection) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + ground.heights.len() * 4);
    out.extend_from_slice(&(HEIGHTS as u32).to_le_bytes());
    out.extend_from_slice(&ground.flags.to_le_bytes());
    for height in ground.heights.iter() {
        out.extend_from_slice(&height.to_le_bytes());
    }
    out
}

fn align_up(n: usize, align: usize) -> usize {
    n.div_ceil(align) * align
}

// ---------------------------------------------------------------- reading

/// Whether [`read_chunk`] knows this version.
pub fn is_supported(version: u32) -> bool {
    (TRIANGLES_VERSION..=HEIGHTS_VERSION).contains(&version)
}

pub fn read_chunk(bytes: &[u8]) -> Result<ChunkData, FormatError> {
    let mut r = Reader { bytes, pos: 0 };

    if r.take(4)? != MAGIC {
        return Err(FormatError::BadMagic);
    }
    let version = r.u32()?;
    if !is_supported(version) {
        return Err(FormatError::UnsupportedVersion(version));
    }
    let _cooker_hash = r.u32()?; // informational
    let _flags = r.u32()?;
    let coord = IVec2::new(r.i32()?, r.i32()?);
    let mut aabb = [0f32; 6];
    for v in &mut aabb {
        *v = r.f32()?;
        if !v.is_finite() {
            return Err(FormatError::NonFiniteFloat("aabb"));
        }
    }
    let section_count = r.u32()?;
    if section_count > MAX_SECTIONS {
        return Err(FormatError::TooLarge("section count"));
    }

    let (mut trimesh, mut heights) = (None, None);
    let mut table = Vec::with_capacity(section_count as usize);
    for _ in 0..section_count {
        table.push((r.u32()?, r.u32()?, r.u32()?)); // (id, offset, size)
    }
    for (id, offset, size) in table {
        if !(offset as usize).is_multiple_of(SECTION_ALIGN) {
            return Err(FormatError::Misaligned {
                section: id,
                offset,
            });
        }
        let end = (offset as usize)
            .checked_add(size as usize)
            .ok_or(FormatError::SectionOutOfBounds { section: id })?;
        if end > bytes.len() {
            return Err(FormatError::SectionOutOfBounds { section: id });
        }
        let payload = &bytes[offset as usize..end];
        if id == SECTION_TRIMESH {
            trimesh = Some(decode_trimesh(payload)?).filter(|it| !it.is_empty());
        } else if id == SECTION_HEIGHTS && version > TRIANGLES_VERSION {
            check_reach(coord)?;
            heights = Some(decode_heights(payload)?);
        } // other ids: skip (forward compat)
    }
    // Version 2 is there for the heights: without them, the ground would be gone.
    if heights.is_none() && (trimesh.is_none() || version > TRIANGLES_VERSION) {
        return Err(FormatError::NoGeometry);
    }

    Ok(ChunkData {
        coord,
        local_aabb: ([aabb[0], aabb[1], aabb[2]], [aabb[3], aabb[4], aabb[5]]),
        trimesh,
        heights,
    })
}

fn decode_trimesh(payload: &[u8]) -> Result<TriMeshSection, FormatError> {
    let mut r = Reader {
        bytes: payload,
        pos: 0,
    };
    let vertex_count = r.u32()?;
    let triangle_count = r.u32()?;
    if vertex_count > MAX_VERTICES {
        return Err(FormatError::TooLarge("vertex count"));
    }
    if triangle_count > MAX_TRIANGLES {
        return Err(FormatError::TooLarge("triangle count"));
    }
    let expected = 8 + vertex_count as usize * 12 + triangle_count as usize * (12 + 8 + 4);
    if payload.len() != expected {
        return Err(FormatError::CountMismatch("trimesh section size"));
    }

    let mut vertices = Vec::with_capacity(vertex_count as usize);
    for _ in 0..vertex_count {
        let v = [r.f32()?, r.f32()?, r.f32()?];
        if v.iter().any(|c| !c.is_finite()) {
            return Err(FormatError::NonFiniteFloat("vertex"));
        }
        vertices.push(v);
    }
    let mut indices = Vec::with_capacity(triangle_count as usize);
    for t in 0..triangle_count as usize {
        let tri = [r.u32()?, r.u32()?, r.u32()?];
        if tri.iter().any(|&i| i >= vertex_count) {
            return Err(FormatError::IndexOutOfRange { triangle: t });
        }
        indices.push(tri);
    }
    let mut triangle_ids = Vec::with_capacity(triangle_count as usize);
    for _ in 0..triangle_count {
        triangle_ids.push(r.u64()?);
    }
    let mut triangle_flags = Vec::with_capacity(triangle_count as usize);
    for _ in 0..triangle_count {
        triangle_flags.push(r.u32()?);
    }

    Ok(TriMeshSection {
        vertices,
        indices,
        triangle_ids,
        triangle_flags,
    })
}

fn decode_heights(payload: &[u8]) -> Result<HeightSection, FormatError> {
    let mut r = Reader {
        bytes: payload,
        pos: 0,
    };
    let (side, flags) = (r.u32()?, r.u32()?);
    if side as usize != HEIGHTS || payload.len() != 8 + HEIGHTS * HEIGHTS * 4 {
        return Err(FormatError::CountMismatch("heights"));
    }
    let mut heights = Box::new([0.0; HEIGHTS * HEIGHTS]);
    for height in heights.iter_mut() {
        *height = r.f32()?;
        if !height.is_finite() {
            return Err(FormatError::NonFiniteFloat("height"));
        }
    }
    Ok(HeightSection { flags, heights })
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        let end = self.pos.checked_add(n).ok_or(FormatError::Truncated)?;
        if end > self.bytes.len() {
            return Err(FormatError::Truncated);
        }
        let s = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, FormatError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, FormatError> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, FormatError> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, FormatError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}

// ---------------------------------------------------------------- manifest

/// `content/collision/<scene>/manifest.ron`. Loader uses it for existence
/// checks and version validation; M4 streams from it. Chunk-set compatibility
/// between client and server is enforced by comparing content hashes.
///
/// `format_version` is the highest among its chunks: a program that takes it can read them all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollisionManifest {
    pub scene: String,
    pub format_version: u32,
    pub cooker_hash: u32,
    pub chunk_size: f32,
    pub chunks: Vec<ManifestChunk>,
}

impl content_format::Content for CollisionManifest {
    const KIND: &'static str = "collision manifest";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManifestChunk {
    pub coord: [i32; 2],
    /// `fnv1a_64` of the chunk's `.ccol` file bytes.
    pub content_hash: u64,
}

/// What a client compares with the server's (M6 D1): two with the same one play on
/// the same ground. It comes from the cells alone, in the order of their places, so
/// the manifest can be written in another form or list them in another order.
pub fn collision_hash(chunks: &[ManifestChunk]) -> u64 {
    let mut cells: Vec<_> = chunks.iter().map(|c| (c.coord, c.content_hash)).collect();
    cells.sort_unstable();
    let bytes = cells.iter().flat_map(|([x, y], hash)| {
        let place = x.to_le_bytes().into_iter().chain(y.to_le_bytes());
        place.chain(hash.to_le_bytes())
    });
    fnv1a_64(&bytes.collect::<Vec<u8>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_chunk() -> ChunkData {
        ChunkData {
            coord: IVec2::new(-2, 5),
            local_aabb: ([0.0, 0.0, -1.0], [64.0, 64.0, 10.0]),
            trimesh: Some(TriMeshSection {
                vertices: vec![[0.0, 0.0, 0.0], [64.0, 0.0, 0.0], [0.0, 64.0, 2.5]],
                indices: vec![[0, 1, 2]],
                triangle_ids: vec![0xDEAD_BEEF_CAFE_F00D],
                triangle_flags: vec![7],
            }),
            heights: None,
        }
    }

    fn heights() -> Option<HeightSection> {
        Some(HeightSection {
            flags: 3,
            heights: Box::new(std::array::from_fn(|i| i as f32 * 0.25)),
        })
    }

    #[test]
    fn a_cell_has_heights_triangles_or_both() {
        let both = ChunkData {
            heights: heights(),
            ..sample_chunk()
        };
        let ground = ChunkData {
            trimesh: None,
            ..both.clone()
        };
        for (chunk, version, sections) in [(sample_chunk(), 1, 1), (both, 2, 2), (ground, 2, 1)] {
            let bytes = write_chunk(&chunk, 5).unwrap();
            assert_eq!(bytes[4..8], u32::to_le_bytes(version));
            assert_eq!(bytes[48..52], u32::to_le_bytes(sections));
            assert_eq!(read_chunk(&bytes), Ok(chunk));
        }
    }

    #[test]
    fn a_cell_that_no_reader_takes_is_not_written() {
        let far = IVec2::new(0, 1 << 15);
        let too_far = ChunkData {
            coord: far,
            heights: heights(),
            ..sample_chunk()
        };
        assert_eq!(write_chunk(&too_far, 0), Err(FormatError::OutOfReach(far)));
        for trimesh in [None, Some(TriMeshSection::default())] {
            let nothing = ChunkData {
                trimesh,
                ..sample_chunk()
            };
            assert_eq!(write_chunk(&nothing, 0), Err(FormatError::NoGeometry));
        }
    }

    /// What a cook has in its hands for ground on which nothing stands.
    #[test]
    fn a_mesh_without_triangles_is_as_none() {
        let ground = |trimesh| ChunkData {
            trimesh,
            heights: heights(),
            ..sample_chunk()
        };
        let bytes = write_chunk(&ground(Some(TriMeshSection::default())), 0);
        assert_eq!(bytes, write_chunk(&ground(None), 0));

        // Nor does a reader mind one that another writer has put there.
        let mut bytes = write_chunk(&ground(sample_chunk().trimesh), 0).unwrap();
        let first = u32::from_le_bytes(bytes[56..60].try_into().unwrap()) as usize;
        bytes[60..64].copy_from_slice(&8u32.to_le_bytes());
        bytes[first..first + 8].fill(0);
        assert_eq!(read_chunk(&bytes), Ok(ground(None)));
        let mut store = crate::collision::ChunkStore::new();
        assert!(store.insert_chunk(&bytes).is_ok());
    }

    #[test]
    fn a_version_2_without_its_heights_is_refused() {
        let chunk = ChunkData {
            heights: heights(),
            ..sample_chunk()
        };
        let mut bytes = write_chunk(&chunk, 0).unwrap();
        // The id of the second section.
        assert_eq!(bytes[64..68], SECTION_HEIGHTS.to_le_bytes());
        bytes[64..68].copy_from_slice(&99u32.to_le_bytes());
        assert_eq!(read_chunk(&bytes), Err(FormatError::NoGeometry));
    }

    /// The committed collision stays as it is, and what other programs have read.
    #[test]
    fn a_cell_of_triangles_is_written_as_before() {
        let bytes = write_chunk(&sample_chunk(), 0x1234).unwrap();
        assert_eq!(fnv1a_64(&bytes), 0x1ed2_ec73_023c_a071);
    }

    #[test]
    fn heights_that_are_not_whole_are_refused() {
        let write = |coord: IVec2| {
            let mut chunk = ChunkData {
                heights: heights(),
                trimesh: None,
                ..sample_chunk()
            };
            chunk.coord = coord;
            write_chunk(&chunk, 0).unwrap()
        };
        let whole = write(IVec2::ZERO);
        // One section, at the first multiple of 16 after the header.
        let (size, side, first) = (60, 64, 72);
        let with = |at: usize, value: u32| {
            let mut bytes = whole.clone();
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            read_chunk(&bytes)
        };
        assert_eq!(with(side, 33), read_chunk(&whole));
        let count = Err(FormatError::CountMismatch("heights"));
        assert_eq!(with(side, 32), count);
        assert_eq!(with(size, 8 + 33 * 32 * 4), count);
        assert_eq!(with(size, 4), Err(FormatError::Truncated));
        let not_a_number = Err(FormatError::NonFiniteFloat("height"));
        assert_eq!(with(first, f32::NAN.to_bits()), not_a_number);
        // A version 1 has none, whatever its sections say.
        assert_eq!(with(4, 1), Err(FormatError::NoGeometry));
        // The cell's X. Its triangles would have the ids of others.
        let too_far = Err(FormatError::OutOfReach(IVec2::new(1 << 15, 0)));
        assert_eq!(with(16, 1 << 15), too_far);
        assert!(read_chunk(&write(IVec2::new(-(1 << 15), (1 << 15) - 1))).is_ok());
    }

    #[test]
    fn roundtrip() {
        let chunk = sample_chunk();
        let bytes = write_chunk(&chunk, 0x1234).unwrap();
        assert_eq!(read_chunk(&bytes).unwrap(), chunk);
    }

    #[test]
    fn sections_are_aligned() {
        let bytes = write_chunk(&sample_chunk(), 0).unwrap();
        // Section table starts at 52; single entry: id at 52, offset at 56.
        let offset = u32::from_le_bytes(bytes[56..60].try_into().unwrap());
        assert_eq!(offset as usize % SECTION_ALIGN, 0);
    }

    #[test]
    fn deterministic_output() {
        let a = write_chunk(&sample_chunk(), 9).unwrap();
        let b = write_chunk(&sample_chunk(), 9).unwrap();
        assert_eq!(a, b);
        assert_eq!(fnv1a_64(&a), fnv1a_64(&b));
    }

    #[test]
    fn rejects_bad_magic() {
        let mut bytes = write_chunk(&sample_chunk(), 0).unwrap();
        bytes[0] = b'X';
        assert_eq!(read_chunk(&bytes), Err(FormatError::BadMagic));
    }

    #[test]
    fn rejects_unknown_version() {
        let mut bytes = write_chunk(&sample_chunk(), 0).unwrap();
        bytes[4..8].copy_from_slice(&99u32.to_le_bytes());
        assert_eq!(read_chunk(&bytes), Err(FormatError::UnsupportedVersion(99)));
    }

    #[test]
    fn rejects_truncation() {
        let bytes = write_chunk(&sample_chunk(), 0).unwrap();
        for cut in [3, 20, 51, bytes.len() - 1] {
            assert!(read_chunk(&bytes[..cut]).is_err(), "cut at {cut}");
        }
    }

    #[test]
    fn rejects_out_of_range_index() {
        let mut chunk = sample_chunk();
        chunk.trimesh.as_mut().unwrap().indices[0][2] = 3; // only 3 vertices
        let bytes = write_chunk(&chunk, 0).unwrap();
        assert_eq!(
            read_chunk(&bytes),
            Err(FormatError::IndexOutOfRange { triangle: 0 })
        );
    }

    #[test]
    fn rejects_non_finite_vertex() {
        let mut chunk = sample_chunk();
        chunk.trimesh.as_mut().unwrap().vertices[1][0] = f32::NAN;
        let bytes = write_chunk(&chunk, 0).unwrap();
        assert_eq!(
            read_chunk(&bytes),
            Err(FormatError::NonFiniteFloat("vertex"))
        );
    }

    #[test]
    fn skips_unknown_section() {
        // Hand-build a file with an unknown section before the trimesh.
        let chunk = sample_chunk();
        let bytes = write_chunk(&chunk, 0).unwrap();
        // Reuse the writer output but claim two sections: rewrite is simpler —
        // append an unknown-section entry pointing at aligned zero padding.
        // Easiest robust check: mutate the section id and expect NoGeometry.
        let mut mutated = bytes.clone();
        mutated[52..56].copy_from_slice(&999u32.to_le_bytes());
        assert_eq!(read_chunk(&mutated), Err(FormatError::NoGeometry));
    }

    #[test]
    fn manifest_ron_roundtrip() {
        let m = CollisionManifest {
            scene: "greybox".into(),
            format_version: HEIGHTS_VERSION,
            cooker_hash: 0xABCD,
            chunk_size: crate::world_grid::CHUNK_SIZE,
            chunks: vec![ManifestChunk {
                coord: [-2, 5],
                content_hash: 42,
            }],
        };
        let text = ron::ser::to_string_pretty(&m, Default::default()).unwrap();
        assert_eq!(ron::from_str::<CollisionManifest>(&text).unwrap(), m);
    }

    #[test]
    fn the_collision_hash_is_that_of_the_cells() {
        let cell = |x, y, content_hash| ManifestChunk {
            coord: [x, y],
            content_hash,
        };
        let (a, b) = (cell(-1, 0, 7), cell(0, -1, 8));
        let hash = collision_hash(&[a.clone(), b.clone()]);
        // Client and server compare it, so it must never be another one.
        assert_eq!(hash, 0x5230_6033_3e60_2d0a);
        assert_eq!(collision_hash(&[b.clone(), a.clone()]), hash);
        for other in [
            vec![a.clone()],
            vec![a.clone(), cell(0, -1, 9)],
            vec![a, cell(-1, -1, 8)],
            vec![cell(-1, 0, 8), cell(0, -1, 7)],
        ] {
            assert_ne!(collision_hash(&other), hash, "{other:?}");
        }
    }
}
