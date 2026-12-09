//! A space's panes and their tabs (decisions.md §6 Space, `mockups/atelier-tabs.html`): a tree of
//! splits, each dividing its area between two children at a ratio, and at each leaf a pane: a strip
//! of tabs, one of them shown. A tab is what the agent protocol calls a pane (its `PaneId`, its
//! `ATELIER_PANE`), so ids name tabs throughout; the focused tab is the shown tab of the focused
//! pane. Pure: the app draws it, the space file saves it, the MCP server drives it.

use std::collections::BTreeMap;

/// A tab, unique within its space: what the agent protocol calls a pane.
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
    /// A pane: its tabs.
    Pane(Tabs),
    Split(Split),
}

/// A pane's tabs, in the order of its strip, and the one it shows: never empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Tabs {
    tabs: Vec<PaneId>,
    shown: usize,
}

impl Tabs {
    /// A pane of one tab.
    pub fn one(tab: PaneId) -> Tabs {
        Tabs { tabs: vec![tab], shown: 0 }
    }

    /// A pane of `tabs`, showing `shown`; `None` if empty or `shown` is not one of them.
    pub fn new(tabs: Vec<PaneId>, shown: PaneId) -> Option<Tabs> {
        let shown = tabs.iter().position(|tab| *tab == shown)?;
        Some(Tabs { tabs, shown })
    }

    /// Its tabs, in strip order.
    pub fn tabs(&self) -> &[PaneId] {
        &self.tabs
    }

    /// The tab it shows.
    pub fn shown(&self) -> PaneId {
        self.tabs[self.shown]
    }

    fn contains(&self, tab: PaneId) -> bool {
        self.tabs.contains(&tab)
    }

    fn show(&mut self, tab: PaneId) -> bool {
        match self.tabs.iter().position(|t| *t == tab) {
            Some(at) => {
                self.shown = at;
                true
            }
            None => false,
        }
    }

    /// Puts `tab` at `index` (clamped) and shows it.
    fn insert(&mut self, index: usize, tab: PaneId) {
        let index = index.min(self.tabs.len());
        self.tabs.insert(index, tab);
        self.shown = index;
    }

    /// Takes `tab` out: where it was. What is shown moves to the tab after it, else before it.
    fn take(&mut self, tab: PaneId) -> Option<usize> {
        let at = self.tabs.iter().position(|t| *t == tab)?;
        self.tabs.remove(at);
        if self.shown > at || self.shown >= self.tabs.len() {
            self.shown = self.shown.saturating_sub(1).min(self.tabs.len().saturating_sub(1));
        }
        Some(at)
    }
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

impl Direction {
    /// The axis a new pane on this side splits along, and whether it comes first.
    fn side(self) -> (Axis, bool) {
        match self {
            Direction::Left => (Axis::Row, true),
            Direction::Right => (Axis::Row, false),
            Direction::Up => (Axis::Column, true),
            Direction::Down => (Axis::Column, false),
        }
    }
}

/// A pane's place in its space, as shares of the whole (0 to 1 on each side).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// A closed tab, and where it goes back (⇧⌘T): into its pane at its place in the strip, or, when
/// its pane closed with it, beside what took the pane's place, as the split was.
#[derive(Clone, Debug, PartialEq)]
pub struct Closed {
    pub tab: PaneId,
    pub name: Option<String>,
    pub back: Back,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Back {
    /// Its pane is still there: found by the tabs it had beside it.
    Into { mates: Vec<PaneId>, index: usize },
    /// Its pane closed with it: the split it was in, and the tabs of what took its place.
    Beside { split: SplitId, axis: Axis, ratio: f32, first: bool, sibling: Vec<PaneId> },
}

/// How a column lays out the space of a task that lands in it (revamp item 4, `atelier-review`):
/// what `layouts:` in `board.yml` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// The task file over the agent, the diff beside them.
    Review,
    /// The agent, the task file beside it.
    AgentTask,
}

impl Preset {
    pub const ALL: [Preset; 2] = [Preset::Review, Preset::AgentTask];

    /// Its name in `board.yml`.
    pub fn name(self) -> &'static str {
        match self {
            Preset::Review => "review",
            Preset::AgentTask => "agent-task",
        }
    }

    /// Whether the task file shows its preview: in review you read it, the agent's summary first.
    pub fn previews_task_file(self) -> bool {
        self == Preset::Review
    }

    pub fn parse(name: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|preset| preset.name() == name)
    }

    /// How a menu says it: `review`, `agent + task`.
    pub fn title(self) -> &'static str {
        match self {
            Preset::Review => "review",
            Preset::AgentTask => "agent + task",
        }
    }
}

/// What fills a preset's places: the task file's tab and the diff's, if the space has them, and
/// the agent's (its last agent's; `None`: its first other tab).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Roles {
    pub task_file: Option<PaneId>,
    pub diff: Option<PaneId>,
    pub agent: Option<PaneId>,
}

/// The tabs an arrangement made for what its preset needs and the space did not have: each to be
/// opened as what it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Made {
    pub task_file: Option<PaneId>,
    pub diff: Option<PaneId>,
    pub shell: Option<PaneId>,
}

/// A preset's splits: halves, and the review's task file over its agent, the larger
/// (`atelier-review`).
const HALF: f32 = 0.5;
const REVIEW_TASK_FILE: f32 = 0.65;

/// The most closed tabs a space remembers for ⇧⌘T.
pub const MAX_CLOSED: usize = 10;

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    root: Node,
    focused: PaneId,
    next_id: u64,
    /// Names given to tabs (⌘R); a tab without one shows its program.
    names: BTreeMap<PaneId, String>,
}

impl Default for Layout {
    /// One pane of one tab.
    fn default() -> Layout {
        Layout { root: Node::Pane(Tabs::one(PaneId(0))), focused: PaneId(0), next_id: 1, names: BTreeMap::new() }
    }
}

