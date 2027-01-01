//! The marks of what has no mesh: where a light, a camera, a sound or an empty entity is in the
//! picture of the editor, which of them is under the pointer, and the lines that show how far
//! the selected one reaches.

use std::collections::HashMap;
use std::f32::consts::TAU;

use glam::{Mat4, Vec2, Vec3, Vec4};
use hecs::{Entity, Or, Without, World};

use super::super::hierarchy_panel::HierarchyPanel;
use crate::engine::audio::AudioEmitter;
use crate::engine::camera::{world_to_screen, CameraView};
use crate::engine::ecs::components::{
    Camera, DirectionalLight, EditorLocked, MeshRenderer, ParticleEffect, PointLight, SpotLight,
    Transform,
};
use crate::engine::ecs::hierarchy::{
    get_world_transform, is_editor_visible, is_marked, parent_of, Children, NotInScene,
};
use crate::engine::ecs::sky::{sky, sun_path};
use crate::engine::ecs::SceneView;

/// Across what a click has to hit.
pub const MARK_HIT: f32 = 24.0;
/// Two that are closer to each other than this are laid side by side, `FAN` apart.
const TOO_CLOSE: f32 = 20.0;
const FAN: f32 = MARK_HIT;
/// Where there is room for one beside another, in steps of `FAN`: in a row first.
const BESIDE: [[f32; 2]; 12] = [
    [1.0, 0.0],
    [-1.0, 0.0],
    [0.0, 1.0],
    [0.0, -1.0],
    [1.0, 1.0],
    [-1.0, 1.0],
    [1.0, -1.0],
    [-1.0, -1.0],
    [2.0, 0.0],
    [-2.0, 0.0],
    [0.0, 2.0],
    [0.0, -2.0],
];
/// From the camera: a mark fades from the first distance to the second, where it is gone.
/// In a large world there would be one on each pixel of the horizon.
const FADE: [f32; 2] = [120.0, 240.0];
/// A ring whose plane is this close to the eye, in degrees, is nearly a line.
const EDGE_ON: f32 = 6.0;
/// Corners of a ring.
const RING: usize = 64;
/// How long the arrow of the sun is, as a share of how far away it is: always as long in the
/// picture.
const ARROW: f32 = 0.22;
/// How much of what a camera sees is drawn, at most.
const CAMERA_REACH: f32 = 3.0;
/// The picture of a game, which the editor has no window for.
const CAMERA_ASPECT: f32 = 16.0 / 9.0;

/// One entity without a mesh, in the picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub entity: Entity,
    /// Its middle, from (0, 0) at the top left of the picture to (1, 1).
    pub at: Vec2,
    /// The file stem of its icon.
    pub icon: &'static str,
    /// It has the line around what is selected.
    pub is_selected: bool,
    /// A click goes through it, as through a mesh that is locked.
    pub is_locked: bool,
    /// How much of it is left at its distance, up to 1.
    pub alpha: f32,
}

/// The marks in the picture of `camera`, the one in front last. `selected` is what has the line
/// of the selection. What is hidden has none, and what only stands in for the scene's own.
pub fn marks(world: &World, camera: &CameraView, selected: &HashMap<Entity, bool>) -> Vec<Mark> {
    let scene = SceneView::new(world);
    let mut found = Vec::new();
    // Exclude ordinary meshes by archetype. A mesh with a light (or sound, etc.) still
    // has a mark, as does a leaf with no mesh at all.
    type Lights<'a> = Or<&'a DirectionalLight, Or<&'a PointLight, &'a SpotLight>>;
    type Marked<'a> = Or<Or<&'a Camera, Lights<'a>>, Or<&'a AudioEmitter, &'a ParticleEffect>>;
    let mut all = world
        .query::<Or<Without<Option<&Children>, &MeshRenderer>, Marked>>()
        .with::<&Transform>()
        .without::<&NotInScene>();
    for (entity, kind) in all.iter() {
        let group = matches!(kind, Or::Left(Some(children)) if !children.is_empty());
        if group || !is_editor_visible(world, entity) {
            continue;
        }
        let place = get_world_transform(world, entity).w_axis.truncate();
        let Ok(at) = world_to_screen(camera, place, [0.0, 0.0, 1.0, 1.0]) else {
            continue;
        };
        let is_selected = selected.contains_key(&entity);
        let distance = place.distance(camera.position);
        let alpha = match is_selected {
            true => 1.0,
            false => 1.0 - ((distance - FADE[0]) / (FADE[1] - FADE[0])).clamp(0.0, 1.0),
        };
        if alpha <= 0.0 {
            continue;
        }
        let mark = Mark {
            entity,
            at: at.into(),
            icon: HierarchyPanel::entity_icon_stem(scene, entity),
            is_selected,
            is_locked: is_marked::<EditorLocked>(world, entity),
            alpha,
        };
        found.push((distance, mark));
    }
    // Two at one place keep their order from frame to frame.
    found.sort_by(|(far, a), (near, b)| {
        let by_distance = near.total_cmp(far);
        (a.is_selected.cmp(&b.is_selected))
            .then(by_distance)
            .then(a.entity.cmp(&b.entity))
    });
    found.into_iter().map(|(_, mark)| mark).collect()
}

