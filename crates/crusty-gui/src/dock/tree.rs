/// Identifier for a tab. Just a `String` for Phase 6 — easy to author by
/// hand and easy to match in the user callback.
pub type TabId = String;

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SplitDirection {
    /// Children sit side-by-side; ratio is the fraction of horizontal
    /// space the first child gets.
    Horizontal,
    /// Children are stacked vertically; ratio is the fraction of vertical
    /// space the first child gets.
    Vertical,
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug)]
pub enum DockNode {
    Split(Split),
    Leaf(Leaf),
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug)]
pub struct Split {
    pub direction: SplitDirection,
    pub ratio: f32,
    pub first: Box<DockNode>,
    pub second: Box<DockNode>,
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug)]
pub struct Leaf {
    pub tabs: Vec<TabId>,
    pub active: usize,
    /// Tab bar collapsed to a corner triangle ("Hide Tabs"). The content
    /// gets the bar's row back; the triangle restores it. Persisted.
    #[cfg_attr(feature = "serde", serde(default))]
    pub tabs_hidden: bool,
    /// The whole leaf is folded away: it takes no space and its neighbour
    /// gets the room, but its tabs stay in the tree. Bringing one of them to
    /// the front ([`DockNode::activate_tab`]) shows it again. Persisted.
    #[cfg_attr(feature = "serde", serde(default))]
    pub collapsed: bool,
    /// The host draws this leaf's tab bar in a row of its own
    /// ([`DockArea::strip`](crate::dock::DockArea::strip)). The leaf keeps
    /// its place when its last tab goes, so the row always has a panel to
    /// open tabs in. At most one leaf of a tree:
    /// [`DockArea::show`](crate::dock::DockArea::show) keeps the first mark in
    /// traversal order and clears any other. Persisted.
    #[cfg_attr(feature = "serde", serde(default))]
    pub strip: bool,
}

/// The leaf a carried tab is dropped in: the one holding a tab, or the strip
/// while it has no tabs. In the drop-target path (`dock/drop/<name>/…`) a
/// leaf goes by its first tab and the strip without tabs by `strip`; that is
/// the only place the word stands for the leaf.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum DropTarget {
    Tab(TabId),
    Strip,
}

impl DropTarget {
    /// The segment of the drop-target path.
    pub(super) fn name(&self) -> &str {
        match self {
            DropTarget::Tab(tab) => tab,
            DropTarget::Strip => "strip",
        }
    }
}

impl Leaf {
    pub fn new(tabs: Vec<TabId>, active: usize) -> Self {
        Self {
            tabs,
            active,
            tabs_hidden: false,
            collapsed: false,
            strip: false,
        }
    }

    /// What a drop in this leaf targets. `None` for an empty leaf that is not
    /// the strip.
    pub(super) fn drop_target(&self) -> Option<DropTarget> {
        match self.tabs.first() {
            Some(tab) => Some(DropTarget::Tab(tab.clone())),
            None => self.strip.then_some(DropTarget::Strip),
        }
    }

    /// True for the leaf `target` names: the one holding the tab, or the
    /// strip.
    pub(super) fn is_target(&self, target: &DropTarget) -> bool {
        match target {
            DropTarget::Tab(tab) => self.tabs.contains(tab),
            DropTarget::Strip => self.strip,
        }
    }

    /// Append `tab` and make it the active tab, unfolding the leaf.
    pub fn push_active(&mut self, tab: impl Into<TabId>) {
        self.insert_active(self.tabs.len(), tab);
    }

    /// Put `tab` at `index` and make it the active tab, unfolding the leaf.
    pub fn insert_active(&mut self, index: usize, tab: impl Into<TabId>) {
        self.tabs.insert(index, tab.into());
        self.active = index;
        self.collapsed = false;
    }
}

impl DockNode {
    pub fn leaf(tab: impl Into<TabId>) -> Self {
        DockNode::Leaf(Leaf::new(vec![tab.into()], 0))
    }

