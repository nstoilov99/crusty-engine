//! The texels of a texture as the GPU reads them, and their file in the cache and the pak.
//!
//! Little-endian: magic b"CTEX", version, form (the number of a [`Form`]),
//! width, height, each a u32, and the mean, three f32. Then every mip level down to one texel,
//! the largest first.

use std::error::Error;
use vulkano::format::Format;
use vulkano::image::max_mip_levels;
use vulkano::image::sampler::{ComponentMapping, ComponentSwizzle};

/// What the texels stand for, which decides how they are filtered and stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Holds {
    /// sRGB. The only one that a sampler decodes.
    Color,
    /// The direction of the surface, x in red and y in green. The shader works out z.
    Normal,
    /// Numbers, such as roughness.
    Data,
}

impl Holds {
    pub fn name(self) -> &'static str {
        match self {
            Holds::Color => "color",
            Holds::Normal => "normal",
            Holds::Data => "data",
        }
    }

    /// Of a picture that is not compressed. [`Form::format`] has the others.
    #[cfg(feature = "asset-disk")]
    pub fn plain_format(self) -> Format {
        match self {
            Holds::Color => Format::R8G8B8A8_SRGB,
            Holds::Normal | Holds::Data => Format::R8G8B8A8_UNORM,
        }
    }
}

/// How the levels are stored, with the number that says so in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Colors.
    Bc7Srgb = 0,
    /// Normals, without their z.
    Bc5 = 1,
    Bc7 = 2,
    /// Data whose red, green and blue are the same, so one of them is stored.
    Bc4 = 3,
}

impl Form {
    const ALL: [Form; 4] = [Form::Bc7Srgb, Form::Bc5, Form::Bc7, Form::Bc4];

    pub fn format(self) -> Format {
        match self {
            Form::Bc7Srgb => Format::BC7_SRGB_BLOCK,
            Form::Bc5 => Format::BC5_UNORM_BLOCK,
            Form::Bc7 => Format::BC7_UNORM_BLOCK,
            Form::Bc4 => Format::BC4_UNORM_BLOCK,
        }
    }

    /// How the shader gets its channels: that of a grey picture is there once.
    pub fn channels(self) -> ComponentMapping {
        match self {
            Form::Bc4 => ComponentMapping {
                g: ComponentSwizzle::Red,
                b: ComponentSwizzle::Red,
                ..ComponentMapping::identity()
            },
            Form::Bc7Srgb | Form::Bc5 | Form::Bc7 => ComponentMapping::identity(),
        }
    }
}

/// A cooked texture.
#[derive(Clone, Debug, PartialEq)]
pub struct Texels {
    pub form: Form,
    pub size: [u32; 2],
    /// Of all texels, red, green and blue as the shader reads them: for what needs one colour
    /// for a whole surface.
    pub mean: [f32; 3],
    /// Level after level down to one texel, the largest first.
    pub bytes: Vec<u8>,
}

const MAGIC: &[u8; 4] = b"CTEX";
const VERSION: u32 = 2;
const HEADER: usize = 32;
/// More than any GPU takes, and few enough that the lengths of the levels can be added up.
const MAX_SIDE: u32 = 1 << 16;

impl Texels {
    pub fn levels(&self) -> u32 {
        max_mip_levels([self.size[0], self.size[1], 1])
    }

    /// How many bytes this level has in an image of this size.
    pub(crate) fn level_len(format: Format, [width, height]: [u32; 2], level: u32) -> u64 {
        let [block_width, block_height, _] = format.block_extent();
        let blocks = |size: u32, block: u32| u64::from((size >> level).max(1).div_ceil(block));
        blocks(width, block_width) * blocks(height, block_height) * format.block_size()
    }

    pub fn to_file(&self) -> Vec<u8> {
        let [width, height] = self.size;
        let [r, g, b] = self.mean.map(f32::to_bits);
        let numbers = [VERSION, self.form as u32, width, height, r, g, b];
        let mut file = Vec::with_capacity(HEADER + self.bytes.len());
        file.extend(MAGIC);
        file.extend(numbers.iter().flat_map(|number| number.to_le_bytes()));
        file.extend(&self.bytes);
        file
    }

    pub fn from_file(mut file: Vec<u8>) -> Result<Self, Box<dyn Error>> {
        if file.len() < HEADER || !file.starts_with(MAGIC) {
            return Err("this is no cooked texture".into());
        }
        let mut numbers = file[MAGIC.len()..HEADER].as_chunks::<4>().0.iter();
        let mut number = || numbers.next().map_or(0, |bytes| u32::from_le_bytes(*bytes));
        let (version, form, size) = (number(), number(), [number(), number()]);
        let mean = [(); 3].map(|()| f32::from_bits(number()));
        if version != VERSION {
            return Err(format!("it has version {version}, and this game reads {VERSION}").into());
        }
        let form = Form::ALL
            .into_iter()
            .find(|known| *known as u32 == form)
            .ok_or_else(|| format!("it has the unknown form {form}"))?;
        file.drain(..HEADER);
        let texels = Texels {
            form,
            size,
            mean,
            bytes: file,
        };
        texels.check()?;
        Ok(texels)
    }

    /// Whether the bytes are those of a texture of this size.
    pub(crate) fn check(&self) -> Result<(), String> {
        let [width, height] = self.size;
        if !self.size.iter().all(|side| (1..=MAX_SIDE).contains(side)) {
            return Err(format!("it cannot be {width} x {height}"));
        }
        if !self.mean.iter().all(|part| part.is_finite()) {
            return Err(format!("its mean is {:?}", self.mean));
        }
        let format = self.form.format();
        let levels = 0..self.levels();
        let expected: u64 = levels
            .map(|level| Self::level_len(format, self.size, level))
            .sum();
        match self.bytes.len() as u64 {
            found if found == expected => Ok(()),
            found => Err(format!("its levels are {found} bytes, not {expected}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_as_it_was_written_or_not_at_all() {
        let size = [5, 2];
        // 2 blocks, then one for each of 2x1 and 1x1.
        let texels = Texels {
            form: Form::Bc4,
            size,
            mean: [0.25, 0.5, 1.0],
            bytes: (0..32).collect(),
        };
        let file = texels.to_file();
        assert_eq!(Texels::from_file(file.clone()).expect("read"), texels);

        let refused = |file: Vec<u8>| Texels::from_file(file).expect_err("refused").to_string();
        assert_eq!(refused(file[..10].to_vec()), "this is no cooked texture");
        let short = file[..file.len() - 1].to_vec();
        assert_eq!(refused(short), "its levels are 31 bytes, not 32");
        for (at, with, why) in [
            (4, 9, "it has version 9, and this game reads 2"),
            (8, 9, "it has the unknown form 9"),
            (12, 0, "it cannot be 0 x 2"),
            (15, 255, "it cannot be 4278190085 x 2"),
            (31, 255, "its mean is [0.25, 0.5, -inf]"),
        ] {
            let mut other = file.clone();
            other[at] = with;
            assert_eq!(refused(other), why);
        }
    }
}
