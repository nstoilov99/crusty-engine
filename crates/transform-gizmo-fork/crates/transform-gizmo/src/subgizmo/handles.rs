//! The handles that move and scale: arrows or cubes, the squares between them and the middle.
//! They are laid out on the screen as one, so that none of them is ever on top of another.

use crate::config::PreparedGizmoConfig;
use crate::gizmo::Ray;
use crate::math::{Pos2, Vec2, intersect_plane, ray_to_ray, world_to_screen};
use crate::shape::ShapeBuilder;
use crate::subgizmo::Picked;
use crate::subgizmo::common::{gizmo_color, gizmo_normal, outline_color};
use crate::{GizmoDirection, GizmoDrawData, GizmoMode};
use ecolor::Color32;
use epaint::Stroke;
use glam::DVec3;
use std::f64::consts::TAU;

/// In points, of a gizmo whose arrows are `NORMAL_SIZE` long. A longer one has larger heads.
const NORMAL_SIZE: f64 = 90.0;
const HEAD_LENGTH: f64 = 18.0;
const HEAD_RADIUS: f64 = 7.0;
const CUBE: f64 = 12.0;
const SQUARE: f64 = 18.0;
const MIDDLE: f64 = 10.0;
/// How much larger the middle is under the pointer: it has no colour that could get lighter.
const MIDDLE_FOCUSED: f64 = 1.4;
/// Where the squares are, as a part of the shafts.
const SQUARE_AT: f64 = 0.4;
/// Between the ends of two handles, each of which would be drawn on top of the other.
const ENDS_APART: f32 = 4.0;
/// A handle is never shorter than this part of it.
const SHORTEST: f64 = 0.45;
/// Between two squares, and a square and the end of a handle.
const SQUARE_GAP: f32 = 2.0;
/// How long a handle looks that points at the viewer, where it begins to fade and is gone.
const FADE_FROM: f64 = 0.28;
const FADE_TO: f64 = 0.2;
/// A square that is seen from its edge is only a line.
const FLATTEST: f64 = 0.3;
/// Two handles closer to each other than this, in degrees on the screen, are told by letters.
const NEAR: f32 = 12.0;
/// From the side of a head to the middle of such a letter, and from the middle of the gizmo to
/// that of an axis without a handle.
const LETTER_BESIDE: f64 = 13.0;
const LETTER_END_ON: f64 = 24.0;
/// How much of its colour a square has under the pointer.
const SQUARE_FOCUSED: f32 = 0.7;
/// How far from a handle the pointer still has it: 22 points for the smallest.
const REACH: f32 = 6.0;
/// The sides of a cube and the foot of an arrow, which are turned away from the light.
const SHADES: [f32; 3] = [1.0, 0.82, 0.66];

const AXES: [GizmoDirection; 3] = [GizmoDirection::X, GizmoDirection::Y, GizmoDirection::Z];

const AXIS_NAMES: [&str; 3] = ["X", "Y", "Z"];
/// By the axis that they are turned to.
const SQUARE_NAMES: [&str; 3] = ["YZ", "XZ", "XY"];

/// What the handle under the pointer is called.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct HandleName {
    /// The axes that it moves, turns or scales.
    pub axes: &'static str,
    /// Whose colour it has.
    pub direction: GizmoDirection,
    /// The middle of the place for it on the screen. None where that is beside the pointer.
    pub at: Option<Pos2>,
}

/// The letter of an axis that one could not tell without it, while nothing is dragged.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct AxisMark {
    pub axis: &'static str,
    pub at: Pos2,
    /// It points at the viewer, or away, so that its handle is not there: the mark stands for it.
    pub is_end_on: bool,
}

/// That of a ring.
pub(crate) fn ring_name(direction: GizmoDirection) -> Option<HandleName> {
    index(direction).map(|axis| HandleName {
        axes: AXIS_NAMES[axis],
        direction,
        at: None,
    })
}