/// Moves marks that would cover each other apart, in a picture of `size` points. What is selected
/// stays at its place, and who goes aside does not depend on which one is in front: they would
/// jump while the camera moves.
pub fn fan_out(marks: &mut [Mark], size: Vec2) {
    let mut order: Vec<usize> = (0..marks.len()).collect();
    order.sort_by_key(|&i| (!marks[i].is_selected, marks[i].entity));
    let mut cells = HashMap::<_, Vec<(usize, Vec2)>>::new();
    let cell = |at: Vec2| (at / TOO_CLOSE).floor().as_ivec2();
    for (rank, i) in order.into_iter().enumerate() {
        let own = marks[i].at * size;
        // Only these nine cells can contain a neighbour. Where several do, keep the
        // first in placement order, irrespective of how the cells are visited.
        let neighbour = |at: Vec2, need_first: bool| {
            let here = cell(at);
            let mut first = None;
            for y in here.y - 1..=here.y + 1 {
                for x in here.x - 1..=here.x + 1 {
                    let Some(nearby) = cells.get(&glam::IVec2::new(x, y)) else {
                        continue;
                    };
                    for &(other, point) in nearby {
                        if first.is_some_and(|(earlier, _)| earlier <= other) {
                            break;
                        }
                        if point.distance_squared(at) < TOO_CLOSE * TOO_CLOSE {
                            if !need_first {
                                return Some(point);
                            }
                            first = Some((other, point));
                            break;
                        }
                    }
                }
            }
            first.map(|(_, point)| point)
        };
        let beside = neighbour(own, true);
        let at = beside.and_then(|one| {
            let mut places = BESIDE.iter().map(|way| one + Vec2::from(*way) * FAN);
            places.find(|at| neighbour(*at, false).is_none())
        });
        // Where there are too many, the rest lie on each other.
        let at = at.unwrap_or(own);
        marks[i].at = at / size;
        if beside != Some(at) {
            cells.entry(cell(at)).or_default().push((rank, at));
        }
    }
}

/// What tells an entity from the others that have a mark: its name, and where two have the same
/// one the names of what they are under, as in the Hierarchy: "Left ▸ Bulb".
pub fn mark_names(scene: SceneView<'_>, marks: &[Mark]) -> Vec<String> {
    let name_of = |entity| scene.name_of(entity);
    let mut names: Vec<String> = marks.iter().map(|it| name_of(it.entity)).collect();
    let mut above: Vec<Entity> = marks.iter().map(|it| it.entity).collect();
    loop {
        let mut count: HashMap<&str, usize> = HashMap::new();
        for name in &names {
            *count.entry(name).or_default() += 1;
        }
        let is_twice: Vec<bool> = names.iter().map(|it| count[it.as_str()] > 1).collect();
        let mut has_changed = false;
        for (i, _) in is_twice.iter().enumerate().filter(|(_, &twice)| twice) {
            if let Some(parent) = parent_of(scene.world(), above[i]) {
                names[i] = format!("{} \u{25b8} {}", name_of(parent), names[i]);
                above[i] = parent;
                has_changed = true;
            }
        }
        if !has_changed {
            return names;
        }
    }
}

/// The mark under `at`, which is a place as [`Mark::at`], in a picture of `size` points. With
/// `locked`, one that is locked counts too.
pub fn mark_at(marks: &[Mark], at: Vec2, size: Vec2, locked: bool) -> Option<&Mark> {
    let hits = |mark: &&Mark| {
        let apart = ((mark.at - at) * size).abs();
        apart.max_element() <= MARK_HIT * 0.5 && (locked || !mark.is_locked)
    };
    // The one in front is drawn last.
    marks.iter().rev().find(hits)
}

