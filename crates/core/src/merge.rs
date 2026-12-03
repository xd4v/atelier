//! A three-way merge of text, line by line: what was there (`base`), your edit (`ours`) and
//! someone else's (`theirs`, an agent writing the same task file). Changes to different lines both
//! land; changes that touch or overlap the same lines are a clash, never guessed at (decisions.md
//! §6 Space, the markdown pane).

/// The outcome of a merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merged {
    /// Both sides' changes, together.
    Clean(String),
    /// Both changed the same lines differently: someone has to choose.
    Clash,
}

pub fn merge(base: &str, ours: &str, theirs: &str) -> Merged {
    let (base, ours, theirs) = (lines(base), lines(ours), lines(theirs));
    let (mine, others) = (hunks(&base, &ours), hunks(&base, &theirs));
    let mut merged = String::new();
    let (mut at, mut i, mut j) = (0, 0, 0);
    while i < mine.len() || j < others.len() {
        // The next change, and every change of either side touching it: one region of the base.
        let first = match (mine.get(i), others.get(j)) {
            (Some(a), Some(b)) => a.base.start.min(b.base.start),
            (Some(a), None) => a.base.start,
            (None, Some(b)) => b.base.start,
            (None, None) => unreachable!(),
        };
        let (from_mine, from_others) = (i, j);
        let mut end = first;
        loop {
            if let Some(hunk) = mine.get(i).filter(|hunk| hunk.base.start <= end) {
                end = end.max(hunk.base.end);
                i += 1;
            } else if let Some(hunk) = others.get(j).filter(|hunk| hunk.base.start <= end) {
                end = end.max(hunk.base.end);
                j += 1;
            } else {
                break;
            }
        }
        merged.extend(base[at..first].iter().copied());
        let region = first..end;
        let mine_there = apply(&base, &ours, &mine[from_mine..i], region.clone());
        let others_there = apply(&base, &theirs, &others[from_others..j], region);
        match (from_mine == i, from_others == j) {
            (false, true) => merged.push_str(&mine_there),
            (true, false) => merged.push_str(&others_there),
            _ if mine_there == others_there => merged.push_str(&mine_there),
            _ => return Merged::Clash,
        }
        at = end;
    }
    merged.extend(base[at..].iter().copied());
    Merged::Clean(merged)
}

/// A text's lines, each with its newline (the last may have none).
fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// A region of the base (line indices) replaced by a region of the other text.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Hunk {
    base: std::ops::Range<usize>,
    new: std::ops::Range<usize>,
}

/// The base's `region` with `hunks` (all inside it, in order) applied, from `new`'s lines.
fn apply(base: &[&str], new: &[&str], hunks: &[Hunk], region: std::ops::Range<usize>) -> String {
    let mut out = String::new();
    let mut at = region.start;
    for hunk in hunks {
        out.extend(base[at..hunk.base.start].iter().copied());
        out.extend(new[hunk.new.clone()].iter().copied());
        at = hunk.base.end;
    }
    out.extend(base[at..region.end].iter().copied());
    out
}

/// Differences beyond which a diff gives up and calls the whole differing middle one change:
/// a merge may then clash where it need not, but never merges wrongly, and time stays bounded.
const MAX_DIFFERENCES: usize = 1_000;

/// How `new` differs from `base`, as hunks in order: the common start and end trimmed, the middle
/// diffed with Myers' algorithm (fast when there are few differences, whatever the size).
fn hunks(base: &[&str], new: &[&str]) -> Vec<Hunk> {
    let prefix = base.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = base[prefix..].iter().rev().zip(new[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&base[prefix..base.len() - suffix], &new[prefix..new.len() - suffix]);
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    let whole = || vec![Hunk { base: prefix..prefix + a.len(), new: prefix..prefix + b.len() }];
    let Some(path) = myers(a, b) else { return whole() };
    // Walk the path; a run of steps off the diagonal is one hunk.
    let mut hunks = Vec::new();
    let mut open: Option<(usize, usize)> = None;
    for pair in path.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        let diagonal = x1 == x0 + 1 && y1 == y0 + 1;
        match (diagonal, open) {
            (true, Some((x, y))) => {
                hunks.push(Hunk { base: prefix + x..prefix + x0, new: prefix + y..prefix + y0 });
                open = None;
            }
            (false, None) => open = Some((x0, y0)),
            _ => {}
        }
    }
    if let (Some((x, y)), Some(&(xe, ye))) = (open, path.last()) {
        hunks.push(Hunk { base: prefix + x..prefix + xe, new: prefix + y..prefix + ye });
    }
    hunks
}