#[derive(Debug, Copy, Clone)]
pub(crate) struct PickResult {
    pub subgizmo_point: DVec3,
    pub picked: bool,
    /// The least is taken: how far the pointer is from the handle on the screen, and then the
    /// one that is drawn on top.
    pub t: f64,
}

impl Picked for PickResult {
    fn picked(&self) -> bool {
        self.picked
    }
}

/// Where all of them are on the screen.
pub(crate) struct Handles<'a> {
    config: &'a PreparedGizmoConfig,
    /// One point of the screen in the world, where the gizmo is.
    unit: f64,
    /// How much larger the ends are than those of a gizmo of normal size.
    large: f64,
    axes: [DVec3; 3],
    /// What is left of the length of each.
    parts: [f64; 3],
    has_cubes: bool,
}

impl<'a> Handles<'a> {
    pub(crate) fn of(config: &'a PreparedGizmoConfig, mode: GizmoMode) -> Self {
        let size = config.visuals.gizmo_size as f64;
        let mut all = Self {
            config,
            unit: config.scale_factor as f64,
            large: (size / NORMAL_SIZE).clamp(0.8, 1.6),
            axes: AXES.map(|it| gizmo_normal(config, it)),
            parts: [1.0; 3],
            has_cubes: mode.is_scale(),
        };
        all.keep_ends_apart();
        all
    }

    /// Of two ends that would touch, the handle that looks shorter anyway gets shorter still,
    /// just as much as it has to.
    fn keep_ends_apart(&mut self) {
        for (a, b) in [(0, 1), (0, 2), (1, 2)] {
            let (long, short) = match self.seen(a) >= self.seen(b) {
                true => (a, b),
                false => (b, a),
            };
            if self.opacity(short) <= 0.0 {
                continue;
            }
            let (now, other) = (self.parts[short], self.end(long));
            let mut is_free = |part: f64| {
                self.parts[short] = part;
                !overlap(&self.end(short), &other, ENDS_APART)
            };
            let steps = (0..=10).map(|i| now - f64::from(i) * (now - SHORTEST) / 10.0);
            let (mut free, mut taken) = (SHORTEST, None);
            for part in steps {
                if is_free(part) {
                    free = part;
                    break;
                }
                taken = Some(part);
            }
            // As long as it can be, or it would jump from step to step while the camera turns.
            if let Some(mut taken) = taken.filter(|&it| it > free) {
                for _ in 0..6 {
                    let part = (free + taken) * 0.5;
                    match is_free(part) {
                        true => free = part,
                        false => taken = part,
                    }
                }
            }
            self.parts[short] = free;
        }
    }

    /// 1 for an axis that points straight at the viewer, and -1 for one that points away.
    fn toward_viewer(&self, axis: usize) -> f64 {
        self.axes[axis].dot(self.config.eye_to_model_dir)
    }

    /// How long an axis looks: 1 if it is seen from its side.
    fn seen(&self, axis: usize) -> f64 {
        (1.0 - self.toward_viewer(axis).powi(2)).max(0.0).sqrt()
    }

    fn opacity(&self, axis: usize) -> f64 {
        ((self.seen(axis) - FADE_TO) / (FADE_FROM - FADE_TO)).clamp(0.0, 1.0)
    }

    /// The point of the screen that is this far from the middle, in the world.
    fn at(&self, offset: DVec3) -> Option<Pos2> {
        let (viewport, config) = (self.config.viewport, self.config);
        world_to_screen(viewport, config.view_projection, config.translation + offset)
    }

    fn screen(&self, offsets: impl IntoIterator<Item = DVec3>) -> Vec<Pos2> {
        offsets.into_iter().filter_map(|it| self.at(it)).collect()
    }

    fn length(&self, axis: usize) -> f64 {
        self.config.visuals.gizmo_size as f64 * self.unit * self.parts[axis]
    }

