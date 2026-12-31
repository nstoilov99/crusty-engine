//! The Landscape mode of the viewport: the left mouse button is a brush for the ground.

use std::ops::RangeInclusive;

use crusty_gui::context::{CursorIcon, Ui};
use crusty_gui::input::Modifiers;
use crusty_gui::math::{Color, Pos2, Rect};
use crusty_gui::widgets::quantity;
use game_shared::brush::Brush;
use game_shared::painting::{self, PaintTool, Painting};
use game_shared::sculpt::{Sculpt, Tool, RADIUS};
use game_shared::terrain::Terrain;
use glam::{DVec2, Vec2};

use super::ground_edits::GroundEdits;
use super::keymap::Action;
use super::paint_edits::PaintEdits;
use super::viewport::EditorCamera;
use crate::engine::assets::asset_source;
use crate::engine::camera::world_to_screen;

/// While the button is held still, the brush comes down again after this time, in seconds.
pub const AGAIN_AFTER: f32 = 0.1;

/// Points on the screen.
const SHORT: f32 = 4.0;
/// What one press of a key makes the brush larger by, and how much a percentage goes on.
const LARGER: f32 = 1.25;
const PERCENT_STEP: f32 = 5.0;
/// The most letters of a material's name in the corner of the picture.
const NAME: usize = 24;
/// The straight pieces of the circle on the ground.
const PIECES: usize = 96;

pub const TOOLS: [(Tool, &str); 4] = [
    (Tool::Raise, "Raise"),
    (Tool::Lower, "Lower"),
    (Tool::Smooth, "Smooth"),
    (Tool::Flatten, "Flatten"),
];

pub const PAINT_TOOLS: [(PaintTool, &str); 3] = [
    (PaintTool::Paint, "Paint"),
    (PaintTool::Erase, "Erase"),
    (PaintTool::Smooth, "Smooth"),
];

/// What the brush does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Work {
    Sculpt(Sculpt),
    Paint(Painting),
}

impl Work {
    fn brush(&self) -> Brush {
        match self {
            Self::Sculpt(it) => it.brush,
            Self::Paint(it) => it.brush,
        }
    }
}

/// What somebody wants of the materials that the ground is painted with.
#[derive(Debug, Clone, PartialEq)]
pub enum MaterialRequest {
    /// This one in place of a layer, or as one more after the last.
    Use { layer: usize, material: String },
    /// One picture of it is to be so wide, in metres.
    Resize { layer: usize, metres: f32 },
    /// It goes, with all that is painted with it.
    Remove { layer: usize },
}

/// Its settings stay for as long as the editor runs.
#[derive(Debug, Clone, PartialEq)]
pub struct SculptMode {
    is_on: bool,
    /// Somebody turned it on, and the world is to be selected.
    is_new: bool,
    /// The brush paints, and does not sculpt.
    pub paints: bool,
    pub tool: Tool,
    pub paint_tool: PaintTool,
    /// Of the materials of the ground, the one that was selected last. An undo can take it away,
    /// so ask [`Self::selected`].
    pub layer: usize,
    pub asked: Option<MaterialRequest>,
    /// The last frame in which the pointer or the keyboard was at the list of materials.
    list_used: Option<u64>,
    /// In metres.
    pub radius: f32,
    /// In percent, as the two below: how much of the brush fades out.
    pub falloff: f32,
    pub strength: f32,
}

impl Default for SculptMode {
    fn default() -> Self {
        Self {
            is_on: false,
            is_new: false,
            paints: false,
            tool: Tool::Raise,
            paint_tool: PaintTool::Paint,
            layer: 0,
            asked: None,
            list_used: None,
            radius: 10.0,
            falloff: 50.0,
            strength: 30.0,
        }
    }
}

impl SculptMode {
    pub fn is_on(&self) -> bool {
        self.is_on
    }

    pub fn turn_on(&mut self) {
        self.is_new = !self.is_on;
        self.is_on = true;
    }

    pub fn turn_off(&mut self) {
        self.is_on = false;
    }

    pub fn toggle(&mut self) {
        match self.is_on {
            true => self.turn_off(),
            false => self.turn_on(),
        }
    }

