use std::hash::Hasher;

use crate::math::{Color, Pos2, Rect, Rounding};
use crate::paint::TextureId;

/// A single drawing command emitted by widgets and consumed by the
/// tessellator. Phase 1 modelled SDF primitives; Phase 2 added [`Glyph`]
/// for sampling rasterised text out of the GPU glyph atlas; Phase 10 adds
/// [`Image`] (user textures) and [`ColorGlyph`] (the RGBA glyph atlas).
#[derive(Clone, Debug)]
pub enum PaintCmd {
    /// Filled axis-aligned rect with no rounding. Useful for backgrounds.
    Rect {
        rect: Rect,
        color: Color,
    },
    /// Generic rounded-rect with fill / stroke / shadow / glow.
    Rrect(RectShape),
    /// A straight stroke of the given `width` between two points, square
    /// caps. Used for thin UI chrome (chevrons, separators) that shouldn't
    /// depend on font glyphs.
    Line {
        from: Pos2,
        to: Pos2,
        width: f32,
        color: Color,
    },
    /// Axis-aligned quad with one color per corner, interpolated across
    /// the surface (color pickers, gradient bars). Corner order:
    /// top-left, top-right, bottom-right, bottom-left. Interpolation is
    /// barycentric per-triangle, not bilinear — subdivide caller-side when
    /// both axes vary (e.g. an SV square) to hide the diagonal seam.
    GradientQuad {
        rect: Rect,
        colors: [Color; 4],
    },
    /// A connected stroked path. Kept as a *path* rather than a run of
    /// [`Line`]s so the tessellator can miter the joints and feather the
    /// whole outline as one strip — per-segment quads double-blend at every
    /// joint and cannot be antialiased consistently.
    Path {
        points: Vec<Pos2>,
        /// The last point joins back to the first.
        closed: bool,
        width: f32,
        color: Color,
    },
    /// A solid-filled **convex** polygon, triangulated as a fan from the
    /// first vertex. Points must wind consistently and describe a convex
    /// outline (circles, triangles, sampled bezier fills, gizmo handles).
    /// Concave shapes will render incorrectly — split them caller-side.
    ConvexPolygon {
        points: Vec<Pos2>,
        color: Color,
    },
    /// Textured quad sampling the glyph atlas as an alpha mask. The
    /// `TextRenderer` emits these for every shaped glyph.
    Glyph {
        rect: Rect,
        uv_min: Pos2,
        uv_max: Pos2,
        color: Color,
    },
    /// Textured quad sampling a user-registered [`TextureId`]. `tint`
    /// multiplies the sampled RGBA (use [`Color::WHITE`] for no tint).
    Image {
        rect: Rect,
        uv_min: Pos2,
        uv_max: Pos2,
        tint: Color,
        texture: TextureId,
    },
    /// Textured quad sampling the RGBA color-glyph atlas (color emoji).
    /// `alpha` scales the sampled alpha for fades; RGB is left untinted.
    ColorGlyph {
        rect: Rect,
        uv_min: Pos2,
        uv_max: Pos2,
        alpha: f32,
    },
    /// Pre-triangulated indexed mesh with per-vertex colors, drawn flat
    /// (no texture). Escape hatch for externally tessellated geometry —
    /// e.g. 3D transform-gizmo draw data — that is neither convex nor
    /// single-colored. Indices reference `vertices`; triangle winding is
    /// not checked.
    Mesh {
        vertices: Vec<(Pos2, Color)>,
        indices: Vec<u32>,
    },
    /// Push a clip rect; subsequent commands are scissored to its intersection
    /// with the current clip until [`PaintCmd::PopClip`].
    PushClip(Rect),
    PopClip,
}

