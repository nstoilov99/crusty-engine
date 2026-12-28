//! The little figure of the Details panel: the skeleton from the front, with
//! the bones a node moves in color. A list of bone names says little; the
//! same bones on a body are seen at once.

use crusty_gui::math::{Color, Pos2, Rect};
use crusty_gui::paint::Painter;

use super::graph_editor_crusty::pick_of;
use super::graph_pickers::{names, GraphBone, Pick};
use crate::engine::animation::graph::{
    ANIM_PIPE_LAYER_TYPE_ID, LAYER_INCLUDE_ROOT_PROP, MASK_BONES_PROP,
};
use crate::engine::node_graph::{NodeInst, PropValue};

/// How thick a bone is, for a figure 100 pixels high: a finger, an arm or a
/// leg, the body, and the head.
const FINGER: f32 = 0.9;
const LIMB: f32 = 4.6;
const BODY: f32 = 9.0;
const HEAD: f32 = 8.5;

/// Which bones the node moves, one flag for each of `bones`; `None` for a
/// node that has nothing to do with bones.
pub(super) fn moved_bones(n: &NodeInst, bones: &[GraphBone]) -> Option<Vec<bool>> {
    let pick = pick_of(n, MASK_BONES_PROP)
        .filter(|p| matches!(p, Pick::Bone | Pick::Bones | Pick::Limb))?;
    let value = match n.properties.get(MASK_BONES_PROP) {
        Some(PropValue::Str(s)) => s.as_str(),
        _ => "",
    };
    let is_layer = n.type_id == ANIM_PIPE_LAYER_TYPE_ID;
    if value.trim().is_empty() {
        // An animation that names no bones plays on all of them.
        return Some(vec![pick == Pick::Bones && !is_layer; bones.len()]);
    }
    let chosen: Vec<bool> = bones
        .iter()
        .map(|b| names(value).any(|name| name == b.name))
        .collect();
    let without_root = is_layer
        && matches!(
            n.properties.get(LAYER_INCLUDE_ROOT_PROP),
            Some(PropValue::Bool(false))
        );
    Some(
        (0..bones.len())
            .map(|i| {
                super::graph_pickers::covered(bones, &chosen, i) || (chosen[i] && !without_root)
            })
            .collect(),
    )
}

/// The figure inside `rect`, the bones of `moved` in `color`. Draws nothing
/// for a skeleton whose bones all lie in one place.
pub(super) fn paint_figure(
    p: &mut Painter,
    rect: Rect,
    bones: &[GraphBone],
    moved: &[bool],
    color: Color,
    rest: Color,
) {
    let Some(spots) = front_view(bones, rect) else {
        return;
    };
    let unit = rect.height() / 100.0;
    let carried = bones_carried(bones);
    let top = spots.iter().map(|at| at.y).fold(f32::MAX, f32::min);
    // The colored ones last: they lie on top.
    for on in [false, true] {
        let tone = if on { color } else { rest };
        for (i, bone) in bones.iter().enumerate() {
            // What lies between two bones turns with the upper one.
            let Some(up) = bone.parent.filter(|p| *p < bones.len()) else {
                continue;
            };
            if moved.get(up) != Some(&on) {
                continue;
            }
            let (from, to) = (spots[up], spots[i]);
            let long = (to.x - from.x).hypot(to.y - from.y);
            let w = if carried[i] * 2 > bones.len() {
                BODY * unit
            } else if to.y <= top + unit && from.y > top + unit {
                HEAD * unit
            } else {
                (long * 0.3).clamp(FINGER * unit, LIMB * unit)
            };
            p.line_segment(from, to, w, tone);
            p.circle_filled(from, w * 0.5, tone);
            p.circle_filled(to, w * 0.5, tone);
        }
    }
}