    pub fn tabs(tabs: impl IntoIterator<Item = TabId>) -> Self {
        DockNode::Leaf(Leaf::new(tabs.into_iter().collect(), 0))
    }

    pub fn split_h(ratio: f32, first: DockNode, second: DockNode) -> Self {
        DockNode::Split(Split {
            direction: SplitDirection::Horizontal,
            ratio: ratio.clamp(0.05, 0.95),
            first: Box::new(first),
            second: Box::new(second),
        })
    }

    pub fn split_v(ratio: f32, first: DockNode, second: DockNode) -> Self {
        DockNode::Split(Split {
            direction: SplitDirection::Vertical,
            ratio: ratio.clamp(0.05, 0.95),
            first: Box::new(first),
            second: Box::new(second),
        })
    }

    /// Append every tab id in the tree to `out`, in left-to-right traversal
    /// order. Lets a host build a "Window" menu of what's currently docked.
    pub fn collect_tabs(&self, out: &mut Vec<TabId>) {
        match self {
            DockNode::Leaf(leaf) => out.extend(leaf.tabs.iter().cloned()),
            DockNode::Split(split) => {
                split.first.collect_tabs(out);
                split.second.collect_tabs(out);
            }
        }
    }

    /// True if `tab` appears anywhere in the tree.
    pub fn contains_tab(&self, tab: &str) -> bool {
        match self {
            DockNode::Leaf(leaf) => leaf.tabs.iter().any(|t| t == tab),
            DockNode::Split(split) => {
                split.first.contains_tab(tab) || split.second.contains_tab(tab)
            }
        }
    }

    /// True if `a` and `b` are tabs of one leaf.
    pub fn share_leaf(&self, a: &str, b: &str) -> bool {
        match self {
            DockNode::Leaf(_) => self.contains_tab(a) && self.contains_tab(b),
            DockNode::Split(split) => split.first.share_leaf(a, b) || split.second.share_leaf(a, b),
        }
    }

    /// Re-open a previously-closed panel by adding it as the active tab of the
    /// least-crowded leaf (fewest tabs), so reopened panels spread out instead
    /// of piling into one narrow column. No-op if it's already present. If the
    /// tree is a single empty leaf, the tab becomes its sole content.
    pub fn add_tab(&mut self, tab: impl Into<TabId>) {
        let tab = tab.into();
        if self.contains_tab(&tab) {
            return;
        }
        match self.smallest_leaf_mut() {
            Some(leaf) => leaf.push_active(tab),
            None => *self = DockNode::leaf(tab),
        }
    }

    /// Make `tab` the active (front) tab of whichever leaf holds it and
    /// unfold that leaf, so re-opening an already-docked panel surfaces it
    /// instead of doing nothing. Returns `true` if the tab was found.
    pub fn activate_tab(&mut self, tab: &str) -> bool {
        match self {
            DockNode::Leaf(leaf) => {
                if let Some(i) = leaf.tabs.iter().position(|t| t == tab) {
                    leaf.active = i;
                    leaf.collapsed = false;
                    true
                } else {
                    false
                }
            }
            DockNode::Split(split) => {
                split.first.activate_tab(tab) || split.second.activate_tab(tab)
            }
        }
    }

    /// Set the hidden-tab-bar flag on the leaf containing `tab`. Returns
    /// `true` if the leaf was found.
    pub fn set_tabs_hidden(&mut self, tab: &str, hidden: bool) -> bool {
        match self {
            DockNode::Leaf(leaf) => {
                if leaf.tabs.iter().any(|t| t == tab) {
                    leaf.tabs_hidden = hidden;
                    true
                } else {
                    false
                }
            }
            DockNode::Split(split) => {
                split.first.set_tabs_hidden(tab, hidden)
                    || split.second.set_tabs_hidden(tab, hidden)
            }
        }
    }

    /// True if the leaf containing `tab` has its tab bar hidden.
    pub fn tabs_hidden(&self, tab: &str) -> bool {
        match self {
            DockNode::Leaf(leaf) => leaf.tabs_hidden && leaf.tabs.iter().any(|t| t == tab),
            DockNode::Split(split) => split.first.tabs_hidden(tab) || split.second.tabs_hidden(tab),
        }
    }

