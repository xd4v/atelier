//! The done timeline (`mockups/atelier-done-timeline.html`): a board's tasks in its last column, by
//! when each got there, newest first, a day at a time, within a range. When a task got there is
//! the vault's history's (each move is a commit, `autocommit`), else its file's time.

use std::collections::HashMap;
use std::path::Path;

use crate::task::TaskId;

/// A day in seconds.
const DAY: i64 = 86_400;

/// Which days the timeline shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    /// The last so many days, today included.
    Days(u32),
    ThisYear,
    All,
    /// From one day to another, both included.
    Custom {
        from: Date,
        to: Date,
    },
}

/// A calendar day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i64,
    pub month: u32,
    pub day: u32,
}

/// The presets the range menu offers, in order.
pub const PRESETS: [Range; 5] = [Range::Days(7), Range::Days(28), Range::Days(90), Range::ThisYear, Range::All];

impl Range {
    /// As the breadcrumb and the menu say it: `last 28 days`, `this year`, `8 nov to 6 dec 2026`.
    pub fn label(&self) -> String {
        match self {
            Range::Days(days) => format!("last {days} days"),
            Range::ThisYear => "this year".into(),
            Range::All => "all time".into(),
            Range::Custom { from, to } => format!("{} to {}", date_words(*from), date_words(*to)),
        }
    }

    /// Its first and last instants (seconds since 1970), in a place `offset` seconds east of UTC;
    /// `None` where it is open.
    pub fn bounds(&self, now: i64, offset: i64) -> (Option<i64>, Option<i64>) {
        let start_of = |days: i64| days * DAY - offset;
        let today = (now + offset).div_euclid(DAY);
        match *self {
            Range::Days(days) => (Some(start_of(today - i64::from(days.max(1)) + 1)), None),
            Range::ThisYear => (Some(start_of(days_from_civil(date_of(now, offset).year, 1, 1))), None),
            Range::All => (None, None),
            Range::Custom { from, to } => (
                Some(start_of(days_from_civil(from.year, from.month, from.day))),
                Some(start_of(days_from_civil(to.year, to.month, to.day) + 1) - 1),
            ),
        }
    }
}

/// The day count from 1970-01-01 of a calendar date (Howard Hinnant's `days_from_civil`), the
/// inverse of `date::civil_from_days`.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let (month, day) = (i64::from(month), i64::from(day));
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// A day as the custom range's fields read it, `8 nov 2026` (a month's first three letters, any
/// case), or `2026-11-08`.
pub fn parse_date(text: &str) -> Option<Date> {
    let text = text.trim();
    let (year, month, day) = match text.split_whitespace().collect::<Vec<_>>()[..] {
        [day, month, year] => {
            let month = month.to_ascii_lowercase();
            let at = MONTHS.iter().position(|name| month.len() >= 3 && month.starts_with(name))?;
            (year.parse().ok()?, at as u32 + 1, day.parse().ok()?)
        }
        [one] => match one.split('-').collect::<Vec<_>>()[..] {
            [year, month, day] => (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?),
            _ => return None,
        },
        _ => return None,
    };
    // A day the calendar has: one past its month's end comes back as another.
    let back = crate::date::civil_from_days(days_from_civil(year, month, day));
    (back == (year, month, day)).then_some(Date { year, month, day })
}

/// A day as the custom range's fields say it: `8 nov 2026`.
pub fn date_words(date: Date) -> String {
    format!("{} {} {}", date.day, MONTHS[date.month.clamp(1, 12) as usize - 1], date.year)
}

/// The day of an instant, in a place `offset` seconds east of UTC.
pub fn date_of(at: i64, offset: i64) -> Date {
    let (year, month, day) = crate::date::civil_from_days((at + offset).div_euclid(DAY));
    Date { year, month, day }
}

/// When each task last moved into `column`, from `git log --format=%x1e%ct%n%B` (newest first):
/// a commit line `id: from → column` or `id: created in column`.
pub fn done_times(log: &str, column: &str) -> HashMap<TaskId, i64> {
    let (moved, made) = (format!(" \u{2192} {column}"), format!("created in {column}"));
    let mut done = HashMap::new();
    for commit in log.split('\u{1e}') {
        let mut lines = commit.lines();
        let Some(at) = lines.next().and_then(|at| at.trim().parse::<i64>().ok()) else { continue };
        for line in lines {
            let Some((id, said)) = line.trim().split_once(": ") else { continue };
            let Ok(id) = TaskId::parse(id) else { continue };
            let what = said.split(" \u{b7} ").next().unwrap_or("");
            if what.ends_with(&moved) || what == made {
                done.entry(id).or_insert(at);
            }
        }
    }
    done
}