impl Layout {
    /// A layout rebuilt from a saved tree: duplicate ids are refused, ratios kept in range, a
    /// focus on a tab that is not there moves to the first pane's shown tab (one there is shown),
    /// and names are kept only for tabs that are.
    pub fn restore(mut root: Node, focused: PaneId, mut names: BTreeMap<PaneId, String>) -> Result<Layout, String> {
        let mut tabs = Vec::new();
        let mut splits = Vec::new();
        root.ids(&mut tabs, &mut splits);
        let unique = |ids: &mut Vec<u64>| {
            ids.sort_unstable();
            ids.windows(2).all(|pair| pair[0] != pair[1])
        };
        let (mut tab_ids, mut split_ids): (Vec<u64>, Vec<u64>) =
            (tabs.iter().map(|t| t.0).collect(), splits.iter().map(|s| s.0).collect());
        if !unique(&mut tab_ids) || !unique(&mut split_ids) {
            return Err("a tab or a split appears twice".into());
        }
        root.clamp_ratios();
        names.retain(|tab, name| tabs.contains(tab) && !name.trim().is_empty());
        let next_id = tab_ids.iter().chain(&split_ids).max().map_or(0, |max| max + 1);
        let mut layout = Layout { focused: root.first_shown(), root, next_id, names };
        layout.focus(focused);
        Ok(layout)
    }

    /// This layout arranged as `preset`: every tab kept, the task file, the diff and the agent
    /// each in its place, the rest tabs of the agent's pane; what the preset needs and the space
    /// has not, made (`Made`).
    pub fn arranged(&self, preset: Preset, roles: Roles) -> (Layout, Made) {
        let mut ids = self.clone();
        let mut made = Made::default();
        let tabs = self.tabs();
        let mine = |tab: Option<PaneId>| tab.filter(|tab| tabs.contains(tab));
        let task_file = mine(roles.task_file).unwrap_or_else(|| *made.task_file.insert(ids.reserve()));
        let diff = match (mine(roles.diff), preset) {
            (Some(diff), _) => Some(diff),
            (None, Preset::Review) => Some(*made.diff.insert(ids.reserve())),
            (None, Preset::AgentTask) => None,
        };
        let placed = |tab: &PaneId| *tab == task_file || Some(*tab) == diff;
        let agent = mine(roles.agent)
            .filter(|agent| !placed(agent))
            .or_else(|| tabs.iter().copied().find(|tab| !placed(tab)))
            .unwrap_or_else(|| *made.shell.insert(ids.reserve()));
        let mut group = vec![agent];
        group.extend(tabs.iter().copied().filter(|tab| !placed(tab) && *tab != agent));
        let pane = |tabs: Vec<PaneId>, shown: PaneId| Box::new(Node::Pane(Tabs::new(tabs, shown).expect("shown")));
        let mut split = |axis, ratio, first, second| {
            Box::new(Node::Split(Split { id: SplitId(ids.reserve().0), axis, ratio, first, second }))
        };
        let (root, focus) = match (preset, diff) {
            (Preset::Review, Some(diff)) => {
                let left = split(Axis::Column, REVIEW_TASK_FILE, pane(vec![task_file], task_file), pane(group, agent));
                (split(Axis::Row, HALF, left, pane(vec![diff], diff)), diff)
            }
            (_, diff) => {
                let beside: Vec<PaneId> = std::iter::once(task_file).chain(diff).collect();
                (split(Axis::Row, HALF, pane(group, agent), pane(beside, task_file)), agent)
            }
        };
        let arranged = Layout::restore(*root, focus, self.names.clone()).expect("every tab once, by construction");
        (arranged, made)
    }

    /// Every tab's name, by tab.
    pub fn names(&self) -> &BTreeMap<PaneId, String> {
        &self.names
    }

    pub fn root(&self) -> &Node {
        &self.root
    }

    /// The focused tab: the shown tab of the focused pane. What keys reach.
    pub fn focused(&self) -> PaneId {
        self.focused
    }

    /// Every tab, in reading order: pane by pane, left to right, top to bottom, each in its strip's
    /// order.
    pub fn tabs(&self) -> Vec<PaneId> {
        let mut tabs = Vec::new();
        self.root.panes(&mut |pane| tabs.extend_from_slice(pane.tabs()));
        tabs
    }

    /// The tab each pane shows, in reading order: what is in view.
    pub fn shown(&self) -> Vec<PaneId> {
        let mut shown = Vec::new();
        self.root.panes(&mut |pane| shown.push(pane.shown()));
        shown
    }

    /// The pane `tab` is in.
    pub fn pane_of(&self, tab: PaneId) -> Option<&Tabs> {
        self.root.pane_ref(tab)
    }

    /// Focuses a tab of this space, showing it in its pane; `false` if it is not one.
    pub fn focus(&mut self, tab: PaneId) -> bool {
        let Some(pane) = self.root.pane_mut(tab) else { return false };
        pane.show(tab);
        self.focused = tab;
        true
    }

    /// Splits the focused pane in two along `axis`: the new pane, after it, holds a new tab, which
    /// takes the focus.
    pub fn split(&mut self, axis: Axis) -> PaneId {
        let tab = self.reserve();
        let side = match axis {
            Axis::Row => Direction::Right,
            Axis::Column => Direction::Down,
        };
        self.place_at(self.focused, tab, side);
        self.focused = tab;
        tab
    }

    /// An id for a tab not in the layout yet (a run kept out of view): never given to another.
    pub fn reserve(&mut self) -> PaneId {
        let tab = PaneId(self.next_id);
        self.next_id += 1;
        tab
    }

    /// Puts `tab` (reserved) in a pane of its own beside `target`'s pane, after it along `axis`,
    /// sharing its place evenly; focus stays where it was. `false` if `target` is not here or
    /// `tab` already is.
    pub fn place_beside(&mut self, target: PaneId, tab: PaneId, axis: Axis) -> bool {
        let side = match axis {
            Axis::Row => Direction::Right,
            Axis::Column => Direction::Down,
        };
        self.place_at(target, tab, side)
    }

