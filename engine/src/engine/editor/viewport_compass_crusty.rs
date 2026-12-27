//! The X/Y/Z compass in the corner of the viewport: which way the world's
//! axes point, and a click to look along one of them.

use crusty_gui::context::Ui;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::show_tooltip_for;
use glam::Vec3;

use super::theme::Palette;
use super::viewport::EditorCamera;

pub const RADIUS: f32 = 48.0;
const ARM: f32 = 32.0;
const BALL: f32 = 10.0;
const LETTER: f32 = 12.0;

/// One end of an axis.
struct End {
    axis: Vec3,
    letter: &'static str,
    /// Its name in the UI tree.
    name: &'static str,
    side: &'static str,
}

impl End {
    fn color(&self) -> Color {
        let axes = Palette::invariant_axis();
        match self.axis.abs() {
            a if a.x > 0.5 => axes.x,
            a if a.y > 0.5 => axes.y,
            _ => axes.z,
        }
    }
}

const ENDS: [End; 6] = {
    const fn end(axis: Vec3, letter: &'static str, name: &'static str, side: &'static str) -> End {
        End {
            axis,
            letter,
            name,
            side,
        }
    }
    [
        end(Vec3::X, "X", "x", "front (+X)"),
        end(Vec3::Y, "Y", "y", "right (+Y)"),
        end(Vec3::Z, "Z", "z", "top (+Z)"),
        end(Vec3::NEG_X, "", "-x", "back (-X)"),
        end(Vec3::NEG_Y, "", "-y", "left (-Y)"),
        end(Vec3::NEG_Z, "", "-z", "bottom (-Z)"),
    ]
};

/// Where a world direction points on screen, and how far away from the viewer
/// its end is, both for a direction of length 1.
fn on_screen(camera: &EditorCamera, direction: Vec3) -> (Vec2, f32) {
    let (forward, right) = (camera.forward(), camera.right());
    let up = forward.cross(right);
    let flat = Vec2::new(direction.dot(right), -direction.dot(up));
    (flat, direction.dot(forward))
}

/// Draw the compass around `center`. Returns the side to look from when one
/// was clicked; `enabled` says whether the user may turn the camera. If not, it
/// only tells directions, without the ends that are there to be clicked.
pub fn compass(ui: &mut Ui, center: Pos2, camera: &EditorCamera, enabled: bool) -> Option<Vec3> {
    let mut picked = None;
    ui.named("compass", |ui| {
        let style = ui.style();
        ui.painter()
            .circle_filled(center, RADIUS, style.palette.window);
        let edge = style.metrics.border;
        ui.painter()
            .circle_stroke(center, RADIUS, edge, style.palette.stroke);

        let mut ends = ENDS.map(|end| {
            let (flat, away) = on_screen(camera, end.axis);
            let at = Pos2::new(center.x + flat.x * ARM, center.y + flat.y * ARM);
            (end, at, away)
        });
        ends.sort_by(|a, b| b.2.total_cmp(&a.2));
        // The arms first, so that none of them crosses a letter.
        for (end, at, _) in ends.iter().filter(|(end, ..)| !end.letter.is_empty()) {
            ui.painter().line_segment(center, *at, 2.0, end.color());
        }
        for (i, (end, at, _)) in ends.iter().enumerate() {
            if end.letter.is_empty() && !enabled {
                continue;
            }
            // Nothing to click where a nearer end is in the way.
            let covered = ends[i + 1..].iter().any(|(_, nearer, _)| {
                let gap = *nearer - *at;
                gap.x.hypot(gap.y) < BALL
            });
            // From where the camera already is, go to the other side.
            let there = camera.forward().dot(end.axis) < -0.999;
            let to = if there { -end.axis } else { end.axis };
            if show_end(ui, end, *at, to, enabled && !covered) {
                picked = Some(to);
            }
        }
    });
    picked
}

/// The end of an axis, a click on which goes to the side `to`. Returns whether
/// it was clicked.
fn show_end(ui: &mut Ui, end: &End, at: Pos2, to: Vec3, enabled: bool) -> bool {
    let color = end.color();
    let rect = Rect::from_center_size(at, Vec2::new(BALL * 2.0, BALL * 2.0));
    let side = ENDS.iter().find(|end| end.axis == to).map(|end| end.side);
    let tooltip = format!("Look from the {}", side.unwrap_or_default());
    let resp = enabled.then(|| {
        let id = ui.alloc_id(end.name);
        ui.name_next(end.name);
        let resp = ui.interact(id, rect);
        ui.record(id, WidgetKind::Button, &tooltip, rect);
        resp
    });
    let hovered = resp.as_ref().is_some_and(|r| r.hovered);

    let ink = ui.style().palette.window;
    let bright = ui.style().palette.text;
    let mut painter = ui.painter();
    if end.letter.is_empty() {
        let fill = if hovered {
            bright
        } else {
            mix(ink, color, 0.35)
        };
        painter.circle_filled(at, BALL * 0.7, fill);
        painter.circle_stroke(at, BALL * 0.7, 1.0, color);
    } else {
        painter.circle_filled(at, BALL, if hovered { bright } else { color });
        let width = painter.measure_text(end.letter, LETTER, None).x;
        let pos = Pos2::new(at.x - width * 0.5, at.y - LETTER * 0.625);
        painter.text(pos, end.letter, LETTER, ink, None);
    }
    if hovered {
        show_tooltip_for(ui, rect, &tooltip);
    }
    resp.is_some_and(|r| r.clicked)
}

fn mix(from: Color, to: Color, amount: f32) -> Color {
    let channel = |from: f32, to: f32| from + (to - from) * amount;
    Color::rgba(
        channel(from.r, to.r),
        channel(from.g, to.g),
        channel(from.b, to.b),
        1.0,
    )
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