/// Turn paint commands from points into physical pixels.
///
/// The edges of rects, images and clips land on whole pixels, so a surface
/// stays crisp and two that touch in points still touch. Strokes of a point
/// or more keep a whole width for the same reason, and so does a filled rect
/// thinner than a pixel (a hairline separator), which overlaps its neighbour
/// by that pixel rather than vanish. At a scale of 1 nothing changes, not
/// even by rounding.
pub fn scale_to_pixels(cmds: &mut [PaintCmd], pixels_per_point: f32) {
    let k = pixels_per_point;
    if k == 1.0 {
        return;
    }
    let point = |p: &mut Pos2| *p = Pos2::new(p.x * k, p.y * k);
    let snap = |r: &mut Rect| {
        let had = (r.width() > 0.0, r.height() > 0.0);
        *r = r.snap_to_pixels(k);
        if had.0 && r.width() == 0.0 {
            r.max.x += 1.0;
        }
        if had.1 && r.height() == 0.0 {
            r.max.y += 1.0;
        }
    };
    let stroke = |w: &mut f32| {
        *w = if *w >= 1.0 {
            (*w * k).round().max(1.0)
        } else {
            *w * k
        }
    };
    for cmd in cmds {
        match cmd {
            PaintCmd::Rect { rect, .. }
            | PaintCmd::GradientQuad { rect, .. }
            | PaintCmd::Glyph { rect, .. }
            | PaintCmd::Image { rect, .. }
            | PaintCmd::ColorGlyph { rect, .. }
            | PaintCmd::PushClip(rect) => snap(rect),
            PaintCmd::Rrect(shape) => {
                snap(&mut shape.rect);
                let r = &mut shape.rounding;
                for corner in [&mut r.nw, &mut r.ne, &mut r.se, &mut r.sw] {
                    *corner *= k;
                }
                if let Some(s) = shape.stroke.as_mut() {
                    stroke(&mut s.width);
                }
                if let Some(s) = shape.shadow.as_mut() {
                    s.spread *= k;
                }
                if let Some(g) = shape.glow.as_mut() {
                    g.size *= k;
                }
            }
            PaintCmd::Line {
                from, to, width, ..
            } => {
                point(from);
                point(to);
                stroke(width);
            }
            PaintCmd::Path { points, width, .. } => {
                points.iter_mut().for_each(point);
                stroke(width);
            }
            PaintCmd::ConvexPolygon { points, .. } => points.iter_mut().for_each(point),
            PaintCmd::Mesh { vertices, .. } => {
                vertices.iter_mut().for_each(|(p, _)| point(p));
            }
            PaintCmd::PopClip => {}
        }
    }
}

/// Multiply the alpha of every colour in a slice of paint commands by `k`.
/// Fades a self-contained block (e.g. a drag decorator) as one unit without
/// per-shape edits or a tessellator-level layer-alpha pass.
pub fn scale_alpha(cmds: &mut [PaintCmd], k: f32) {
    for cmd in cmds {
        match cmd {
            PaintCmd::Rect { color, .. } => color.a *= k,
            PaintCmd::GradientQuad { colors, .. } => {
                for c in colors {
                    c.a *= k;
                }
            }
            PaintCmd::Line { color, .. } => color.a *= k,
            PaintCmd::Path { color, .. } => color.a *= k,
            PaintCmd::ConvexPolygon { color, .. } => color.a *= k,
            PaintCmd::Mesh { vertices, .. } => {
                for (_, c) in vertices {
                    c.a *= k;
                }
            }
            PaintCmd::Glyph { color, .. } => color.a *= k,
            PaintCmd::Image { tint, .. } => tint.a *= k,
            PaintCmd::ColorGlyph { alpha, .. } => *alpha *= k,
            PaintCmd::Rrect(shape) => {
                if let Some(c) = shape.fill.as_mut() {
                    c.a *= k;
                }
                if let Some(s) = shape.stroke.as_mut() {
                    s.color.a *= k;
                }
                if let Some(s) = shape.shadow.as_mut() {
                    s.color.a *= k;
                }
                if let Some(g) = shape.glow.as_mut() {
                    g.color.a *= k;
                }
            }
            PaintCmd::PushClip(_) | PaintCmd::PopClip => {}
        }
    }
}

