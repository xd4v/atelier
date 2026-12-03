//! A space's panes (decisions.md §6 Space): a tree of splits, each dividing its area between two
//! children at a ratio. Pure: the app draws it, M1.5 saves it, the MCP server will drive it.

/// A pane, unique within its space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PaneId(pub u64);

/// A split, unique within its space: what a divider drags.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SplitId(pub u64);

/// How a split divides its area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Side by side: split right (⌘D).
    Row,
    /// Stacked: split down (⇧⌘D).
    Column,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Pane(PaneId),
    Split(Split),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    pub id: SplitId,
    pub axis: Axis,
    /// The first child's share of the area, between `MIN_RATIO` and `1 - MIN_RATIO`.
    pub ratio: f32,
    pub first: Box<Node>,
    pub second: Box<Node>,
}

/// The smallest share a ratio gives either side, so no pane can vanish into a divider.
pub const MIN_RATIO: f32 = 0.05;

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    root: Node,
    focused: PaneId,
    next_id: u64,
}

impl Default for Layout {
    /// One pane.
    fn default() -> Layout {
        Layout { root: Node::Pane(PaneId(0)), focused: PaneId(0), next_id: 1 }
    }
}

impl Layout {
    pub fn root(&self) -> &Node {
        &self.root
    }

    pub fn focused(&self) -> PaneId {
        self.focused
    }

    /// Every pane, in reading order: left to right, top to bottom.
    pub fn panes(&self) -> Vec<PaneId> {
        let mut panes = Vec::new();
        self.root.collect(&mut panes);
        panes
    }

    /// Focuses a pane of this space; `false` if it is not one.
    pub fn focus(&mut self, pane: PaneId) -> bool {
        let found = self.panes().contains(&pane);
        if found {
            self.focused = pane;
        }
        found
    }

    /// Splits the focused pane in two along `axis`; the new pane, after it, takes the focus.
    pub fn split(&mut self, axis: Axis) -> PaneId {
        let (pane, split) = (PaneId(self.next_id), SplitId(self.next_id + 1));
        self.next_id += 2;
        let slot = self.root.find(self.focused).expect("the focused pane is always in the tree");
        let old = std::mem::replace(slot, Node::Pane(pane));
        *slot = Node::Split(Split {
            id: split,
            axis,
            ratio: 0.5,
            first: Box::new(old),
            second: Box::new(Node::Pane(pane)),
        });
        self.focused = pane;
        pane
    }

    /// Closes a pane: its sibling takes the whole of their split. The last pane stays; `false` then,
    /// or when the pane is not in this space.
    pub fn close(&mut self, pane: PaneId) -> bool {
        let Some(heir) = self.root.remove(pane) else { return false };
        if self.focused == pane {
            self.focused = heir;
        }
        true
    }

    /// Sets a split's ratio, kept within `MIN_RATIO` of either end.
    pub fn set_ratio(&mut self, split: SplitId, ratio: f32) {
        if let Some(found) = self.root.split_mut(split) {
            found.ratio = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
        }
    }
}

impl Node {
    fn collect(&self, panes: &mut Vec<PaneId>) {
        match self {
            Node::Pane(pane) => panes.push(*pane),
            Node::Split(split) => {
                split.first.collect(panes);
                split.second.collect(panes);
            }
        }
    }

    /// The first pane in reading order.
    fn first_pane(&self) -> PaneId {
        match self {
            Node::Pane(pane) => *pane,
            Node::Split(split) => split.first.first_pane(),
        }
    }

    fn contains(&self, pane: PaneId) -> bool {
        match self {
            Node::Pane(p) => *p == pane,
            Node::Split(split) => split.first.contains(pane) || split.second.contains(pane),
        }
    }

    fn has_split(&self, id: SplitId) -> bool {
        match self {
            Node::Pane(_) => false,
            Node::Split(split) => split.id == id || split.first.has_split(id) || split.second.has_split(id),
        }
    }

    // Each step decides where the target is with read-only checks first, then takes one mutable
    // borrow down that path.
    fn find(&mut self, pane: PaneId) -> Option<&mut Node> {
        let here = matches!(self, Node::Pane(p) if *p == pane);
        let in_first = matches!(self, Node::Split(split) if split.first.contains(pane));
        if here {
            return Some(self);
        }
        let Node::Split(split) = self else { return None };
        if in_first { split.first.find(pane) } else { split.second.find(pane) }
    }