/// A line of what something reaches.
pub struct Reach {
    pub line: Vec<Vec3>,
    /// It is a ring seen from its edge: a line through the picture that says little.
    pub is_faint: bool,
}

impl Reach {
    fn line(line: Vec<Vec3>) -> Self {
        Self {
            line,
            is_faint: false,
        }
    }

    /// A ring around `at`, in the plane of `a` and `b`, which are as long as its radius.
    fn ring(at: Vec3, a: Vec3, b: Vec3, eye: Vec3) -> Self {
        let up = a.cross(b).normalize_or_zero();
        let from_plane = (eye - at).normalize_or_zero().dot(up).abs();
        Self {
            line: ring(at, a, b),
            is_faint: from_plane < EDGE_ON.to_radians().sin(),
        }
    }
}

/// What a light, a camera or a sound reaches, as lines in the world. Nothing for any other
/// entity. `eye`: the camera of the picture.
pub fn reach_of(world: &World, entity: Entity, eye: Vec3) -> Vec<Reach> {
    let place = get_world_transform(world, entity);
    let at = place.w_axis.truncate();
    let mut lines = Vec::new();
    if let Ok(light) = world.get::<&PointLight>(entity) {
        lines.extend(ball(at, light.radius, eye));
    }
    if let Ok(light) = world.get::<&SpotLight>(entity) {
        lines.extend(cone(place, light.radius, light.outer_angle, eye));
    }
    if let Ok(light) = world.get::<&DirectionalLight>(entity) {
        // Where there is a sky, its hour turns the sun.
        let along = match sky(world) {
            Some(sky) => -sun_path(&sky).to_sun,
            None => light.direction,
        };
        if let Some(along) = along.try_normalize() {
            let arrow = arrow(at, along, at.distance(eye) * ARROW, eye);
            lines.extend(arrow.into_iter().map(Reach::line));
        }
    }
    if let Ok(camera) = world.get::<&Camera>(entity) {
        lines.extend(frustum(place, &camera).into_iter().map(Reach::line));
    }
    if let Ok(sound) = world.get::<&AudioEmitter>(entity) {
        if sound.spatial {
            lines.extend(ball(at, sound.max_distance, eye));
        }
    }
    lines.retain(|it| it.line.iter().all(|at| at.is_finite()));
    lines
}

/// The parts of a line of the world that are in the picture, each from point to point as
/// [`Mark::at`].
pub fn seen_parts(line: &[Vec3], camera: &CameraView) -> Vec<Vec<Vec2>> {
    let to_clip = camera.clip_from_relative();
    let clip: Vec<Vec4> = line
        .iter()
        .map(|at| to_clip * (*at - camera.position).extend(1.0))
        .collect();
    let in_picture = |at: Vec4| (Vec2::new(at.x, at.y) / at.w) * 0.5 + 0.5;
    let mut parts: Vec<Vec<Vec2>> = Vec::new();
    let mut goes_on = false;
    for pair in clip.windows(2) {
        let Some([from, to]) = cut(pair[0], pair[1]) else {
            goes_on = false;
            continue;
        };
        match parts.last_mut().filter(|_| goes_on && from == pair[0]) {
            Some(part) => part.push(in_picture(to)),
            None => parts.push(vec![in_picture(from), in_picture(to)]),
        }
        goes_on = to == pair[1];
    }
    parts
}

/// What of a line in clip space is in the picture and in front of the camera.
fn cut(from: Vec4, to: Vec4) -> Option<[Vec4; 2]> {
    /// In front of the camera, where a division by it is safe.
    const NEAR: f32 = 1e-3;
    let sides = |at: Vec4| {
        [
            at.w - NEAR,
            at.w + at.x,
            at.w - at.x,
            at.w + at.y,
            at.w - at.y,
        ]
    };
    let (mut begin, mut end) = (0.0_f32, 1.0_f32);
    for (a, b) in sides(from).into_iter().zip(sides(to)) {
        match (a >= 0.0, b >= 0.0) {
            (true, true) => {}
            (false, false) => return None,
            (false, true) => begin = begin.max(a / (a - b)),
            (true, false) => end = end.min(a / (a - b)),
        }
    }
    let at = |share: f32| match share {
        0.0 => from,
        1.0 => to,
        _ => from.lerp(to, share),
    };
    (begin < end).then(|| [at(begin), at(end)])
}

