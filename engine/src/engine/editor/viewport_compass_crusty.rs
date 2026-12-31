//! The X/Y/Z compass in the corner of the viewport: which way the world's
//! axes point, and a click to look along one of them.

use crusty_gui::context::Ui;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::show_tooltip_for;
use glam::Vec3;

use super::theme::Palette;
use super::viewport::EditorCamera;

/// From its centre to the far edge of what a click on an end can hit.
pub const RADIUS: f32 = ARM + HIT * 0.5;
const ARM: f32 = 30.0;
const BALL: f32 = 9.0;
const LETTER: f32 = 12.0;
/// What a click on an end has to hit, which is more than the ball.
const HIT: f32 = 24.0;
/// The least between the middles of two ends: their balls do not touch, and
/// each has its whole target.
const APART: f32 = HIT;
/// The ring at the other end of an axis, where it points away from: its radius.
const RING: f32 = 5.5;
/// How much of the colour of its axis is in that ring.
const BACK_ALPHA: f32 = 0.35;
/// How far from the centre that ring is: nearer than the ball of the axis.
const BACK_ARM: f32 = 24.0;
/// The least between a ring and the ball of an end: nearer, it is left out.
const RING_GAP: f32 = 4.0;
/// What a click on a ring has to hit.
const BACK_HIT: f32 = 20.0;
/// The least between the middles of two rings: each has its whole target.
const RINGS_APART: f32 = BACK_HIT;
/// The letters of a ring under the pointer, which is as big as a ball then.
const BACK_LETTER: f32 = 10.5;

struct Axis {
    direction: Vec3,
    letter: &'static str,
    /// Its name in the UI tree.
    name: &'static str,
    /// The side the axis points to, and the opposite one.
    sides: [&'static str; 2],
}

impl Axis {
    #[cfg(test)]
    fn clone_for_test(&self) -> Self {
        Self {
            direction: self.direction,
            letter: self.letter,
            name: self.name,
            sides: self.sides,
        }
    }

