//! The X/Y/Z compass in the corner of the viewport: which way the world's
//! axes point, and a click to look along one of them.

use crusty_gui::context::Ui;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::show_tooltip_for;
use glam::Vec3;

use super::theme::Palette;
use super::viewport::EditorCamera;

/// From its centre to the far edge of an end.
pub const RADIUS: f32 = ARM + BALL;
const ARM: f32 = 26.0;
const BALL: f32 = 7.0;
const LETTER: f32 = 10.0;

struct Axis {
    direction: Vec3,
    letter: &'static str,
    /// Its name in the UI tree.
    name: &'static str,
    /// The side the axis points to, and the opposite one.
    sides: [&'static str; 2],
}

impl Axis {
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
    let (forward, right) = (camera.forward(), camera.right());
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
    ends.map(|(axis, at, _)| (axis, at))
}

/// What a click on the end at `at` has to hit.
fn end_rect(at: Pos2) -> Rect {
    Rect::from_center_size(at, Vec2::splat(BALL * 2.0))
}

fn is_near(a: Pos2, b: Pos2) -> bool {
    let gap = a - b;
    gap.x.hypot(gap.y) < BALL
}

/// Whether the pointer at `at` is on an end. Between them is the scene.
pub fn covers(center: Pos2, camera: &EditorCamera, at: Pos2) -> bool {
    ends(center, camera)
        .iter()
        .any(|(_, end)| end_rect(*end).contains(at))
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
        for (i, (axis, at)) in ends.iter().enumerate() {
            // Nothing to click where a nearer end is in the way.
            let covered = ends[i + 1..]
                .iter()
                .any(|(_, nearer)| is_near(*nearer, *at));
            // From where the camera already is, go to the other side.
            let there = camera.is_looking_from(axis.direction);
            if show_end(ui, axis, *at, axis.sides[usize::from(there)], !covered) {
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
/// clicked.
fn show_end(ui: &mut Ui, axis: &Axis, at: Pos2, side: &str, enabled: bool) -> bool {
    let rect = end_rect(at);
    let tooltip = format!("Look from the {side}");
    let resp = enabled.then(|| {
        let id = ui.alloc_id(axis.name);
        ui.name_next(axis.name);
        let resp = ui.interact(id, rect);
        ui.record(id, WidgetKind::Button, &tooltip, rect);
        resp
    });
    let hovered = resp.as_ref().is_some_and(|r| r.hovered);

    let palette = ui.style().palette;
    let fill = if hovered { palette.text } else { axis.color() };
    let mut painter = ui.painter();
    painter.circle_filled(at, BALL, fill);
    let width = painter.measure_text(axis.letter, LETTER, None).x;
    let pos = Pos2::new(at.x - width * 0.5, at.y - LETTER * 0.625);
    painter.text(pos, axis.letter, LETTER, palette.window, None);
    if hovered {
        show_tooltip_for(ui, rect, &tooltip);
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
}
