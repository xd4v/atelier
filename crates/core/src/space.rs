//! A space's panes (decisions.md §6 Space): a tree of splits, each dividing its area between two
//! children at a ratio. Pure: the app draws it, M1.5 saves it, the MCP server will drive it.

use std::collections::BTreeMap;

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

/// How far one press of a resize key moves a divider, as a share of its split.
pub const NUDGE: f32 = 0.05;

/// A way to move from the focused pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// A pane's place in its space, as shares of the whole (0 to 1 on each side).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    root: Node,
    focused: PaneId,
    next_id: u64,
    /// Names given to panes (⌘R); a pane without one shows its program.
    names: BTreeMap<PaneId, String>,
}

impl Default for Layout {
    /// One pane.
    fn default() -> Layout {
        Layout { root: Node::Pane(PaneId(0)), focused: PaneId(0), next_id: 1, names: BTreeMap::new() }
    }
}

impl Layout {
    /// A layout rebuilt from a saved tree: duplicate ids are refused, ratios kept in range, a
    /// focus on a pane that is not there moves to the first pane, and names are kept only for
    /// panes that are.
    pub fn restore(mut root: Node, focused: PaneId, mut names: BTreeMap<PaneId, String>) -> Result<Layout, String> {
        let mut panes = Vec::new();
        let mut splits = Vec::new();
        root.ids(&mut panes, &mut splits);
        let unique = |ids: &mut Vec<u64>| {
            ids.sort_unstable();
            ids.windows(2).all(|pair| pair[0] != pair[1])
        };
        let (mut pane_ids, mut split_ids): (Vec<u64>, Vec<u64>) =
            (panes.iter().map(|p| p.0).collect(), splits.iter().map(|s| s.0).collect());
        if !unique(&mut pane_ids) || !unique(&mut split_ids) {
            return Err("a pane or a split appears twice".into());
        }
        root.clamp_ratios();
        names.retain(|pane, name| panes.contains(pane) && !name.trim().is_empty());
        let focused = if panes.contains(&focused) { focused } else { panes[0] };
        let next_id = pane_ids.iter().chain(&split_ids).max().map_or(0, |max| max + 1);
        Ok(Layout { root, focused, next_id, names })
    }

    /// Every pane's name, by pane.
    pub fn names(&self) -> &BTreeMap<PaneId, String> {
        &self.names
    }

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

    /// An id for a pane not in the layout yet (a run kept out of view): never given to another.
    pub fn reserve(&mut self) -> PaneId {
        let pane = PaneId(self.next_id);
        self.next_id += 1;
        pane
    }

    /// Puts `pane` (reserved) beside `target`, after it along `axis`, sharing its place evenly;
    /// focus stays where it was. `false` if `target` is not here or `pane` already is.
    pub fn place_beside(&mut self, target: PaneId, pane: PaneId, axis: Axis) -> bool {
        if self.root.contains(pane) {
            return false;
        }
        let split = SplitId(self.next_id);
        let Some(slot) = self.root.find(target) else { return false };
        let old = std::mem::replace(slot, Node::Pane(pane));
        *slot = Node::Split(Split {
            id: split,
            axis,
            ratio: 0.5,
            first: Box::new(old),
            second: Box::new(Node::Pane(pane)),
        });
        self.next_id += 1;
        true
    }

    /// Closes a pane: its sibling takes the whole of their split. The last pane stays; `false` then,
    /// or when the pane is not in this space.
    pub fn close(&mut self, pane: PaneId) -> bool {
        let Some(heir) = self.root.remove(pane) else { return false };
        self.names.remove(&pane);
        if self.focused == pane {
            self.focused = heir;
        }
        true
    }

    /// Each pane's place, as shares of the whole space.
    pub fn rects(&self) -> Vec<(PaneId, Rect)> {
        let mut rects = Vec::new();
        self.root.place(Rect { x: 0.0, y: 0.0, width: 1.0, height: 1.0 }, &mut rects);
        rects
    }