/// Order-sensitive content hash of a paint list.
///
/// Renderers compare it against the previous frame's value to skip
/// re-tessellation and vertex re-upload when nothing changed;
/// [`Context::end_frame`](crate::context::Context::end_frame) uses it to
/// report [`FrameOutput::paint_changed`](crate::context::FrameOutput).
/// Every field of every variant is destructured on purpose so that adding a
/// variant or field breaks this function instead of silently going unhashed.
pub fn paint_hash(cmds: &[PaintCmd]) -> u64 {
    let mut h = PaintHasher(ahash::AHasher::default());
    h.0.write_usize(cmds.len());
    for cmd in cmds {
        match cmd {
            PaintCmd::Rect { rect, color } => {
                h.tag(0);
                h.rect(*rect);
                h.color(*color);
            }
            PaintCmd::Rrect(shape) => {
                let RectShape {
                    rect,
                    rounding: Rounding { nw, ne, sw, se },
                    fill,
                    stroke,
                    shadow,
                    glow,
                    translucent,
                } = shape;
                h.tag(1);
                h.rect(*rect);
                h.tag(u8::from(*translucent));
                for r in [nw, ne, sw, se] {
                    h.f32(*r);
                }
                match fill {
                    Some(c) => {
                        h.tag(1);
                        h.color(*c);
                    }
                    None => h.tag(0),
                }
                match stroke {
                    Some(Stroke { width, color }) => {
                        h.tag(1);
                        h.f32(*width);
                        h.color(*color);
                    }
                    None => h.tag(0),
                }
                match shadow {
                    Some(Shadow { spread, color }) => {
                        h.tag(1);
                        h.f32(*spread);
                        h.color(*color);
                    }
                    None => h.tag(0),
                }
                match glow {
                    Some(Glow { size, color }) => {
                        h.tag(1);
                        h.f32(*size);
                        h.color(*color);
                    }
                    None => h.tag(0),
                }
            }
            PaintCmd::Line {
                from,
                to,
                width,
                color,
            } => {
                h.tag(2);
                h.pos(*from);
                h.pos(*to);
                h.f32(*width);
                h.color(*color);
            }
            PaintCmd::GradientQuad { rect, colors } => {
                h.tag(3);
                h.rect(*rect);
                for c in colors {
                    h.color(*c);
                }
            }
            PaintCmd::Path {
                points,
                closed,
                width,
                color,
            } => {
                h.tag(12);
                h.0.write_usize(points.len());
                for p in points {
                    h.pos(*p);
                }
                h.tag(if *closed { 1 } else { 0 });
                h.f32(*width);
                h.color(*color);
            }
            PaintCmd::ConvexPolygon { points, color } => {
                h.tag(4);
                h.0.write_usize(points.len());
                for p in points {
                    h.pos(*p);
                }
                h.color(*color);
            }
            PaintCmd::Glyph {
                rect,
                uv_min,
                uv_max,
                color,
            } => {
                h.tag(5);
                h.rect(*rect);
                h.pos(*uv_min);
                h.pos(*uv_max);
                h.color(*color);
            }
            PaintCmd::Image {
                rect,
                uv_min,
                uv_max,
                tint,
                texture,
            } => {
                h.tag(6);
                h.rect(*rect);
                h.pos(*uv_min);
                h.pos(*uv_max);
                h.color(*tint);
                h.0.write_u64(texture.0);
            }
            PaintCmd::ColorGlyph {
                rect,
                uv_min,
                uv_max,
                alpha,
            } => {
                h.tag(7);
                h.rect(*rect);
                h.pos(*uv_min);
                h.pos(*uv_max);
                h.f32(*alpha);
            }
            PaintCmd::Mesh { vertices, indices } => {
                h.tag(8);
                h.0.write_usize(vertices.len());
                for (p, c) in vertices {
                    h.pos(*p);
                    h.color(*c);
                }
                h.0.write_usize(indices.len());
                for i in indices {
                    h.0.write_u32(*i);
                }
            }
            PaintCmd::PushClip(rect) => {
                h.tag(9);
                h.rect(*rect);
            }
            PaintCmd::PopClip => h.tag(10),
        }
    }
    h.0.finish()
}

struct PaintHasher(ahash::AHasher);

impl PaintHasher {
    fn tag(&mut self, t: u8) {
        self.0.write_u8(t);
    }
    fn f32(&mut self, v: f32) {
        self.0.write_u32(v.to_bits());
    }
    fn pos(&mut self, p: Pos2) {
        self.f32(p.x);
        self.f32(p.y);
    }
    fn rect(&mut self, r: Rect) {
        self.pos(r.min);
        self.pos(r.max);
    }
    fn color(&mut self, c: Color) {
        self.f32(c.r);
        self.f32(c.g);
        self.f32(c.b);
        self.f32(c.a);
    }
}

/// Fully-parameterised rounded rectangle. Fields are optional and combined
/// in a fixed order during tessellation: shadow, glow, fill, stroke.
#[derive(Clone, Debug)]
pub struct RectShape {
    pub rect: Rect,
    pub rounding: Rounding,
    pub fill: Option<Color>,
    pub stroke: Option<Stroke>,
    pub shadow: Option<Shadow>,
    pub glow: Option<Glow>,
    /// Treat `fill`'s alpha as real opacity instead of glass tint strength.
    ///
    /// The default (`false`) is the design system's surface fill: it mixes the
    /// *blurred* backdrop toward `fill.rgb` by `fill.a` and always emits a
    /// fully opaque interior — correct for panels and popovers, which are
    /// meant to obscure. Set this when the shape must genuinely reveal the
    /// live content under it (a selection marquee, a tint band, a drag ghost),
    /// where "8% alpha" has to mean 8% alpha.
    pub translucent: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Stroke {
    pub width: f32,
    pub color: Color,
}

#[derive(Clone, Copy, Debug)]
pub struct Shadow {
    /// Soft falloff radius in pixels.
    pub spread: f32,
    pub color: Color,
}

#[derive(Clone, Copy, Debug)]
pub struct Glow {
    /// Falloff radius in pixels.
    pub size: f32,
    pub color: Color,
}

impl RectShape {
    pub fn fill(rect: Rect, rounding: impl Into<Rounding>, color: Color) -> Self {
        Self {
            rect,
            rounding: rounding.into(),
            fill: Some(color),
            stroke: None,
            shadow: None,
            glow: None,
            translucent: false,
        }
    }