    /// Puts `tab` (not in the layout) in a pane of its own on `side` of `target`'s pane, sharing
    /// its place evenly.
    fn place_at(&mut self, target: PaneId, tab: PaneId, side: Direction) -> bool {
        if self.root.contains(tab) {
            return false;
        }
        let id = SplitId(self.next_id);
        let Some(slot) = self.root.find(target) else { return false };
        self.next_id += 1;
        wrap(slot, Node::Pane(Tabs::one(tab)), id, side, 0.5);
        true
    }

    /// Puts `tab` (reserved) at the end of `target`'s pane's strip, not shown; focus stays where it
    /// was. `false` if `target` is not here or `tab` already is.
    pub fn place_as_tab(&mut self, target: PaneId, tab: PaneId) -> bool {
        if self.root.contains(tab) {
            return false;
        }
        let Some(pane) = self.root.pane_mut(target) else { return false };
        pane.tabs.push(tab);
        true
    }

    /// Where an agent's new pane goes (David, 9 December 2026), `tab` reserved: beside `caller`'s
    /// pane when it is the only one shown (`room` for it), else a tab of the pane next to it, shown
    /// unless you are typing there; alone with no room, a tab of its own pane, unshown. Focus stays.
    pub fn place_for_agent(&mut self, caller: PaneId, tab: PaneId, room: bool) -> bool {
        if self.root.contains(tab) {
            return false;
        }
        let caller = if self.root.contains(caller) { caller } else { self.focused };
        if self.shown().len() == 1 {
            return match room {
                true => self.place_beside(caller, tab, Axis::Row),
                false => self.place_as_tab(caller, tab),
            };
        }
        let shown = self.pane_of(caller).map(Tabs::shown).unwrap_or(caller);
        let next = self
            .beside(caller)
            .or_else(|| [Direction::Down, Direction::Up].into_iter().find_map(|side| self.toward_from(shown, side)));
        let Some(next) = next else { return self.place_as_tab(caller, tab) };
        let focused = self.focused;
        let Some(pane) = self.root.pane_mut(next) else { return false };
        if pane.contains(focused) {
            pane.tabs.push(tab);
        } else {
            pane.insert(pane.tabs.len(), tab);
        }
        true
    }

    /// A new tab at the end of the focused pane's strip, focused.
    pub fn new_tab(&mut self) -> PaneId {
        let tab = self.reserve();
        let focused = self.focused;
        if let Some(pane) = self.root.pane_mut(focused) {
            pane.insert(pane.tabs.len(), tab);
            self.focused = tab;
        }
        tab
    }

    /// Shows the next tab of the focused pane's strip (`forward`), or the one before, round the
    /// ends. `false` with one tab.
    pub fn step(&mut self, forward: bool) -> bool {
        let Some(pane) = self.root.pane_mut(self.focused) else { return false };
        let count = pane.tabs.len();
        if count < 2 {
            return false;
        }
        let at = if forward { (pane.shown + 1) % count } else { (pane.shown + count - 1) % count };
        pane.shown = at;
        self.focused = pane.tabs[at];
        true
    }

    /// Shows the focused pane's tab at `index` (from 0). `false` if there is none there.
    pub fn select(&mut self, index: usize) -> bool {
        let Some(pane) = self.root.pane_mut(self.focused) else { return false };
        let Some(&tab) = pane.tabs.get(index) else { return false };
        pane.shown = index;
        self.focused = tab;
        true
    }

    /// Moves the focused tab along its strip by `delta` places (kept within it). `false` if it
    /// cannot move.
    pub fn shift(&mut self, delta: isize) -> bool {
        let tab = self.focused;
        let Some(pane) = self.root.pane_mut(tab) else { return false };
        let at = pane.shown;
        let to = (at as isize + delta).clamp(0, pane.tabs.len() as isize - 1) as usize;
        if to == at {
            return false;
        }
        pane.tabs.remove(at);
        pane.insert(to, tab);
        true
    }

    /// Moves `tab` into the pane holding `target`, at `index` (clamped), shown and focused; its own
    /// pane closes if it was its last. `false` if either is not here.
    pub fn move_tab(&mut self, tab: PaneId, target: PaneId, index: usize) -> bool {
        if !self.root.contains(tab) || !self.root.contains(target) {
            return false;
        }
        let Some(target) = self.staying(tab, target) else { return false };
        self.take_out(tab);
        let Some(pane) = self.root.pane_mut(target) else { return false };
        pane.insert(index, tab);
        self.focused = tab;
        true
    }

    /// Moves the focused tab to the end of the strip of the pane that way. `false` if none.
    pub fn move_toward(&mut self, direction: Direction) -> bool {
        match self.toward(direction) {
            Some(target) => self.move_tab(self.focused, target, usize::MAX),
            None => false,
        }
    }

    /// Moves `tab` out to a pane of its own on `side` of `target`'s pane, focused; its own pane
    /// closes if it was its last. `false` if it would be the pane it is leaving, alone.
    pub fn move_out(&mut self, tab: PaneId, target: PaneId, side: Direction) -> bool {
        let Some(from) = self.root.pane_ref(tab) else { return false };
        let alone_beside_itself = from.contains(target) && from.tabs.len() == 1;
        if alone_beside_itself || !self.root.contains(target) {
            return false;
        }
        let Some(target) = self.staying(tab, target) else { return false };
        self.take_out(tab);
        self.place_at(target, tab, side);
        self.focused = tab;
        true
    }

    /// `target`'s pane, named by a tab that stays in it when `tab` leaves: `target`, or, if that is
    /// `tab` itself (dropped on its own pane), one of its mates. `None` if `tab` is alone.
    fn staying(&self, tab: PaneId, target: PaneId) -> Option<PaneId> {
        if target != tab {
            return Some(target);
        }
        self.root.pane_ref(tab)?.tabs.iter().copied().find(|mate| *mate != tab)
    }