    fn tip(&self, axis: usize) -> Option<Pos2> {
        self.at(self.axes[axis] * self.length(axis))
    }

    /// Where the shaft ends and the arrow or the cube begins.
    fn neck(&self, axis: usize) -> DVec3 {
        let end = if self.has_cubes { CUBE } else { HEAD_LENGTH };
        self.axes[axis] * (self.length(axis) - end * self.large * self.unit)
    }

    /// The round foot of an arrow.
    fn foot(&self, axis: usize) -> Vec<Pos2> {
        let radius = HEAD_RADIUS * self.large * self.unit;
        let (a, b) = (self.axes[(axis + 1) % 3], self.axes[(axis + 2) % 3]);
        self.screen((0..32).map(|i| {
            let (sin, cos) = (i as f64 / 32.0 * TAU).sin_cos();
            self.neck(axis) + (a * cos + b * sin) * radius
        }))
    }

    /// The outline of the arrow or the cube at the end of an axis.
    fn end(&self, axis: usize) -> Vec<Pos2> {
        if self.has_cubes {
            let half = CUBE * self.large * self.unit * 0.5;
            return hull(self.cube(self.neck(axis) + self.axes[axis] * half, half));
        }
        let mut points = self.foot(axis);
        points.extend(self.tip(axis));
        hull(points)
    }

    fn cube(&self, center: DVec3, half: f64) -> Vec<Pos2> {
        let [x, y, z] = self.axes.map(|it| it * half);
        let signs = [-1.0, 1.0];
        let corners = signs.into_iter().flat_map(|a| {
            signs
                .into_iter()
                .flat_map(move |b| signs.into_iter().map(move |c| x * a + y * b + z * c))
        });
        self.screen(corners.map(|it| center + it))
    }

    /// The square between the two other axes.
    fn square(&self, normal: usize) -> Vec<Pos2> {
        let (a, b) = (self.axes[(normal + 1) % 3], self.axes[(normal + 2) % 3]);
        let middle = (a + b) * (self.config.visuals.gizmo_size as f64 * SQUARE_AT * self.unit);
        let half = SQUARE * self.large * 0.5 * self.unit;
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        self.screen(corners.map(|(i, j)| middle + (a * i + b * j) * half))
    }

    /// Whether a square is wide enough, and has its place for itself: of two that would overlap
    /// the wider one stays, and the ends of the handles come before both.
    fn shows_square(&self, normal: usize) -> bool {
        let width = |it: usize| self.toward_viewer(it).abs();
        if width(normal) < FLATTEST {
            return false;
        }
        let here = self.square(normal);
        let ends = (0..3).filter(|&it| self.opacity(it) > 0.0);
        if ends.into_iter().any(|it| overlap(&here, &self.end(it), SQUARE_GAP)) {
            return false;
        }
        (0..3).all(|other| {
            let is_wider = (width(other), other) > (width(normal), normal);
            !is_wider || !overlap(&here, &self.square(other), SQUARE_GAP) || !self.shows_square(other)
        })
    }

    /// What is drawn later is on top. The shorter handle is: its end can be on the shaft of a
    /// longer one that goes the same way on the screen, and never the other way round.
    pub(crate) fn order(&self, direction: GizmoDirection, is_axis: bool) -> f64 {
        match index(direction) {
            Some(axis) if is_axis => -self.seen(axis) * self.parts[axis],
            Some(_) => -2.0,
            None => 2.0,
        }
    }

    /// The axes that a handle goes along, and where their letters have room: beside its end.
    pub(crate) fn name(&self, direction: GizmoDirection, is_axis: bool) -> Option<HandleName> {
        let axis = index(direction)?;
        let from = self.at(DVec3::ZERO)?;
        let beyond = |to: Pos2, room: f32| to + (to - from).normalized() * room;
        let at = match is_axis {
            true => match self.beside_end(axis) {
                Some(at) => at,
                None => beyond(self.tip(axis)?, 14.0 * self.large as f32),
            },
            false => beyond(center(&self.square(axis)), 26.0 * self.large as f32),
        };
        Some(HandleName {
            axes: if is_axis { AXIS_NAMES } else { SQUARE_NAMES }[axis],
            direction,
            at: Some(at),
        })
    }