/// How many bones hang from each one, itself included. More than half of all
/// of them hang from the spine: that is how it is told from an arm.
fn bones_carried(bones: &[GraphBone]) -> Vec<usize> {
    let mut carried = vec![0; bones.len()];
    for i in 0..bones.len() {
        let mut at = Some(i);
        // A broken file could name a loop of parents.
        for _ in 0..bones.len() {
            let Some(here) = at.filter(|b| *b < bones.len()) else {
                break;
            };
            carried[here] += 1;
            at = bones[here].parent;
        }
    }
    carried
}

/// Where each bone is on the screen: the body seen from the front, so its
/// right hand is on the left, as large as `rect` allows.
fn front_view(bones: &[GraphBone], rect: Rect) -> Option<Vec<Pos2>> {
    let flat: Vec<[f32; 2]> = bones.iter().map(|b| [-b.at[1], -b.at[2]]).collect();
    let range = |axis: usize| {
        flat.iter()
            .map(|at| at[axis])
            .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    let ((x0, x1), (y0, y1)) = (range(0), range(1));
    let (w, h) = (x1 - x0, y1 - y0);
    if !w.is_finite() || !h.is_finite() || h < 1e-3 {
        return None;
    }
    let k = (rect.height() / h).min(rect.width() / w.max(1e-3));
    let c = rect.center();
    Some(
        flat.iter()
            .map(|[x, y]| {
                Pos2::new(
                    c.x + (x - (x0 + x1) * 0.5) * k,
                    c.y + (y - (y0 + y1) * 0.5) * k,
                )
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::animation::graph::plan::ANIM_PLAY_ONCE_TYPE_ID;

    fn body() -> Vec<GraphBone> {
        [
            ("Hips", None, [0.0, 0.0, 1.0]),
            ("Spine", Some(0), [0.0, 0.0, 1.4]),
            ("RightHand", Some(1), [0.0, 0.5, 1.4]),
            ("LeftFoot", Some(0), [0.0, -0.1, 0.0]),
        ]
        .map(|(name, parent, at)| GraphBone {
            name: name.to_string(),
            parent,
            at,
        })
        .to_vec()
    }

    fn node(type_id: &str, bones: &str) -> NodeInst {
        NodeInst {
            id: 1,
            type_id: type_id.to_string(),
            type_version: 1,
            position: [0.0, 0.0],
            properties: [(MASK_BONES_PROP.to_string(), PropValue::Str(bones.into()))].into(),
            subgraph: None,
            title: None,
            tint: None,
        }
    }

    #[test]
    fn a_node_moves_its_bones_and_all_under_them() {
        let bones = body();
        let layer = node(ANIM_PIPE_LAYER_TYPE_ID, "Spine");
        let moved = moved_bones(&layer, &bones);
        assert_eq!(moved, Some(vec![false, true, true, false]));
        let mut under = layer;
        under
            .properties
            .insert(LAYER_INCLUDE_ROOT_PROP.into(), PropValue::Bool(false));
        let moved = moved_bones(&under, &bones);
        assert_eq!(moved, Some(vec![false, false, true, false]));
    }

    #[test]
    fn no_bones_is_the_whole_body_for_an_animation_and_nothing_for_a_layer() {
        let bones = body();
        let once = moved_bones(&node(ANIM_PLAY_ONCE_TYPE_ID, " "), &bones);
        assert_eq!(once, Some(vec![true; 4]));
        let layer = moved_bones(&node(ANIM_PIPE_LAYER_TYPE_ID, ""), &bones);
        assert_eq!(layer, Some(vec![false; 4]));
        assert_eq!(moved_bones(&node("branch", ""), &bones), None);
    }

    #[test]
    fn the_right_hand_is_on_the_left_of_a_body_seen_from_the_front() {
        let rect = Rect::from_min_max(Pos2::new(10.0, 10.0), Pos2::new(110.0, 110.0));
        let spots = front_view(&body(), rect).expect("a body has a size");
        assert!(spots[2].x < spots[1].x);
        assert!(spots[3].y > spots[0].y, "a foot is under the hips");
        assert!(spots.iter().all(|at| rect.expand(0.01).contains(*at)));
        let point = vec![body().remove(0)];
        assert!(front_view(&point, rect).is_none());
    }
}
