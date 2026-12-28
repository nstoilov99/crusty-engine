//! The little figure of the Details panel: the skeleton from the front, with
//! the bones a node moves in color. A list of bone names says little; the
//! same bones on a body are seen at once.

use crusty_gui::math::{Color, Pos2, Rect};
use crusty_gui::paint::Painter;

use super::graph_editor_crusty::pick_of;
use super::graph_pickers::{covered, GraphBone, Pick};
use crate::engine::animation::graph::pipeline::bone_list;
use crate::engine::animation::graph::{
    ANIM_PIPE_LAYER_TYPE_ID, LAYER_INCLUDE_ROOT_PROP, MASK_BONES_PROP,
};
use crate::engine::node_graph::{NodeInst, PropValue};

/// Bones, joints and the head, for a figure 100 pixels high.
const BONE: f32 = 2.6;
const JOINT: f32 = 2.6;
/// The joint a colored part begins with. It is all there is to see of a hand
/// or a foot that ends the skeleton.
const FIRST_JOINT: f32 = 4.2;
const HEAD: f32 = 7.0;
/// A bone shorter than this is left out: fingers would be a blot.
const SHORTEST: f32 = 4.5;
/// How far arms held straight out are lowered, in degrees.
const LOWER_ARMS: f32 = 50.0;

/// Which bones the node moves, one flag for each of `bones`; `None` for a
/// node that has nothing to do with bones.
pub(super) fn moved_bones(n: &NodeInst, bones: &[GraphBone]) -> Option<Vec<bool>> {
    let pick = pick_of(n, MASK_BONES_PROP)
        .filter(|p| matches!(p, Pick::Bone | Pick::Bones | Pick::Limb))?;
    let names = bone_list(n, MASK_BONES_PROP);
    let is_layer = n.type_id == ANIM_PIPE_LAYER_TYPE_ID;
    if names.is_empty() {
        // An animation that names no bones plays on all of them.
        return Some(vec![pick == Pick::Bones && !is_layer; bones.len()]);
    }
    let chosen: Vec<bool> = bones.iter().map(|b| names.contains(&b.name)).collect();
    let without_root = is_layer
        && matches!(
            n.properties.get(LAYER_INCLUDE_ROOT_PROP),
            Some(PropValue::Bool(false))
        );
    Some(
        (0..bones.len())
            .map(|i| covered(bones, &chosen, i) || (chosen[i] && !without_root))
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
    let long = |a: Pos2, b: Pos2| (b.x - a.x).hypot(b.y - a.y);
    // What lies between two bones turns with the upper one.
    let above = |i: usize| bones[i].parent.filter(|up| *up < bones.len());
    let top = (0..bones.len()).min_by(|a, b| spots[*a].y.total_cmp(&spots[*b].y));
    // The colored ones last: they lie on top.
    for on in [false, true] {
        let tone = if on { color } else { rest };
        for i in 0..bones.len() {
            let (is_on, to) = (moved.get(i) == Some(&true), spots[i]);
            if Some(i) == top {
                if is_on == on {
                    let r = HEAD * unit;
                    p.circle_filled(Pos2::new(to.x, to.y + r), r, tone);
                }
                continue;
            }
            let up_on = above(i).map(|up| moved.get(up) == Some(&true));
            if on && is_on && up_on != Some(true) {
                p.circle_filled(to, FIRST_JOINT * unit, tone);
            }
            let Some(up) = above(i).filter(|_| up_on == Some(on)) else {
                continue;
            };
            let from = spots[up];
            if long(from, to) >= SHORTEST * unit {
                p.line_segment(from, to, BONE * unit, tone);
                p.circle_filled(from, JOINT * unit, tone);
                p.circle_filled(to, JOINT * unit, tone);
            }
        }
    }
}

/// Bone `at` and all above it, up to the root.
fn up_from(bones: &[GraphBone], at: usize) -> impl Iterator<Item = usize> + '_ {
    let up = move |i: &usize| bones[*i].parent.filter(|up| *up < bones.len());
    // A broken file could name a loop of parents.
    std::iter::successors(Some(at), up).take(bones.len())
}