    /// The way of an axis on the screen, if it has a handle there.
    fn way(&self, axis: usize) -> Option<Vec2> {
        let is_there = self.opacity(axis) > 0.0;
        let (from, to) = self.at(DVec3::ZERO).zip(self.at(self.neck(axis)))?;
        is_there.then(|| (to - from).normalized())
    }

    /// Where the letter of an axis has room that has another one close beside it: at the side
    /// of its end that is turned away from that.
    fn beside_end(&self, axis: usize) -> Option<Pos2> {
        let own = self.way(axis)?;
        let near = (0..3).filter(|&it| it != axis).find_map(|it| {
            let way = self.way(it)?;
            (own.dot(way) > NEAR.to_radians().cos()).then(|| (it, cross(own, way)))
        });
        let (other, side) = near?;
        let is_left = side > 0.0 || side == 0.0 && axis < other;
        // `rot90` of a way is at its left on the screen, where y is down.
        let out = if is_left { own.rot90() } else { -own.rot90() };
        let room = (HEAD_RADIUS * self.large + LETTER_BESIDE) as f32;
        Some(center(&self.end(axis)) + out * room)
    }

    /// The letters that are there without a pointer on a handle.
    pub(crate) fn axis_marks(&self) -> Vec<AxisMark> {
        let ways = [0, 1, 2].map(|axis| self.way(axis));
        let Some(middle) = self.at(DVec3::ZERO) else {
            return Vec::new();
        };
        let mark = |axis: usize| match ways[axis] {
            Some(_) => self.beside_end(axis).map(|at| (at, false)),
            None => {
                // Across from the two others, where nothing else is.
                let others = ways.iter().flatten().fold(Vec2::ZERO, |sum, way| sum + *way);
                let out = match others.length() > 0.1 {
                    true => -others.normalized(),
                    false => ways.iter().flatten().next()?.rot90(),
                };
                Some((middle + out * (LETTER_END_ON * self.large) as f32, true))
            }
        };
        let marks = (0..3).filter_map(|axis| {
            let (at, is_end_on) = mark(axis)?;
            let axis = AXIS_NAMES[axis];
            Some(AxisMark { axis, at, is_end_on })
        });
        marks.collect()
    }

    /// How far the pointer is from a handle, in points. None if it is not there.
    fn distance(&self, direction: GizmoDirection, is_axis: bool, pointer: Pos2) -> Option<f32> {
        let Some(axis) = index(direction) else {
            let radius = (MIDDLE * self.large * 0.5) as f32;
            return Some(pointer.distance(self.at(DVec3::ZERO)?) - radius);
        };
        if !is_axis {
            let is_there = self.shows_square(axis);
            return is_there.then(|| to_polygon(&self.square(axis), pointer));
        }
        if self.opacity(axis) < 0.5 {
            return None;
        }
        let (from, to) = (self.at(DVec3::ZERO)?, self.at(self.neck(axis))?);
        let shaft = to_segment(from, to, pointer) - self.config.visuals.stroke_width * 0.5;
        Some(shaft.min(to_polygon(&self.end(axis), pointer)))
    }

    pub(crate) fn pick(&self, ray: Ray, direction: GizmoDirection, is_axis: bool) -> PickResult {
        let distance = self.distance(direction, is_axis, ray.screen_pos);
        let on_top = self.order(direction, is_axis);
        let point = match is_axis {
            true => point_on_axis(self.config, ray, direction),
            false => point_on_plane(self.config, ray, direction),
        };
        let distance = distance.unwrap_or(f32::MAX).max(0.0);
        PickResult {
            subgizmo_point: point.unwrap_or(self.config.translation),
            picked: point.is_some() && distance <= REACH,
            t: f64::from(distance) - on_top * 1e-3,
        }
    }