    /// Focuses the nearest pane on one side of the focused one: of those on that side, the closest,
    /// then the one overlapping it most, then the first in reading order. `false` if none.
    pub fn focus_toward(&mut self, direction: Direction) -> bool {
        const EPSILON: f32 = 1e-4;
        let rects = self.rects();
        let Some(&(_, from)) = rects.iter().find(|(pane, _)| *pane == self.focused) else { return false };
        let overlap = |a: f32, a_len: f32, b: f32, b_len: f32| (a + a_len).min(b + b_len) - a.max(b);
        let best = rects
            .iter()
            .enumerate()
            .filter(|(_, (pane, _))| *pane != self.focused)
            .filter_map(|(order, (pane, to))| {
                let (gap, shared) = match direction {
                    Direction::Left => (from.x - (to.x + to.width), overlap(from.y, from.height, to.y, to.height)),
                    Direction::Right => (to.x - (from.x + from.width), overlap(from.y, from.height, to.y, to.height)),
                    Direction::Up => (from.y - (to.y + to.height), overlap(from.x, from.width, to.x, to.width)),
                    Direction::Down => (to.y - (from.y + from.height), overlap(from.x, from.width, to.x, to.width)),
                };
                (gap > -EPSILON && shared > EPSILON).then_some((gap, shared, order, *pane))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1)).then(a.2.cmp(&b.2)));
        match best {
            Some((_, _, _, pane)) => {
                self.focused = pane;
                true
            }
            None => false,
        }
    }

    /// Moves the nearest divider of the focused pane that runs across `direction`, one `NUDGE` that
    /// way. `false` if the pane has no such divider.
    pub fn nudge(&mut self, direction: Direction) -> bool {
        let (axis, delta) = match direction {
            Direction::Left => (Axis::Row, -NUDGE),
            Direction::Right => (Axis::Row, NUDGE),
            Direction::Up => (Axis::Column, -NUDGE),
            Direction::Down => (Axis::Column, NUDGE),
        };
        let mut path = Vec::new();
        self.root.path_to(self.focused, &mut path);
        let Some((id, ratio)) =
            path.iter().rev().find(|(_, split_axis, _)| *split_axis == axis).map(|(id, _, r)| (*id, *r))
        else {
            return false;
        };
        self.set_ratio(id, ratio + delta);
        true
    }

    /// Gives every pane along each axis the same share, through nested splits on that axis.
    pub fn even_out(&mut self) {
        self.root.even_out();
    }

    /// Names a pane; an empty name clears it.
    pub fn rename(&mut self, pane: PaneId, name: &str) {
        match name.trim() {
            "" => self.names.remove(&pane),
            name => self.names.insert(pane, name.to_string()),
        };
    }

    pub fn name(&self, pane: PaneId) -> Option<&str> {
        self.names.get(&pane).map(String::as_str)
    }

    /// Sets a split's ratio, kept within `MIN_RATIO` of either end.
    pub fn set_ratio(&mut self, split: SplitId, ratio: f32) {
        if let Some(found) = self.root.split_mut(split) {
            found.ratio = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
        }
    }
}

impl Split {
    /// The rects of its two children within its own.
    fn divide(&self, rect: Rect) -> (Rect, Rect) {
        match self.axis {
            Axis::Row => {
                let first = rect.width * self.ratio;
                (Rect { width: first, ..rect }, Rect { x: rect.x + first, width: rect.width - first, ..rect })
            }
            Axis::Column => {
                let first = rect.height * self.ratio;
                (Rect { height: first, ..rect }, Rect { y: rect.y + first, height: rect.height - first, ..rect })
            }
        }
    }
}

impl Node {
    fn ids(&self, panes: &mut Vec<PaneId>, splits: &mut Vec<SplitId>) {
        match self {
            Node::Pane(pane) => panes.push(*pane),
            Node::Split(split) => {
                splits.push(split.id);
                split.first.ids(panes, splits);
                split.second.ids(panes, splits);
            }
        }
    }

    fn clamp_ratios(&mut self) {
        if let Node::Split(split) = self {
            split.ratio = split.ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
            split.first.clamp_ratios();
            split.second.clamp_ratios();
        }
    }

    fn place(&self, rect: Rect, rects: &mut Vec<(PaneId, Rect)>) {
        match self {
            Node::Pane(pane) => rects.push((*pane, rect)),
            Node::Split(split) => {
                let (first, second) = split.divide(rect);
                split.first.place(first, rects);
                split.second.place(second, rects);
            }
        }
    }

    /// The splits from here down to `pane`, outermost first: their id, axis and ratio.
    fn path_to(&self, pane: PaneId, path: &mut Vec<(SplitId, Axis, f32)>) -> bool {
        match self {
            Node::Pane(p) => *p == pane,
            Node::Split(split) => {
                path.push((split.id, split.axis, split.ratio));
                if split.first.path_to(pane, path) || split.second.path_to(pane, path) {
                    return true;
                }
                path.pop();
                false
            }
        }
    }

    /// How many panes line up along `axis` in this node: its same-axis splits count each side.
    fn weight(&self, axis: Axis) -> f32 {
        match self {
            Node::Split(split) if split.axis == axis => split.first.weight(axis) + split.second.weight(axis),
            _ => 1.0,
        }
    }

    fn even_out(&mut self) {
        if let Node::Split(split) = self {
            let (first, second) = (split.first.weight(split.axis), split.second.weight(split.axis));
            split.ratio = first / (first + second);
            split.first.even_out();
            split.second.even_out();
        }
    }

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

    #[test]
    fn a_pane_kept_out_of_view_shows_beside_its_caller_without_taking_focus() {
        let mut layout = Layout::default();
        let right = layout.split(Axis::Row);
        layout.focus(PaneId(0));
        let run = layout.reserve();
        assert!(!layout.panes().contains(&run), "out of view");
        let later = layout.split(Axis::Column);
        assert!(![PaneId(0), right, later].contains(&run), "its id is never given again");
        layout.focus(right);
        assert!(layout.place_beside(PaneId(0), run, Axis::Row));
        assert_eq!(layout.focused(), right, "focus stays");
        let rects: BTreeMap<PaneId, Rect> = layout.rects().into_iter().collect();
        assert!(rects[&run].x > rects[&PaneId(0)].x, "to its right");
        assert!((rects[&run].width - rects[&PaneId(0)].width).abs() < 1e-6, "sharing its place");
        assert!(!layout.place_beside(PaneId(0), run, Axis::Row), "already there");
        let another = layout.reserve();
        assert!(!layout.place_beside(PaneId(99), another, Axis::Row), "beside a pane not here");
    }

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

