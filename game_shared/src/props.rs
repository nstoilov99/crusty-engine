//! What stands in a streamed world and never moves: rocks, plants. A prop is no entity (ADR
//! 0007, decision 7), but a line in a list: what it is, where it stands, how it is turned and
//! how large it is. A world has one list of the large ones, which are always there, and one for
//! each sector of the small ones.

use glam::{Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};

const MAGIC: [u8; 4] = *b"RPRP";
const VERSION: u32 = 1;
/// Six floats and what it is.
const BYTES: usize = 28;
/// In meters. A larger one is a mistake.
const LARGEST: f32 = 1_000.0;

/// What a prop can be. A list has its number among those of the world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropKind {
    /// Content-relative path of a mesh with one part, which does not bend: a `.mesh`, or a
    /// model, which is imported.
    pub mesh: String,
    /// Content-relative path.
    pub material: String,
    /// Content-relative path of the mesh that stops who walks into it: a few triangles, since
    /// each prop has its own in the collision of its cell. Without one it stops nobody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collision: Option<String>,
}

/// Where a list is, and what is in it: how much room it needs is known before it is read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropList {
    /// Content-relative path of what [`to_bytes`] gives.
    pub path: String,
    /// How many it has of each kind.
    pub counts: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prop {
    pub kind: u32,
    /// In the world, before it is moved anywhere.
    pub place: Vec3,
    /// Times as large as its mesh.
    pub size: f32,
    /// Where its X axis points. Its Z axis is that of the world.
    pub heading: Vec2,
}

impl Prop {
    pub fn matrix(&self) -> Mat4 {
        let (along, up) = (self.heading.extend(0.0) * self.size, Vec3::Z * self.size);
        let across = Vec3::new(-along.y, along.x, 0.0);
        Mat4::from_cols(
            along.extend(0.0),
            across.extend(0.0),
            up.extend(0.0),
            self.place.extend(1.0),
        )
    }

    fn check(&self, kinds: usize) -> Result<(), String> {
        if self.kind as usize >= kinds {
            return Err(format!(
                "it is of kind {}, and there are {kinds}",
                self.kind
            ));
        }
        let is_near = |x: f32| x.abs() <= 1e6;
        if !self.place.to_array().into_iter().all(is_near) {
            return Err(format!("it stands at {}", self.place));
        }
        if !(self.size > 0.0 && self.size <= LARGEST) {
            return Err(format!("it is {} times as large as its mesh", self.size));
        }
        let is_one_long = (self.heading.length_squared() - 1.0).abs() < 1e-4;
        if !is_one_long {
            return Err(format!("its heading {} is not 1 long", self.heading));
        }
        Ok(())
    }
}

/// How many there are of each of so many kinds.
pub fn counts(props: &[Prop], kinds: usize) -> Vec<u32> {
    let mut counts = vec![0; kinds];
    for prop in props {
        counts[prop.kind as usize] += 1;
    }
    counts
}

/// Little-endian: `RPRP`, the version, how many there are, and for each its place, its size, its
/// heading and its kind.
pub fn to_bytes(props: &[Prop]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + props.len() * BYTES);
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(props.len() as u32).to_le_bytes());
    for prop in props {
        let ([x, y, z], [u, v]) = (prop.place.to_array(), prop.heading.to_array());
        let numbers = [x, y, z, prop.size, u, v].map(f32::to_le_bytes);
        out.extend_from_slice(numbers.as_flattened());
        out.extend_from_slice(&prop.kind.to_le_bytes());
    }
    out
}

/// `counts` are those that the manifest has for the list. An error if it has others.
pub fn read(bytes: &[u8], counts: &[u32]) -> Result<Vec<Prop>, String> {
    let (words, left) = bytes.as_chunks::<4>();
    let ([magic, version, count, rest @ ..], []) = (words, left) else {
        return Err("it is no list of props".into());
    };
    let [version, count] = [version, count].map(|it| u32::from_le_bytes(*it));
    if *magic != MAGIC {
        return Err("it is no list of props".into());
    }
    if version != VERSION {
        return Err(format!("version {version} is not {VERSION}"));
    }
    let (props, left) = rest.as_chunks::<{ BYTES / 4 }>();
    if props.len() != count as usize || !left.is_empty() {
        return Err(format!("it has {} props and not {count}", props.len()));
    }
    let props: Vec<Prop> = props
        .iter()
        .map(|[x, y, z, size, u, v, kind]| {
            let [x, y, z, size, u, v] = [x, y, z, size, u, v].map(|it| f32::from_le_bytes(*it));
            Prop {
                kind: u32::from_le_bytes(*kind),
                place: Vec3::new(x, y, z),
                size,
                heading: Vec2::new(u, v),
            }
        })
        .collect();
    for (i, prop) in props.iter().enumerate() {
        let checked = prop.check(counts.len());
        checked.map_err(|e| format!("prop {i}: {e}"))?;
    }
    let found = self::counts(&props, counts.len());
    if found != counts {
        return Err(format!(
            "it has {found:?} of each kind, and the world says {counts:?}"
        ));
    }
    Ok(props)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> [Prop; 2] {
        let one = Prop {
            kind: 2,
            place: Vec3::new(-4000.5, 12.25, 90.0),
            size: 3.5,
            heading: Vec2::new(0.6, 0.8),
        };
        let other = Prop {
            kind: 0,
            heading: Vec2::X,
            ..one
        };
        [one, other]
    }

    #[test]
    fn a_list_comes_back_as_it_was() {
        let bytes = to_bytes(&two());
        assert_eq!(bytes.len(), 12 + 2 * 28);
        assert_eq!(counts(&two(), 3), [1, 0, 1]);
        assert_eq!(read(&bytes, &[1, 0, 1]), Ok(two().to_vec()));
        assert_eq!(read(&to_bytes(&[]), &[0; 3]), Ok(vec![]));
    }

    #[test]
    fn a_broken_list_is_refused() {
        let bytes = to_bytes(&two());
        for cut in 0..bytes.len() {
            assert!(read(&bytes[..cut], &[1, 0, 1]).is_err(), "{cut}");
        }
        for counts in [&[1, 1, 0][..], &[1, 0], &[2, 0, 1], &[]] {
            assert!(read(&bytes, counts).is_err(), "{counts:?}");
        }
        // The version, how many there are, and then the first one's.
        let nan = f32::NAN.to_bits();
        for (word, wrong) in [
            (0, 0),
            (1, 2),
            (2, u32::MAX),
            (3, nan),
            (5, f32::INFINITY.to_bits()),
            (6, 0),
            (6, (-1f32).to_bits()),
            (6, nan),
            (7, 0),
            (8, nan),
            (9, 3),
        ] {
            let mut bytes = bytes.clone();
            bytes[word * 4..][..4].copy_from_slice(&u32::to_le_bytes(wrong));
            assert!(read(&bytes, &[1, 0, 1]).is_err(), "{word}: {wrong}");
        }
    }

    #[test]
    fn it_stands_upright_where_it_is_and_points_where_it_heads() {
        let [prop, _] = two();
        let at = |place: Vec3| prop.matrix().transform_point3(place) - prop.place;
        assert!(at(Vec3::ZERO).length() < 1e-3);
        assert!((at(Vec3::X) - Vec3::new(2.1, 2.8, 0.0)).length() < 1e-3);
        assert!((at(Vec3::Y) - Vec3::new(-2.8, 2.1, 0.0)).length() < 1e-3);
        assert!((at(Vec3::Z) - Vec3::Z * 3.5).length() < 1e-3);
    }
}
