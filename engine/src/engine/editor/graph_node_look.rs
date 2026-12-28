//! How a node on the graph canvas looks: its title, its body, its icon, and
//! the shape of its pins. Drawing only: where things go is decided by the
//! geometry pass of `graph_editor_crusty`.

use crusty_gui::math::{Color, Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::Painter;
use crusty_gui::style::Style;

use super::theme::tokens::NodeTone;
use crate::engine::animation::graph::plan::{
    ANIM_BLEND1D_TYPE_ID, ANIM_BLEND2D_TYPE_ID, ANIM_CLIP_TYPE_ID, ANIM_IK_CHAIN_TYPE_ID,
    ANIM_PLAY_ONCE_TYPE_ID, ANIM_RULE_RESULT_TYPE_ID, ANIM_STATE_ALIAS_TYPE_ID, ANIM_STATE_TYPE_ID,
    ANIM_TRANSITION_TYPE_ID, TRIGGER_PARAM_DOMAIN,
};
use crate::engine::animation::graph::{
    ANIM_PIPE_LAYER_TYPE_ID, ANIM_PIPE_MACHINE_TYPE_ID, ANIM_POSE_DOMAIN,
};
use crate::engine::node_graph::std_events::EVENT_INPUT_ACTION_TYPE_ID;
use crate::engine::node_graph::std_nodes as std_ids;
use crate::engine::node_graph::{NodeKind, PinType, SUBGRAPH_TYPE_ID};

/// The color of a title fades out this far from the left end, at zoom 1. The
/// same on every node, so a wide node is not a more colorful one.
const TITLE_FADE_W: f32 = 64.0;
/// The line under the title, at zoom 1.
const TITLE_LINE_H: f32 = 2.0;
/// Pins are drawn on a square of this many units, in the shapes below.
const PIN_UNITS: f32 = 14.0;
/// …and are this large at zoom 1.
pub const PIN_SIZE: f32 = 13.0;
/// How much a pin that takes the wire in hand grows.
const PIN_FIT_GROW: f32 = 1.25;

/// The file stem in `engine/icons` of the icon a node wears in its title.
pub fn node_icon(type_id: &str, category: &str) -> &'static str {
    match type_id {
        std_ids::BRANCH => return "node-branch",
        std_ids::DELAY => return "node-time",
        std_ids::GATE | std_ids::DO_ONCE | std_ids::FLIP_FLOP => return "node-gate",
        std_ids::FOR_LOOP
        | std_ids::WHILE_LOOP
        | std_ids::FOR_EACH_FLOAT
        | std_ids::FOR_EACH_INT
        | std_ids::FOR_EACH_ENTITY => return "loop",
        std_ids::SELECT_FLOAT
        | std_ids::SELECT_INT
        | std_ids::SELECT_BOOL
        | std_ids::SELECT_STRING => return "node-select",
        std_ids::COMPARE_FLOAT | std_ids::COMPARE_INT => return "node-compare",
        std_ids::RANDOM_FLOAT | std_ids::RANDOM_INT => return "node-random",
        std_ids::INT_TO_FLOAT | std_ids::FLOAT_TO_INT => return "node-convert",
        std_ids::PRINT => return "node-text",
        std_ids::SPAWN_PREFAB => return "node-spawn",
        std_ids::DESTROY_ENTITY => return "node-destroy",
        std_ids::GET_SELF => return "node-object",
        std_ids::EMIT_EVENT => return "node-event",
        EVENT_INPUT_ACTION_TYPE_ID => return "node-input",
        SUBGRAPH_TYPE_ID => return "node-graph",
        ANIM_CLIP_TYPE_ID => return "node-clip",
        ANIM_BLEND1D_TYPE_ID | ANIM_BLEND2D_TYPE_ID => return "blend-space",
        ANIM_PLAY_ONCE_TYPE_ID => return "node-once",
        ANIM_IK_CHAIN_TYPE_ID => return "node-ik",
        ANIM_PIPE_LAYER_TYPE_ID => return "node-layers",
        ANIM_PIPE_MACHINE_TYPE_ID => return "node-machine",
        ANIM_STATE_TYPE_ID | ANIM_STATE_ALIAS_TYPE_ID => return "node-state",
        ANIM_TRANSITION_TYPE_ID | ANIM_RULE_RESULT_TYPE_ID => return "node-transition",
        _ => {}
    }
    match NodeKind::of_type(type_id) {
        NodeKind::VarGet | NodeKind::VarSet => return "node-variable",
        NodeKind::Timeline => return "curve",
        _ => {}
    }
    match category {
        "Event" => "node-event",
        "Flow" => "node-sequence",
        "Math" => "node-math",
        "Logic" => "node-logic",
        "Text" => "node-text",
        "Data" => "node-variable",
        "Spatial" => "node-position",
        "Gameplay" => "node-object",
        "Animation" => "node-pose",
        _ => "node-graph",
    }
}