    /// Whether it was turned on since the last time.
    pub fn take_new(&mut self) -> bool {
        std::mem::take(&mut self.is_new)
    }

    /// Of the brush, in metres.
    pub fn radius_range(&self) -> RangeInclusive<f32> {
        let range = match self.paints {
            true => painting::RADIUS,
            false => RADIUS,
        };
        *range.start() as f32 / 100.0..=*range.end() as f32 / 100.0
    }

    /// To sculpt or to paint.
    pub fn set_paints(&mut self, paints: bool) {
        self.paints = paints;
        let range = self.radius_range();
        self.radius = self.radius.clamp(*range.start(), *range.end());
    }

    /// A key of the viewport.
    pub fn act(&mut self, action: Action) {
        let percent = |value: f32, step: f32| (value + step).clamp(0.0, 100.0);
        let range = self.radius_range();
        let radius = |radius: f32| radius.clamp(*range.start(), *range.end());
        match action {
            // To whole metres, but always to another one.
            Action::BRUSH_SMALLER => self.radius = radius((self.radius / LARGER).ceil() - 1.0),
            Action::BRUSH_LARGER => self.radius = radius((self.radius * LARGER).floor() + 1.0),
            Action::BRUSH_WEAKER => self.strength = percent(self.strength, -PERCENT_STEP),
            Action::BRUSH_STRONGER => self.strength = percent(self.strength, PERCENT_STEP),
            Action::BRUSH_HARDER => self.falloff = percent(self.falloff, -PERCENT_STEP),
            Action::BRUSH_SOFTER => self.falloff = percent(self.falloff, PERCENT_STEP),
            _ => {}
        }
    }

    /// The other way round while Shift is held, for the two tools that have one.
    pub fn tool_with(&self, shift: bool) -> Tool {
        match (self.tool, shift) {
            (Tool::Raise, true) => Tool::Lower,
            (Tool::Lower, true) => Tool::Raise,
            (tool, _) => tool,
        }
    }

    pub fn paint_tool_with(&self, shift: bool) -> PaintTool {
        match (self.paint_tool, shift) {
            (PaintTool::Paint, true) => PaintTool::Erase,
            (PaintTool::Erase, true) => PaintTool::Paint,
            (tool, _) => tool,
        }
    }

    /// What Shift makes of the tool, if it makes another one of it.
    pub fn with_shift(&self) -> Option<&'static str> {
        match self.paints {
            true => {
                let other = self.paint_tool_with(true);
                let name = PAINT_TOOLS.iter().find(|(tool, _)| *tool == other);
                name.filter(|_| other != self.paint_tool).map(|it| it.1)
            }
            false => {
                let other = self.tool_with(true);
                let name = TOOLS.iter().find(|(tool, _)| *tool == other);
                name.filter(|_| other != self.tool).map(|it| it.1)
            }
        }
    }

    /// What it paints with, of so many materials of the ground.
    pub fn selected(&self, materials: usize) -> usize {
        self.layer.min(materials.saturating_sub(1))
    }

    /// The pointer or the keyboard is at the list of the materials in this frame.
    pub fn list_has_keys(&mut self, frame: u64) {
        self.list_used = Some(frame);
    }

    /// Whether Del, pressed in this frame, is for the list of the materials and not for what is
    /// selected in the scene: the frame before was the last one that drew the list.
    pub fn takes_delete(&self, frame: u64) -> bool {
        let is_now = |used| frame.wrapping_sub(used) <= 1;
        self.paints && self.list_used.is_some_and(is_now)
    }

    /// The material `layer` is gone. The brush keeps its own one, whose number may be another.
    pub fn was_removed(&mut self, layer: usize) {
        if self.layer > layer {
            self.layer -= 1;
        }
    }

    pub fn work(&self, shift: bool, paint: &PaintEdits) -> Work {
        let brush = Brush {
            radius: (self.radius * 100.0).round() as u32,
            falloff: self.falloff / 100.0,
        };
        let strength = self.strength / 100.0;
        match self.paints {
            true => Work::Paint(Painting {
                tool: self.paint_tool_with(shift),
                layer: self.selected(paint.materials().len()),
                brush,
                strength,
            }),
            false => Work::Sculpt(Sculpt {
                tool: self.tool_with(shift),
                brush,
                strength,
            }),
        }
    }
}