    /// True for a leaf with no tabs that is not the strip: the one node a
    /// tree does not keep.
    pub fn is_disposable_leaf(&self) -> bool {
        matches!(self, DockNode::Leaf(leaf) if leaf.tabs.is_empty() && !leaf.strip)
    }

    /// Take out every empty leaf that is not the strip and close up its
    /// split, as [`close_tab`](Self::close_tab) does for the leaf it empties.
    /// A tree of nothing but empty leaves is left as one.
    pub fn prune_empty_leaves(&mut self) {
        let DockNode::Split(split) = self else {
            return;
        };
        split.first.prune_empty_leaves();
        split.second.prune_empty_leaves();
        let survivor = if split.first.is_disposable_leaf() {
            &mut split.second
        } else if split.second.is_disposable_leaf() {
            &mut split.first
        } else {
            return;
        };
        *self = std::mem::replace(survivor, DockNode::tabs([]));
    }

    /// The leaf with `tab` in it.
    pub fn leaf_of(&self, tab: &str) -> Option<&Leaf> {
        match self {
            DockNode::Leaf(leaf) => leaf.tabs.iter().any(|t| t == tab).then_some(leaf),
            DockNode::Split(split) => split
                .first
                .leaf_of(tab)
                .or_else(|| split.second.leaf_of(tab)),
        }
    }

    /// The leaf marked [`Leaf::strip`], the first in traversal order.
    pub fn strip_leaf(&self) -> Option<&Leaf> {
        match self {
            DockNode::Leaf(leaf) => leaf.strip.then_some(leaf),
            DockNode::Split(split) => split
                .first
                .strip_leaf()
                .or_else(|| split.second.strip_leaf()),
        }
    }

    /// [`strip_leaf`](Self::strip_leaf), to change it.
    pub fn strip_leaf_mut(&mut self) -> Option<&mut Leaf> {
        match self {
            DockNode::Leaf(leaf) => leaf.strip.then_some(leaf),
            DockNode::Split(split) => {
                let second = &mut split.second;
                let first = split.first.strip_leaf_mut();
                first.or_else(|| second.strip_leaf_mut())
            }
        }
    }

    /// Keep the rule on [`Leaf::strip`]: the first marked leaf in traversal
    /// order is the strip, and the mark comes off any other.
    pub(super) fn keep_one_strip(&mut self) {
        fn walk(node: &mut DockNode, found: &mut bool) {
            match node {
                DockNode::Leaf(leaf) => {
                    leaf.strip &= !*found;
                    *found |= leaf.strip;
                }
                DockNode::Split(split) => {
                    walk(&mut split.first, found);
                    walk(&mut split.second, found);
                }
            }
        }
        walk(self, &mut false);
    }

    /// True when nothing under this node takes any space.
    pub fn is_collapsed(&self) -> bool {
        match self {
            DockNode::Leaf(leaf) => leaf.collapsed,
            DockNode::Split(split) => split.first.is_collapsed() && split.second.is_collapsed(),
        }
    }

    /// Unfold every leaf.
    pub(super) fn expand_all(&mut self) {
        match self {
            DockNode::Leaf(leaf) => leaf.collapsed = false,
            DockNode::Split(split) => {
                split.first.expand_all();
                split.second.expand_all();
            }
        }
    }

    /// True when `tab` can be seen: it is in front in a leaf that is not
    /// folded away.
    pub fn is_tab_showing(&self, tab: &str) -> bool {
        match self {
            DockNode::Leaf(leaf) => {
                !leaf.collapsed && leaf.tabs.get(leaf.active).is_some_and(|t| t == tab)
            }
            DockNode::Split(split) => {
                split.first.is_tab_showing(tab) || split.second.is_tab_showing(tab)
            }
        }
    }

