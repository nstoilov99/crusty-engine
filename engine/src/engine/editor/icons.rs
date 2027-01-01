//! The editor's icon set: every SVG in `engine/icons`, looked up by file
//! stem. A new icon needs only a new file. The drawing rules, and which icons
//! the editor tints, are in `docs/editor-ui-style.md`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crusty_gui::context::Ui;
use crusty_gui::math::{Color, Pos2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::widgets::WidgetIcons;

use crate::engine::assets::asset_type::AssetType;

/// The folder of the icon set, from the working directory.
pub const ICONS_DIR: &str = "engine/icons";

/// Edge lengths each icon is drawn at, one per mip level. Every level comes
/// from the vector, so an icon shown at 16, 32 or 64 px is not resampled.
const ICON_MIPS: [u32; 3] = [64, 32, 16];

/// Tint for an icon with colours of its own: as drawn, or faded when it is
/// `dimmed` (disabled, hidden).
pub fn own_colors(dimmed: bool) -> Color {
    Color::WHITE.with_alpha(if dimmed { 0.4 } else { 1.0 })
}

/// Tint for such an icon where there is one in each row of a list: it tells the rows apart, and
/// the names come first. `is_lit`: the row is selected or under the pointer.
pub fn row_colors(dimmed: bool, is_lit: bool) -> Color {
    match dimmed || is_lit {
        true => own_colors(dimmed),
        false => Color::WHITE.with_alpha(0.7),
    }
}

/// The pictures that the widgets of crusty-gui have on buttons of their own.
pub fn of_widgets(icons: &HashMap<String, TextureId>) -> WidgetIcons {
    WidgetIcons {
        search: icons.get("search").copied(),
        reset: icons.get("undo").copied(),
        warning: icons.get("warning").copied(),
        error: icons.get("error").copied(),
        add: icons.get("add").copied(),
    }
}

/// Draw an icon `size` points square around `center`, on whole pixels and the
/// same number of them wherever it is.
pub fn paint_icon(ui: &mut Ui, icon: TextureId, center: Pos2, size: f32, tint: Color) {
    let rect = ui.ctx().snap_square(center, size);
    ui.ctx_mut().paint.push(PaintCmd::Image {
        rect,
        uv_min: Pos2::new(0.0, 0.0),
        uv_max: Pos2::new(1.0, 1.0),
        tint,
        texture: icon,
    });
}

/// The icon files in `dir`: the SVG set and the engine's own `logo.png`.
pub fn icon_files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    Ok(std::fs::read_dir(dir)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "svg" || e == "png"))
        .collect())
}

/// One icon as straight-alpha RGBA, ready to upload.
pub struct IconImage {
    /// Every mip level in turn, the largest first.
    pub rgba: Vec<u8>,
    /// Edge length of the largest level, in pixels.
    pub edge_px: u32,
    pub mip_levels: u32,
}

/// The open folder without its yellow, for a row of buttons whose other icons are gray:
/// colours are for kinds in lists.
pub const PLAIN_FOLDER: &str = "folder-open-plain";

/// The name of the gray picture of `stem`, if it is the sign of a kind of asset: it stands in a
/// slot where nothing is set, which must not look like something that is.
pub fn plain_kind(stem: &str) -> Option<String> {
    let mut kinds = AssetType::all().iter();
    let is_kind = kinds.any(|kind| kind.icon() == stem);
    is_kind.then(|| format!("{stem}-plain"))
}

/// The icons that are marks in the 3D view too, and the prefix of those: they are drawn in white,
/// so that the tint alone is their colour. There yellow is what is selected, and a lamp is not.
pub const MARK_ICONS: [&str; 11] = [
    "camera",
    "directional-light",
    "point-light",
    "light",
    "audio",
    "particles",
    "character",
    "skeleton",
    "collider",
    "group",
    "empty",
];
pub const MARK_PREFIX: &str = "mark/";