    /// Takes `tab` out of its pane, which closes if it was its last (unless it is the only one):
    /// where it goes back to, for ⇧⌘T. The focus, if it was on `tab`, moves to what is shown in
    /// its place.
    fn take_out(&mut self, tab: PaneId) -> Option<Back> {
        let pane = self.root.pane_mut(tab)?;
        let back = if pane.tabs.len() > 1 {
            let index = pane.take(tab)?;
            let heir = pane.shown();
            let back = Back::Into { mates: pane.tabs.clone(), index };
            if self.focused == tab {
                self.focused = heir;
            }
            back
        } else {
            let (split, axis, ratio, first, sibling) = self.root.remove_pane(tab)?;
            if self.focused == tab {
                let heir = self.root.smallest_holding(&sibling).map(|node| node.first_shown());
                self.focused = heir.unwrap_or_else(|| self.root.first_shown());
            }
            Back::Beside { split, axis, ratio, first, sibling }
        };
        Some(back)
    }

    /// Closes a tab, as `close` does: where it goes back to, and its name, for ⇧⌘T.
    pub fn close_tab(&mut self, tab: PaneId) -> Option<Closed> {
        let back = self.take_out(tab)?;
        let name = self.names.remove(&tab);
        Some(Closed { tab, name, back })
    }

    /// Puts a closed tab back where it was (`close_tab`), focused, under its name: into its pane at
    /// its place, else beside what took its pane's place as the split was, else to the right of
    /// the focused pane. `false` if its id is in the layout again.
    pub fn reopen(&mut self, closed: &Closed) -> bool {
        let tab = closed.tab;
        if self.root.contains(tab) {
            return false;
        }
        let placed = match &closed.back {
            Back::Into { mates, index } => match mates.iter().find(|mate| self.root.contains(**mate)) {
                Some(&mate) => self.root.pane_mut(mate).map(|pane| pane.insert(*index, tab)).is_some(),
                None => false,
            },
            Back::Beside { split, axis, ratio, first, sibling } => {
                let there: Vec<PaneId> = sibling.iter().copied().filter(|t| self.root.contains(*t)).collect();
                // Its split's id, never given again, unless something has it.
                let id = if self.root.has_split(*split) { SplitId(self.next_id) } else { *split };
                let side = match (axis, first) {
                    (Axis::Row, true) => Direction::Left,
                    (Axis::Row, false) => Direction::Right,
                    (Axis::Column, true) => Direction::Up,
                    (Axis::Column, false) => Direction::Down,
                };
                match self.root.smallest_holding(&there) {
                    Some(node) => {
                        if id.0 == self.next_id {
                            self.next_id += 1;
                        }
                        wrap(node, Node::Pane(Tabs::one(tab)), id, side, *ratio);
                        true
                    }
                    None => false,
                }
            }
        };
        if !placed {
            self.place_at(self.focused, tab, Direction::Right);
        }
        if let Some(name) = &closed.name {
            self.names.insert(tab, name.clone());
        }
        self.focus(tab)
    }

    /// Closes a tab: its pane shows the tab after it, else before it; a pane closed with its last
    /// tab gives its sibling the whole of their split. The last tab of the last pane stays; `false`
    /// then, or when the tab is not in this space.
    pub fn close(&mut self, tab: PaneId) -> bool {
        self.close_tab(tab).is_some()
    }

    /// Each pane's place, as shares of the whole space, by the tab it shows.
    pub fn rects(&self) -> Vec<(PaneId, Rect)> {
        let mut rects = Vec::new();
        self.root.place(Rect { x: 0.0, y: 0.0, width: 1.0, height: 1.0 }, &mut rects);
        rects
    }

    /// The nearest pane on one side of the focused one: of those on that side, the closest, then
    /// the one overlapping it most, then the first in reading order. By the tab it shows.
    fn toward(&self, direction: Direction) -> Option<PaneId> {
        self.toward_from(self.focused, direction)
    }

    /// The nearest pane on one side of the pane showing `shown`, as `toward` finds it.
    fn toward_from(&self, shown: PaneId, direction: Direction) -> Option<PaneId> {
        const EPSILON: f32 = 1e-4;
        let rects = self.rects();
        let &(_, from) = rects.iter().find(|(tab, _)| *tab == shown)?;
        let overlap = |a: f32, a_len: f32, b: f32, b_len: f32| (a + a_len).min(b + b_len) - a.max(b);
        rects
            .iter()
            .enumerate()
            .filter(|(_, (tab, _))| *tab != shown)
            .filter_map(|(order, (tab, to))| {
                let (gap, shared) = match direction {
                    Direction::Left => (from.x - (to.x + to.width), overlap(from.y, from.height, to.y, to.height)),
                    Direction::Right => (to.x - (from.x + from.width), overlap(from.y, from.height, to.y, to.height)),
                    Direction::Up => (from.y - (to.y + to.height), overlap(from.x, from.width, to.x, to.width)),
                    Direction::Down => (to.y - (from.y + from.height), overlap(from.x, from.width, to.x, to.width)),
                };
                (gap > -EPSILON && shared > EPSILON).then_some((gap, shared, order, *tab))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1)).then(a.2.cmp(&b.2)))
            .map(|(_, _, _, tab)| tab)
    }

    /// The pane beside `tab`'s, by the tab it shows: the nearest to its right, else to its left
    /// (where a ⌘-clicked file opens). `None` if there is none on either side.
    pub fn beside(&self, tab: PaneId) -> Option<PaneId> {
        let shown = self.pane_of(tab)?.shown();
        self.toward_from(shown, Direction::Right).or_else(|| self.toward_from(shown, Direction::Left))
    }

    /// Focuses the nearest pane on one side of the focused one (`toward`). `false` if none.
    pub fn focus_toward(&mut self, direction: Direction) -> bool {
        match self.toward(direction) {
            Some(tab) => {
                self.focused = tab;
                true
            }
            None => false,
        }
    }

    /// ⌥⌘ + arrow: left and right step through the focused pane's tabs, then on to the pane beside
    /// at the strip's end, at the tab it shows; up and down go from pane to pane. Never round.
    /// `false` if there is nowhere to go.
    pub fn walk(&mut self, direction: Direction) -> bool {
        let forward = match direction {
            Direction::Left => false,
            Direction::Right => true,
            Direction::Up | Direction::Down => return self.focus_toward(direction),
        };
        if let Some(pane) = self.root.pane_mut(self.focused) {
            let next = if forward { pane.shown + 1 } else { pane.shown.wrapping_sub(1) };
            if let Some(&tab) = pane.tabs.get(next) {
                pane.shown = next;
                self.focused = tab;
                return true;
            }
        }
        self.focus_toward(direction)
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

    /// Names a tab; an empty name clears it.
    pub fn rename(&mut self, tab: PaneId, name: &str) {
        match name.trim() {
            "" => self.names.remove(&tab),
            name => self.names.insert(tab, name.to_string()),
        };
    }

    pub fn name(&self, tab: PaneId) -> Option<&str> {
        self.names.get(&tab).map(String::as_str)
    }

    /// Sets a split's ratio, kept within `MIN_RATIO` of either end.
    pub fn set_ratio(&mut self, split: SplitId, ratio: f32) {
        if let Some(found) = self.root.split_mut(split) {
            found.ratio = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
        }
    }
}