    /// The leaf with the fewest tabs (ties broken left-to-right), or `None` if
    /// the tree somehow has no leaves.
    fn smallest_leaf_mut(&mut self) -> Option<&mut Leaf> {
        match self {
            DockNode::Leaf(leaf) => Some(leaf),
            DockNode::Split(split) => {
                let a = split.first.smallest_leaf_mut();
                let b = split.second.smallest_leaf_mut();
                match (a, b) {
                    (Some(a), Some(b)) => {
                        if b.tabs.len() < a.tabs.len() {
                            Some(b)
                        } else {
                            Some(a)
                        }
                    }
                    (a, b) => a.or(b),
                }
            }
        }
    }
}

#[cfg(test)]
mod prune_tests {
    use super::*;

    fn tabs(node: &DockNode) -> Vec<TabId> {
        let mut out = Vec::new();
        node.collect_tabs(&mut out);
        out
    }

    #[test]
    fn empty_leaves_go_and_the_strip_stays() {
        let mut strip = Leaf::new(vec![], 0);
        strip.strip = true;
        let mut tree = DockNode::split_h(
            0.5,
            DockNode::split_v(0.5, DockNode::tabs([]), DockNode::leaf("a")),
            DockNode::split_v(0.5, DockNode::Leaf(strip), DockNode::tabs([])),
        );
        tree.prune_empty_leaves();
        let DockNode::Split(split) = &tree else {
            panic!("the strip and `a` stay, got {tree:?}")
        };
        assert_eq!(tabs(&split.first), ["a"]);
        assert!(matches!(&*split.second, DockNode::Leaf(leaf) if leaf.strip));
    }

    #[test]
    fn a_tree_of_empty_leaves_is_one_empty_leaf() {
        let mut tree = DockNode::split_h(0.5, DockNode::tabs([]), DockNode::tabs([]));
        tree.prune_empty_leaves();
        assert!(tree.is_disposable_leaf());
    }

    #[test]
    fn only_the_first_mark_stays() {
        let marked = |tab: &str| {
            let mut leaf = Leaf::new(vec![tab.into()], 0);
            leaf.strip = true;
            DockNode::Leaf(leaf)
        };
        let mut tree = DockNode::split_h(
            0.5,
            DockNode::leaf("a"),
            DockNode::split_v(0.5, marked("b"), marked("c")),
        );
        tree.keep_one_strip();
        let DockNode::Split(split) = &tree else {
            unreachable!("the tree keeps its shape")
        };
        let DockNode::Split(inner) = &*split.second else {
            unreachable!("the tree keeps its shape")
        };
        assert!(matches!(&*inner.first, DockNode::Leaf(leaf) if leaf.strip));
        assert!(matches!(&*inner.second, DockNode::Leaf(leaf) if !leaf.strip));
    }

    #[test]
    fn the_strip_without_tabs_is_a_drop_target_of_its_own() {
        let mut strip = Leaf::new(vec![], 0);
        strip.strip = true;
        let named = Leaf::new(vec!["strip".into()], 0);
        assert_eq!(strip.drop_target(), Some(DropTarget::Strip));
        assert_eq!(named.drop_target(), Some(DropTarget::Tab("strip".into())));
        assert!(!named.is_target(&DropTarget::Strip));
        assert!(!strip.is_target(&DropTarget::Tab("strip".into())));
        assert_eq!(Leaf::new(vec![], 0).drop_target(), None);
    }
}

#[cfg(all(test, feature = "serde"))]
mod tests {
    use super::*;

    #[test]
    fn dock_tree_json_round_trip() {
        let tree = DockNode::split_h(
            0.25,
            DockNode::leaf("Hierarchy"),
            DockNode::tabs(vec!["Console".into(), "Profiler".into()]),
        );
        let json = serde_json::to_string(&tree).unwrap();
        let back: DockNode = serde_json::from_str(&json).unwrap();
        assert_eq!(
            serde_json::to_string(&back).unwrap(),
            json,
            "tree should survive a JSON round trip unchanged"
        );
    }
}
