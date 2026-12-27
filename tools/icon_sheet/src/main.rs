//! `cargo run -p icon_sheet -- <out.png> <icon.svg>...`
//!
//! One row per icon on the editor's panel colour: at 16, 24, 32 and 48 px,
//! then the 16 px version enlarged 8 times, then at 128 px. For judging a new
//! icon next to the ones it is shown with (`add-icon` skill).

use resvg::tiny_skia::{Color, Pixmap, PixmapPaint, Transform};
use resvg::usvg;

const ROW: u32 = 144;
const GAP: i32 = 16;
/// `(pixel size, enlargement)`.
const SIZES: [(u32, u32); 6] = [(16, 1), (24, 1), (32, 1), (48, 1), (16, 8), (128, 1)];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = args
        .next()
        .ok_or("usage: icon_sheet <out.png> <icon.svg>...")?;
    let icons: Vec<String> = args.collect();
    let width: u32 = SIZES.iter().map(|(px, zoom)| px * zoom + GAP as u32).sum();
    let mut sheet =
        Pixmap::new(width + GAP as u32, ROW * icons.len() as u32).ok_or("no icons given")?;
    sheet.fill(Color::from_rgba8(24, 24, 28, 255));

    for (row, path) in icons.iter().enumerate() {
        let tree = usvg::Tree::from_data(&std::fs::read(path)?, &usvg::Options::default())
            .map_err(|e| format!("{path}: {e}"))?;
        let mut x = GAP;
        for (px, zoom) in SIZES {
            let scale = px as f32 / tree.size().width();
            let mut icon = Pixmap::new(px, px).ok_or("no size")?;
            resvg::render(
                &tree,
                Transform::from_scale(scale, scale),
                &mut icon.as_mut(),
            );
            let edge = (px * zoom) as i32;
            let y = row as i32 * ROW as i32 + (ROW as i32 - edge) / 2;
            sheet.draw_pixmap(
                0,
                0,
                icon.as_ref(),
                &PixmapPaint::default(),
                Transform::from_scale(zoom as f32, zoom as f32).post_translate(x as f32, y as f32),
                None,
            );
            x += edge + GAP;
        }
    }
    sheet.save_png(&out)?;
    Ok(())
}