/// What a number input is measured in, shown in grey behind the value. The
/// engine itself keeps no units: to a graph both seconds and meters are plain
/// numbers, and only the name of the input says which one it wants.
pub fn field_unit(type_id: &str, slug: &str) -> &'static str {
    use crate::engine::animation::graph::plan::{
        DURATION_PROP, IK_MAX_ANGLE_PROP, SLOT_FADE_IN_PROP, SLOT_FADE_OUT_PROP, SPEED_PROP,
    };
    match (type_id, slug) {
        (std_ids::DELAY, "duration") | (std_ids::PRINT, "time" | "duration") => "s",
        (_, DURATION_PROP | SLOT_FADE_IN_PROP | SLOT_FADE_OUT_PROP) => "s",
        (_, IK_MAX_ANGLE_PROP) => "\u{b0}",
        (ANIM_CLIP_TYPE_ID | ANIM_PLAY_ONCE_TYPE_ID | ANIM_STATE_TYPE_ID, SPEED_PROP) => "\u{d7}",
        _ => "",
    }
}

/// The ground of a node at `rect`: a shadow, and a body that gets darker
/// towards the bottom.
pub fn paint_body(p: &mut Painter, rect: Rect, title_h: f32, round: f32, st: &Style, zoom: f32) {
    let palette = &st.palette;
    p.rect_shadowed(
        rect,
        round,
        palette.panel,
        (9.0 * zoom).min(14.0),
        Color::BLACK.with_alpha(0.55),
    );
    let bottom = rect.max.y - round;
    let top = (rect.min.y + title_h).min(bottom);
    if bottom - top > 1.0 {
        p.gradient_v(
            Rect::from_min_max(Pos2::new(rect.min.x, top), Pos2::new(rect.max.x, bottom)),
            palette.elevated,
            palette.panel,
        );
    }
}

/// The title of a node: almost black, the deep color of its kind fading out
/// from the left, and the line of its kind under it. `alone` is a node with
/// nothing below the title, which is round at the bottom too.
pub fn paint_title(
    p: &mut Painter,
    rect: Rect,
    round: f32,
    tone: &NodeTone,
    st: &Style,
    zoom: f32,
    alone: bool,
) {
    let foot = if alone { round } else { 0.0 };
    let line_h = (TITLE_LINE_H * zoom).max(1.0);
    let ground = Rounding {
        nw: round,
        ne: round,
        sw: foot,
        se: foot,
    };
    p.rect_filled(rect, ground, st.palette.input);
    let fade_end = (rect.min.x + TITLE_FADE_W * zoom).min(rect.max.x - round);
    let solid_end = rect.min.x + round.max(1.0);
    if fade_end > solid_end {
        let left = Rect::from_min_max(rect.min, Pos2::new(solid_end + round, rect.max.y));
        p.rect_filled(
            left,
            Rounding {
                nw: round,
                ne: 0.0,
                sw: foot,
                se: 0.0,
            },
            tone.deep,
        );
        p.gradient_h(
            Rect::from_min_max(
                Pos2::new(solid_end, rect.min.y),
                Pos2::new(fade_end, rect.max.y),
            ),
            tone.deep,
            st.palette.input,
        );
    }
    // Light from above, on the top edge.
    p.rect_filled_translucent(
        Rect::from_min_size(
            Pos2::new(rect.min.x + round, rect.min.y),
            Vec2::new((rect.width() - round * 2.0).max(0.0), 1.0),
        ),
        0.0,
        Color::WHITE.with_alpha(0.10),
    );
    let inset = if alone { round * 0.75 } else { 0.0 };
    p.rect_filled(
        Rect::from_min_max(
            Pos2::new(rect.min.x + inset, rect.max.y - line_h),
            Pos2::new(rect.max.x - inset, rect.max.y),
        ),
        0.0,
        tone.line,
    );
}

/// The shapes a pin can have. There are few, and each one says one thing: what
/// kind of value goes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinShape {
    /// The order things happen in.
    Flow,
    /// A number, a color, or a list.
    Circle,
    /// Yes or no, and a trigger.
    Square,
    /// Text, or a name out of a list.
    Capsule,
    /// A position, or another vector.
    Diamond,
    /// A thing: an object of the scene, a mesh, a texture.
    Object,
    /// The pose of a skeleton.
    Pose,
}

impl PinShape {
    pub fn of(ty: &PinType) -> Self {
        match ty {
            PinType::Exec => Self::Flow,
            PinType::Bool => Self::Square,
            PinType::String | PinType::Enum => Self::Capsule,
            PinType::Vec2 | PinType::Vec3 | PinType::Vec4 => Self::Diamond,
            PinType::Entity | PinType::Mesh | PinType::Texture => Self::Object,
            PinType::Domain(k) if k == ANIM_POSE_DOMAIN => Self::Pose,
            PinType::Domain(k) if k == TRIGGER_PARAM_DOMAIN => Self::Square,
            _ => Self::Circle,
        }
    }