    pub(crate) fn draw(
        &self,
        direction: GizmoDirection,
        is_axis: bool,
        focused: bool,
    ) -> GizmoDrawData {
        let color = gizmo_color(self.config, focused, direction);
        match index(direction) {
            None => self.draw_middle(color, focused),
            Some(axis) if is_axis => self.draw_axis(axis, color),
            Some(axis) => self.draw_square(axis, color, focused),
        }
    }

    fn builder(&self) -> ShapeBuilder {
        let config = self.config;
        let view = config.view_projection;
        ShapeBuilder::new(view, config.viewport, config.pixels_per_point)
    }

    /// The line around everything, so that it is seen on a ground of its own colour.
    fn edge(&self, points: &[Pos2], opacity: f32) -> GizmoDrawData {
        let edge = outline_color(self.config).gamma_multiply(opacity);
        let stroke = Stroke::new(2.0 * self.config.visuals.outline_width, edge);
        self.builder().outline(points, stroke).into()
    }

    fn fill(&self, points: Vec<Pos2>, color: Color32) -> GizmoDrawData {
        // The soft edge of a side that is only a line would be drawn as a spike.
        let (area, around) = sides(&points).fold((0.0, 0.0), |(area, around), (a, b)| {
            (area + cross(a.to_vec2(), b.to_vec2()), around + a.distance(b))
        });
        if area.abs() < 1.5 * around {
            return GizmoDrawData::default();
        }
        self.builder().filled(points, color).into()
    }

    fn draw_axis(&self, axis: usize, color: Color32) -> GizmoDrawData {
        let opacity = self.opacity(axis) as f32;
        let ends = self.at(DVec3::ZERO).zip(self.at(self.neck(axis)));
        let Some((from, to)) = ends.filter(|_| opacity > 0.0) else {
            return GizmoDrawData::default();
        };
        let color = color.gamma_multiply(opacity);
        let width = self.config.visuals.stroke_width;
        let across = (to - from).normalized().rot90() * width * 0.5;
        let shaft = vec![from - across, from + across, to + across, to - across];
        let end = self.end(axis);

        let mut drawn = self.edge(&shaft, opacity);
        drawn += self.fill(shaft, color);
        drawn += self.edge(&end, opacity);
        if self.has_cubes {
            let half = CUBE * self.large * self.unit * 0.5;
            drawn += self.draw_cube(self.neck(axis) + self.axes[axis] * half, half, color);
        } else {
            drawn += self.fill(end, color);
            if self.toward_viewer(axis) < 0.0 {
                drawn += self.fill(self.foot(axis), shaded(color, SHADES[2]));
            }
        }
        drawn
    }

    /// The sides that are seen, each in its own shade: the one that faces the viewer most is
    /// the brightest.
    fn draw_cube(&self, center: DVec3, half: f64, color: Color32) -> GizmoDrawData {
        // Below them, so that there is no seam.
        let mut drawn = self.fill(hull(self.cube(center, half)), shaded(color, SHADES[1]));
        let mut sides = [0, 1, 2];
        sides.sort_by(|&a, &b| {
            let facing = |it| self.toward_viewer(it).abs();
            facing(b).total_cmp(&facing(a))
        });
        for (side, shade) in sides.into_iter().zip(SHADES) {
            let out = self.axes[side] * self.toward_viewer(side).signum() * half;
            let a = self.axes[(side + 1) % 3] * half;
            let b = self.axes[(side + 2) % 3] * half;
            let middle = center + out;
            let corners = [middle - a - b, middle + a - b, middle + a + b, middle - a + b];
            drawn += self.fill(self.screen(corners), shaded(color, shade));
        }
        drawn
    }