/// When each task of `board` last moved into `column`, read from the vault's history at `root`
/// (since `since`, when given); none where the vault keeps no history. Git: off the UI thread.
pub fn read_done_times(root: &Path, board: &str, column: &str, since: Option<i64>) -> HashMap<TaskId, i64> {
    let since = since.map(|since| format!("--since=@{since}"));
    let path = format!("boards/{board}");
    let mut args = vec!["log", "--format=%x1e%ct%n%B"];
    args.extend(since.as_deref());
    args.extend(["--", path.as_str()]);
    crate::git::run_untrimmed(root, &args).map(|log| done_times(&log, column)).unwrap_or_default()
}

/// A day of the timeline: what it is called, and its tasks with when each got there (`17:52`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Day {
    pub title: String,
    pub tasks: Vec<(TaskId, String)>,
}

/// `done` (each task and when it got there) as the timeline shows it within `range`: a day at a
/// time, newest first, each called `today · sun 6 dec`, `yesterday · sat 5 dec`, `fri 4 dec`, its
/// year said once it is not this one.
pub fn days(done: &[(TaskId, i64)], range: Range, now: i64, offset: i64) -> Vec<Day> {
    let (start, end) = range.bounds(now, offset);
    let mut shown: Vec<&(TaskId, i64)> = done
        .iter()
        .filter(|(_, at)| start.is_none_or(|start| *at >= start) && end.is_none_or(|end| *at <= end))
        .collect();
    shown.sort_by(|(a_id, a), (b_id, b)| b.cmp(a).then_with(|| a_id.cmp(b_id)));
    let today = (now + offset).div_euclid(DAY);
    let this_year = date_of(now, offset).year;
    let mut days: Vec<Day> = Vec::new();
    let mut last = None;
    for (task, at) in shown {
        let local = at + offset;
        let day = local.div_euclid(DAY);
        if last != Some(day) {
            last = Some(day);
            let date = date_of(*at, offset);
            let weekday = WEEKDAYS[(day + 4).rem_euclid(7) as usize];
            let mut title = format!("{weekday} {} {}", date.day, MONTHS[date.month as usize - 1]);
            if date.year != this_year {
                title = format!("{title} {}", date.year);
            }
            match today - day {
                0 => title = format!("today \u{b7} {title}"),
                1 => title = format!("yesterday \u{b7} {title}"),
                _ => {}
            }
            days.push(Day { title, tasks: Vec::new() });
        }
        let minutes = local.rem_euclid(DAY) / 60;
        let time = format!("{:02}:{:02}", minutes / 60, minutes % 60);
        if let Some(day) = days.last_mut() {
            day.tasks.push((task.clone(), time));
        }
    }
    days
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sun 6 Dec 2026, 18:00 in Paris (UTC+1).
    const NOW: i64 = 1_796_576_400;
    const PARIS: i64 = 3_600;

    fn id(task: &str) -> TaskId {
        TaskId::parse(task).unwrap()
    }

    fn date(year: i64, month: u32, day: u32) -> Date {
        Date { year, month, day }
    }

    #[test]
    fn a_task_is_done_when_it_last_moved_into_the_column() {
        let log = "\u{1e}1796576000\nm4-2: review → done\n\nTask-Id: m4-2\n\
                   \u{1e}1796570000\n3 tasks: m4-4, m5-1, x\n\nm4-4: review → done · implementation\nm5-1: in-progress → review\nx: created in done\n\nTask-Id: m4-4\n\
                   \u{1e}1796500000\nm4-2: done → review\n\
                   \u{1e}1796400000\nm4-2: review → done\n\
                   \u{1e}1796300000\nboard atelier: board.yml\n";
        let done = done_times(log, "done");
        assert_eq!(done.get(&id("m4-2")), Some(&1_796_576_000), "the newest move into it");
        assert_eq!(done.get(&id("m4-4")), Some(&1_796_570_000), "a line among several");
        assert_eq!(done.get(&id("x")), Some(&1_796_570_000), "made there");
        assert_eq!(done.get(&id("m5-1")), None, "moved elsewhere");
        assert_eq!(done.len(), 3);
    }

    #[test]
    fn done_times_are_read_from_the_vault_s_history_and_none_without_one() {
        let dir = std::env::temp_dir().join(format!("atelier-timeline-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("boards/b")).unwrap();
        assert!(read_done_times(&dir, "b", "done", None).is_empty(), "no history: none");
        let git = |args: &[&str]| {
            let ran = std::process::Command::new("git").args(args).current_dir(&dir).output().unwrap();
            assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        };
        git(&["init", "-q"]);
        for (status, message) in [("review", "x: created in review"), ("done", "x: review \u{2192} done")] {
            std::fs::write(dir.join("boards/b/x.md"), format!("---\nstatus: {status}\n---\n# X\n")).unwrap();
            git(&["add", "."]);
            git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", message]);
        }
        let done = read_done_times(&dir, "b", "done", None);
        assert!(done.contains_key(&id("x")), "{done:?}");
        assert!(read_done_times(&dir, "b", "done", Some(i64::from(i32::MAX))).is_empty(), "since a time to come");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_day_reads_as_typed_and_says_itself_the_same_way() {
        assert_eq!(parse_date("8 nov 2026"), Some(date(2026, 11, 8)));
        assert_eq!(parse_date(" 6 Dec 2026 "), Some(date(2026, 12, 6)));
        assert_eq!(parse_date("2026-11-08"), Some(date(2026, 11, 8)));
        for not in ["", "31 feb 2026", "8 nov", "nov 8 2026", "8 xyz 2026"] {
            assert_eq!(parse_date(not), None, "{not:?}");
        }
        assert_eq!(date_words(date(2026, 11, 8)), "8 nov 2026");
        assert_eq!(date_of(NOW, PARIS), date(2026, 12, 6));
        assert_eq!(date_of(NOW + 6 * 3600 + 1, PARIS), date(2026, 12, 7), "past midnight in Paris");
    }

    #[test]
    fn a_range_says_itself_and_its_bounds_are_whole_local_days() {
        assert_eq!(Range::Days(28).label(), "last 28 days");
        assert_eq!(Range::ThisYear.label(), "this year");
        assert_eq!(Range::All.label(), "all time");
        let custom = Range::Custom { from: date(2026, 11, 8), to: date(2026, 12, 6) };
        assert_eq!(custom.label(), "8 nov 2026 to 6 dec 2026");
        // Midnight of Sun 6 Dec in Paris, as UTC seconds.
        let midnight = NOW - 18 * 3600;
        assert_eq!(Range::Days(1).bounds(NOW, PARIS), (Some(midnight), None), "today");
        assert_eq!(Range::Days(7).bounds(NOW, PARIS), (Some(midnight - 6 * DAY), None));
        assert_eq!(Range::All.bounds(NOW, PARIS), (None, None));
        let (start, _) = Range::ThisYear.bounds(NOW, PARIS);
        assert_eq!(date_of(start.unwrap(), PARIS), date(2026, 1, 1));
        assert_eq!(date_of(start.unwrap() - 1, PARIS), date(2025, 12, 31));
        assert_eq!(custom.bounds(NOW, PARIS), (Some(midnight - 28 * DAY), Some(midnight + DAY - 1)));
    }

    #[test]
    fn done_tasks_are_shown_a_day_at_a_time_newest_first_within_the_range() {
        let at = |day_back: i64, hour: i64, minute: i64| NOW - 18 * 3600 - day_back * DAY + hour * 3600 + minute * 60;
        let done = [
            (id("a"), at(0, 14, 55)),
            (id("b"), at(0, 17, 52)),
            (id("c"), at(1, 19, 12)),
            (id("d"), at(2, 9, 15)),
            (id("e"), at(400, 10, 0)),
        ];
        let shown = days(&done, Range::Days(28), NOW, PARIS);
        let titles: Vec<&str> = shown.iter().map(|day| day.title.as_str()).collect();
        assert_eq!(titles, ["today \u{b7} sun 6 dec", "yesterday \u{b7} sat 5 dec", "fri 4 dec"]);
        assert_eq!(shown[0].tasks, [(id("b"), "17:52".to_string()), (id("a"), "14:55".to_string())], "newest first");
        let all = days(&done, Range::All, NOW, PARIS);
        assert_eq!(all.last().unwrap().title, "sat 1 nov 2025", "another year says it");
        assert_eq!(days(&done, Range::Custom { from: date(2026, 12, 5), to: date(2026, 12, 5) }, NOW, PARIS).len(), 1);
    }
}