    /// A fill whose alpha is real opacity — see [`RectShape::translucent`].
    pub fn fill_translucent(rect: Rect, rounding: impl Into<Rounding>, color: Color) -> Self {
        Self {
            translucent: true,
            ..Self::fill(rect, rounding, color)
        }
    }

    pub fn with_stroke(mut self, width: f32, color: Color) -> Self {
        self.stroke = Some(Stroke { width, color });
        self
    }

    pub fn with_shadow(mut self, spread: f32, color: Color) -> Self {
        self.shadow = Some(Shadow { spread, color });
        self
    }

    pub fn with_glow(mut self, size: f32, color: Color) -> Self {
        self.glow = Some(Glow { size, color });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1))
    }

    #[test]
    fn surfaces_that_touch_in_points_touch_in_pixels() {
        for k in [0.85, 1.15, 1.25, 1.5, 1.75, 2.0] {
            for edge in 0..40 {
                let y = edge as f32;
                let color = Color::WHITE;
                let mut cmds = [
                    PaintCmd::Rect {
                        rect: rect(0.0, 0.0, 10.0, y),
                        color,
                    },
                    PaintCmd::PushClip(rect(0.0, y, 10.0, 50.0)),
                ];
                scale_to_pixels(&mut cmds, k);
                let [
                    PaintCmd::Rect { rect: above, .. },
                    PaintCmd::PushClip(below),
                ] = &cmds
                else {
                    unreachable!()
                };
                assert_eq!(above.max.y, below.min.y, "{y} points at {k}");
                assert_eq!(above.max.y.fract(), 0.0, "{y} points at {k}");
            }
        }
    }

    #[test]
    fn a_hairline_stays_a_whole_pixel_wide() {
        for (k, width) in [(0.75, 1.0), (1.25, 1.0), (1.5, 2.0), (2.0, 2.0)] {
            let mut cmds = [PaintCmd::Rrect(
                RectShape::fill(rect(0.0, 0.0, 9.0, 9.0), 3.0, Color::WHITE)
                    .with_stroke(1.0, Color::WHITE),
            )];
            scale_to_pixels(&mut cmds, k);
            let [PaintCmd::Rrect(shape)] = &cmds else {
                unreachable!()
            };
            assert_eq!(shape.stroke.map(|s| s.width), Some(width), "at {k}");
            assert_eq!(shape.rounding, Rounding::same(3.0 * k));
        }
    }

    #[test]
    fn a_filled_hairline_keeps_a_pixel_at_small_scales() {
        for k in [0.75, 0.85] {
            for edge in 0..400 {
                let y = edge as f32 * 0.1;
                let mut cmds = [
                    PaintCmd::Rect {
                        rect: rect(0.0, y, 10.0, y + 1.0),
                        color: Color::WHITE,
                    },
                    PaintCmd::Rrect(RectShape::fill(
                        rect(y, 0.0, y + 1.0, 10.0),
                        0.0,
                        Color::WHITE,
                    )),
                ];
                scale_to_pixels(&mut cmds, k);
                let [PaintCmd::Rect { rect: row, .. }, PaintCmd::Rrect(column)] = &cmds else {
                    unreachable!()
                };
                assert_eq!(row.height(), 1.0, "{y} points at {k}");
                assert_eq!(column.rect.width(), 1.0, "{y} points at {k}");
            }
        }
    }

    #[test]
    fn an_empty_rect_stays_empty() {
        let mut cmds = [PaintCmd::PushClip(rect(3.0, 3.0, 3.0, 3.0))];
        scale_to_pixels(&mut cmds, 0.85);
        let [PaintCmd::PushClip(after)] = &cmds else {
            unreachable!()
        };
        assert_eq!(after.size(), crate::math::Vec2::ZERO);
    }

    #[test]
    fn a_scale_of_one_changes_nothing() {
        let before = rect(0.3, 1.7, 9.4, 9.9);
        let mut cmds = [PaintCmd::PushClip(before)];
        scale_to_pixels(&mut cmds, 1.0);
        assert!(matches!(cmds, [PaintCmd::PushClip(after)] if after == before));
    }
}