    /// The outline on a square of [`PIN_UNITS`], clockwise.
    fn outline(self) -> Vec<[f32; 2]> {
        // Points on an arc from `from` to `to`, in degrees, clockwise from
        // the right.
        let arc = |c: [f32; 2], r: f32, from: f32, to: f32, n: usize| {
            (0..=n).map(move |i| {
                let a = (from + (to - from) * i as f32 / n as f32).to_radians();
                [c[0] + r * a.cos(), c[1] + r * a.sin()]
            })
        };
        match self {
            Self::Flow => vec![
                [2.4, 2.4],
                [6.8, 2.4],
                [11.8, 7.0],
                [6.8, 11.6],
                [2.4, 11.6],
            ],
            Self::Circle => arc([7.0, 7.0], 4.7, 0.0, 345.0, 23).collect(),
            Self::Square => vec![[2.8, 2.8], [11.2, 2.8], [11.2, 11.2], [2.8, 11.2]],
            Self::Capsule => arc([4.8, 7.0], 3.4, 90.0, 270.0, 10)
                .chain(arc([9.2, 7.0], 3.4, -90.0, 90.0, 10))
                .collect(),
            Self::Diamond => vec![[7.0, 1.6], [12.4, 7.0], [7.0, 12.4], [1.6, 7.0]],
            Self::Object => std::iter::once([2.6, 2.4])
                .chain(arc([6.8, 7.0], 4.6, -90.0, 90.0, 12))
                .chain(std::iter::once([2.6, 11.6]))
                .collect(),
            Self::Pose => vec![
                [7.0, 1.7],
                [11.8, 4.4],
                [11.8, 9.6],
                [7.0, 12.3],
                [2.2, 9.6],
                [2.2, 4.4],
            ],
        }
    }
}

/// How one pin is drawn.
pub struct PinLook {
    pub shape: PinShape,
    pub color: Color,
    /// Filled when something is plugged in, hollow when it is free.
    pub filled: bool,
    /// It takes the wire in hand: larger, and lit.
    pub fits: bool,
}

/// Draw a pin around `c`. `scale` is pixels to a unit of zoom 1.
pub fn paint_pin(p: &mut Painter, look: &PinLook, c: Pos2, scale: f32, ground: Color) {
    let mut k = PIN_SIZE / PIN_UNITS * scale;
    if look.fits {
        k *= PIN_FIT_GROW;
        p.circle_filled(c, 10.0 * scale, look.color.with_alpha(0.16));
        p.circle_filled(c, 8.0 * scale, look.color.with_alpha(0.16));
    }
    let half = PIN_UNITS * 0.5;
    let points: Vec<Pos2> = look
        .shape
        .outline()
        .into_iter()
        .map(|[x, y]| Pos2::new(c.x + (x - half) * k, c.y + (y - half) * k))
        .collect();
    let fill = if look.filled { look.color } else { ground };
    p.convex_polygon_filled(points.clone(), fill);
    p.polygon_stroke(&points, (1.8 * k).max(1.0), look.color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_of_a_node_is_a_file() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("icons");
        let known = [
            std_ids::BRANCH,
            std_ids::DELAY,
            std_ids::GATE,
            std_ids::FOR_LOOP,
            std_ids::SELECT_INT,
            std_ids::COMPARE_INT,
            std_ids::RANDOM_INT,
            std_ids::INT_TO_FLOAT,
            std_ids::PRINT,
            std_ids::SPAWN_PREFAB,
            std_ids::DESTROY_ENTITY,
            std_ids::GET_SELF,
            std_ids::EMIT_EVENT,
            EVENT_INPUT_ACTION_TYPE_ID,
            SUBGRAPH_TYPE_ID,
            ANIM_CLIP_TYPE_ID,
            ANIM_BLEND1D_TYPE_ID,
            ANIM_PLAY_ONCE_TYPE_ID,
            ANIM_IK_CHAIN_TYPE_ID,
            ANIM_PIPE_LAYER_TYPE_ID,
            ANIM_PIPE_MACHINE_TYPE_ID,
            ANIM_STATE_TYPE_ID,
            ANIM_TRANSITION_TYPE_ID,
            "var_get",
            "timeline",
        ];
        let categories = [
            "Event",
            "Flow",
            "Math",
            "Logic",
            "Text",
            "Data",
            "Spatial",
            "Gameplay",
            "Animation",
            "Other",
        ];
        let icons = known
            .iter()
            .map(|id| node_icon(id, ""))
            .chain(categories.iter().map(|c| node_icon("", c)));
        for icon in icons {
            let file = dir.join(format!("{icon}.svg"));
            assert!(file.is_file(), "{} is missing", file.display());
        }
    }

    #[test]
    fn a_pin_stays_inside_its_square() {
        for shape in [
            PinShape::Flow,
            PinShape::Circle,
            PinShape::Square,
            PinShape::Capsule,
            PinShape::Diamond,
            PinShape::Object,
            PinShape::Pose,
        ] {
            for [x, y] in shape.outline() {
                assert!(
                    (1.0..=13.0).contains(&x) && (1.0..=13.0).contains(&y),
                    "{shape:?}"
                );
            }
        }
    }
}
