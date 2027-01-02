//! Text shaping, glyph rasterization and atlas management.
//!
//! [`TextRenderer`] wraps cosmic-text's [`FontSystem`] + [`SwashCache`]
//! and a GPU [`GlyphAtlas`]. Call [`TextRenderer::add_text`] to append
//! `PaintCmd::Glyph` commands for a shaped string to a paint list — the
//! atlas is filled lazily as new glyphs appear.

mod atlas;

pub use atlas::{AtlasRect, GlyphAtlas};

use std::collections::HashMap;
use std::sync::Arc;

use ahash::AHasher;
use cosmic_text::{
    Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight,
};
use vulkano::device::Device;

use crate::backend::{SharedAllocator, default_allocator};
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::paint::PaintCmd;

/// Cached per-glyph data: atlas position plus the swash placement we need
/// to position the quad on screen.
#[derive(Clone, Copy, Debug)]
struct CachedGlyph {
    atlas: AtlasRect,
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    /// True when the glyph lives in the RGBA color page (emoji) rather than
    /// the R8 mask page.
    color: bool,
}

/// A fully shaped layout, kept across frames so repeated labels don't
/// re-run cosmic-text's (expensive) `Shaping::Advanced` every frame.
struct ShapedText {
    buffer: Buffer,
    size: Vec2,
    last_used: u64,
}

/// Which bundled font family a text run shapes with.
///
/// `Ui` is IBM Plex Sans; `Mono` is JetBrains Mono — per the design
/// system, mono is used wherever a value can change width (numbers,
/// paths, shortcuts, logs) to stop layout jitter. If the mono face
/// failed to load, `Mono` falls back to the UI family.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontFamily {
    #[default]
    Ui,
    /// The UI face, a little heavier: titles and the one main button.
    Medium,
    Mono,
}

/// One of the lines that [`TextRenderer::wrap`] makes of a text.
#[derive(Clone, Debug, PartialEq)]
pub struct WrappedLine {
    pub text: String,
    /// How far it is below the top of the whole text, in points.
    pub top: f32,
}

/// Where [`TextRenderer::elide`] takes characters from a string too wide for
/// its room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elide {
    /// The start goes; the end (a file name) stays.
    Start,
    /// The end goes; the start stays.
    End,
    /// Both ends stay: names of assets differ at either.
    Middle,
}

// Bundled fonts (SIL OFL 1.1 — licenses alongside in fonts/).
const FONT_UI_REGULAR: &[u8] = include_bytes!("../../fonts/IBMPlexSans-Regular.ttf");
const FONT_UI_MEDIUM: &[u8] = include_bytes!("../../fonts/IBMPlexSans-Medium.ttf");
const FONT_MONO: &[u8] = include_bytes!("../../fonts/JetBrainsMono-Regular.ttf");

pub struct TextRenderer {
    font_system: FontSystem,
    swash_cache: SwashCache,
    atlas: GlyphAtlas,
    cache: HashMap<u64, Option<CachedGlyph>, std::hash::BuildHasherDefault<AHasher>>,
    shape_cache: HashMap<u64, ShapedText, std::hash::BuildHasherDefault<AHasher>>,
    frame: u64,
    ui_family: Option<String>,
    mono_family: Option<String>,
    /// Text of the UI family is drawn in the medium weight.
    heavier: bool,
    /// Sizes and positions come in points; glyphs are shaped and drawn at
    /// this many pixels a point.
    pixels_per_point: f32,
    /// The atlas size at one pixel a point.
    atlas_extent: [u32; 2],
}

impl TextRenderer {
    pub fn new(device: Arc<Device>, atlas_extent: [u32; 2]) -> Self {
        Self::with_allocator(default_allocator(device.clone()), device, atlas_extent)
    }

    /// Like [`new`](Self::new), with the glyph atlas allocated from the
    /// host's allocator.
    pub fn with_allocator(
        memory_allocator: SharedAllocator,
        device: Arc<Device>,
        atlas_extent: [u32; 2],
    ) -> Self {
        let font_system = FontSystem::new();
        let swash_cache = SwashCache::new();
        let atlas = GlyphAtlas::new(memory_allocator, device, atlas_extent);
        let mut this = Self {
            font_system,
            swash_cache,
            atlas,
            cache: HashMap::default(),
            shape_cache: HashMap::default(),
            frame: 0,
            ui_family: None,
            mono_family: None,
            heavier: false,
            pixels_per_point: 1.0,
            atlas_extent,
        };
        this.load_bundled_fonts();
        this
    }

    fn load_bundled_fonts(&mut self) {
        self.ui_family = self.load_font(FONT_UI_REGULAR.to_vec());
        self.load_font(FONT_UI_MEDIUM.to_vec());
        self.mono_family = self.load_font(FONT_MONO.to_vec());
    }