/// What the chip over the picture says of the brush.
#[derive(Debug, Clone, PartialEq)]
pub struct BrushSummary {
    /// The tool, and what it paints with.
    pub what: String,
    pub settings: String,
    /// What it does while Shift is held, for the tools that have another way.
    pub with_shift: Option<&'static str>,
    pub has_stroke: bool,
}

/// What the brush does, and its settings.
fn summary(work: Work, paint: &PaintEdits) -> [String; 2] {
    let (name, strength) = match work {
        Work::Sculpt(it) => {
            let name = TOOLS.iter().find(|(tool, _)| *tool == it.tool);
            (name.map_or("", |(_, name)| *name).to_string(), it.strength)
        }
        Work::Paint(it) => {
            let name = PAINT_TOOLS.iter().find(|(tool, _)| *tool == it.tool);
            let name = name.map_or("", |(_, name)| *name);
            let material = paint.materials().get(it.layer);
            let material = material.filter(|_| it.tool != PaintTool::Smooth);
            let material = material.map(|it| material_name(&it.material));
            let name = match material {
                Some(it) if it.chars().count() > NAME => {
                    let short: String = it.chars().take(NAME - 1).collect();
                    format!("{name} {short}\u{2026}")
                }
                Some(it) => format!("{name} {it}"),
                None => name.to_string(),
            };
            (name, it.strength)
        }
    };
    let radius = quantity(work.brush().radius as f32 / 100.0, "m");
    let [falloff, strength] = [work.brush().falloff, strength].map(|it| it * 100.0);
    let settings =
        format!("Radius {radius} \u{b7} Falloff {falloff:.0} % \u{b7} Strength {strength:.0} %");
    [name, settings]
}

/// The name of its file, without the ending.
pub fn material_name(path: &str) -> &str {
    let name = asset_source::file_name(path);
    name.rsplit_once('.').map_or(name, |(name, _)| name)
}

/// What the inspector needs to choose and set the brush.
pub struct Landscape<'a> {
    pub mode: &'a mut SculptMode,
    pub paint: &'a PaintEdits,
}

/// What the viewport needs to sculpt and to paint a world. There is none in a scene without ground.
pub struct Ground<'a> {
    pub mode: &'a mut SculptMode,
    pub edits: &'a GroundEdits,
    pub paint: &'a PaintEdits,
}

impl Ground<'_> {
    /// What the brush does: a stroke ends as it began, whatever is set meanwhile.
    fn work(&self, shift: bool) -> Work {
        let sculpts = self.edits.sculpting().map(Work::Sculpt);
        let going_on = sculpts.or_else(|| self.paint.painting().map(Work::Paint));
        going_on.unwrap_or_else(|| self.mode.work(shift, self.paint))
    }

    fn has_stroke(&self) -> bool {
        self.edits.is_sculpting() || self.paint.painting().is_some()
    }

    /// For the chip over the picture. Nothing without the mode.
    pub fn summary(&self, shift: bool) -> Option<BrushSummary> {
        if !self.mode.is_on() {
            return None;
        }
        let [what, settings] = summary(self.work(shift), self.paint);
        Some(BrushSummary {
            what,
            settings,
            with_shift: self.mode.with_shift(),
            has_stroke: self.has_stroke(),
        })
    }
}

/// What the mouse did with the brush in this frame.
#[derive(Debug, Clone, PartialEq)]
pub struct BrushInput {
    /// The button went down: a stroke of this begins.
    pub begins: Option<Work>,
    /// Where the mouse went on the ground, in metres. `None` is off the ground.
    pub places: Vec<Option<DVec2>>,
    pub ends: bool,
}