/// Where each bone is on the screen: the body seen from the front, so its
/// right hand is on the left, as large as `rect` allows.
fn front_view(bones: &[GraphBone], rect: Rect) -> Option<Vec<Pos2>> {
    let mut flat: Vec<[f32; 2]> = bones.iter().map(|b| [-b.at[1], -b.at[2]]).collect();
    lower_arms(bones, &mut flat);
    let ((x0, x1), (y0, y1)) = (range(&flat, 0), range(&flat, 1));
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

fn range(flat: &[[f32; 2]], axis: usize) -> (f32, f32) {
    flat.iter()
        .map(|at| at[axis])
        .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

/// Skeletons are saved with the arms straight out, which looks like a cross.
/// Turn both down at the shoulder.
fn lower_arms(bones: &[GraphBone], flat: &mut [[f32; 2]]) {
    let (lo, hi) = range(flat, 1);
    let tall = hi - lo;
    // How many bones hang from each one, and the way to the one furthest out.
    let mut carried = vec![0; bones.len()];
    let mut far = vec![[0.0f32; 2]; bones.len()];
    for i in 0..bones.len() {
        for up in up_from(bones, i) {
            carried[up] += 1;
            let way = [flat[i][0] - flat[up][0], flat[i][1] - flat[up][1]];
            if way[0].abs() > far[up][0].abs() {
                far[up] = way;
            }
        }
    }
    // An arm: a side branch of the body that reaches far out, and not down.
    let is_arm = |i: usize| {
        let [x, y] = far[i];
        carried[i] * 2 <= bones.len() && x.abs() > tall * 0.25 && y.abs() < x.abs() * 0.5
    };
    for i in 0..bones.len() {
        let above = bones[i].parent.filter(|up| *up < bones.len());
        if !is_arm(i) || above.is_none_or(is_arm) {
            continue;
        }
        // A collar bone stays: the arm turns at its end.
        let mut under = (0..bones.len()).filter(|b| bones[*b].parent == Some(i));
        let shoulder = match (under.next(), under.next()) {
            (Some(b), None) if (flat[b][0] - flat[i][0]).abs() < tall * 0.12 => b,
            _ => i,
        };
        let [px, py] = flat[shoulder];
        let (sin, cos) = LOWER_ARMS.to_radians().sin_cos();
        let sin = sin * far[i][0].signum();
        for (b, at) in flat.iter_mut().enumerate() {
            if up_from(bones, b).any(|up| up == shoulder) {
                let (x, y) = (at[0] - px, at[1] - py);
                *at = [px + x * cos - y * sin, py + x * sin + y * cos];
            }
        }
    }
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
        // As the runtime reads it: a list of nothing, and a text saved as a
        // file name.
        let commas = moved_bones(&node(ANIM_PLAY_ONCE_TYPE_ID, " , ,"), &bones);
        assert_eq!(commas, Some(vec![true; 4]));
        let mut saved = node(ANIM_PLAY_ONCE_TYPE_ID, "");
        let hand = PropValue::Asset("RightHand".into());
        saved.properties.insert(MASK_BONES_PROP.into(), hand);
        let moved = moved_bones(&saved, &bones);
        assert_eq!(moved, Some(vec![false, false, true, false]));
    }

    #[test]
    fn the_right_hand_is_on_the_left_of_a_body_seen_from_the_front() {
        let rect = Rect::from_min_max(Pos2::new(10.0, 10.0), Pos2::new(110.0, 110.0));
        let spots = front_view(&body(), rect).expect("a body has a size");
        assert!(spots[2].x < spots[1].x);
        assert!(spots[3].y > spots[0].y, "a foot is under the hips");
        assert!(spots[2].y > spots[1].y, "an arm straight out is lowered");
        assert!(spots.iter().all(|at| rect.expand(0.01).contains(*at)));
        let point = vec![body().remove(0)];
        assert!(front_view(&point, rect).is_none());
    }
}
