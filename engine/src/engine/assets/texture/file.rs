//! The texels of a texture as the GPU reads them, and their file in the cache and the pak.
//!
//! Little-endian: magic b"CTEX", version, form (0 colour, 1 normal, 2 data, 3 grey data),
//! width, height, each a u32. Then every mip level down to one texel, the largest first.

use std::error::Error;
use vulkano::format::Format;
use vulkano::image::max_mip_levels;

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
}

/// How the levels are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// A picture as it was read: four bytes for each texel, and one level.
    Plain(Holds),
    Color,
    Normal,
    Data,
    /// Red, green and blue are the same, so one of them is stored.
    Grey,
}

impl Form {
    const COOKED: [Form; 4] = [Form::Color, Form::Normal, Form::Data, Form::Grey];

    pub fn format(self) -> Format {
        match self {
            Form::Plain(Holds::Color) => Format::R8G8B8A8_SRGB,
            Form::Plain(_) => Format::R8G8B8A8_UNORM,
            Form::Color => Format::BC7_SRGB_BLOCK,
            Form::Normal => Format::BC5_UNORM_BLOCK,
            Form::Data => Format::BC7_UNORM_BLOCK,
            Form::Grey => Format::BC4_UNORM_BLOCK,
        }
    }
}

/// A texture that is not on the GPU yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Texels {
    pub form: Form,
    pub size: [u32; 2],
    /// Level after level, the largest first.
    pub bytes: Vec<u8>,
}

const MAGIC: &[u8; 4] = b"CTEX";
const VERSION: u32 = 1;
const HEADER: usize = 20;
/// More than any GPU takes, and few enough that the lengths of the levels can be added up.
const MAX_SIDE: u32 = 1 << 16;

impl Texels {
    #[cfg(feature = "asset-disk")]
    pub fn of_picture(picture: image::RgbaImage, holds: Holds) -> Self {
        Self {
            form: Form::Plain(holds),
            size: picture.dimensions().into(),
            bytes: picture.into_raw(),
        }
    }

    pub fn levels(&self) -> u32 {
        match self.form {
            Form::Plain(_) => 1,
            _ => max_mip_levels([self.size[0], self.size[1], 1]),
        }
    }

    /// How many bytes this level has in an image of this size.
    pub(crate) fn level_len(format: Format, [width, height]: [u32; 2], level: u32) -> u64 {
        let [block_width, block_height, _] = format.block_extent();
        let blocks = |size: u32, block: u32| u64::from((size >> level).max(1).div_ceil(block));
        blocks(width, block_width) * blocks(height, block_height) * format.block_size()
    }

    /// The file. Only what is cooked has one.
    pub fn to_file(&self) -> Option<Vec<u8>> {
        let form = Form::COOKED.iter().position(|form| *form == self.form)?;
        let numbers = [VERSION, form as u32, self.size[0], self.size[1]];
        let mut file = Vec::with_capacity(HEADER + self.bytes.len());
        file.extend(MAGIC);
        file.extend(numbers.iter().flat_map(|number| number.to_le_bytes()));
        file.extend(&self.bytes);
        Some(file)
    }

    pub fn from_file(mut file: Vec<u8>) -> Result<Self, Box<dyn Error>> {
        if file.len() < HEADER || !file.starts_with(MAGIC) {
            return Err("this is no cooked texture".into());
        }
        let mut numbers = file[MAGIC.len()..HEADER].as_chunks::<4>().0.iter();
        let mut number = || numbers.next().map_or(0, |bytes| u32::from_le_bytes(*bytes));
        let (version, form, size) = (number(), number(), [number(), number()]);
        if version != VERSION {
            return Err(format!("it has version {version}, and this game reads {VERSION}").into());
        }
        let form = *Form::COOKED
            .get(form as usize)
            .ok_or_else(|| format!("it has the unknown form {form}"))?;
        file.drain(..HEADER);
        let texels = Texels {
            form,
            size,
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
            form: Form::Grey,
            size,
            bytes: (0..32).collect(),
        };
        let file = texels.to_file().expect("cooked");
        assert_eq!(Texels::from_file(file.clone()).expect("read"), texels);

        let refused = |file: Vec<u8>| Texels::from_file(file).expect_err("refused").to_string();
        assert_eq!(refused(file[..10].to_vec()), "this is no cooked texture");
        let short = file[..file.len() - 1].to_vec();
        assert_eq!(refused(short), "its levels are 31 bytes, not 32");
        for (at, with, why) in [
            (4, 9, "it has version 9, and this game reads 1"),
            (8, 9, "it has the unknown form 9"),
            (12, 0, "it cannot be 0 x 2"),
            (15, 255, "it cannot be 4278190085 x 2"),
        ] {
            let mut other = file.clone();
            other[at] = with;
            assert_eq!(refused(other), why);
        }
    }
}