/// The shortest edit path from `a` to `b` as the points it passes, (0, 0) to (len a, len b); `None`
/// past `MAX_DIFFERENCES`.
fn myers(a: &[&str], b: &[&str]) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = (n + m) as usize;
    // For each number of differences d, the furthest x reached on each diagonal k = x - y, for k in
    // -d..=d: kept per d to walk back the path.
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut previous: Vec<isize> = vec![0];
    for d in 0..=max.min(MAX_DIFFERENCES) as isize {
        let mut v = vec![0isize; (2 * d + 1) as usize];
        let at = |row: &Vec<isize>, row_d: isize, k: isize| row[(k + row_d) as usize];
        for k in (-d..=d).step_by(2) {
            let mut x = if d == 0 {
                0
            } else if k == -d || (k != d && at(&previous, d - 1, k - 1) < at(&previous, d - 1, k + 1)) {
                at(&previous, d - 1, k + 1)
            } else {
                at(&previous, d - 1, k - 1) + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[(k + d) as usize] = x;
            if x >= n && y >= m {
                trace.push(v);
                return Some(walk_back(&trace, n, m));
            }
        }
        trace.push(v.clone());
        previous = v;
    }
    None
}

/// The points of the path found, from the trace of furthest reaches.
fn walk_back(trace: &[Vec<isize>], n: isize, m: isize) -> Vec<(usize, usize)> {
    let mut points = vec![(n as usize, m as usize)];
    let (mut x, mut y) = (n, m);
    for d in (1..trace.len() as isize).rev() {
        let previous = &trace[(d - 1) as usize];
        let at = |k: isize| previous[(k + d - 1) as usize];
        let k = x - y;
        let previous_k = if k == -d || (k != d && at(k - 1) < at(k + 1)) { k + 1 } else { k - 1 };
        let previous_x = at(previous_k);
        let previous_y = previous_x - previous_k;
        // The diagonal run back to where this difference ended.
        let (step_x, step_y) =
            if previous_k == k + 1 { (previous_x, previous_y + 1) } else { (previous_x + 1, previous_y) };
        while x > step_x && y > step_y {
            x -= 1;
            y -= 1;
            points.push((x as usize, y as usize));
        }
        x = previous_x;
        y = previous_y;
        points.push((x as usize, y as usize));
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        points.push((x as usize, y as usize));
    }
    points.reverse();
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "---\nstatus: todo\n---\n\n# Fix auth\n\n## Spec\nRefresh tokens.\n\n## Decisions\n";

    fn clean(base: &str, ours: &str, theirs: &str) -> String {
        match merge(base, ours, theirs) {
            Merged::Clean(text) => text,
            Merged::Clash => panic!("a clash merging\n{ours}\nwith\n{theirs}"),
        }
    }

    #[test]
    fn one_side_changed_is_that_side() {
        let ours = BASE.replace("Refresh tokens.", "Refresh tokens before they expire.");
        assert_eq!(clean(BASE, BASE, BASE), BASE);
        assert_eq!(clean(BASE, &ours, BASE), ours);
        assert_eq!(clean(BASE, BASE, &ours), ours);
    }

    #[test]
    fn an_agent_s_move_and_your_spec_edit_both_land() {
        let ours = BASE.replace("Refresh tokens.", "Refresh tokens.\nAnd log them.");
        let theirs = BASE.replace("status: todo", "status: review");
        let both =
            BASE.replace("status: todo", "status: review").replace("Refresh tokens.", "Refresh tokens.\nAnd log them.");
        assert_eq!(clean(BASE, &ours, &theirs), both);
        assert_eq!(clean(BASE, &theirs, &ours), both, "either way round");
    }

    #[test]
    fn insertions_and_deletions_in_different_places_both_land() {
        let ours = format!("{BASE}- 12-03: chose X\n");
        let theirs = BASE.replace("\n# Fix auth\n", "\n# Fix the auth\n");
        assert_eq!(clean(BASE, &ours, &theirs), format!("{}- 12-03: chose X\n", theirs));
        let deleted = BASE.replace("Refresh tokens.\n", "");
        assert_eq!(clean(BASE, &deleted, &theirs), theirs.replace("Refresh tokens.\n", ""));
    }

    #[test]
    fn the_same_change_on_both_sides_is_no_clash() {
        let edit = BASE.replace("status: todo", "status: done");
        assert_eq!(clean(BASE, &edit, &edit), edit);
    }

    #[test]
    fn changes_to_the_same_or_touching_lines_clash() {
        let ours = BASE.replace("Refresh tokens.", "Rotate tokens.");
        let theirs = BASE.replace("Refresh tokens.", "Revoke tokens.");
        assert_eq!(merge(BASE, &ours, &theirs), Merged::Clash);
        let next_line = BASE.replace("## Spec\n", "## Specification\n");
        assert_eq!(merge(BASE, &ours, &next_line), Merged::Clash, "touching lines");
        let here = BASE.replace("## Decisions\n", "## Decisions\n- mine\n");
        let there = BASE.replace("## Decisions\n", "## Decisions\n- theirs\n");
        assert_eq!(merge(BASE, &here, &there), Merged::Clash, "two insertions at one place");
    }

    #[test]
    fn a_missing_final_newline_is_kept_as_each_side_left_it() {
        let base = "a\nb\nc\nd";
        assert_eq!(clean(base, "A\nb\nc\nd", "a\nb\nc\nd\n"), "A\nb\nc\nd\n");
        assert_eq!(clean("", "", "new\n"), "new\n");
    }

    /// Lines drawn from a small alphabet, so texts share and repeat lines: Myers' hard cases.
    fn random_lines(seed: &mut u64) -> Vec<&'static str> {
        let mut next = || {
            *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (*seed >> 33) as usize
        };
        let len = next() % 9;
        (0..len).map(|_| ["a\n", "b\n", "c\n"][next() % 3]).collect()
    }

    #[test]
    fn diffs_rebuild_the_new_text_and_one_sided_merges_are_that_side() {
        let mut seed = 7;
        for _ in 0..5_000 {
            let (base, new) = (random_lines(&mut seed), random_lines(&mut seed));
            let rebuilt = apply(&base, &new, &hunks(&base, &new), 0..base.len());
            assert_eq!(rebuilt, new.concat(), "{base:?} to {new:?}");
            let (base, new) = (base.concat(), new.concat());
            assert_eq!(merge(&base, &new, &base), Merged::Clean(new.clone()));
            assert_eq!(merge(&base, &base, &new), Merged::Clean(new.clone()));
            assert_eq!(merge(&base, &new, &new), Merged::Clean(new.clone()));
        }
    }

    #[test]
    fn far_apart_edits_on_one_side_go_through_the_diff() {
        let base: String = (0..10_000).map(|i| format!("line {i}\n")).collect();
        let ours = base.replace("line 10\n", "line ten\n").replace("line 8000\n", "");
        let theirs = base.replace("line 5000\n", "line five thousand\n");
        let start = std::time::Instant::now();
        let merged = clean(&base, &ours, &theirs);
        assert_eq!(merged, ours.replace("line 5000\n", "line five thousand\n"));
        assert!(start.elapsed() < std::time::Duration::from_millis(50), "{:?}", start.elapsed());
    }

    #[test]
    fn a_large_file_with_far_apart_edits_merges_quickly() {
        let base: String = (0..10_000).map(|i| format!("line {i}\n")).collect();
        let ours = base.replace("line 10\n", "line ten\n");
        let theirs = base.replace("line 9000\n", "line nine thousand\n");
        let start = std::time::Instant::now();
        let merged = clean(&base, &ours, &theirs);
        assert!(merged.contains("line ten\n") && merged.contains("line nine thousand\n"));
        assert!(start.elapsed() < std::time::Duration::from_millis(50), "{:?}", start.elapsed());
    }
}