impl IconImage {
    /// Only its light and dark, with the brightest part in white.
    pub fn in_white(mut self) -> Self {
        let light = |texel: &[u8; 4]| texel[0].max(texel[1]).max(texel[2]);
        let texels = self.rgba.as_chunks_mut::<4>().0;
        let seen = texels.iter().filter(|texel| texel[3] > 0);
        let most = f32::from(seen.map(light).max().unwrap_or(0).max(1));
        for texel in texels {
            let light = (f32::from(light(texel)) / most * 255.0) as u8;
            texel[..3].fill(light);
        }
        self
    }

    /// Shades of the gray-blue that tools are drawn in.
    pub fn in_gray(mut self) -> Self {
        for texel in self.rgba.as_chunks_mut::<4>().0 {
            let [r, g, b] = [texel[0], texel[1], texel[2]].map(f32::from);
            let light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            texel[0] = (light * 0.92) as u8;
            texel[1] = (light * 0.96) as u8;
            texel[2] = light as u8;
        }
        self
    }
}

/// Load one icon file.
pub fn load_icon(path: &Path) -> Result<IconImage, String> {
    if path.extension().is_some_and(|e| e == "png") {
        let image = image::open(path).map_err(|e| e.to_string())?.to_rgba8();
        let (w, h) = image.dimensions();
        if w != h {
            return Err(format!("{w}x{h} is not square"));
        }
        return Ok(IconImage {
            rgba: image.into_raw(),
            edge_px: w,
            mip_levels: 1,
        });
    }
    let levels: Result<Vec<_>, _> = ICON_MIPS
        .iter()
        .map(|&px| rasterize_svg(path, px))
        .collect();
    Ok(IconImage {
        rgba: levels?.concat(),
        edge_px: ICON_MIPS[0],
        mip_levels: ICON_MIPS.len() as u32,
    })
}

/// Draw an SVG as `px` × `px` straight-alpha RGBA.
fn rasterize_svg(path: &Path, px: u32) -> Result<Vec<u8>, String> {
    use resvg::{tiny_skia, usvg};

    let svg = std::fs::read(path).map_err(|e| format!("read failed: {e}"))?;
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default())
        .map_err(|e| format!("parse failed: {e}"))?;
    let scale = px as f32 / tree.size().width().max(tree.size().height());
    let mut pixmap = tiny_skia::Pixmap::new(px, px).ok_or("pixmap allocation failed")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut rgba: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    bleed_edges(&mut rgba, px as usize);
    Ok(rgba)
}