/// The brush under the pointer: its circle, and what it does. `is_free`: the pointer is on the
/// picture, not on what lies over it, and the camera does not have it.
pub fn brush(
    ui: &mut Ui,
    picture: Rect,
    camera: &EditorCamera,
    ground: &Ground,
    is_free: bool,
) -> Option<BrushInput> {
    let input = &ui.ctx().input;
    let (pressed, released) = (input.pointer_pressed, input.pointer_released);
    let (press, pointer) = (input.press_pos, input.pointer_pos);
    let shift = input.modifiers.contains(Modifiers::SHIFT);
    let camera_button = input.right_down || input.middle_down;
    let other = camera_button || input.modifiers.contains(Modifiers::ALT);
    let begins = pressed && is_free && !other && picture.contains(press);
    // A release outside of the window may never come.
    let ends = released || !input.pointer_down || pointer.is_none() || camera_button;

    let on_ground = |at: Pos2| {
        let at = at - picture.min;
        let ray = camera.ray_through(Vec2::new(at.x / picture.width(), at.y / picture.height()));
        let to = ray.origin + (ray.direction * ray.reach).as_dvec3();
        let hit = ground.edits.under_the_mouse().first_hit(ray.origin, to);
        hit.map(|hit| hit.truncate())
    };
    let is_held = begins || ground.has_stroke();
    let is_over = is_free && (is_held || !other);
    let place = pointer.filter(|_| is_over).and_then(on_ground);
    let mut way = match begins {
        // What it did before is no part of the stroke.
        true => vec![Some(press)],
        false => thinned(&input.pointer_path),
    };
    way.retain_mut(|at| {
        *at = at.filter(|at| is_over && picture.contains(*at));
        is_held
    });
    let mut places: Vec<_> = way.into_iter().map(|at| at.and_then(on_ground)).collect();
    // The camera can have moved.
    if places.is_empty() {
        places.push(place);
    }
    if let Some(place) = place {
        ui.ctx_mut().set_cursor_icon(CursorIcon::Crosshair);
        let (heights, brush) = (ground.edits.heights(), ground.work(shift).brush());
        circles(ui, picture, camera, heights, place, brush);
    }
    is_held.then(|| BrushInput {
        begins: begins.then(|| ground.mode.work(shift, ground.paint)),
        places,
        ends,
    })
}

/// The way of the pointer without the steps that are too short to matter: some mice tell
/// thousands of places in a second, and each is looked for on the ground.
fn thinned(way: &[Option<Pos2>]) -> Vec<Option<Pos2>> {
    let mut kept: Vec<Option<Pos2>> = Vec::new();
    for (i, at) in way.iter().enumerate() {
        let is_near = match (kept.last(), at) {
            (Some(Some(last)), Some(at)) => {
                let way = *at - *last;
                way.x * way.x + way.y * way.y < SHORT * SHORT
            }
            (Some(None), None) => true,
            _ => false,
        };
        if !is_near || i + 1 == way.len() {
            kept.push(*at);
        }
    }
    kept
}