/// A ring around `at`, in the plane of `a` and `b`, which are as long as its radius.
fn ring(at: Vec3, a: Vec3, b: Vec3) -> Vec<Vec3> {
    let corner = |i: usize| {
        let (sin, cos) = ((i % RING) as f32 / RING as f32 * TAU).sin_cos();
        at + a * cos + b * sin
    };
    (0..=RING).map(corner).collect()
}

/// Three rings: across each axis of the world. Only the level one from inside, and no other that
/// is seen from its edge: it would go through the picture from the top to the bottom.
fn ball(at: Vec3, radius: f32, eye: Vec3) -> impl Iterator<Item = Reach> {
    let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| axis * radius);
    let is_inside = at.distance(eye) <= radius;
    let level = Reach::ring(at, x, y, eye);
    let upright = [(y, z), (z, x)].map(|(a, b)| Reach::ring(at, a, b, eye));
    let upright = upright.into_iter();
    let upright = upright.filter(move |ring| !is_inside && !ring.is_faint);
    std::iter::once(level).chain(upright)
}

/// The axes of an entity without its scale: ahead, to the right and up.
fn axes(place: Mat4) -> [Vec3; 3] {
    let axis = |of: Vec4, or: Vec3| of.truncate().normalize_or(or);
    [
        axis(place.x_axis, Vec3::X),
        axis(place.y_axis, Vec3::Y),
        axis(place.z_axis, Vec3::Z),
    ]
}

/// Along the X axis of `place`, `half_angle` degrees to each side, as the light is cut off.
fn cone(place: Mat4, reach: f32, half_angle: f32, eye: Vec3) -> Vec<Reach> {
    let [ahead, right, up] = axes(place);
    let at = place.w_axis.truncate();
    let (sin, cos) = half_angle.clamp(0.0, 90.0).to_radians().sin_cos();
    let middle = at + ahead * (reach * cos);
    let [right, up] = [right, up].map(|axis| axis * (reach * sin));
    let edges = [right, up, -right, -up].map(|side| vec![at, middle + side]);
    let mut lines = vec![Reach::ring(middle, right, up, eye)];
    lines.extend(edges.map(Reach::line));
    lines
}

/// Its head lies flat for an eye at `eye`.
fn arrow(at: Vec3, along: Vec3, length: f32, eye: Vec3) -> Vec<Vec<Vec3>> {
    let tip = at + along * length;
    let side = along
        .cross(tip - eye)
        .normalize_or(along.any_orthonormal_vector());
    let back = tip - along * (length * 0.2);
    let wide = side * (length * 0.1);
    vec![vec![at, tip], vec![back + wide, tip, back - wide]]
}