    /// Forget the system's fonts and locale and shape with the bundled faces
    /// alone, so the same text gives the same pixels on every machine. A
    /// glyph the bundled faces lack is then drawn as missing instead of
    /// borrowed from whatever the system has.
    pub fn use_bundled_fonts_only(&mut self) {
        self.font_system = FontSystem::new_with_locale_and_db(
            "en-US".to_string(),
            cosmic_text::fontdb::Database::new(),
        );
        self.cache.clear();
        self.shape_cache.clear();
        self.load_bundled_fonts();
    }

    /// Register a font from raw TTF/OTF bytes and return its family name
    /// (pass it to [`set_default_family`](Self::set_default_family) to make
    /// it the default UI font).
    pub fn load_font(&mut self, data: Vec<u8>) -> Option<String> {
        let ids = self
            .font_system
            .db_mut()
            .load_font_source(cosmic_text::fontdb::Source::Binary(Arc::new(data)));
        let id = *ids.first()?;
        let face = self.font_system.db().face(id)?;
        face.families.first().map(|(name, _)| name.clone())
    }

    /// Override the UI font family (replaces the bundled IBM Plex Sans).
    /// Clears the shape cache so existing labels reflow.
    pub fn set_default_family(&mut self, name: impl Into<String>) {
        self.ui_family = Some(name.into());
        self.shape_cache.clear();
    }

    /// Override the mono font family (replaces the bundled JetBrains Mono).
    pub fn set_mono_family(&mut self, name: impl Into<String>) {
        self.mono_family = Some(name.into());
        self.shape_cache.clear();
    }

    /// Draw and measure text of the UI family in the medium weight until this
    /// is set back. Returns what it was. See `Ui::heavier_text`.
    pub(crate) fn set_heavier(&mut self, heavier: bool) -> bool {
        std::mem::replace(&mut self.heavier, heavier)
    }

    /// Draw text at `pixels_per_point` from now on. The glyphs of the old
    /// scale are of no more use, so the atlas starts empty, with room for the
    /// larger glyphs. A frame laid out before this and drawn after it shows
    /// wrong glyphs, once.
    pub fn set_pixels_per_point(&mut self, pixels_per_point: f32) {
        if pixels_per_point == self.pixels_per_point {
            return;
        }
        self.pixels_per_point = pixels_per_point;
        let grow = pixels_per_point.ceil().max(1.0) as u32;
        self.atlas = self.atlas.fresh(self.atlas_extent.map(|side| side * grow));
        self.cache.clear();
        self.shape_cache.clear();
    }

