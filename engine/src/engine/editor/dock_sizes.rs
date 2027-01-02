//! How wide the side panels of a layout that comes with the editor are, and how high each
//! panel of the bottom dock is.

use super::dock_crusty::{bottom_leaf, tab_id};
use super::dock_layout::EditorTab;
use crusty_gui::dock::{DockNode, SplitDirection, SPLITTER_THICKNESS};
use crusty_gui::math::Vec2;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

/// The widths of the window in which the side panels are as wide as their rows need. In a
/// narrower one the documents need the room, in a wider one there is more for everybody.
const ROWS_COUNT: RangeInclusive<f32> = 1200.0..=1700.0;
/// The Hierarchy and the Variables: names.
const LIST_W: f32 = 216.0;
/// The Inspector and the Details: a label and three number fields.
const DETAILS_W: f32 = 352.0;

/// How much of the height the bottom panel leaves to the rest.
pub(super) const ABOVE_BOTTOM: f32 = 0.73;
/// The Profiler shows rows of time over each other: its share of the window, and its height
/// in a low one.
const PROFILER_SHARE: f32 = 0.45;
const PROFILER_H: f32 = 320.0;
/// What stays above the Profiler in any case.
const ABOVE_PROFILER: f32 = 216.0;

const HALF_SPLITTER: f32 = SPLITTER_THICKNESS * 0.5;

/// Where the two splits of `left | (documents | right)` are, in a window this wide. `shares`
/// are those that count when the widths of the rows do not.
pub(super) fn side_ratios(window: f32, shares: (f32, f32)) -> (f32, f32) {
    if !ROWS_COUNT.contains(&window) {
        return shares;
    }
    let left = LIST_W + HALF_SPLITTER;
    let rest = window - left - HALF_SPLITTER;
    (left / window, 1.0 - (DETAILS_W + HALF_SPLITTER) / rest)
}

/// Kept with a tree of panels.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct PanelSizes {
    /// The width of the window that the side panels were made for. `None` in a file from
    /// before, and for a layout of the user's own: they stay as they are.
    #[serde(default)]
    pub made_for: Option<f32>,
    /// The panel in front of the bottom dock. The split above it has its height.
    #[serde(default)]
    front: Option<String>,
    /// How much of the height the others left above them when they were in front.
    #[serde(default)]
    above: BTreeMap<String, f32>,
}

impl PanelSizes {
    pub fn made_for(window: f32) -> Self {
        let made_for = Some(window);
        Self {
            made_for,
            ..Self::default()
        }
    }

    /// Side panels that nobody moved get the widths for this window. `made` is the tree as it
    /// comes with the editor, for the width of a window.
    pub fn fit_width(&mut self, tree: &mut DockNode, window: f32, made: impl Fn(f32) -> DockNode) {
        if let Some(old) = self.made_for.filter(|old| *old != window) {
            move_untouched(tree, &made(old), &made(window));
            self.made_for = Some(window);
        }
    }

    /// Gives the panel that came to the front of the bottom dock its own height, in a dock
    /// `dock_h` high.
    pub fn fit_height(&mut self, tree: &mut DockNode, window_h: f32, dock_h: f32) {
        let front = bottom_leaf(tree).and_then(|leaf| leaf.tabs.get(leaf.active));
        let Some(front) = front.filter(|tab| self.front.as_ref() != Some(tab)) else {
            return;
        };
        let front = front.clone();
        let Some((ratio, room)) = split_above(tree, dock_h, &front) else {
            // Not below the rest: its height is that of its neighbours.
            self.front = None;
            return;
        };
        // The first one seen keeps what it has.
        if let Some(old) = self.front.replace(front.clone()) {
            self.above.insert(old, *ratio);
            let own = self.above.get(&front).copied();
            *ratio = own.unwrap_or_else(|| self.first_time(&front, *ratio, window_h, room));
        }
    }

    /// What `tab` leaves above it when it comes to the front for the first time, in a split
    /// `room` high in which the last one left `now`.
    fn first_time(&self, tab: &str, now: f32, window_h: f32, room: f32) -> f32 {
        let profiler = tab_id(&EditorTab::Profiler);
        if tab == profiler {
            let wanted = (window_h * PROFILER_SHARE).max(PROFILER_H);
            let above = room - wanted - HALF_SPLITTER;
            let above = above.max(ABOVE_PROFILER + HALF_SPLITTER);
            // Where even that is not there it is as high as the last one.
            return (above / room.max(1.0)).min(now);
        }
        // The lists are as high as each other until the user makes one higher.
        let lists = self.above.iter().filter(|(other, _)| **other != profiler);
        let list = lists.map(|(_, above)| *above).next();
        list.unwrap_or(ABOVE_BOTTOM)
    }
}

/// Moves the splits between panels side by side that are where `old` has them to where `new`
/// has them.
fn move_untouched(tree: &mut DockNode, old: &DockNode, new: &DockNode) {
    let (DockNode::Split(split), DockNode::Split(old), DockNode::Split(new)) = (tree, old, new)
    else {
        return;
    };
    if split.direction != old.direction {
        return;
    }
    let is_untouched = (split.ratio - old.ratio).abs() < 1e-4;
    if split.direction == SplitDirection::Horizontal && is_untouched {
        split.ratio = new.ratio;
    }
    move_untouched(&mut split.first, &old.first, &new.first);
    move_untouched(&mut split.second, &old.second, &new.second);
}

/// The ratio of the split that has the leaf of `tab` as its lower part, and the height of that
/// split when `node` is `height` high.
fn split_above<'a>(node: &'a mut DockNode, height: f32, tab: &str) -> Option<(&'a mut f32, f32)> {
    let DockNode::Split(split) = node else {
        return None;
    };
    let (mut first, mut second) = (height, height);
    if split.direction == SplitDirection::Vertical {
        if matches!(&*split.second, DockNode::Leaf(leaf) if leaf.tabs.iter().any(|t| t == tab)) {
            return Some((&mut split.ratio, height));
        }
        first = height * split.ratio - HALF_SPLITTER;
        second = height - first - SPLITTER_THICKNESS;
    }
    split_above(&mut split.first, first, tab)
        .or_else(|| split_above(&mut split.second, second, tab))
}

/// The window and the height of the dock in it, as they were last drawn.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Room {
    pub window: Vec2,
    pub dock_h: f32,
}
