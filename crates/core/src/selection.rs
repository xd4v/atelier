//! The selected task on a board (`docs/plans/task-menu.md`): what the arrow keys move, ↵ opens and
//! ⌘⌫ deletes. Pure: a board is its columns' tasks, in order.

use crate::task::TaskId;

/// An arrow key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

/// What the first arrow selects, with nothing selected: the task you last opened, else the one
/// under the pointer, else the first of the first column that has one.
pub fn first(columns: &[Vec<TaskId>], last_opened: Option<&TaskId>, hovered: Option<&TaskId>) -> Option<TaskId> {
    let here = |task: &&TaskId| place(columns, task).is_some();
    last_opened.filter(here).or(hovered.filter(here)).or_else(|| columns.iter().flatten().next()).cloned()
}

/// Where a task is: its column and its place in it.
fn place(columns: &[Vec<TaskId>], task: &TaskId) -> Option<(usize, usize)> {
    columns.iter().enumerate().find_map(|(column, tasks)| Some((column, tasks.iter().position(|t| t == task)?)))
}

/// Where `arrow` takes the selection from `from`: up and down within its column, stopping at its
/// ends; left and right to the column beside that has tasks, to the one nearest the same height
/// (`height_of` a task's middle, as last drawn), else at the same place. `None`: it stays.
pub fn step(
    columns: &[Vec<TaskId>],
    from: &TaskId,
    arrow: Arrow,
    height_of: impl Fn(&TaskId) -> Option<f32>,
) -> Option<TaskId> {
    let (column, index) = place(columns, from)?;
    let tasks = &columns[column];
    let filled = |tasks: &&Vec<TaskId>| !tasks.is_empty();
    let target = match arrow {
        Arrow::Up => return index.checked_sub(1).map(|up| tasks[up].clone()),
        Arrow::Down => return tasks.get(index + 1).cloned(),
        Arrow::Left => columns[..column].iter().rev().find(filled)?,
        Arrow::Right => columns[column + 1..].iter().find(filled)?,
    };
    land(target, from, index, height_of)
}

/// Where a selection from `from` (at `index` in its column) lands in another column, `target`:
/// nearest the same height as drawn, else at the same place, else the last there is.
fn land(target: &[TaskId], from: &TaskId, index: usize, height_of: impl Fn(&TaskId) -> Option<f32>) -> Option<TaskId> {
    let nearest = height_of(from).and_then(|height| {
        let drawn = target.iter().filter_map(|task| Some((task, (height_of(task)? - height).abs())));
        drawn.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(task, _)| task.clone())
    });
    nearest.or_else(|| target.get(index.min(target.len().checked_sub(1)?)).cloned())
}

/// Where ⌘ + `arrow` takes the selection from `from`, all the way: the top or the bottom of its
/// column, or the first or the last column with tasks, nearest the same height as `step` lands.
/// `None`: it is there already.
pub fn jump(
    columns: &[Vec<TaskId>],
    from: &TaskId,
    arrow: Arrow,
    height_of: impl Fn(&TaskId) -> Option<f32>,
) -> Option<TaskId> {
    let (column, index) = place(columns, from)?;
    let tasks = &columns[column];
    let filled = |(_, tasks): &(usize, &Vec<TaskId>)| !tasks.is_empty();
    let (to, target) = match arrow {
        Arrow::Up => return tasks.first().filter(|top| *top != from).cloned(),
        Arrow::Down => return tasks.last().filter(|bottom| *bottom != from).cloned(),
        Arrow::Left => columns.iter().enumerate().find(filled)?,
        Arrow::Right => columns.iter().enumerate().rev().find(filled)?,
    };
    if to == column {
        return None;
    }
    land(target, from, index, height_of)
}