    /// Advance the frame counter and drop shaped layouts that haven't been
    /// touched recently. Call once per frame.
    pub fn new_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        let frame = self.frame;
        self.shape_cache
            .retain(|_, s| frame.wrapping_sub(s.last_used) < 120);
    }

    /// Shape `text` (or reuse a cached layout) and return the cache key.
    fn ensure_shaped(
        &mut self,
        text: &str,
        font_size: f32,
        max_width: Option<f32>,
        family: FontFamily,
    ) -> u64 {
        let family = match family {
            FontFamily::Ui if self.heavier => FontFamily::Medium,
            family => family,
        };
        let hash = shape_key_hash(text, font_size, max_width, family);
        if let Some(s) = self.shape_cache.get_mut(&hash) {
            s.last_used = self.frame;
            return hash;
        }

        let k = self.pixels_per_point;
        let line_height = (font_size * 1.3).max(font_size + 2.0);
        let metrics = Metrics::new(font_size * k, line_height * k);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_size(&mut self.font_system, max_width.map(|w| w * k), None);
        let name = match family {
            FontFamily::Ui | FontFamily::Medium => self.ui_family.as_deref(),
            FontFamily::Mono => self.mono_family.as_deref().or(self.ui_family.as_deref()),
        };
        let mut attrs = match name {
            Some(name) => Attrs::new().family(Family::Name(name)),
            None => Attrs::new(),
        };
        if family == FontFamily::Medium {
            attrs = attrs.weight(Weight::MEDIUM);
        }
        buffer.set_text(&mut self.font_system, text, attrs, Shaping::Advanced);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let size = measure_buffer(&buffer, font_size * k) * (1.0 / k);
        self.shape_cache.insert(
            hash,
            ShapedText {
                buffer,
                size,
                last_used: self.frame,
            },
        );
        hash
    }

    pub fn atlas(&self) -> &GlyphAtlas {
        &self.atlas
    }

    pub fn atlas_mut(&mut self) -> &mut GlyphAtlas {
        &mut self.atlas
    }

    /// Shape `text` at `font_size` points and return its tight bounding-box
    /// size in points. Does not rasterise or upload glyphs — pair with a
    /// subsequent [`add_text`](Self::add_text) at the same parameters to
    /// emit paint commands. Uses the UI family.
    pub fn measure(&mut self, text: &str, font_size: f32, max_width: Option<f32>) -> Vec2 {
        self.measure_family(text, font_size, max_width, FontFamily::Ui)
    }

    /// `text` when it fits in `max_width`, else as much of it as fits with
    /// an ellipsis where the rest was: at the end (`Elide::End`, a name) or
    /// at the start (`Elide::Start`, a path, which keeps its file name). The
    /// cut is found by bisection, so a long string costs a few measurements,
    /// not one per character. Empty when there is no room at all. Uses the UI
    /// family.
    pub fn elide(&mut self, text: &str, size_px: f32, max_width: f32, from: Elide) -> String {
        self.elide_family(text, size_px, max_width, from, FontFamily::Ui)
    }

    /// [`elide`](Self::elide) with an explicit font family.
    pub fn elide_family(
        &mut self,
        text: &str,
        size_px: f32,
        max_width: f32,
        from: Elide,
        family: FontFamily,
    ) -> String {
        if self.measure_family(text, size_px, None, family).x <= max_width {
            return text.to_string();
        }
        if max_width <= 0.0 {
            return String::new();
        }
        const ELLIPSIS: char = '\u{2026}';
        let bounds: Vec<usize> = text
            .char_indices()
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect();
        let chars = bounds.len() - 1;
        // The shown string with `keep` of the text's characters.
        let shown = |keep: usize| match from {
            Elide::End => format!("{}{ELLIPSIS}", &text[..bounds[keep]]),
            Elide::Start => format!("{ELLIPSIS}{}", &text[bounds[chars - keep]..]),
            Elide::Middle => {
                let (start, end) = (keep.div_ceil(2), keep / 2);
                let (start, end) = (&text[..bounds[start]], &text[bounds[chars - end]..]);
                format!("{start}{ELLIPSIS}{end}")
            }
        };
        // The most characters that fit: fitting is monotone in `keep`, and
        // all of them (`keep == chars`) did not fit above.
        let (mut lo, mut hi) = (0, chars.saturating_sub(1));
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let width = self.measure_family(&shown(mid), size_px, None, family).x;
            if width <= max_width {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        shown(lo)
    }

    /// [`measure`](Self::measure) with an explicit font family.
    pub fn measure_family(
        &mut self,
        text: &str,
        font_size: f32,
        max_width: Option<f32>,
        family: FontFamily,
    ) -> Vec2 {
        let hash = self.ensure_shaped(text, font_size, max_width, family);
        self.shape_cache[&hash].size
    }

    /// The lines that `text` has in `max_width`, in the UI family: to draw each by itself,
    /// where [`add_text`](Self::add_text) would have drawn it.
    pub fn wrap(&mut self, text: &str, font_size: f32, max_width: f32) -> Vec<WrappedLine> {
        let hash = self.ensure_shaped(text, font_size, Some(max_width), FontFamily::Ui);
        let k = self.pixels_per_point;
        let runs = self.shape_cache[&hash].buffer.layout_runs();
        runs.map(|run| {
            let start = run.glyphs.iter().map(|glyph| glyph.start).min();
            let end = run.glyphs.iter().map(|glyph| glyph.end).max();
            let text = &run.text[start.unwrap_or(0)..end.unwrap_or(0)];
            WrappedLine {
                text: text.trim_end().into(),
                top: run.line_top / k,
            }
        })
        .collect()
    }

    /// Shape `text` at `font_size` and append a [`PaintCmd::Glyph`] for
    /// every glyph. `position` is the top-left corner of the layout box.
    /// `max_width` constrains line breaks (`None` = unbounded). Uses the
    /// UI family.
    pub fn add_text(
        &mut self,
        paint: &mut Vec<PaintCmd>,
        text: &str,
        font_size: f32,
        position: Pos2,
        color: Color,
        max_width: Option<f32>,
    ) {
        self.add_text_family(
            paint,
            text,
            font_size,
            position,
            color,
            max_width,
            FontFamily::Ui,
        )
    }

    /// [`add_text`](Self::add_text) with an explicit font family.
    #[allow(clippy::too_many_arguments)]
    pub fn add_text_family(
        &mut self,
        paint: &mut Vec<PaintCmd>,
        text: &str,
        font_size: f32,
        position: Pos2,
        color: Color,
        max_width: Option<f32>,
        family: FontFamily,
    ) {
        let hash = self.ensure_shaped(text, font_size, max_width, family);
        let k = self.pixels_per_point;

        // Collect physical glyph placements first (borrows the shaped
        // buffer), then rasterise — `ensure_cached` needs `&mut self`.
        let mut pending: Vec<(CacheKey, i32, i32)> = Vec::new();
        {
            let shaped = &self.shape_cache[&hash];
            for run in shaped.buffer.layout_runs() {
                let baseline_y = position.y * k + run.line_y;
                for glyph in run.glyphs.iter() {
                    let physical = glyph.physical((position.x * k, baseline_y), 1.0);
                    pending.push((physical.cache_key, physical.x, physical.y));
                }
            }
        }

        for (key, px, py) in pending {
            let Some(cached) = self.ensure_cached(key) else {
                continue;
            };
            let (w, h) = (cached.width as f32, cached.height as f32);
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let (x, y) = ((px + cached.left) as f32, (py - cached.top) as f32);
            // Back to points, like every other paint command.
            let rect =
                Rect::from_min_max(Pos2::new(x / k, y / k), Pos2::new((x + w) / k, (y + h) / k));
            if cached.color {
                paint.push(PaintCmd::ColorGlyph {
                    rect,
                    uv_min: cached.atlas.uv_min,
                    uv_max: cached.atlas.uv_max,
                    alpha: color.a,
                });
            } else {
                paint.push(PaintCmd::Glyph {
                    rect,
                    uv_min: cached.atlas.uv_min,
                    uv_max: cached.atlas.uv_max,
                    color,
                });
            }
        }
    }

    fn ensure_cached(&mut self, key: CacheKey) -> Option<CachedGlyph> {
        let hash = cache_key_hash(&key);
        if let Some(entry) = self.cache.get(&hash) {
            return *entry;
        }

        let image = self
            .swash_cache
            .get_image_uncached(&mut self.font_system, key);
        let Some(image) = image else {
            self.cache.insert(hash, None);
            return None;
        };

        // Zero-extent glyphs (e.g. space) still get a non-None None entry
        // so we don't redo the work, but we have nothing to draw.
        if image.placement.width == 0 || image.placement.height == 0 {
            self.cache.insert(hash, None);
            return None;
        }

        // Mask / subpixel glyphs go to the R8 page; color glyphs (emoji) to
        // the RGBA page (Phase 10).
        let is_color = matches!(image.content, SwashContent::Color);
        let atlas_rect = match image.content {
            SwashContent::Mask => self.atlas.insert(
                image.placement.width,
                image.placement.height,
                image.data.clone(),
            ),
            SwashContent::SubpixelMask => {
                // SubpixelMask stores 3 sub-channels per pixel; collapse to
                // luminance by averaging.
                let bytes: Vec<u8> = image
                    .data
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| ((c[0] as u32 + c[1] as u32 + c[2] as u32) / 3) as u8)
                    .collect();
                self.atlas
                    .insert(image.placement.width, image.placement.height, bytes)
            }
            SwashContent::Color => {
                // swash hands us straight-alpha RGBA, 4 bytes/pixel.
                self.atlas.insert_rgba(
                    image.placement.width,
                    image.placement.height,
                    image.data.clone(),
                )
            }
        };
        let Some(atlas_rect) = atlas_rect else {
            // Atlas full — don't poison the cache; future frames may evict
            // and have room. For now leave as None so we don't infinitely
            // retry within one frame.
            self.cache.insert(hash, None);
            return None;
        };

        let cached = CachedGlyph {
            atlas: atlas_rect,
            left: image.placement.left,
            top: image.placement.top,
            width: image.placement.width,
            height: image.placement.height,
            color: is_color,
        };
        self.cache.insert(hash, Some(cached));
        Some(cached)
    }
}