/// Puts `new` on `side` of the node in `slot`, the two sharing its place at `ratio` (the first's).
fn wrap(slot: &mut Node, new: Node, id: SplitId, side: Direction, ratio: f32) {
    let (axis, new_first) = side.side();
    let old = std::mem::replace(slot, Node::Pane(Tabs::one(PaneId(u64::MAX))));
    let (first, second) = if new_first { (new, old) } else { (old, new) };
    *slot = Node::Split(Split {
        id,
        axis,
        ratio: ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO),
        first: Box::new(first),
        second: Box::new(second),
    });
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
    fn ids(&self, tabs: &mut Vec<PaneId>, splits: &mut Vec<SplitId>) {
        match self {
            Node::Pane(pane) => tabs.extend_from_slice(pane.tabs()),
            Node::Split(split) => {
                splits.push(split.id);
                split.first.ids(tabs, splits);
                split.second.ids(tabs, splits);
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

    /// Each pane, in reading order.
    fn panes(&self, each: &mut dyn FnMut(&Tabs)) {
        match self {
            Node::Pane(pane) => each(pane),
            Node::Split(split) => {
                split.first.panes(each);
                split.second.panes(each);
            }
        }
    }

    fn place(&self, rect: Rect, rects: &mut Vec<(PaneId, Rect)>) {
        match self {
            Node::Pane(pane) => rects.push((pane.shown(), rect)),
            Node::Split(split) => {
                let (first, second) = split.divide(rect);
                split.first.place(first, rects);
                split.second.place(second, rects);
            }
        }
    }

    /// The splits from here down to the pane holding `tab`, outermost first: id, axis and ratio.
    fn path_to(&self, tab: PaneId, path: &mut Vec<(SplitId, Axis, f32)>) -> bool {
        match self {
            Node::Pane(pane) => pane.contains(tab),
            Node::Split(split) => {
                path.push((split.id, split.axis, split.ratio));
                if split.first.path_to(tab, path) || split.second.path_to(tab, path) {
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

    /// The tab the first pane in reading order shows.
    fn first_shown(&self) -> PaneId {
        match self {
            Node::Pane(pane) => pane.shown(),
            Node::Split(split) => split.first.first_shown(),
        }
    }

    fn contains(&self, tab: PaneId) -> bool {
        match self {
            Node::Pane(pane) => pane.contains(tab),
            Node::Split(split) => split.first.contains(tab) || split.second.contains(tab),
        }
    }

    /// Whether this node holds every one of `tabs` (and at least one).
    fn holds_all(&self, tabs: &[PaneId]) -> bool {
        !tabs.is_empty() && tabs.iter().all(|tab| self.contains(*tab))
    }

    fn has_split(&self, id: SplitId) -> bool {
        match self {
            Node::Pane(_) => false,
            Node::Split(split) => split.id == id || split.first.has_split(id) || split.second.has_split(id),
        }
    }

    fn pane_ref(&self, tab: PaneId) -> Option<&Tabs> {
        match self {
            Node::Pane(pane) => pane.contains(tab).then_some(pane),
            Node::Split(split) => split.first.pane_ref(tab).or_else(|| split.second.pane_ref(tab)),
        }
    }

    fn pane_mut(&mut self, tab: PaneId) -> Option<&mut Tabs> {
        match self.find(tab)? {
            Node::Pane(pane) => Some(pane),
            Node::Split(_) => None,
        }
    }

    // Each step decides where the target is with read-only checks first, then takes one mutable
    // borrow down that path.
    /// The leaf (pane) holding `tab`.
    fn find(&mut self, tab: PaneId) -> Option<&mut Node> {
        let here = matches!(self, Node::Pane(pane) if pane.contains(tab));
        let in_first = matches!(self, Node::Split(split) if split.first.contains(tab));
        if here {
            return Some(self);
        }
        let Node::Split(split) = self else { return None };
        if in_first { split.first.find(tab) } else { split.second.find(tab) }
    }

    /// The smallest node holding all of `tabs`.
    fn smallest_holding(&mut self, tabs: &[PaneId]) -> Option<&mut Node> {
        if !self.holds_all(tabs) {
            return None;
        }
        let down = match self {
            Node::Split(split) if split.first.holds_all(tabs) => Some(true),
            Node::Split(split) if split.second.holds_all(tabs) => Some(false),
            _ => None,
        };
        match (down, self) {
            (Some(true), Node::Split(split)) => split.first.smallest_holding(tabs),
            (Some(false), Node::Split(split)) => split.second.smallest_holding(tabs),
            (_, node) => Some(node),
        }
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

    /// Removes the pane holding `tab`, putting its sibling in place of their split: the split it
    /// was in (id, axis, ratio, whether it was first) and the sibling's tabs, for ⇧⌘T. `None` if
    /// it is the whole tree.
    fn remove_pane(&mut self, tab: PaneId) -> Option<(SplitId, Axis, f32, bool, Vec<PaneId>)> {
        let Node::Split(split) = self else { return None };
        let is = |node: &Node| matches!(node, Node::Pane(pane) if pane.contains(tab));
        let first = is(&split.first);
        if !first && !is(&split.second) {
            return match split.first.remove_pane(tab) {
                Some(removed) => Some(removed),
                None => split.second.remove_pane(tab),
            };
        }
        let (id, axis, ratio) = (split.id, split.axis, split.ratio);
        let keep = if first { &mut split.second } else { &mut split.first };
        let sibling = std::mem::replace(&mut **keep, Node::Pane(Tabs::one(tab)));
        let mut tabs = Vec::new();
        sibling.panes(&mut |pane| tabs.extend_from_slice(pane.tabs()));
        *self = sibling;
        Some((id, axis, ratio, first, tabs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_review_shows_the_task_file_as_its_preview() {
        assert!(Preset::Review.previews_task_file(), "`atelier-review`: read, not edited");
        assert!(!Preset::AgentTask.previews_task_file(), "the spec, being written");
    }

    /// A pane's tabs, and the one it shows.
    fn group(node: &Node) -> (Vec<u64>, u64) {
        match node {
            Node::Pane(tabs) => (tabs.tabs().iter().map(|tab| tab.0).collect(), tabs.shown().0),
            Node::Split(_) => panic!("a split, not a pane"),
        }
    }

    #[test]
    fn a_review_puts_the_task_file_over_the_agent_and_the_diff_beside_keeping_every_tab() {
        // A shell, the task file beside it, an agent and a file read as tabs of the shell's pane.
        let mut layout = Layout::default();
        let task_file = layout.split(Axis::Row);
        layout.focus(PaneId(0));
        let (agent, read) = (layout.new_tab(), layout.new_tab());
        let roles = Roles { task_file: Some(task_file), diff: None, agent: Some(agent) };
        let (arranged, made) = layout.arranged(Preset::Review, roles);
        let diff = made.diff.expect("a diff made");
        assert_eq!((made.task_file, made.shell), (None, None));
        let Node::Split(outer) = arranged.root() else { panic!("a split") };
        assert_eq!(outer.axis, Axis::Row);
        let Node::Split(left) = outer.first.as_ref() else { panic!("the left, split") };
        assert_eq!(left.axis, Axis::Column);
        assert_eq!(group(&left.first), (vec![task_file.0], task_file.0), "the task file at the top");
        assert_eq!(group(&left.second), (vec![agent.0, 0, read.0], agent.0), "the agent under it, the rest its tabs");
        assert_eq!(group(&outer.second), (vec![diff.0], diff.0), "the diff beside");
        assert_eq!(arranged.focused(), diff, "where you review");
        let mut tabs = arranged.tabs();
        tabs.sort();
        assert_eq!(tabs, [PaneId(0), task_file, agent, read, diff], "nothing closed");
        assert_eq!(arranged.names(), layout.names());
    }

    #[test]
    fn agent_and_task_puts_the_agent_left_the_task_file_right_and_makes_what_is_missing() {
        // Only a diff: the agent's place gets a shell, the task file its own.
        let mut layout = Layout::default();
        let roles = Roles { task_file: None, diff: Some(PaneId(0)), agent: None };
        let (arranged, made) = layout.arranged(Preset::AgentTask, roles);
        let (shell, task_file) = (made.shell.expect("a shell made"), made.task_file.expect("the task file made"));
        assert_eq!(made.diff, None);
        let Node::Split(outer) = arranged.root() else { panic!("a split") };
        assert_eq!(group(&outer.first), (vec![shell.0], shell.0));
        assert_eq!(group(&outer.second), (vec![task_file.0, 0], task_file.0), "the diff a tab beside the task file");
        assert_eq!(arranged.focused(), shell);
        // No agent named: the first shell is its place.
        let task_file = layout.split(Axis::Row);
        let roles = Roles { task_file: Some(task_file), diff: None, agent: None };
        let (arranged, _) = layout.arranged(Preset::AgentTask, roles);
        let Node::Split(outer) = arranged.root() else { panic!("a split") };
        assert_eq!(group(&outer.first), (vec![0], 0));
    }

    #[test]
    fn a_pane_kept_out_of_view_shows_beside_its_caller_without_taking_focus() {
        let mut layout = Layout::default();
        let right = layout.split(Axis::Row);
        layout.focus(PaneId(0));
        let run = layout.reserve();
        assert!(!layout.tabs().contains(&run), "out of view");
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

    #[test]
    fn a_pane_kept_out_of_view_can_join_its_caller_s_strip_unshown() {
        let mut layout = Layout::default();
        let run = layout.reserve();
        assert!(layout.place_as_tab(PaneId(0), run));
        let tabs = layout.pane_of(run).unwrap();
        assert_eq!((tabs.tabs(), tabs.shown()), (&[PaneId(0), run][..], PaneId(0)), "at its end, not shown");
        assert_eq!(layout.focused(), PaneId(0), "focus stays");
        assert!(!layout.place_as_tab(PaneId(0), run), "already there");
        let another = layout.reserve();
        assert!(!layout.place_as_tab(PaneId(99), another), "beside a pane not here");
    }

    #[test]
    fn an_agent_s_new_pane_goes_beside_it_alone_else_into_the_pane_next_to_it() {
        // Alone, with room: a pane of its own beside the agent's.
        let mut layout = Layout::default();
        let run = layout.reserve();
        assert!(layout.place_for_agent(PaneId(0), run, true));
        assert_eq!(layout.shown(), [PaneId(0), run], "side by side");
        // Two or more: a tab of the pane next to the agent's, shown there, focus where it was.
        let next = layout.reserve();
        assert!(layout.place_for_agent(PaneId(0), next, true));
        let strip = layout.pane_of(next).unwrap();
        assert_eq!((strip.tabs(), strip.shown()), (&[run, next][..], next), "in the next pane, shown");
        assert_eq!(layout.focused(), PaneId(0));
        // You are typing in that pane: it joins it, not shown, your keyboard where it was.
        layout.focus(next);
        let third = layout.reserve();
        assert!(layout.place_for_agent(PaneId(0), third, true));
        let strip = layout.pane_of(third).unwrap();
        assert_eq!((strip.tabs().len(), strip.shown()), (3, next), "not shown over where you type");
        // Alone with no room: a tab of the agent's own pane, the agent still shown.
        let mut alone = Layout::default();
        let tab = alone.reserve();
        assert!(alone.place_for_agent(PaneId(0), tab, false));
        let strip = alone.pane_of(tab).unwrap();
        assert_eq!((strip.tabs(), strip.shown()), (&[PaneId(0), tab][..], PaneId(0)));
        // A pane only below it is next to it too.
        let mut stacked = Layout::default();
        let below = stacked.split(Axis::Column);
        stacked.focus(PaneId(0));
        let run = stacked.reserve();
        assert!(stacked.place_for_agent(PaneId(0), run, true));
        assert_eq!(stacked.pane_of(run).unwrap().tabs(), [below, run]);
    }

    /// A space of tabs: `a` and `b` in the left pane, `c` alone on the right.
    fn tabbed() -> (Layout, PaneId, PaneId, PaneId) {
        let mut layout = Layout::default();
        let a = layout.focused();
        let b = layout.new_tab();
        let c = layout.split(Axis::Row);
        (layout, a, b, c)
    }

    #[test]
    fn a_tab_moved_onto_itself_stays_in_the_layout() {
        // [a, b] | [c]: b is shown, and dragged onto its own pane.
        let (mut layout, a, b, c) = tabbed();
        assert!(layout.move_tab(b, b, usize::MAX), "to the end of its own strip");
        assert_eq!(layout.pane_of(b).map(Tabs::tabs), Some(&[a, b][..]));
        assert!(layout.move_tab(b, b, 0));
        assert_eq!(layout.pane_of(b).map(Tabs::tabs), Some(&[b, a][..]));
        assert!(layout.move_out(b, b, Direction::Down), "out below its own pane");
        assert_eq!(
            (layout.pane_of(a).map(Tabs::tabs), layout.pane_of(b).map(Tabs::tabs)),
            (Some(&[a][..]), Some(&[b][..]))
        );
        assert_eq!(layout.tabs().len(), 3);
        // Alone, onto itself: nothing moves.
        assert!(!layout.move_tab(c, c, 0) && !layout.move_out(c, c, Direction::Left));
        assert_eq!(layout.tabs().len(), 3);
    }

    #[test]
    fn beside_a_pane_is_the_one_to_its_right_else_its_left() {
        let mut layout = Layout::default();
        assert_eq!(layout.beside(PaneId(0)), None);
        let right = layout.split(Axis::Row);
        assert_eq!((layout.beside(PaneId(0)), layout.beside(right)), (Some(right), Some(PaneId(0))));
        layout.focus(PaneId(0));
        let hidden = layout.new_tab();
        layout.focus(PaneId(0));
        assert_eq!(layout.beside(right), Some(PaneId(0)), "by the tab it shows");
        assert_eq!(layout.beside(hidden), Some(right), "from a tab in the background too");
        let below = layout.split(Axis::Column);
        assert_eq!(layout.beside(below), Some(right), "only across");
        assert_eq!(layout.focused(), below, "the focus stays");
        assert_eq!(layout.beside(PaneId(99)), None);
    }

    #[test]
    fn a_pane_holds_tabs_and_shows_one() {
        let mut layout = Layout::default();
        let a = layout.focused();
        let b = layout.new_tab();
        let c = layout.new_tab();
        assert_eq!(layout.tabs(), [a, b, c], "at the end of the strip");
        assert_eq!((layout.focused(), layout.shown()), (c, vec![c]), "the new one, shown and focused");
        assert!(layout.focus(a));
        assert_eq!((layout.focused(), layout.pane_of(c).unwrap().shown()), (a, a));
        assert_eq!(layout.rects().len(), 1, "one pane");
        let d = layout.split(Axis::Row);
        assert_eq!(layout.shown(), [a, d], "each pane's shown tab");
        assert_eq!(layout.pane_of(b).unwrap().tabs(), [a, b, c]);
        assert_eq!(layout.pane_of(d).unwrap().tabs(), [d]);
    }

    #[test]
    fn tabs_step_round_and_are_picked_by_place() {
        let (mut layout, a, b, _) = tabbed();
        layout.focus(a);
        assert!(layout.step(true));
        assert_eq!(layout.focused(), b);
        assert!(layout.step(true), "round the end");
        assert_eq!(layout.focused(), a);
        assert!(layout.step(false));
        assert_eq!(layout.focused(), b);
        assert!(layout.select(0));
        assert_eq!(layout.focused(), a);
        assert!(!layout.select(5), "no tab there");
        assert_eq!(layout.focused(), a);
        layout.focus(layout.shown()[1]);
        assert!(!layout.step(true), "one tab: nowhere to go");
    }

    #[test]
    fn a_closed_tab_gives_its_place_to_the_one_after_and_its_pane_goes_with_its_last() {
        let mut layout = Layout::default();
        let a = layout.focused();
        let b = layout.new_tab();
        let c = layout.new_tab();
        layout.focus(b);
        assert!(layout.close(b));
        assert_eq!((layout.tabs(), layout.focused()), (vec![a, c], c), "the one after it");
        assert!(layout.close(c));
        assert_eq!(layout.focused(), a, "else the one before");
        let right = layout.split(Axis::Row);
        let other = layout.new_tab();
        layout.focus(a);
        assert!(layout.close(other), "a tab out of view");
        assert_eq!(layout.focused(), a, "the focus stays");
        assert!(layout.close(right), "its last tab: the pane goes");
        assert_eq!(layout.rects().len(), 1);
        assert!(!layout.close(a), "the last tab of the last pane stays");
    }

    #[test]
    fn a_tab_moves_along_its_strip_and_into_other_panes() {
        let (mut layout, a, b, c) = tabbed();
        layout.focus(a);
        assert!(layout.shift(1));
        assert_eq!(layout.pane_of(a).unwrap().tabs(), [b, a]);
        assert!(!layout.shift(1), "already last");
        assert!(layout.shift(-5), "kept within the strip");
        assert_eq!(layout.pane_of(a).unwrap().tabs(), [a, b]);
        // Into the pane on the right, at its end, focused.
        assert!(layout.move_toward(Direction::Right));
        assert_eq!(layout.pane_of(c).unwrap().tabs(), [c, a]);
        assert_eq!((layout.focused(), layout.rects().len()), (a, 2));
        // Back, by a drag, to its place; c's pane keeps c.
        assert!(layout.move_tab(a, b, 0));
        assert_eq!(layout.pane_of(b).unwrap().tabs(), [a, b]);
        // c alone moved away: its pane goes with it.
        assert!(layout.move_tab(c, b, 9));
        assert_eq!((layout.rects().len(), layout.tabs()), (1, vec![a, b, c]));
        assert!(!layout.move_toward(Direction::Left), "no pane that way");
    }

    #[test]
    fn a_tab_dropped_on_a_pane_s_edge_makes_a_pane_there() {
        let (mut layout, a, b, c) = tabbed();
        assert!(layout.move_out(b, c, Direction::Down));
        let rects: BTreeMap<PaneId, Rect> = layout.rects().into_iter().collect();
        assert!(rects[&b].y > rects[&c].y && (rects[&b].x - rects[&c].x).abs() < 1e-6, "below c");
        assert_eq!((layout.focused(), layout.pane_of(a).unwrap().tabs()), (b, &[a][..]));
        assert!(!layout.move_out(b, b, Direction::Left), "alone in its pane, beside itself: nothing");
        assert!(layout.move_out(a, b, Direction::Left), "its pane goes, and it comes back beside b");
        assert_eq!(layout.rects().len(), 3);
    }

    /// The layout as it stands, ids and ratios, to compare after reopening.
    fn snapshot(layout: &Layout) -> (Node, Vec<PaneId>, BTreeMap<PaneId, String>) {
        (layout.root().clone(), layout.tabs(), layout.names().clone())
    }

    #[test]
    fn closing_three_and_reopening_three_puts_the_layout_back_ratios_included() {
        // a b | c over d, uneven.
        let (mut layout, a, b, c) = tabbed();
        let d = layout.split(Axis::Column);
        let root = root_split(&layout).id;
        layout.set_ratio(root, 0.3);
        layout.rename(c, "server");
        layout.focus(b);
        let before = snapshot(&layout);
        let mut closed = Vec::new();
        for tab in [b, c, d] {
            closed.push(layout.close_tab(tab).expect("closed"));
        }
        assert_eq!(layout.tabs(), [a]);
        for back in closed.iter().rev() {
            assert!(layout.reopen(back));
        }
        assert_eq!(snapshot(&layout), before, "as it was, ratios and names included");
        assert_eq!(layout.focused(), b, "the last one back, focused");
        assert!(!layout.reopen(&closed[0]), "already back");
    }

    #[test]
    fn a_tab_whose_place_is_gone_comes_back_beside_the_focused_pane() {
        let (mut layout, a, b, c) = tabbed();
        let closed = layout.close_tab(c).unwrap();
        // What took its pane's place, gone too: beside the focused one.
        assert!(layout.close(a));
        assert!(layout.reopen(&closed));
        assert_eq!(layout.rects().len(), 2);
        assert_eq!((layout.focused(), layout.shown()), (c, vec![b, c]));
        // Its pane-mates gone: beside the focused pane too.
        let (mut layout, a, b, _) = tabbed();
        let closed = layout.close_tab(a).unwrap();
        assert!(layout.close(b));
        assert!(layout.reopen(&closed));
        assert_eq!(layout.focused(), a);
    }

    fn ids(layout: &Layout) -> Vec<u64> {
        layout.tabs().into_iter().map(|p| p.0).collect()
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
    fn left_and_right_walk_a_strip_s_tabs_then_cross_to_the_pane_beside() {
        let mut layout = Layout::default();
        let a = layout.focused();
        let b = layout.split(Axis::Row);
        let (b2, b3) = (layout.new_tab(), layout.new_tab());
        layout.focus(b2);
        let c = layout.split(Axis::Row);
        layout.focus(a);
        let mut walked = |direction| layout.walk(direction).then(|| layout.focused());
        assert_eq!(walked(Direction::Right), Some(b2), "into b's pane at the tab it shows");
        assert_eq!(walked(Direction::Right), Some(b3));
        assert_eq!(walked(Direction::Right), Some(c), "its last tab: on to the pane beside");
        assert_eq!(walked(Direction::Right), None, "nothing further: never round");
        assert_eq!(walked(Direction::Left), Some(b3), "back at the tab it shows");
        assert_eq!(walked(Direction::Left), Some(b2));
        assert_eq!(walked(Direction::Left), Some(b));
        assert_eq!(walked(Direction::Left), Some(a), "its first tab: on to the pane beside");
        assert_eq!(walked(Direction::Up), None, "up and down are panes only");
    }

    #[test]
    fn focus_prefers_the_closest_side_over_a_farther_one() {
        // a | b | c in a row: from c, left is b, not a.
        let mut layout = Layout::default();
        layout.split(Axis::Row);
        let c = layout.split(Axis::Row);
        assert_eq!(layout.focused(), c);
        assert!(layout.focus_toward(Direction::Left));
        assert_eq!(layout.tabs()[1], layout.focused());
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