/// The selection once the board changed: its task wherever it went; gone, the task after it in
/// its column, else the one before, else none.
pub fn after_change(before: &[Vec<TaskId>], now: &[Vec<TaskId>], selected: &TaskId) -> Option<TaskId> {
    if place(now, selected).is_some() {
        return Some(selected.clone());
    }
    let (column, index) = place(before, selected)?;
    let tasks = &before[column];
    let here = |task: &&TaskId| place(now, task).is_some();
    tasks[index + 1..].iter().find(here).or_else(|| tasks[..index].iter().rev().find(here)).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(names: &[&[&str]]) -> Vec<Vec<TaskId>> {
        names.iter().map(|column| column.iter().map(|name| TaskId::parse(name).unwrap()).collect()).collect()
    }

    fn id(name: &str) -> TaskId {
        TaskId::parse(name).unwrap()
    }

    #[test]
    fn the_first_arrow_selects_what_you_last_opened_else_what_is_under_the_pointer_else_the_first() {
        let board = ids(&[&[], &["a", "b"], &["c"]]);
        assert_eq!(first(&board, None, None), Some(id("a")), "the first of the first column with one");
        assert_eq!(first(&board, None, Some(&id("c"))), Some(id("c")));
        assert_eq!(first(&board, Some(&id("b")), Some(&id("c"))), Some(id("b")));
        assert_eq!(first(&board, Some(&id("gone")), None), Some(id("a")), "a task no longer here");
        assert_eq!(first(&ids(&[&[], &[]]), None, None), None);
    }

    #[test]
    fn up_and_down_stay_in_the_column_and_stop_at_its_ends() {
        let board = ids(&[&["a", "b", "c"]]);
        let none = |_: &TaskId| None;
        assert_eq!(step(&board, &id("a"), Arrow::Down, none), Some(id("b")));
        assert_eq!(step(&board, &id("c"), Arrow::Up, none), Some(id("b")));
        assert_eq!(step(&board, &id("a"), Arrow::Up, none), None);
        assert_eq!(step(&board, &id("c"), Arrow::Down, none), None);
        assert_eq!(step(&board, &id("x"), Arrow::Down, none), None);
    }

    #[test]
    fn left_and_right_skip_empty_columns_and_land_nearest_the_same_height() {
        let board = ids(&[&["a", "b", "c"], &[], &["d", "e"]]);
        // As drawn: a, b, c at 10, 50, 120; d, e at 20, 100.
        let height = |task: &TaskId| match task.as_str() {
            "a" => Some(10.),
            "b" => Some(50.),
            "c" => Some(120.),
            "d" => Some(20.),
            "e" => Some(100.),
            _ => None,
        };
        assert_eq!(step(&board, &id("c"), Arrow::Right, height), Some(id("e")), "past the empty column");
        assert_eq!(step(&board, &id("b"), Arrow::Right, height), Some(id("d")));
        assert_eq!(step(&board, &id("e"), Arrow::Left, height), Some(id("c")));
        assert_eq!(step(&board, &id("e"), Arrow::Right, height), None, "the board's edge");
        // Not drawn (scrolled away): the same place, or the last there is.
        let none = |_: &TaskId| None;
        assert_eq!(step(&board, &id("b"), Arrow::Right, none), Some(id("e")));
        assert_eq!(step(&board, &id("c"), Arrow::Right, none), Some(id("e")));
    }

    #[test]
    fn command_arrows_go_all_the_way() {
        let board = ids(&[&[], &["a", "b", "c"], &["d"], &["e", "f"], &[]]);
        let height = |task: &TaskId| match task.as_str() {
            "a" | "e" => Some(10.),
            "b" => Some(50.),
            "c" | "f" => Some(120.),
            "d" => Some(20.),
            _ => None,
        };
        assert_eq!(jump(&board, &id("b"), Arrow::Down, height), Some(id("c")), "the bottom of its column");
        assert_eq!(jump(&board, &id("c"), Arrow::Up, height), Some(id("a")), "the top");
        assert_eq!(jump(&board, &id("a"), Arrow::Up, height), None, "there already");
        assert_eq!(jump(&board, &id("c"), Arrow::Right, height), Some(id("f")), "the last column with tasks, nearest");
        assert_eq!(jump(&board, &id("f"), Arrow::Left, height), Some(id("c")), "the first, nearest");
        assert_eq!(jump(&board, &id("d"), Arrow::Left, height), Some(id("a")));
        assert_eq!(jump(&board, &id("e"), Arrow::Right, height), None, "in the last already");
        assert_eq!(jump(&board, &id("x"), Arrow::Down, height), None);
    }

    #[test]
    fn the_selection_follows_its_task_and_when_it_goes_takes_the_next() {
        let before = ids(&[&["a", "b", "c"], &["d"]]);
        assert_eq!(after_change(&before, &ids(&[&["a", "c"], &["d", "b"]]), &id("b")), Some(id("b")), "moved");
        assert_eq!(after_change(&before, &ids(&[&["a", "c"], &["d"]]), &id("b")), Some(id("c")), "the one after");
        assert_eq!(after_change(&before, &ids(&[&["a", "b"], &["d"]]), &id("c")), Some(id("b")), "else before");
        assert_eq!(after_change(&before, &ids(&[&[], &["d"]]), &id("a")), None, "else none");
        assert_eq!(after_change(&before, &ids(&[&["b", "a"], &["d"]]), &id("x")), None);
    }
}