/// How far the brush reaches, and inside of that how far its whole strength does.
fn circles(
    ui: &mut Ui,
    picture: Rect,
    camera: &EditorCamera,
    ground: &Terrain,
    at: DVec2,
    brush: Brush,
) {
    let view = camera.view();
    let area = [
        picture.min.x,
        picture.min.y,
        picture.width(),
        picture.height(),
    ];
    let on_picture = |place: DVec2| {
        let place = place.as_vec2();
        let height = ground.ground_at(place)?;
        let [x, y] = world_to_screen(&view, place.extend(height), area).ok()?;
        Some(Pos2::new(x, y))
    };
    let accent = ui.style().palette.accent_active;
    let radius = f64::from(brush.radius) / 100.0;
    let whole = radius * (1.0 - f64::from(brush.falloff));
    // The inner one has gaps of two pieces.
    for (radius, dash) in [(radius, PIECES), (whole, 2)] {
        if radius <= 0.0 {
            continue;
        }
        let places = (0..=PIECES).map(|i| {
            let angle = std::f64::consts::TAU * i as f64 / PIECES as f64;
            on_picture(at + DVec2::from_angle(angle) * radius)
        });
        let places: Vec<_> = places.collect();
        // Dark on both sides, or it is lost on bright ground, and on orange.
        for (width, color) in [(4.0, Color::BLACK.with_alpha(0.55)), (2.0, accent)] {
            for (i, piece) in places.windows(2).enumerate() {
                if let ([Some(from), Some(to)], 0) = (piece, i / dash % 2) {
                    ui.painter().line_segment(*from, *to, width, color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_stay_in_the_range_and_always_do_something() {
        let mut mode = SculptMode::default();
        let mut sizes = Vec::new();
        for _ in 0..40 {
            mode.act(Action::BRUSH_SMALLER);
        }
        assert_eq!(mode.radius, 2.0);
        while mode.radius < 300.0 {
            sizes.push(mode.radius);
            mode.act(Action::BRUSH_LARGER);
            assert!(mode.radius > sizes[sizes.len() - 1], "{sizes:?}");
        }
        let work = mode.work(false, &PaintEdits::default());
        assert_eq!(work.brush().radius, *RADIUS.end());
        // The other one can be smaller.
        mode.set_paints(true);
        for _ in 0..40 {
            mode.act(Action::BRUSH_SMALLER);
        }
        assert_eq!(mode.radius, 1.0);
        mode.set_paints(false);
        assert_eq!(mode.radius, 2.0);
        for _ in 0..30 {
            mode.act(Action::BRUSH_WEAKER);
            mode.act(Action::BRUSH_SOFTER);
        }
        assert_eq!((mode.strength, mode.falloff), (0.0, 100.0));
        for _ in 0..30 {
            mode.act(Action::BRUSH_STRONGER);
            mode.act(Action::BRUSH_HARDER);
        }
        assert_eq!((mode.strength, mode.falloff), (100.0, 0.0));
    }

    #[test]
    fn shift_turns_a_tool_round_that_has_another_way() {
        let mut mode = SculptMode::default();
        let paint = PaintEdits::default();
        let sculpt = |mode: &SculptMode, shift| match mode.work(shift, &paint) {
            Work::Sculpt(sculpt) => sculpt.tool,
            Work::Paint(it) => panic!("{it:?}"),
        };
        let tools = [Tool::Lower, Tool::Raise, Tool::Smooth, Tool::Flatten];
        for ((tool, name), other) in TOOLS.into_iter().zip(tools) {
            mode.tool = tool;
            assert_eq!(sculpt(&mode, true), other);
            assert_eq!(sculpt(&mode, false), tool);
            assert_eq!(
                summary(mode.work(false, &paint), &paint),
                [
                    name,
                    "Radius 10.0 m \u{b7} Falloff 50 % \u{b7} Strength 30 %"
                ]
            );
            let has_other = matches!(tool, Tool::Raise | Tool::Lower);
            assert_eq!(mode.with_shift().is_some(), has_other);
        }
        mode.set_paints(true);
        let tools = [PaintTool::Erase, PaintTool::Paint, PaintTool::Smooth];
        for ((tool, _), other) in PAINT_TOOLS.into_iter().zip(tools) {
            mode.paint_tool = tool;
            assert_eq!(mode.paint_tool_with(true), other);
            assert_eq!(mode.paint_tool_with(false), tool);
            assert!(matches!(mode.work(true, &paint), Work::Paint(it) if it.tool == other));
        }
        assert_eq!(material_name("materials/a/Wet Grass.material"), "Wet Grass");
    }

    #[test]
    fn short_steps_of_the_mouse_are_left_out() {
        let at = |x: f32| Some(Pos2::new(x, 5.0));
        // The last one counts always, and so does each time that it leaves the window.
        let way = [
            at(0.0),
            at(1.0),
            at(3.0),
            at(4.0),
            None,
            None,
            at(5.0),
            at(6.0),
        ];
        let kept = [at(0.0), at(4.0), None, at(5.0), at(6.0)];
        assert_eq!(thinned(&way), kept);
        assert_eq!(thinned(&[]), []);
    }

    #[test]
    fn del_is_for_the_list_of_materials_only_while_somebody_is_at_it() {
        let mut mode = SculptMode {
            paints: true,
            ..Default::default()
        };
        assert!(!mode.takes_delete(0));
        mode.list_has_keys(7);
        assert!(mode.takes_delete(7) && mode.takes_delete(8));
        // Since then something else was drawn there.
        assert!(!mode.takes_delete(9));
        mode.paints = false;
        assert!(!mode.takes_delete(8));
    }

    #[test]
    fn it_is_new_once() {
        let mut mode = SculptMode::default();
        mode.toggle();
        assert!(mode.is_on() && mode.take_new() && !mode.take_new());
        mode.turn_on();
        assert!(!mode.take_new());
        mode.toggle();
        assert!(!mode.is_on() && !mode.take_new());
    }
}