    fn color(&self) -> Color {
        let axes = Palette::invariant_axis();
        match self.direction {
            d if d.x > 0.5 => axes.x,
            d if d.y > 0.5 => axes.y,
            _ => axes.z,
        }
    }
}

const AXES: [Axis; 3] = [
    Axis {
        direction: Vec3::X,
        letter: "X",
        name: "x",
        sides: ["front (+X)", "back (-X)"],
    },
    Axis {
        direction: Vec3::Y,
        letter: "Y",
        name: "y",
        sides: ["right (+Y)", "left (-Y)"],
    },
    Axis {
        direction: Vec3::Z,
        letter: "Z",
        name: "z",
        sides: ["top (+Z)", "bottom (-Z)"],
    },
];

/// Where a world direction points on screen, and how far away from the viewer
/// its end is, both for a direction of length 1.
fn on_screen(camera: &EditorCamera, direction: Vec3) -> (Vec2, f32) {
    let (forward, right) = (camera.direction, camera.right());
    let up = forward.cross(right);
    let flat = Vec2::new(direction.dot(right), -direction.dot(up));
    (flat, direction.dot(forward))
}

/// The axes with the places of their ends, the farthest from the viewer first.
fn ends(center: Pos2, camera: &EditorCamera) -> [(Axis, Pos2); 3] {
    let mut ends = AXES.map(|axis| {
        let (flat, away) = on_screen(camera, axis.direction);
        let at = Pos2::new(center.x + flat.x * ARM, center.y + flat.y * ARM);
        (axis, at, away)
    });
    ends.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut places = ends.each_ref().map(|(_, at, _)| *at);
    keep_apart(&mut places, APART);
    let mut places = places.into_iter();
    ends.map(|(axis, at, _)| (axis, places.next().unwrap_or(at)))
}

/// Push ends that would lie on each other apart, each by the same, until
/// their middles are `apart`: a letter under a ball cannot be read, nor clicked.
fn keep_apart(ends: &mut [Pos2; 3], apart: f32) {
    // Each push can bring one of the two near the third, so more than once.
    for _ in 0..8 {
        for (a, b) in [(0, 1), (0, 2), (1, 2)] {
            let gap = ends[b] - ends[a];
            let far = gap.x.hypot(gap.y);
            if far >= apart {
                continue;
            }
            // Two at one place go apart sideways.
            let along = match far > 0.01 {
                true => Vec2::new(gap.x / far, gap.y / far),
                false => Vec2::new(1.0, 0.0),
            };
            let push = (apart - far) * 0.5;
            ends[a] = ends[a] - along * push;
            ends[b] += along * push;
        }
    }
}

/// What a click on the end at `at` has to hit.
fn end_rect(at: Pos2) -> Rect {
    Rect::from_center_size(at, Vec2::splat(HIT))
}

/// Which of `ends` the pointer at `at` is on: the nearest of those it can hit.
fn end_at(ends: &[(Axis, Pos2); 3], at: Pos2) -> Option<usize> {
    let far = |end: Pos2| {
        let gap = end - at;
        gap.x.hypot(gap.y)
    };
    let hit = (0..ends.len()).filter(|i| end_rect(ends[*i].1).contains(at));
    hit.min_by(|a, b| far(ends[*a].1).total_cmp(&far(ends[*b].1)))
}

/// Whether the pointer at `at` is on an end. Between them is the scene.
pub fn covers(center: Pos2, camera: &EditorCamera, at: Pos2) -> bool {
    // Also where a ring is left out: a click so near an end is not for the scene.
    let on_ring = |ring: Pos2| Rect::from_center_size(ring, Vec2::splat(BACK_HIT)).contains(at);
    let rings = back_ends(center, camera);
    end_at(&ends(center, camera), at).is_some() || rings.into_iter().any(on_ring)
}

/// Where the rings of [`AXES`] are, in their order: each at the side that its
/// axis points away from, and no two on each other.
fn back_ends(center: Pos2, camera: &EditorCamera) -> [Pos2; 3] {
    let mut rings = AXES.each_ref().map(|axis| {
        let (flat, _) = on_screen(camera, -axis.direction);
        Pos2::new(center.x + flat.x * BACK_ARM, center.y + flat.y * BACK_ARM)
    });
    keep_apart(&mut rings, RINGS_APART);
    rings
}

/// Draw the compass around `center`. Returns the side to look from when an
/// axis was clicked.
pub fn compass(ui: &mut Ui, center: Pos2, camera: &EditorCamera) -> Option<Vec3> {
    let mut picked = None;
    ui.named("compass", |ui| {
        let ends = ends(center, camera);
        // The arms first, so that none of them crosses a letter.
        for (axis, at) in &ends {
            ui.painter().line_segment(center, *at, 2.0, axis.color());
        }
        // Where their targets meet, the nearest end has the pointer.
        let pointed = ui.ctx().input.pointer_pos;
        let pointed = pointed.and_then(|at| end_at(&ends, at));
        // The other sides, below the ends: an end that lies on one wins.
        for (axis, at) in AXES.iter().zip(back_ends(center, camera)) {
            let far = |end: &Pos2| (end.x - at.x).hypot(end.y - at.y);
            let free = ends
                .iter()
                .all(|(_, end)| far(end) >= BALL + RING + RING_GAP);
            if free && show_back_end(ui, axis, at, pointed.is_none()) {
                picked = Some(-axis.direction);
            }
        }
        for (i, (axis, at)) in ends.iter().enumerate() {
            // From where the camera already is, go to the other side.
            let there = camera.is_looking_from(axis.direction);
            let side = axis.sides[usize::from(there)];
            let takes_pointer = pointed.is_none_or(|pointed| pointed == i);
            if show_end(ui, axis, *at, side, takes_pointer) {
                picked = Some(if there {
                    -axis.direction
                } else {
                    axis.direction
                });
            }
        }
    });
    picked
}

/// The end of an axis, a click on which goes to `side`. Returns whether it was
/// clicked. Without `takes_pointer` the pointer is on another end.
fn show_end(ui: &mut Ui, axis: &Axis, at: Pos2, side: &str, takes_pointer: bool) -> bool {
    let rect = end_rect(at);
    let tooltip = format!("Look from the {side}");
    let id = ui.alloc_id(axis.name);
    ui.name_next(axis.name);
    let resp = takes_pointer.then(|| ui.interact(id, rect));
    ui.record(id, WidgetKind::Button, &tooltip, rect);
    let hovered = resp.as_ref().is_some_and(|r| r.hovered);

    let palette = ui.style().palette;
    let fill = if hovered { palette.text } else { axis.color() };
    let mut painter = ui.painter();
    painter.circle_filled(at, BALL, fill);
    let medium = FontFamily::Medium;
    let size = painter.measure_text_family(axis.letter, LETTER, None, medium);
    let pos = Pos2::new(at.x - size.x * 0.5, at.y - size.y * 0.5);
    painter.text_family(pos, axis.letter, LETTER, palette.window, None, medium);
    if hovered {
        show_tooltip_for(ui, rect, &tooltip);
    }
    resp.is_some_and(|r| r.clicked)
}

/// The ring at the other side of `axis`: a click looks from there. Returns
/// whether it was clicked. Without `takes_pointer` the pointer is on an end.
fn show_back_end(ui: &mut Ui, axis: &Axis, at: Pos2, takes_pointer: bool) -> bool {
    let rect = Rect::from_center_size(at, Vec2::splat(BACK_HIT));
    let tooltip = format!("Look from the {}", axis.sides[1]);
    let name = format!("-{}", axis.name);
    let id = ui.alloc_id(&name);
    ui.name_next(&name);
    let resp = takes_pointer.then(|| ui.interact(id, rect));
    ui.record(id, WidgetKind::Button, &tooltip, rect);
    let hovered = resp.as_ref().is_some_and(|r| r.hovered);

    let palette = ui.style().palette;
    let mut painter = ui.painter();
    if hovered {
        // As big as the ball of an end, and with its name: which side it is.
        painter.circle_filled(at, BALL, palette.text);
        let (letters, medium) = (format!("-{}", axis.letter), FontFamily::Medium);
        let size = painter.measure_text_family(&letters, BACK_LETTER, None, medium);
        let pos = Pos2::new(at.x - size.x * 0.5, at.y - size.y * 0.5);
        painter.text_family(pos, &letters, BACK_LETTER, palette.window, None, medium);
        show_tooltip_for(ui, rect, &tooltip);
    } else {
        painter.circle_filled(at, RING, axis.color().with_alpha(BACK_ALPHA));
        painter.circle_stroke(at, RING, 1.5, axis.color());
    }
    resp.is_some_and(|r| r.clicked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_axes_point_where_the_picture_shows_them() {
        // Behind the origin and above it, looking along +X.
        let camera = EditorCamera::new(800.0, 600.0);
        let (x, x_away) = on_screen(&camera, Vec3::X);
        let (y, _) = on_screen(&camera, Vec3::Y);
        let (z, _) = on_screen(&camera, Vec3::Z);
        assert!(x_away > 0.8, "X goes away from the viewer");
        assert!(x.x.abs() < 1e-5);
        assert!(y.x > 0.99, "Y is to the right");
        assert!(z.y < -0.8, "Z is up, where y is down on screen");
    }

    /// However the camera looks at the axes, no ball lies on another.
    #[test]
    fn the_ends_do_not_touch() {
        let center = Pos2::new(100.0, 100.0);
        for turn in 0..72 {
            for tilt in -17..=17 {
                let (yaw, pitch) = (
                    (turn as f32 * 5.0).to_radians(),
                    (tilt as f32 * 5.0).to_radians(),
                );
                let forward = Vec3::new(
                    yaw.cos() * pitch.cos(),
                    yaw.sin() * pitch.cos(),
                    pitch.sin(),
                );
                let right = Vec3::new(-yaw.sin(), yaw.cos(), 0.0);
                let up = forward.cross(right);
                let mut ends = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| {
                    Pos2::new(
                        center.x + axis.dot(right) * ARM,
                        center.y - axis.dot(up) * ARM,
                    )
                });
                keep_apart(&mut ends, APART);
                for (a, b) in [(0, 1), (0, 2), (1, 2)] {
                    let gap = ends[b] - ends[a];
                    let far = gap.x.hypot(gap.y);
                    assert!(far > APART - 1.0, "{far} at {turn} {tilt}");
                    let from_center = ends[a] - center;
                    assert!(from_center.x.hypot(from_center.y) < ARM + BALL);
                }
            }
        }
    }

    /// However the camera looks at the axes, no ring lies on another.
    #[test]
    fn the_rings_do_not_touch() {
        let center = Pos2::new(100.0, 100.0);
        let mut camera = EditorCamera::new(800.0, 600.0);
        for turn in 0..72 {
            for tilt in -17..=17 {
                let (yaw, pitch) = (
                    (turn as f32 * 5.0).to_radians(),
                    (tilt as f32 * 5.0).to_radians(),
                );
                camera.direction = Vec3::new(
                    yaw.cos() * pitch.cos(),
                    yaw.sin() * pitch.cos(),
                    pitch.sin(),
                );
                let rings = back_ends(center, &camera);
                for (a, b) in [(0, 1), (0, 2), (1, 2)] {
                    let gap = rings[b] - rings[a];
                    let far = gap.x.hypot(gap.y);
                    assert!(far > RINGS_APART - 1.0, "{far} at {turn} {tilt}");
                }
            }
        }
    }

    #[test]
    fn the_nearest_end_has_the_pointer() {
        let end = |x: f32| (AXES[0].clone_for_test(), Pos2::new(x, 0.0));
        let ends = [end(0.0), end(20.0), end(100.0)];
        assert_eq!(end_at(&ends, Pos2::new(8.0, 0.0)), Some(0));
        assert_eq!(end_at(&ends, Pos2::new(11.0, 0.0)), Some(1));
        assert_eq!(end_at(&ends, Pos2::new(60.0, 0.0)), None);
    }
}
