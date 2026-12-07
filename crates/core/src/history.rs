//! Back and forward (⌘[ / ⌘]) through where a window has been, boards and spaces, like a browser
//! (decisions.md §6). From a space you just opened, back is its board.

use crate::windows::Location;

/// Places kept behind and ahead; the oldest goes first.
pub const MAX: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct History {
    places: Vec<Location>,
    at: usize,
}

impl History {
    /// A window opening at `place`; a space opened at launch has its `board`
    /// behind it.
    pub fn new(place: Location, board: Option<String>) -> History {
        match (place.behind_a_board(), board) {
            (true, Some(board)) => History { places: vec![Location::Board(board), place], at: 1 },
            _ => History { places: vec![place], at: 0 },
        }
    }

    pub fn current(&self) -> &Location {
        &self.places[self.at]
    }

    /// Goes to `place`: what was ahead is dropped; going where you are changes nothing.
    pub fn go(&mut self, place: Location) {
        if self.current() == &place {
            return;
        }
        self.places.truncate(self.at + 1);
        self.places.push(place);
        if self.places.len() > MAX {
            self.places.remove(0);
        }
        self.at = self.places.len() - 1;
    }

    /// Back to the nearest earlier place that `exists` (a board or task may be gone since).
    pub fn back(&mut self, exists: impl Fn(&Location) -> bool) -> Option<&Location> {
        self.at = (0..self.at).rev().find(|&i| exists(&self.places[i]))?;
        Some(self.current())
    }

    /// Board `from` renamed `to`: every place of it, behind and ahead and here, is of `to`.
    pub fn rename_board(&mut self, from: &str, to: &str) {
        for place in &mut self.places {
            if let Location::Board(board)
            | Location::BoardFile(board)
            | Location::Done(board)
            | Location::ReposFile(board) = place
                && board == from
            {
                *board = to.to_string();
            }
        }
    }

    /// Forward to the nearest later place that `exists`.
    pub fn forward(&mut self, exists: impl Fn(&Location) -> bool) -> Option<&Location> {
        self.at = (self.at + 1..self.places.len()).find(|&i| exists(&self.places[i]))?;
        Some(self.current())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::TaskId;

    #[test]
    fn a_board_renamed_is_renamed_wherever_it_has_been() {
        let mut history = History::new(board("core"), None);
        history.go(Location::Done("core".into()));
        history.go(board("web"));
        history.go(Location::BoardFile("core".into()));
        history.rename_board("core", "engine");
        assert_eq!(history.current(), &Location::BoardFile("engine".into()), "here");
        assert_eq!(history.back(|_| true), Some(&board("web")), "another board's, as it was");
        assert_eq!(history.back(|_| true), Some(&Location::Done("engine".into())));
        assert_eq!(history.back(|_| true), Some(&board("engine")), "behind");
    }

    fn board(name: &str) -> Location {
        Location::Board(name.into())
    }

    fn space(id: &str) -> Location {
        Location::Space(TaskId::parse(id).unwrap())
    }

    const ALL: fn(&Location) -> bool = |_| true;

    #[test]
    fn back_and_forward_walk_where_you_have_been() {
        let mut history = History::new(board("core"), None);
        history.go(space("fix-auth"));
        history.go(board("web"));
        assert_eq!(history.back(ALL), Some(&space("fix-auth")));
        assert_eq!(history.back(ALL), Some(&board("core")));
        assert_eq!(history.back(ALL), None, "nothing before the first");
        assert_eq!(history.current(), &board("core"));
        assert_eq!(history.forward(ALL), Some(&space("fix-auth")));
        history.go(space("landing"));
        assert_eq!(history.forward(ALL), None, "going somewhere new drops what was ahead");
        assert_eq!(history.back(ALL), Some(&space("fix-auth")));
    }

    #[test]
    fn going_where_you_are_changes_nothing() {
        let mut history = History::new(board("core"), None);
        history.go(board("core"));
        assert_eq!(history.back(ALL), None);
    }

    #[test]
    fn a_space_opened_at_launch_has_its_board_behind_it() {
        let mut history = History::new(space("fix-auth"), Some("core".into()));
        assert_eq!(history.current(), &space("fix-auth"));
        assert_eq!(history.back(ALL), Some(&board("core")));
        let mut on_a_board = History::new(board("core"), Some("ignored".into()));
        assert_eq!(on_a_board.back(ALL), None);
        let mut editing = History::new(Location::BoardFile("core".into()), Some("core".into()));
        assert_eq!(editing.back(ALL), Some(&board("core")), "a board's file, its board");
    }

    #[test]
    fn places_that_are_gone_are_skipped() {
        let mut history = History::new(board("core"), None);
        history.go(space("deleted"));
        history.go(board("web"));
        let exists = |place: &Location| place != &space("deleted");
        assert_eq!(history.back(exists), Some(&board("core")));
        assert_eq!(history.forward(exists), Some(&board("web")));
        let mut stuck = History::new(board("web"), None);
        stuck.go(space("deleted"));
        assert_eq!(stuck.back(|_| false), None, "nowhere left to go: stay");
        assert_eq!(stuck.current(), &space("deleted"));
    }

    #[test]
    fn history_is_bounded() {
        let mut history = History::new(board("b0"), None);
        for i in 1..MAX * 2 {
            history.go(board(&format!("b{i}")));
        }
        let mut steps = 0;
        while history.back(ALL).is_some() {
            steps += 1;
        }
        assert_eq!(steps, MAX - 1);
    }
}