    fn draw_square(&self, normal: usize, color: Color32, focused: bool) -> GizmoDrawData {
        if !self.shows_square(normal) {
            return GizmoDrawData::default();
        }
        let visuals = &self.config.visuals;
        let filled = match focused {
            true => visuals.plane_alpha.max(SQUARE_FOCUSED),
            false => visuals.plane_alpha,
        };
        let points = self.square(normal);
        let mut drawn = self.fill(points.clone(), color.linear_multiply(filled));
        // A line of the full colour, and the dark one outside of it.
        let builder = self.builder();
        let (width, dark) = (visuals.outline_width, outline_color(self.config));
        let middle = center(&points);
        let out = |it: &Pos2| *it + (*it - middle).normalized() * 1.5 * width;
        let outside: Vec<_> = points.iter().map(out).collect();
        drawn += builder.outline(&outside, Stroke::new(width, dark)).into();
        drawn += builder.outline(&points, Stroke::new(1.5 * width, color)).into();
        drawn
    }

    fn draw_middle(&self, color: Color32, focused: bool) -> GizmoDrawData {
        let larger = if focused { MIDDLE_FOCUSED } else { 1.0 };
        if self.has_cubes {
            let half = CUBE * self.large * larger * self.unit * 0.5;
            let mut drawn = self.edge(&hull(self.cube(DVec3::ZERO, half)), 1.0);
            drawn += self.draw_cube(DVec3::ZERO, half, color);
            return drawn;
        }
        let Some(at) = self.at(DVec3::ZERO) else {
            return GizmoDrawData::default();
        };
        let radius = (MIDDLE * self.large * larger * 0.5) as f32;
        let round: Vec<_> = (0..32)
            .map(|i| at + Vec2::angled(i as f32 / 32.0 * TAU as f32) * radius)
            .collect();
        let mut drawn = self.edge(&round, 1.0);
        drawn += self.fill(round, color);
        drawn
    }
}

fn index(direction: GizmoDirection) -> Option<usize> {
    AXES.iter().position(|&it| it == direction)
}

fn shaded(color: Color32, shade: f32) -> Color32 {
    let [r, g, b, a] = color.to_array();
    let dark = |it: u8| (it as f32 * shade) as u8;
    Color32::from_rgba_premultiplied(dark(r), dark(g), dark(b), a)
}

/// The point of an axis that is closest to the pointer.
pub(crate) fn point_on_axis(
    config: &PreparedGizmoConfig,
    ray: Ray,
    direction: GizmoDirection,
) -> Option<DVec3> {
    let along = gizmo_normal(config, direction);
    let (_, t) = ray_to_ray(ray.origin, ray.direction, config.translation, along);
    Some(config.translation + along * t)
}

/// The point below the pointer of the plane through the middle.
pub(crate) fn point_on_plane(
    config: &PreparedGizmoConfig,
    ray: Ray,
    normal: GizmoDirection,
) -> Option<DVec3> {
    let normal = gizmo_normal(config, normal);
    let mut t = 0.0;
    let hits = intersect_plane(normal, config.translation, ray.origin, ray.direction, &mut t);
    hits.then(|| ray.origin + ray.direction * t)
}

fn center(points: &[Pos2]) -> Pos2 {
    let sum = points.iter().fold(Vec2::ZERO, |sum, it| sum + it.to_vec2());
    (sum / points.len().max(1) as f32).to_pos2()
}

fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// The smallest convex polygon around the points.
fn hull(points: Vec<Pos2>) -> Vec<Pos2> {
    // A corner between two that are nearly one would be drawn as a spike.
    let mut apart: Vec<Pos2> = Vec::with_capacity(points.len());
    for next in points {
        if apart.iter().all(|it| it.distance(next) > 0.5) {
            apart.push(next);
        }
    }
    let mut points = apart;
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let half = |points: &mut dyn Iterator<Item = Pos2>| {
        let mut side: Vec<Pos2> = Vec::new();
        for next in points {
            while let [.., a, b] = side[..] {
                if cross(b - a, next - b) > 0.02 * (next - a).length() {
                    break;
                }
                side.pop();
            }
            side.push(next);
        }
        side.pop();
        side
    };
    let mut all = half(&mut points.iter().copied());
    all.extend(half(&mut points.iter().rev().copied()));
    all
}