/// Tight size of a shaped buffer, in the pixels it was shaped at.
fn measure_buffer(buffer: &Buffer, size_px: f32) -> Vec2 {
    let mut max_x: f32 = 0.0;
    let mut max_baseline: f32 = 0.0;
    for run in buffer.layout_runs() {
        max_baseline = max_baseline.max(run.line_y);
        for glyph in run.glyphs.iter() {
            max_x = max_x.max(glyph.x + glyph.w);
        }
    }
    // Approximate height as the bottom of the last baseline plus a descent
    // allowance. Sufficient for single-line layouts.
    let height = (max_baseline + size_px * 0.35).max(size_px);
    Vec2::new(max_x.ceil(), height.ceil())
}

fn shape_key_hash(text: &str, font_size: f32, max_width: Option<f32>, family: FontFamily) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = AHasher::default();
    text.hash(&mut h);
    font_size.to_bits().hash(&mut h);
    max_width.map(|w| w.to_bits()).hash(&mut h);
    family.hash(&mut h);
    h.finish()
}

fn cache_key_hash(key: &CacheKey) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = AHasher::default();
    key.font_id.hash(&mut h);
    key.glyph_id.hash(&mut h);
    key.font_size_bits.hash(&mut h);
    key.x_bin.hash(&mut h);
    key.y_bin.hash(&mut h);
    h.finish()
}