    fn close_to(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    /// Left pane `a` (30%), and on the right `b` above `c` (70% / 30%).
    fn uneven() -> (Layout, PaneId, PaneId, PaneId) {
        let mut layout = Layout::default();
        let a = layout.focused();
        let b = layout.split(Axis::Row);
        let c = layout.split(Axis::Column);
        let root = root_split(&layout).id;
        layout.set_ratio(root, 0.3);
        let right = match layout.root() {
            Node::Split(Split { second, .. }) => match second.as_ref() {
                Node::Split(right) => right.id,
                Node::Pane(_) => panic!("the right side is split"),
            },
            Node::Pane(_) => panic!("the root is split"),
        };
        layout.set_ratio(right, 0.7);
        (layout, a, b, c)
    }

    #[test]
    fn rects_share_the_space_by_ratio() {
        let (layout, a, b, c) = uneven();
        let rects: std::collections::HashMap<_, _> = layout.rects().into_iter().collect();
        let r = |p| rects[&p];
        assert!(close_to(r(a).width, 0.3) && close_to(r(a).height, 1.0) && close_to(r(a).x, 0.0));
        assert!(close_to(r(b).x, 0.3) && close_to(r(b).width, 0.7) && close_to(r(b).height, 0.7));
        assert!(close_to(r(c).y, 0.7) && close_to(r(c).height, 0.3));
    }

    #[test]
    fn focus_moves_to_the_nearest_pane_on_that_side() {
        let (mut layout, a, b, c) = uneven();
        assert_eq!(layout.focused(), c);
        assert!(layout.focus_toward(Direction::Up));
        assert_eq!(layout.focused(), b);
        assert!(layout.focus_toward(Direction::Left));
        assert_eq!(layout.focused(), a);
        assert!(!layout.focus_toward(Direction::Left), "nothing further left");
        assert!(!layout.focus_toward(Direction::Up));
        // From the full-height left pane, right reaches the pane it overlaps most: `b`, 70% of it.
        assert!(layout.focus_toward(Direction::Right));
        assert_eq!(layout.focused(), b);
        assert!(layout.focus_toward(Direction::Down));
        assert_eq!(layout.focused(), c);
        assert!(!layout.focus_toward(Direction::Down));
    }

    #[test]
    fn focus_prefers_the_closest_side_over_a_farther_one() {
        // a | b | c in a row: from c, left is b, not a.
        let mut layout = Layout::default();
        layout.split(Axis::Row);
        let c = layout.split(Axis::Row);
        assert_eq!(layout.focused(), c);
        assert!(layout.focus_toward(Direction::Left));
        assert_eq!(layout.panes()[1], layout.focused());
    }

    #[test]
    fn nudging_moves_the_nearest_divider_that_way() {
        let (mut layout, a, _, c) = uneven();
        // `c` is below `b`: up moves their divider up, shrinking `b`.
        assert!(layout.nudge(Direction::Up));
        let rects: std::collections::HashMap<_, _> = layout.rects().into_iter().collect();
        // The right column is full height, so its divider moving one NUDGE grows `c` by that much.
        assert!(close_to(rects[&c].height, 0.3 + NUDGE), "{:?}", rects[&c]);
        // Left moves the divider between the columns, for `c` too.
        assert!(layout.nudge(Direction::Left));
        let rects: std::collections::HashMap<_, _> = layout.rects().into_iter().collect();
        assert!(close_to(rects[&a].width, 0.3 - NUDGE));
        layout.focus(a);
        assert!(!layout.nudge(Direction::Up), "a full-height pane has no divider above or below");
    }

    #[test]
    fn evening_out_gives_every_pane_an_equal_share() {
        // a | b | c, made uneven, then evened: a third each, though the splits are nested.
        let mut layout = Layout::default();
        layout.split(Axis::Row);
        layout.split(Axis::Row);
        let root = root_split(&layout).id;
        layout.set_ratio(root, 0.8);
        layout.even_out();
        assert_eq!(layout.rects().len(), 3);
        for (_, rect) in layout.rects() {
            assert!(close_to(rect.width, 1.0 / 3.0), "{rect:?}");
        }
    }

    #[test]
    fn panes_keep_their_names_until_closed() {
        let mut layout = Layout::default();
        let pane = layout.split(Axis::Row);
        assert_eq!(layout.name(pane), None);
        layout.rename(pane, "  server  ");
        assert_eq!(layout.name(pane), Some("server"));
        layout.rename(pane, " ");
        assert_eq!(layout.name(pane), None, "an empty name clears it");
        layout.rename(pane, "logs");
        assert!(layout.close(pane));
        assert_eq!(layout.name(pane), None);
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