fn sides(points: &[Pos2]) -> impl Iterator<Item = (Pos2, Pos2)> + '_ {
    let next = points.iter().cycle().skip(1);
    points.iter().copied().zip(next.copied())
}

fn to_segment(from: Pos2, to: Pos2, at: Pos2) -> f32 {
    let along = to - from;
    let t = (at - from).dot(along) / along.length_sq().max(1e-6);
    at.distance(from + along * t.clamp(0.0, 1.0))
}

/// 0 in it.
fn to_polygon(points: &[Pos2], at: Pos2) -> f32 {
    let turns = sides(points).map(|(a, b)| cross(b - a, at - a));
    let (mut left, mut right) = (false, false);
    for turn in turns {
        left |= turn < 0.0;
        right |= turn > 0.0;
    }
    if !(left && right) {
        return 0.0;
    }
    let all = sides(points).map(|(a, b)| to_segment(a, b, at));
    all.fold(f32::MAX, f32::min)
}

/// Whether two convex polygons are closer to each other than `gap`.
fn overlap(a: &[Pos2], b: &[Pos2], gap: f32) -> bool {
    let span = |points: &[Pos2], along: Vec2| {
        let all = points.iter().map(|it| it.to_vec2().dot(along));
        all.fold((f32::MAX, f32::MIN), |(from, to), it| {
            (from.min(it), to.max(it))
        })
    };
    sides(a).chain(sides(b)).all(|(from, to)| {
        let along = (to - from).normalized().rot90();
        let (a, b) = (span(a, along), span(b, along));
        a.0 < b.1 + gap && b.0 < a.1 + gap
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GizmoConfig, GizmoVisuals};
    use crate::math::{DMat4, DQuat, Rect, Transform};

    /// A camera that looks at the gizmo from this side, and the gizmo turned by this.
    fn seen(from: DVec3, turned: DQuat) -> PreparedGizmoConfig {
        let mut config = PreparedGizmoConfig::default();
        config.update_for_config(GizmoConfig {
            view_matrix: DMat4::look_at_rh(from * 10.0, DVec3::ZERO, DVec3::Z).into(),
            projection_matrix: DMat4::perspective_rh(1.0, 4.0 / 3.0, 0.1, 100.0).into(),
            viewport: Rect::from_min_max(Pos2::ZERO, Pos2::new(800.0, 600.0)),
            orientation: crate::GizmoOrientation::Local,
            visuals: GizmoVisuals {
                gizmo_size: NORMAL_SIZE as f32,
                stroke_width: 3.0,
                ..Default::default()
            },
            ..Default::default()
        });
        config.update_for_targets(&[Transform {
            rotation: turned.into(),
            ..Default::default()
        }]);
        config
    }

    fn all_views() -> impl Iterator<Item = PreparedGizmoConfig> {
        let rounds = (0..72).flat_map(|i| (-8..=8).map(move |j| (i, j)));
        rounds.flat_map(|(i, j)| {
            let (yaw, pitch) = (f64::from(i) * 5.0, f64::from(j) * 10.0);
            let from = DQuat::from_rotation_z(yaw.to_radians())
                * DQuat::from_rotation_y(pitch.to_radians())
                * DVec3::X;
            [DQuat::IDENTITY, DQuat::from_euler(glam::EulerRot::XYZ, 0.4, 0.9, 0.2)]
                .map(|turned| seen(from, turned))
        })
    }

    #[test]
    fn no_end_and_no_square_is_on_another_from_any_side() {
        let (mut views, mut squares) = (0, 0);
        for config in all_views() {
            for mode in [GizmoMode::TranslateX, GizmoMode::ScaleX] {
                let all = Handles::of(&config, mode);
                let ends: Vec<_> = (0..3).filter(|&it| all.opacity(it) > 0.0).collect();
                assert!(ends.len() >= 2);
                let mut parts: Vec<_> = ends.iter().map(|&it| all.end(it)).collect();
                let shown: Vec<_> = (0..3).filter(|&it| all.shows_square(it)).collect();
                squares += shown.len();
                views += 1;
                parts.extend(shown.iter().map(|&it| all.square(it)));
                for (i, a) in parts.iter().enumerate() {
                    for b in &parts[i + 1..] {
                        let gap = 1.0;
                        assert!(!overlap(a, b, gap), "{:?} {a:?} {b:?}", all.parts);
                    }
                }
            }
        }
        assert!(squares > views, "{squares} squares in {views} views");
    }

    /// Each handle that is seen can be taken at its own end, and at the middle only the middle.
    #[test]
    fn the_pointer_takes_what_it_is_on() {
        for config in all_views() {
            let all = Handles::of(&config, GizmoMode::TranslateX);
            let every = AXES.map(|it| (it, true)).into_iter();
            let every = every.chain(AXES.map(|it| (it, false)));
            let every: Vec<_> = every.chain([(GizmoDirection::View, false)]).collect();
            let taken = |at: Pos2| {
                let ray = Ray {
                    screen_pos: at,
                    origin: -config.eye_to_model_dir,
                    direction: config.eye_to_model_dir,
                };
                let picks = every.iter().map(|&it| (it, all.pick(ray, it.0, it.1)));
                let picks = picks.filter(|(_, pick)| pick.picked);
                picks.min_by(|a, b| a.1.t.total_cmp(&b.1.t)).map(|(it, _)| it)
            };
            let middle = all.at(DVec3::ZERO).unwrap();
            for axis in 0..3 {
                if all.opacity(axis) >= 0.5 {
                    let at = center(&all.end(axis));
                    let who = all.parts.map(|it| it as f32);
                    assert_eq!(taken(at), Some((AXES[axis], true)), "{who:?} {at:?} {middle:?}");
                }
            }
            assert_eq!(taken(middle), Some((GizmoDirection::View, false)));
            assert_eq!(taken(middle + Vec2::new(300.0, 0.0)), None);
        }
    }

    /// A letter tells two handles apart that go the same way, and stands for one that is gone.
    #[test]
    fn what_cannot_be_told_has_its_letter() {
        let (mut beside, mut end_on) = (0, 0);
        for config in all_views() {
            for mode in [GizmoMode::TranslateX, GizmoMode::ScaleX] {
                let all = Handles::of(&config, mode);
                let marks = all.axis_marks();
                let gone = (0..3).filter(|&it| all.opacity(it) <= 0.0).count();
                assert_eq!(marks.iter().filter(|it| it.is_end_on).count(), gone);
                let near = marks.len() - gone;
                assert!(near != 1, "one alone has nothing to be told from");
                (beside, end_on) = (beside + near, end_on + gone);
                for (i, a) in marks.iter().enumerate() {
                    for b in &marks[i + 1..] {
                        let far = a.at.distance(b.at);
                        assert!(far > 16.0, "{far} {marks:?}");
                    }
                }
            }
        }
        assert!(beside > 0 && end_on > 0, "{beside} {end_on}");
    }

    #[test]
    fn a_hull_leaves_out_what_is_inside() {
        let at = |x, y| Pos2::new(x, y);
        let all = vec![at(0.0, 0.0), at(2.0, 2.0), at(4.0, 0.0), at(4.0, 4.0), at(0.0, 4.0)];
        let around = hull(all);
        assert_eq!(around.len(), 4);
        assert_eq!(to_polygon(&around, at(2.0, 2.0)), 0.0);
        assert_eq!(to_polygon(&around, at(7.0, 2.0)), 3.0);
    }
}
