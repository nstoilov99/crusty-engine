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
    /// Tab strip collapsed to a corner triangle ("Hide Tabs"). The content
    /// gets the strip's row back; the triangle restores it. Persisted.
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
    /// open tabs in. At most one leaf of a tree. Persisted.
    #[cfg_attr(feature = "serde", serde(default))]
    pub strip: bool,
}

/// What an empty [`Leaf::strip`] is called where another leaf goes by its
/// first tab.
pub const STRIP: &str = "strip";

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

    /// The name of the leaf: its first tab, or [`STRIP`] for a strip with no
    /// tabs. `None` for any other empty leaf.
    pub(super) fn anchor(&self) -> Option<&str> {
        let first = self.tabs.first().map(String::as_str);
        first.or(self.strip.then_some(STRIP))
    }

    /// True for the leaf that `anchor` or one of its tabs names.
    pub(super) fn is_called(&self, name: &str) -> bool {
        self.tabs.iter().any(|t| t == name) || self.anchor() == Some(name)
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

    /// Set the hidden-tab-strip flag on the leaf containing `tab`. Returns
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

    /// True if the leaf containing `tab` has its tab strip hidden.
    pub fn tabs_hidden(&self, tab: &str) -> bool {
        match self {
            DockNode::Leaf(leaf) => leaf.tabs_hidden && leaf.tabs.iter().any(|t| t == tab),
            DockNode::Split(split) => split.first.tabs_hidden(tab) || split.second.tabs_hidden(tab),
        }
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