/// Give each empty pixel the colour of a drawn neighbour, still at alpha 0.
/// Without it, filtering between two pixels mixes black into the edge.
fn bleed_edges(rgba: &mut [u8], px: usize) {
    let source = rgba.to_vec();
    for y in 0..px {
        for x in 0..px {
            let at = (y * px + x) * 4;
            if source[at + 3] != 0 {
                continue;
            }
            let neighbour = (y.saturating_sub(1)..(y + 2).min(px))
                .flat_map(|ny| (x.saturating_sub(1)..(x + 2).min(px)).map(move |nx| (ny, nx)))
                .map(|(ny, nx)| (ny * px + nx) * 4)
                .max_by_key(|&n| source[n + 3]);
            if let Some(n) = neighbour {
                rgba[at..at + 3].copy_from_slice(&source[n..n + 3]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::assets::AssetType;
    use std::collections::BTreeSet;

    /// The table under `## Palette` in `docs/editor-ui-style.md`, one colour
    /// family per row. The first is white and grey-blue, which do not count
    /// towards an icon's colours.
    fn palette() -> Vec<Vec<String>> {
        let guide = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/editor-ui-style.md");
        let guide = std::fs::read_to_string(guide).expect("the style guide");
        let rows: Vec<&str> = guide
            .lines()
            .skip_while(|line| *line != "## Palette")
            .skip(1)
            .take_while(|line| !line.starts_with("## "))
            .filter(|line| line.starts_with('|') && line.contains("`#"))
            .collect();
        assert_eq!(rows.len(), 9, "colour families in the palette table");
        assert!(
            rows[0].starts_with("| Tools, buttons, paper, supports |"),
            "white and grey-blue come first"
        );
        rows.iter()
            .map(|row| {
                row.split('`')
                    .filter(|cell| cell.starts_with('#'))
                    .map(str::to_string)
                    .collect()
            })
            .collect()
    }

    fn icon_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("icons")
    }

    fn stem(path: &Path) -> &str {
        path.file_stem().and_then(|s| s.to_str()).unwrap_or("")
    }

    /// What breaks the style rules in one icon's source.
    fn style_errors(palette: &[Vec<String>], name: &str, svg: &str) -> Vec<String> {
        let mut errors = Vec::new();
        if !svg.contains(r#"viewBox="0 0 24 24""#) {
            errors.push("canvas is not 24 x 24".to_string());
        }
        for banned in [
            "Gradient", "<filter", "<text", "<image", "style=", "opacity",
        ] {
            if svg.contains(banned) {
                errors.push(format!("uses {banned}"));
            }
        }
        let mut families = BTreeSet::new();
        for attribute in [" fill=\"", " stroke=\""] {
            for rest in svg.split(attribute).skip(1) {
                let color = rest.split('"').next().unwrap_or("");
                if color == "none" {
                    continue;
                }
                match palette
                    .iter()
                    .position(|row| row.iter().any(|c| c.eq_ignore_ascii_case(color)))
                {
                    Some(0) => {}
                    Some(family) => {
                        families.insert(family);
                    }
                    None => errors.push(format!("{color} is not in the palette")),
                }
            }
        }
        let axes = ["move", "rotation", "scale"].contains(&name);
        if families.len() > if axes { 3 } else { 2 } {
            errors.push(format!("{} colours", families.len()));
        }
        errors
    }

    #[test]
    fn a_folder_among_buttons_has_no_yellow() {
        let rgba = vec![255, 197, 70, 200, 0, 0, 0, 0];
        let icon = IconImage {
            rgba,
            edge_px: 1,
            mip_levels: 1,
        };
        let gray = icon.in_gray().rgba;
        assert!(
            gray[..3].iter().all(|it| (180..=205).contains(it)),
            "{gray:?}"
        );
        assert_eq!(gray[3..], [200, 0, 0, 0, 0]);
    }

    #[test]
    fn every_icon_follows_the_style() {
        let palette = palette();
        let mut errors = Vec::new();
        for path in icon_files(&icon_dir()).expect("icon folder") {
            if stem(&path) == "logo" {
                continue;
            }
            let svg = std::fs::read_to_string(&path).expect("an SVG");
            for e in style_errors(&palette, stem(&path), &svg) {
                errors.push(format!("{}: {e}", stem(&path)));
            }
            let icon = load_icon(&path).expect("draws");
            let largest = (icon.edge_px * icon.edge_px * 4) as usize;
            let drawn = icon.rgba[..largest].chunks(4).any(|p| p[3] > 0);
            assert!(drawn, "{} is empty", stem(&path));
        }
        assert!(errors.is_empty(), "{errors:#?}");
    }

    #[test]
    fn the_style_check_finds_what_it_is_for() {
        let palette = palette();
        let paths: String = palette[..4]
            .iter()
            .map(|row| format!("<path fill=\"{}\"/>", row[0].to_lowercase()))
            .collect();
        let svg = format!(
            r#"<svg viewBox="0 0 32 32"><g opacity="1"><path stroke="black"/>{paths}</g></svg>"#
        );
        // Canvas, opacity, black and three colours.
        assert_eq!(style_errors(&palette, "mesh", &svg).len(), 4);
        assert_eq!(style_errors(&palette, "move", &svg).len(), 3);
    }

    #[test]
    fn every_asset_type_has_an_icon() {
        for t in AssetType::all() {
            let file = icon_dir().join(format!("{}.svg", t.icon()));
            assert!(file.is_file(), "{t:?} has no icon");
        }
    }

    #[test]
    fn empty_pixels_take_the_colour_of_the_edge() {
        let mut rgba = [200, 100, 50, 255, 0, 0, 0, 0].repeat(2);
        bleed_edges(&mut rgba, 2);
        assert_eq!(rgba[4..8], [200, 100, 50, 0]);
    }
}
