//! Where every 3D preview stands: one background and one floor, with one switch for all of
//! them.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::PaintCmd;
use crusty_gui::response::Response;
use crusty_gui::widgets::{Button, Popup};
use glam::{Mat4, Vec3};
use std::sync::atomic::{AtomicBool, Ordering};

use super::mesh_editor::MeshPreviewState;

/// Behind the previews, whose targets are clear where there is nothing. Dark, so that a dark
/// material and one that gives light both stand out from it.
pub const PREVIEW_BG: Color = Color::rgb(0.025, 0.026, 0.031);
/// Squares from the middle to where the floor has faded away.
const REACH: i32 = 6;

/// One for all previews, in all windows.
static HAS_FLOOR: AtomicBool = AtomicBool::new(true);

/// Of [`view_menu`].
pub(super) const VIEW_W: f32 = 56.0;

/// One key at the right of each 3D preview, with the same shortcut. `blocked`: why it cannot now.
pub(super) fn frame_button(ui: &mut Ui, bar: Rect, name: &str, blocked: Option<&str>) -> Response {
    let frame = Button::new("Frame")
        .tooltip("Frame (F)")
        .blocked(blocked)
        .takes_focus(false)
        .tab_stop();
    let size = frame.desired_size(ui);
    let at = Pos2::new(
        bar.max.x - ui.style().spacing.padding - size.x,
        bar.center().y - size.y * 0.5,
    );
    ui.name_next(name);
    frame.at(Rect::from_min_size(at, size)).show(ui)
}

/// The View button in the bar of a preview, from `at` on. Its menu has what `body` adds and
/// at the end the switch of the floor.
pub(super) fn view_menu(ui: &mut Ui, id: Id, at: Pos2, tip: &str, body: impl FnOnce(&mut Ui)) {
    let size = Vec2::new(VIEW_W, ui.style().metrics.control_height);
    ui.name_next("view menu");
    let button = Button::new("View")
        .caret()
        .open(Popup::is_open(ui, id))
        .tooltip(tip)
        .takes_focus(false)
        .at(Rect::from_min_size(at, size))
        .show(ui);
    if button.clicked {
        Popup::toggle(ui, id);
    }
    Popup::new(id, button.rect, 160.0)
        .opener(button.id)
        .show(ui, |ui| {
            body(ui);
            floor_switch(ui);
        });
}

/// The switch of the floor in the bar of a preview that has nothing else to choose: a menu of
/// one row would be one click more. Its right edge is at `end`; `None` if it would begin
/// before `start`.
pub(super) fn floor_button(ui: &mut Ui, bar: Rect, start: f32, end: f32) -> Option<Rect> {
    let is_on = has_floor();
    let button = Button::new("Floor")
        .toggled(is_on)
        .tooltip("Show the floor in all previews")
        .takes_focus(false)
        .tab_stop();
    let size = button.desired_size(ui);
    let at = Pos2::new(end - size.x, bar.center().y - size.y * 0.5);
    if at.x < start {
        return None;
    }
    let rect = Rect::from_min_size(at, size);
    ui.name_next("floor");
    if button.at(rect).show(ui).clicked {
        HAS_FLOOR.store(!is_on, Ordering::Relaxed);
    }
    Some(rect)
}

fn has_floor() -> bool {
    HAS_FLOOR.load(Ordering::Relaxed)
}

/// The line for the menu of a preview that has one of its own.
pub(super) fn floor_switch(ui: &mut Ui) {
    let mut is_on = has_floor();
    if ui.menu_check("Floor", None, &mut is_on) {
        HAS_FLOOR.store(is_on, Ordering::Relaxed);
    }
}

/// How high the floor of a mesh is and how wide its squares are: a tenth, one or ten metres,
/// so that a cup and a house both stand on some of them.
fn floor_of(preview: &MeshPreviewState) -> (f32, f32) {
    let (size, height) = match &preview.bind {
        // Its origin can be anywhere, and it stands on its lowest point.
        Some(bind) => (bind.size, preview.mesh_center.z - bind.size.z * 0.5),
        // A character that moves, over its own ground, or a shape with a material.
        None => (Vec3::splat(2.0 * preview.mesh_radius), preview.floor),
    };
    (height, square(size.max_element()))
}

fn square(size: f32) -> f32 {
    10.0_f32.powf(size.max(1e-3).log10().floor())
}

/// Paints the background and the floor. The picture of the preview goes over it, so no line
/// is ever in front of the mesh. `joints` are those of the character, for the shadow at its
/// feet.
pub(super) fn stage(ui: &mut Ui, view: Rect, preview: Option<&MeshPreviewState>, joints: &[Mat4]) {
    ui.painter().rect_filled(view, 0.0, PREVIEW_BG);
    let Some(preview) = preview.filter(|_| has_floor() && view.height() > 0.0) else {
        return;
    };
    let (height, square) = floor_of(preview);
    // From below it would be a ceiling.
    if preview.camera_position().z <= height {
        return;
    }
    let project = preview.compute_view_projection(view.width() / view.height());
    let screen = |point| {
        let p = project.project_point3(point);
        (0.0..1.0)
            .contains(&p.z)
            .then(|| view.center() + Vec2::new(p.x * view.width(), p.y * view.height()) * 0.5)
    };
    let tint = ui.style().palette.text_secondary;
    ui.ctx_mut().paint.push(PaintCmd::PushClip(view));
    let mut painter = ui.painter();
    for x in -REACH..=REACH {
        for y in -REACH..=REACH {
            let at = Vec3::new(x as f32, y as f32, 0.0);
            let place = |at: Vec3| screen(at * square + Vec3::Z * height);
            let Some(a) = place(at) else { continue };
            for step in [Vec3::X, Vec3::Y] {
                let fade = (1.0 - (at + step * 0.5).length() / REACH as f32).max(0.0);
                if let Some(b) = place(at + step).filter(|_| fade > 0.0) {
                    painter.line_segment(a, b, 1.0, tint.with_alpha(0.16 * fade));
                }
            }
        }
    }
    // A soft contact patch follows the low joints and fades when they lift.
    let mut center = Vec3::ZERO;
    let mut weight = 0.0;
    for joint in joints {
        let p = joint.w_axis.truncate();
        let contact = (1.0 - p.z.abs() / 0.2).max(0.0);
        center += p * contact;
        weight += contact;
    }
    if weight > 0.0 {
        center /= weight;
        center.z = 0.0;
        for ring in 1..=12 {
            let radius = ring as f32 * 0.045;
            let points = (0..32)
                .map(|i| {
                    let (s, c) = (std::f32::consts::TAU * i as f32 / 32.0).sin_cos();
                    screen(center + Vec3::new(c, s, 0.0) * radius)
                })
                .collect::<Option<Vec<_>>>();
            if let Some(points) = points {
                painter
                    .convex_polygon_filled(points, Color::BLACK.with_alpha(0.06 * weight.min(1.0)));
            }
        }
    }
    ui.ctx_mut().paint.push(PaintCmd::PopClip);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_floor_has_squares_for_what_stands_on_it() {
        for (size, side) in [(0.3, 0.1), (1.8, 1.0), (9.0, 1.0), (40.0, 10.0)] {
            assert!((square(size) - side).abs() < 1e-4, "{size}");
            assert!(square(size) * REACH as f32 > size * 0.5, "{size}");
        }
    }
}