/// What the game sees through a camera, as far as [`CAMERA_REACH`]. It looks along X.
fn frustum(place: Mat4, camera: &Camera) -> Vec<Vec<Vec3>> {
    let [ahead, right, up] = axes(place);
    let at = place.w_axis.truncate();
    let reach = camera.far.min(CAMERA_REACH);
    let high = (camera.fov.clamp(1.0, 179.0).to_radians() * 0.5).tan() * reach;
    let (up, right) = (up * high, right * (high * CAMERA_ASPECT));
    let middle = at + ahead * reach;
    let corners = [up - right, up + right, right - up, -up - right].map(|it| middle + it);
    let mut lines: Vec<_> = corners.iter().map(|corner| vec![at, *corner]).collect();
    let [a, b, c, d] = corners;
    lines.push(vec![a, b, c, d, a]);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::components::{EditorHidden, Sky};
    use crate::engine::ecs::hierarchy::set_parent;
    use crate::engine::editor::EditorCamera;
    use glam::Quat;

    /// At the origin, along +X.
    fn camera() -> CameraView {
        let mut camera = crate::engine::camera::Camera3D::new(800.0, 400.0);
        camera.look_at(Vec3::ZERO, Vec3::X);
        camera.view()
    }

    fn of(world: &World) -> Vec<Entity> {
        let found = marks(world, &camera(), &HashMap::new());
        found.into_iter().map(|mark| mark.entity).collect()
    }

    fn ahead(x: f32) -> Transform {
        Transform::new(Vec3::new(x, 0.0, 0.0))
    }

    const MIDDLE: Vec2 = Vec2::new(0.5, 0.5);
    const SIZE: Vec2 = Vec2::new(800.0, 400.0);

    #[test]
    fn marks_at_one_place_are_fanned_out_with_the_selected_one_in_its_place() {
        let mut world = World::new();
        let lamps: Vec<Entity> = (0..4)
            .map(|_| world.spawn((ahead(5.0), PointLight::default())))
            .collect();
        world.spawn((
            Transform::new(Vec3::new(5.0, 3.0, 0.0)),
            PointLight::default(),
        ));
        let selected = HashMap::from([(lamps[2], true)]);
        let mut all = marks(&world, &camera(), &selected);
        let before: Vec<Vec2> = all.iter().map(|mark| mark.at).collect();
        fan_out(&mut all, SIZE);
        for (i, mark) in all.iter().enumerate() {
            let is_moved = mark.at != before[i];
            let alone = !lamps.contains(&mark.entity);
            assert!(!is_moved || !(mark.is_selected || alone), "{i}");
            for other in &all[i + 1..] {
                assert!(((mark.at - other.at) * SIZE).length() >= 19.9, "{i}");
            }
        }
    }

    #[test]
    fn two_marks_with_one_name_say_what_they_are_in() {
        let mut world = World::new();
        let named = |name: &str| (ahead(5.0), crate::engine::ecs::components::Name::new(name));
        for side in ["Left", "Right"] {
            let side = world.spawn(named(side));
            let bulb = world.spawn(named("Bulb"));
            world.insert_one(bulb, PointLight::default()).unwrap();
            set_parent(&mut world, bulb, side);
        }
        let alone = world.spawn(named("Moon"));
        world.insert_one(alone, PointLight::default()).unwrap();
        let all = marks(&world, &camera(), &HashMap::new());
        let mut names = mark_names(SceneView::new(&world), &all);
        names.sort();
        assert_eq!(names, ["Left \u{25b8} Bulb", "Moon", "Right \u{25b8} Bulb"]);
    }

    #[test]
    fn what_has_no_mesh_has_a_mark() {
        let mut world = World::new();
        let light = world.spawn((ahead(5.0), PointLight::default()));
        let spot = world.spawn((ahead(5.0), SpotLight::default()));
        let sun = world.spawn((ahead(5.0), DirectionalLight::default()));
        let eye = world.spawn((ahead(5.0), Camera::default()));
        let sound = world.spawn((ahead(5.0), AudioEmitter::default()));
        let empty = world.spawn((ahead(5.0),));
        // A lamp can be a mesh that shines.
        let lamp = world.spawn((ahead(5.0), MeshRenderer::default(), PointLight::default()));
        world.spawn((ahead(5.0), MeshRenderer::default()));
        // It has no place.
        world.spawn((Sky::default(),));
        world.spawn((ahead(-5.0), PointLight::default()));
        let mut found = of(&world);
        found.sort();
        let mut all = vec![light, spot, sun, eye, sound, empty, lamp];
        all.sort();
        assert_eq!(found, all);
    }

    #[test]
    fn a_group_has_none_and_its_children_have_theirs() {
        let mut world = World::new();
        let group = world.spawn((ahead(5.0),));
        let child = world.spawn((ahead(1.0), PointLight::default()));
        assert!(set_parent(&mut world, child, group));
        let found = marks(&world, &camera(), &HashMap::new());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].entity, child);
        // At its place in the world, and not at the one below its parent.
        assert!(reach_of(&world, child, Vec3::ZERO)[0]
            .line
            .iter()
            .all(|at| (at.distance(Vec3::X * 6.0) - 10.0).abs() < 1e-3));
    }

    #[test]
    fn a_hidden_one_has_no_mark_and_neither_has_a_stand_in() {
        let mut world = World::new();
        let group = world.spawn((ahead(0.0),));
        let light = world.spawn((ahead(5.0), PointLight::default()));
        assert!(set_parent(&mut world, light, group));
        world.spawn((ahead(5.0), DirectionalLight::default(), NotInScene));
        assert_eq!(of(&world), [light]);
        world.insert_one(group, EditorHidden).expect("there");
        assert_eq!(of(&world), []);
    }

    #[test]
    fn the_nearest_one_is_picked_and_a_locked_one_is_not() {
        let mut world = World::new();
        let near = world.spawn((ahead(5.0), PointLight::default()));
        let far = world.spawn((ahead(9.0), SpotLight::default()));
        let pick = |world: &World, at: Vec2, locked: bool| {
            let marks = marks(world, &camera(), &HashMap::new());
            mark_at(&marks, at, SIZE, locked).map(|mark| mark.entity)
        };
        assert_eq!(pick(&world, MIDDLE, false), Some(near));
        // 24 points across, whatever the picture is.
        let beside = |points: f32| MIDDLE + Vec2::new(points, 0.0) / SIZE;
        assert_eq!(pick(&world, beside(11.0), false), Some(near));
        assert_eq!(pick(&world, beside(13.0), false), None);
        world.insert_one(near, EditorLocked).expect("there");
        assert_eq!(pick(&world, MIDDLE, false), Some(far));
        assert_eq!(pick(&world, MIDDLE, true), Some(near));
    }

    #[test]
    fn the_selected_one_is_in_front_and_does_not_fade() {
        let mut world = World::new();
        let near = world.spawn((ahead(5.0), PointLight::default()));
        let far = world.spawn((ahead(FADE[1] + 1.0), PointLight::default()));
        assert_eq!(of(&world), [near]);
        let selected = HashMap::from([(far, true)]);
        let found = marks(&world, &camera(), &selected);
        let front = mark_at(&found, MIDDLE, SIZE, false).expect("a mark");
        assert_eq!((front.entity, front.alpha), (far, 1.0));
    }

    #[test]
    fn a_spot_light_shines_along_x_inside_its_cone() {
        let mut world = World::new();
        let spot = SpotLight {
            radius: 2.0,
            outer_angle: 60.0,
            ..SpotLight::default()
        };
        // Turned to +Y, around Z.
        let turned = Transform {
            rotation: Quat::from_rotation_z(TAU / 4.0),
            scale: Vec3::splat(3.0),
            ..Transform::default()
        };
        let entity = world.spawn((turned, spot));
        let lines = reach_of(&world, entity, Vec3::NEG_X);
        for at in &lines[0].line {
            assert!((at.length() - 2.0).abs() < 1e-4, "{at}");
            assert!((at.y - 1.0).abs() < 1e-4, "{at}");
        }
    }

    /// Seen from inside or from its edge a ring is a line through the picture.
    #[test]
    fn a_ring_does_not_cross_the_picture() {
        let mut world = World::new();
        let light = world.spawn((ahead(5.0), PointLight::default()));
        let inside = reach_of(&world, light, Vec3::ZERO);
        assert_eq!(inside.len(), 1);
        assert!(inside[0].line.iter().all(|at| at.z.abs() < 1e-4));
        // From far away, at the height of the light: the level ring is a line then.
        let outside = reach_of(&world, light, Vec3::NEG_X * 40.0);
        let faint: Vec<bool> = outside.iter().map(|reach| reach.is_faint).collect();
        assert_eq!(faint, [true, false], "the other upright one is gone");
        let above = reach_of(&world, light, Vec3::new(-40.0, 9.0, 25.0));
        assert!(!above[0].is_faint);
    }

    #[test]
    fn the_arrow_of_the_sun_goes_where_its_light_goes() {
        let mut world = World::new();
        let sun = world.spawn((Transform::default(), DirectionalLight::default()));
        let eye = Vec3::NEG_X * 10.0;
        let along = |world: &World| {
            let shaft = reach_of(world, sun, eye).remove(0).line;
            (shaft[1] - shaft[0]).normalize()
        };
        assert!(along(&world).abs_diff_eq(Vec3::NEG_Z, 1e-5));
        // At nine the sun of the sky is in the east, and shines from there.
        let morning = Sky {
            hour: 9.0,
            tilt: 0.0,
            ..Sky::default()
        };
        world.spawn((morning,));
        let along = along(&world);
        assert!(along.z < -0.5 && along.y.abs() > 0.5, "{along}");
        assert!(along.abs_diff_eq(-sun_path(&morning).to_sun, 1e-5));
    }

    #[test]
    fn a_camera_looks_along_x_with_its_angle() {
        let mut world = World::new();
        let eye = Camera {
            fov: 90.0,
            ..Camera::default()
        };
        let entity = world.spawn((Transform::default(), eye));
        let lines = reach_of(&world, entity, Vec3::ZERO);
        let corners: Vec<Vec3> = lines[..4].iter().map(|it| it.line[1]).collect();
        for corner in corners {
            assert!((corner.x - CAMERA_REACH).abs() < 1e-4);
            assert!((corner.z.abs() - CAMERA_REACH).abs() < 1e-3);
            assert!((corner.y.abs() - CAMERA_REACH * CAMERA_ASPECT).abs() < 1e-3);
        }
    }

    #[test]
    fn a_sound_has_a_range_only_in_space() {
        let mut world = World::new();
        let mut sound = AudioEmitter::default();
        let flat = world.spawn((Transform::default(), sound.clone()));
        sound.spatial = true;
        sound.max_distance = 7.0;
        let spatial = world.spawn((Transform::default(), sound));
        assert!(reach_of(&world, flat, Vec3::ZERO).is_empty());
        let rings = reach_of(&world, spatial, Vec3::splat(20.0));
        assert_eq!(rings.len(), 3);
        let all = rings.iter().flat_map(|ring| &ring.line);
        assert!(all.into_iter().all(|at| (at.length() - 7.0).abs() < 1e-3));
    }

    #[test]
    fn only_what_is_in_the_picture_is_drawn() {
        // From behind the camera to ahead of it, and back.
        let line = [Vec3::X * -5.0, Vec3::new(5.0, 0.1, 0.1), Vec3::X * -5.0];
        let parts = seen_parts(&line, &camera());
        assert!(!parts.is_empty());
        let inside =
            |at: &Vec2| at.cmpge(Vec2::splat(-1e-3)).all() && at.cmple(Vec2::splat(1.001)).all();
        assert!(parts.iter().flatten().all(inside), "{parts:?}");
        // All around the camera: the ring leaves the picture and comes back.
        let around = ball(Vec3::ZERO, 10.0, Vec3::splat(20.0));
        let parts: Vec<_> = around
            .flat_map(|it| seen_parts(&it.line, &camera()))
            .collect();
        assert!(parts.iter().flatten().all(inside));
        // A line that is seen whole stays one.
        let whole = [
            Vec3::X * 5.0,
            Vec3::new(5.0, 1.0, 0.0),
            Vec3::new(5.0, 1.0, 1.0),
        ];
        assert_eq!(seen_parts(&whole, &camera()).len(), 1);
        assert_eq!(seen_parts(&whole, &camera())[0].len(), 3);
    }

    /// The marks and the meshes are asked with the same numbers.
    #[test]
    fn a_mark_is_where_a_ray_through_it_goes() {
        let view = EditorCamera::new(800.0, 400.0);
        let mut world = World::new();
        let ray = view.ray_through(Vec2::new(0.3, 0.6));
        let at = (ray.origin + (ray.direction * 7.0).as_dvec3()).as_vec3();
        world.spawn((Transform::new(at), PointLight::default()));
        let found = marks(&world, &view.view(), &HashMap::new());
        assert!(
            found[0].at.abs_diff_eq(Vec2::new(0.3, 0.6), 1e-3),
            "{:?}",
            found[0].at
        );
    }

    #[test]
    fn many_lights_in_a_closed_group() {
        use crate::engine::ecs::hierarchy::Parent;
        use crate::engine::editor::document::Roots;
        use std::time::Instant;

        let mut world = World::new();
        let root = world.spawn((Transform::default(),));
        let lights = (0..4096)
            .map(|i| {
                let at = Vec3::new(100.0, (i % 64) as f32 - 32.0, (i / 64) as f32 - 32.0);
                world.spawn((Transform::new(at), PointLight::default(), Parent(root)))
            })
            .collect();
        world.insert_one(root, Children(lights)).unwrap();
        world.spawn((ahead(1.0), NotInScene));
        let roots = Roots::new(vec![root]);
        let mut panel = HierarchyPanel::new();
        let mut times = Vec::new();
        for _ in 0..5 {
            let start = Instant::now();
            panel.build_visible_rows(SceneView::new(&world), &roots);
            let rows = start.elapsed();
            assert_eq!((panel.flat_rows.len(), panel.entities), (1, 4097));
            let start = Instant::now();
            let mut found = marks(&world, &camera(), &HashMap::new());
            let gather = start.elapsed();
            assert_eq!(found.len(), 4096);
            let start = Instant::now();
            fan_out(&mut found, Vec2::new(1600.0, 900.0));
            let fan = start.elapsed();
            assert!(found.iter().all(|it| it.at.is_finite()));
            times.push((rows, gather, fan));
        }
        eprintln!("rows, marks, fan_out: {times:?}");
    }
}