    fn split_mut(&mut self, id: SplitId) -> Option<&mut Split> {
        let here = matches!(self, Node::Split(split) if split.id == id);
        let in_first = matches!(self, Node::Split(split) if split.first.has_split(id));
        let Node::Split(split) = self else { return None };
        if here {
            Some(split)
        } else if in_first {
            split.first.split_mut(id)
        } else {
            split.second.split_mut(id)
        }
    }

    /// Removes `pane`, putting its sibling in place of their split. Returns the first pane of that
    /// sibling, which inherits the focus if the closed pane had it.
    fn remove(&mut self, pane: PaneId) -> Option<PaneId> {
        let Node::Split(split) = self else { return None };
        let is = |node: &Node| matches!(node, Node::Pane(p) if *p == pane);
        let sibling = if is(&split.first) {
            std::mem::replace(&mut *split.second, Node::Pane(pane))
        } else if is(&split.second) {
            std::mem::replace(&mut *split.first, Node::Pane(pane))
        } else {
            return match split.first.remove(pane) {
                Some(heir) => Some(heir),
                None => split.second.remove(pane),
            };
        };
        let heir = sibling.first_pane();
        *self = sibling;
        Some(heir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(layout: &Layout) -> Vec<u64> {
        layout.panes().into_iter().map(|p| p.0).collect()
    }

    fn root_split(layout: &Layout) -> &Split {
        match layout.root() {
            Node::Split(split) => split,
            Node::Pane(_) => panic!("expected a split"),
        }
    }

    #[test]
    fn a_space_starts_with_one_focused_pane() {
        let layout = Layout::default();
        assert_eq!((ids(&layout), layout.focused()), (vec![0], PaneId(0)));
    }

    #[test]
    fn splitting_halves_the_focused_pane_and_focuses_the_new_one() {
        let mut layout = Layout::default();
        let right = layout.split(Axis::Row);
        assert_eq!((ids(&layout), layout.focused()), (vec![0, right.0], right));
        let split = root_split(&layout);
        assert_eq!((split.axis, split.ratio), (Axis::Row, 0.5));
    }

    #[test]
    fn reading_order_follows_nested_splits() {
        let mut layout = Layout::default();
        let right = layout.split(Axis::Row);
        assert!(layout.focus(PaneId(0)));
        let below = layout.split(Axis::Column);
        // The left column (0 above `below`), then the right pane.
        assert_eq!(ids(&layout), vec![0, below.0, right.0]);
        assert!(!layout.focus(PaneId(99)));
    }

    #[test]
    fn closing_gives_the_sibling_the_whole_split() {
        let mut layout = Layout::default();
        let right = layout.split(Axis::Row);
        let below = layout.split(Axis::Column);
        assert!(layout.close(right));
        assert_eq!(ids(&layout), vec![0, below.0]);
        assert_eq!(layout.focused(), below, "the pane that took its place has the focus");
        assert_eq!(root_split(&layout).axis, Axis::Row);

        assert!(layout.close(PaneId(0)));
        assert_eq!((ids(&layout), layout.focused()), (vec![below.0], below));
        assert!(!layout.close(below), "the last pane stays");
        assert!(!layout.close(PaneId(42)));
    }

    #[test]
    fn closing_an_unfocused_pane_keeps_the_focus() {
        let mut layout = Layout::default();
        let right = layout.split(Axis::Row);
        assert!(layout.close(PaneId(0)));
        assert_eq!(layout.focused(), right);
    }

    #[test]
    fn ratios_stay_away_from_the_edges() {
        let mut layout = Layout::default();
        layout.split(Axis::Row);
        let id = root_split(&layout).id;
        layout.set_ratio(id, 0.3);
        assert_eq!(root_split(&layout).ratio, 0.3);
        layout.set_ratio(id, 0.0);
        assert_eq!(root_split(&layout).ratio, MIN_RATIO);
        layout.set_ratio(id, 2.0);
        assert_eq!(root_split(&layout).ratio, 1.0 - MIN_RATIO);
        layout.set_ratio(SplitId(77), 0.5);
        assert_eq!(root_split(&layout).ratio, 1.0 - MIN_RATIO);
    }

    #[test]
    fn ids_are_never_reused() {
        let mut layout = Layout::default();
        let first = layout.split(Axis::Row);
        assert!(layout.close(first));
        let second = layout.split(Axis::Row);
        assert_ne!(first, second);
    }
}
