//! Setting up a task's copies of its repos (`docs/plans/repo-setup.md`): `atl setup`, which a
//! new task's first pane runs before your shell. Each copy's `repos.yml` commands run in it, shown
//! as if you had typed them, marked in violet (automations); then what your checkout has that the
//! copy lacks. Pure here: running a command, asking about one, and looking for files are given.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use crate::board::Hook;

/// One copy of a repo in a task's folder, and how it is set up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    /// The repo (`github.com/org/api`), as `repos.yml` and trust name it.
    pub repo: String,
    /// How it is said (`api`): its folder's name in the task folder.
    pub name: String,
    /// The copy: the task's worktree of the repo.
    pub dir: PathBuf,
    /// This Mac's checkout of the repo, as `MAIN_CHECKOUT`, and as it is said (`~/code/api`).
    pub main_checkout: PathBuf,
    pub main_said: String,
    /// Its commands, from `repos.yml`.
    pub setup: Vec<Hook>,
}

/// Each copy `plan` makes, with its setup from `repos`; `home` to say where its checkout is.
pub fn copies(
    plan: &crate::task_folder::Plan,
    repos: &crate::repos_file::Repos,
    home: Option<&std::path::Path>,
) -> Vec<Copy> {
    let name =
        |path: &std::path::Path| path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    plan.worktrees
        .iter()
        .map(|planned| Copy {
            repo: planned.repo.clone(),
            name: name(&planned.path),
            dir: planned.path.clone(),
            main_checkout: planned.clone.clone(),
            main_said: crate::paths::tilde(&planned.clone, home),
            setup: repos.setup_of(&planned.repo).to_vec(),
        })
        .collect()
}

/// How a command ended: its exit code (`None`: a signal ended it), or why it never started; and
/// how long it took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub exit: Result<Option<i32>, String>,
    pub took: Duration,
}

/// What you said to a command you never trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    /// Yes, and never ask again for it.
    Always,
    No,
}

/// The colours the lines are written in (`core::ink`): a terminal's, or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ink {
    pub automation: String,
    pub secondary: String,
    pub quiet: String,
    pub failed: String,
    pub reset: String,
}

impl Ink {
    /// As a terminal shows them: 24-bit colour.
    pub fn terminal() -> Ink {
        use crate::ink::{AUTOMATION, FAILED, QUIET, RESET, SECONDARY, fg};
        Ink {
            automation: fg(AUTOMATION),
            secondary: fg(SECONDARY),
            quiet: fg(QUIET),
            failed: fg(FAILED),
            reset: RESET.into(),
        }
    }

    /// Words only.
    pub fn plain() -> Ink {
        Ink {
            automation: String::new(),
            secondary: String::new(),
            quiet: String::new(),
            failed: String::new(),
            reset: String::new(),
        }
    }
}

/// What a setup is given: the task's copies, what went wrong before (said first), and where its
/// `repos.yml` is, as said (`~/vault/repos.yml`).
#[derive(Clone, Debug)]
pub struct Setup<'a> {
    pub copies: &'a [Copy],
    pub trouble: &'a [String],
    pub repos_file: &'a str,
}

/// What a setup came to: how many commands failed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub failed: usize,
}

/// The violet bar that starts each line Atelier writes, where a prompt would be.
pub fn bar(ink: &Ink) -> String {
    format!("{}\u{258d}{}", ink.automation, ink.reset)
}

/// A setup command, as if you had typed it: `▍ api · npm install  repos.yml`; one of several
/// lines, each further line under its first.
pub fn announced(ink: &Ink, copy: &Copy, hook: &Hook) -> String {
    let Ink { secondary, quiet, reset, .. } = ink;
    let (bar, file) = (bar(ink), crate::repos_file::FILE);
    let mut lines = hook.cmd.trim_end_matches(['\n', '\r']).lines();
    let first = lines.next().unwrap_or_default();
    let mut said = format!("{bar} {secondary}{} \u{b7}{reset} {first}  {quiet}{file}{reset}\n", copy.name);
    let under = " ".repeat(copy.name.chars().count() + " \u{b7} ".chars().count());
    for line in lines {
        said.push_str(&format!("{bar} {under}{line}\n"));
    }
    said
}

/// How a command ended, as said under it (`▍ ✓ 0.2s`, a failure in coral), and whether it passed.
pub fn ended_line(ink: &Ink, ended: &Ended) -> (String, bool) {
    let Ink { secondary, failed, reset, .. } = ink;
    let (bar, took) = (bar(ink), crate::date::clock(ended.took));
    let failure = match &ended.exit {
        Ok(Some(0)) => None,
        Ok(Some(code)) => Some(format!("exit {code} \u{b7} {took}")),
        Ok(None) => Some(format!("stopped by a signal \u{b7} {took}")),
        Err(why) => Some(format!("could not start: {why}")),
    };
    match failure {
        None => (format!("{bar} {secondary}\u{2713} {took}{reset}\n"), true),
        Some(failure) => (format!("{bar} {failed}\u{d7} {failure}{reset}\n"), false),
    }
}

/// Sets `copies` up, writing to `out` as it goes: each copy's commands in order, each announced
/// (`▍ api · npm install  repos.yml`) and its end said (`▍ ✓ 0.2s`, `▍ × exit 1 · 4.1s` in coral);
/// a command not `trusted` asked about first (`ask`), skipped on no; a copy stopping at its first
/// failure, the others going on. Then, for each copy, what its checkout has that it lacks
/// (`lacks`), and the `atl link` line that links one for every task; `atl setup` again after a
/// failure. What went wrong before any of it (`trouble`: a copy that could not be made, a line of
/// `repos.yml` left out) is said first, in coral. Nothing to say, nothing written.
pub fn run(
    setup: &Setup,
    ink: &Ink,
    trusted: impl Fn(&Copy, &Hook) -> bool,
    mut ask: impl FnMut(&Copy, &Hook, &mut dyn Write) -> Answer,
    mut exec: impl FnMut(&Copy, &Hook) -> Ended,
    mut lacks: impl FnMut(&Copy) -> Vec<String>,
    out: &mut dyn Write,
) -> std::io::Result<Done> {
    let Setup { copies, trouble, repos_file } = setup;
    let Ink { secondary, failed, reset, .. } = ink;
    let bar = bar(ink);
    let mut done = Done::default();
    let mut said = false;
    for why in *trouble {
        said = true;
        writeln!(out, "{bar} {failed}\u{d7} {why}{reset}")?;
    }
    for copy in *copies {
        for hook in &copy.setup {
            said = true;
            write!(out, "{}", announced(ink, copy, hook))?;
            if !trusted(copy, hook) && ask(copy, hook, out) == Answer::No {
                writeln!(out, "{bar} {secondary}skipped{reset}")?;
                continue;
            }
            out.flush()?;
            let (line, ok) = ended_line(ink, &exec(copy, hook));
            write!(out, "{line}")?;
            if !ok {
                done.failed += 1;
                break;
            }
        }
    }
    let mut after = String::new();
    let mut example = None;
    for copy in *copies {
        let files = lacks(copy);
        let Some(first) = files.first() else { continue };
        example.get_or_insert_with(|| first.clone());
        let main = &copy.main_said;
        after.push_str(&format!(
            "{bar} {secondary}{main} has files that look like secrets or settings, not in this copy:{reset}\n"
        ));
        for file in files.iter().take(MAX_SAID) {
            after.push_str(&format!("{bar}   {file}\n"));
        }
        if files.len() > MAX_SAID {
            after.push_str(&format!("{bar}   {secondary}and {} more{reset}\n", files.len() - MAX_SAID));
        }
    }
    if done.failed > 0 {
        after.push_str(&format!("{bar} {secondary}run the setup again:{reset} atl setup\n"));
    }
    // How it works, every time a task's copies are set up: the command, and the file to open.
    if !copies.is_empty() {
        let link = match &example {
            Some(file) => format!("{secondary}link one into every task's copy:{reset} atl link {file}"),
            None => format!("{secondary}link a file of your checkout into every task's copy:{reset} atl link <file>"),
        };
        after.push_str(&format!("{bar} {link}\n"));
        after.push_str(&format!("{bar} {secondary}how each repo's copy is set up:{reset} {repos_file}\n"));
    }
    // A blank line closes the commands, and what follows them, before your prompt.
    if said {
        writeln!(out)?;
    }
    if !after.is_empty() {
        writeln!(out, "{after}")?;
    }
    out.flush()?;
    Ok(done)
}

/// The setup line that links `file` from your checkout into a copy: what `atl link` adds.
pub fn link_line(file: &str) -> String {
    let word = crate::quote::shell_word(file);
    match word == file {
        true => format!("ln -sf \"$MAIN_CHECKOUT/{file}\" {file}"),
        // A name the shell would split or read: quoted, outside the variable's quotes.
        false => format!("ln -sf \"$MAIN_CHECKOUT\"/{word} {word}"),
    }
}

/// A task's copies, made where they are missing (only adding, as opening its space does), each
/// with its setup; and what went wrong on the way, to say: what `atl setup` sets up. `reference`
/// names the task as `atl` does (an id, `board/id`, or its branch). Disk and git.
pub fn of_task(
    root: &std::path::Path,
    machine: &crate::machine::Machine,
    reference: &str,
    home: Option<&std::path::Path>,
) -> Result<(Vec<Copy>, Vec<String>), String> {
    let vault = crate::vault::Vault::load(root).map_err(|e| format!("cannot read the vault: {e}"))?;
    let (board, task) = vault.resolve(reference).map_err(|e| format!("{reference}: {e}"))?;
    let (plan, folder, _) = crate::task_folder::make(root, machine, board.name(), &task.id, &task.repos);
    let repos = crate::repos_file::load(root)?;
    let mut trouble = folder.errors;
    trouble.extend(folder.missing.iter().map(|repo| format!("{repo} has no checkout on this Mac: not set up")));
    let file = crate::repos_file::FILE;
    trouble.extend(repos.bad.iter().map(|(line, why)| format!("{file} line {line}: {why}")));
    // A copy that could not be made has nothing to set up: said above.
    let copies = copies(&plan, &repos, home).into_iter().filter(|copy| copy.dir.is_dir()).collect();
    Ok((copies, trouble))
}

/// The largest file offered for linking: secrets and configs are small; caches and databases are not.
pub const MAX_OFFERED: u64 = 64 * 1024;

/// What a path holds, when it looks like a secret or a setting (David: a few words that match, not
/// everything git ignores, which in a real repo is caches, samples and data by the hundred).
pub const LOOKS_LIKE: [&str; 7] = [".env", "config", "secret", "credential", ".local", ".pem", ".key"];

/// The most files a copy is said to lack: what is past it is counted (`and 3 more`).
pub const MAX_SAID: usize = 5;

/// What a copy lacks, as setup says it (`docs/plans/repo-setup.md`), from `listed`, `git ls-files
/// --others --ignored --exclude-standard --directory -z` in your checkout: the files git ignores
/// there whose path holds one of `LOOKS_LIKE` (any case), small (`size`, none for one that cannot be
/// read) and missing from the copy (`in_copy`). Folders (`node_modules/`) are what setup commands
/// make again: never offered. In git's order.
pub fn missing(listed: &str, size: impl Fn(&str) -> Option<u64>, in_copy: impl Fn(&str) -> bool) -> Vec<String> {
    let looks_like = |path: &str| {
        let path = path.to_lowercase();
        LOOKS_LIKE.iter().any(|word| path.contains(word))
    };
    listed
        .split('\0')
        .filter(|path| !path.is_empty() && !path.ends_with('/') && looks_like(path))
        .filter(|path| size(path).is_some_and(|size| size <= MAX_OFFERED))
        .filter(|path| !in_copy(path))
        .map(String::from)
        .collect()
}

/// What a copy lacks: `missing`, read from the checkout at `main` (git, then the
/// files' sizes) and the copy at `copy`. Disk and git: off the UI thread.
pub fn missing_in(main: &std::path::Path, copy: &std::path::Path) -> Result<Vec<String>, String> {
    let args = ["ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z"];
    let listed = crate::git::run_untrimmed(main, &args)?;
    let size =
        |path: &str| std::fs::metadata(main.join(path)).ok().filter(|file| file.is_file()).map(|file| file.len());
    // A link already there counts, wherever it points.
    let in_copy = |path: &str| copy.join(path).symlink_metadata().is_ok();
    Ok(missing(&listed, size, in_copy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(name: &str, cmds: &[&str]) -> Copy {
        Copy {
            repo: format!("github.com/org/{name}"),
            name: name.into(),
            dir: format!("/w/t/{name}").into(),
            main_checkout: format!("/Users/me/code/{name}").into(),
            main_said: format!("~/code/{name}"),
            setup: cmds.iter().map(|cmd| Hook { name: None, cmd: cmd.to_string() }).collect(),
        }
    }

    fn ended(exit: i32, millis: u64) -> Ended {
        Ended { exit: Ok(Some(exit)), took: Duration::from_millis(millis) }
    }

    /// What `run` wrote, words only, and what it ran.
    fn said(
        copies: &[Copy],
        trusted: impl Fn(&Copy, &Hook) -> bool,
        answer: Answer,
        exits: &[(&str, i32)],
        lacking: &[(&str, &[&str])],
    ) -> (String, Vec<String>, Done) {
        let mut out = Vec::new();
        let mut ran = Vec::new();
        let done = run(
            &Setup { copies, trouble: &[], repos_file: "~/v/repos.yml" },
            &Ink::plain(),
            trusted,
            |_, _, out| {
                let _ = write!(out, "[asked] ");
                answer
            },
            |copy, hook| {
                ran.push(format!("{} {}", copy.name, hook.cmd));
                let exit = exits.iter().find(|(cmd, _)| *cmd == hook.cmd).map_or(0, |(_, exit)| *exit);
                ended(exit, 200)
            },
            |copy| {
                let files = lacking.iter().find(|(name, _)| *name == copy.name).map(|(_, files)| files.to_vec());
                files.unwrap_or_default().into_iter().map(String::from).collect()
            },
            &mut out,
        )
        .unwrap();
        (String::from_utf8(out).unwrap(), ran, done)
    }

    #[test]
    fn each_copy_the_task_makes_comes_with_its_repo_s_setup() {
        use crate::task_folder::{Plan, Planned};
        let planned = |name: &str| Planned {
            repo: format!("github.com/org/{name}"),
            clone: format!("/Users/me/code/{name}").into(),
            path: format!("/w/t/{name}").into(),
        };
        let plan = Plan {
            dir: "/w/t".into(),
            branch: "task/t".into(),
            worktrees: vec![planned("api"), planned("web")],
            missing: vec![],
            invalid: vec![],
            open_in: "/w/t".into(),
        };
        let repos = crate::repos_file::Repos::from_raw("github.com/org/web:\n  setup: [npm install]\n").unwrap();
        let copies = copies(&plan, &repos, Some(std::path::Path::new("/Users/me")));
        assert_eq!(copies.len(), 2, "every copy: what it lacks is said even with no setup");
        assert_eq!((copies[0].name.as_str(), copies[0].setup.len()), ("api", 0));
        assert_eq!(copies[1], copy("web", &["npm install"]));
    }

    #[test]
    fn each_command_is_announced_run_and_its_end_said() {
        let (out, ran, done) =
            said(&[copy("api", &["ln -sf x .env"]), copy("web", &["npm install"])], |_, _| true, Answer::Yes, &[], &[]);
        assert_eq!(ran, ["api ln -sf x .env", "web npm install"]);
        assert_eq!(
            out,
            concat!(
                "\u{258d} api \u{b7} ln -sf x .env  repos.yml\n\u{258d} \u{2713} 0.2s\n",
                "\u{258d} web \u{b7} npm install  repos.yml\n\u{258d} \u{2713} 0.2s\n\n",
                "\u{258d} link a file of your checkout into every task's copy: atl link <file>\n",
                "\u{258d} how each repo's copy is set up: ~/v/repos.yml\n\n"
            )
        );
        assert_eq!(done, Done { failed: 0 });
    }

    #[test]
    fn a_command_of_several_lines_is_announced_line_by_line_under_its_first() {
        let hook = Hook { name: None, cmd: "test -f .env ||\n  ln -sf x .env\n".into() };
        assert_eq!(
            announced(&Ink::plain(), &copy("api", &[]), &hook),
            "\u{258d} api \u{b7} test -f .env ||  repos.yml\n\u{258d}         ln -sf x .env\n"
        );
    }

    #[test]
    fn a_failure_stops_its_copy_in_coral_and_the_others_go_on() {
        let copies = [copy("api", &["exit 3", "never"]), copy("web", &["touch still"])];
        let (out, ran, done) = said(&copies, |_, _| true, Answer::Yes, &[("exit 3", 3)], &[]);
        assert_eq!(ran, ["api exit 3", "web touch still"], "stopped there, the next copy ran");
        assert!(out.contains("\u{258d} \u{d7} exit 3 \u{b7} 0.2s\n"), "{out}");
        assert!(out.contains("\u{258d} run the setup again: atl setup\n"), "{out}");
        assert_eq!(done, Done { failed: 1 });
    }

    #[test]
    fn a_command_never_trusted_is_asked_about_and_skipped_on_no() {
        let copies = [copy("api", &["npm install"])];
        let (out, ran, _) = said(&copies, |_, _| false, Answer::No, &[], &[]);
        assert!(ran.is_empty(), "not run");
        assert!(out.contains("[asked] ") && out.contains("\u{258d} skipped\n"), "{out}");
        let (_, ran, _) = said(&copies, |_, _| false, Answer::Always, &[], &[]);
        assert_eq!(ran, ["api npm install"]);
    }

    #[test]
    fn what_a_copy_lacks_is_said_with_the_line_that_links_one() {
        let copies = [copy("api", &[]), copy("web", &[])];
        let lacking: &[&str] = &[".env.local", "config/keys.json", "a.env", "b.env", "c.env", "d.env", "e.env"];
        let (out, ran, _) = said(&copies, |_, _| true, Answer::Yes, &[], &[("web", lacking)]);
        assert!(ran.is_empty());
        assert_eq!(
            out,
            concat!(
                "\u{258d} ~/code/web has files that look like secrets or settings, not in this copy:\n",
                "\u{258d}   .env.local\n\u{258d}   config/keys.json\n\u{258d}   a.env\n\u{258d}   b.env\n\u{258d}   c.env\n",
                "\u{258d}   and 2 more\n",
                "\u{258d} link one into every task's copy: atl link .env.local\n",
                "\u{258d} how each repo's copy is set up: ~/v/repos.yml\n\n"
            ),
            "at most five, so a pane never floods"
        );
    }

    #[test]
    fn what_went_wrong_before_is_said_first_in_coral() {
        let mut out = Vec::new();
        let trouble = ["repos.yml line 3: its commands go under `setup:`".to_string()];
        let ink = Ink { failed: "<coral>".into(), ..Ink::plain() };
        run(
            &Setup { copies: &[copy("api", &[])], trouble: &trouble, repos_file: "~/v/repos.yml" },
            &ink,
            |_, _| true,
            |_, _, _| Answer::Yes,
            |_, _| ended(0, 0),
            |_| vec![],
            &mut out,
        )
        .unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(
            out.starts_with("\u{258d} <coral>\u{d7} repos.yml line 3: its commands go under `setup:`\n\n"),
            "{out}"
        );
    }

    #[test]
    fn a_link_line_names_the_file_in_your_checkout_and_in_the_copy() {
        assert_eq!(link_line(".env"), "ln -sf \"$MAIN_CHECKOUT/.env\" .env");
        assert_eq!(link_line("config/keys.json"), "ln -sf \"$MAIN_CHECKOUT/config/keys.json\" config/keys.json");
        assert_eq!(
            link_line("my keys"),
            "ln -sf \"$MAIN_CHECKOUT\"/'my keys' 'my keys'",
            "a name the shell would split"
        );
    }

    #[test]
    fn a_task_with_no_copy_writes_nothing() {
        let (out, _, _) = said(&[], |_, _| true, Answer::Yes, &[], &[]);
        assert_eq!(out, "");
    }

    #[test]
    fn its_lines_are_marked_in_violet_and_a_failure_in_coral() {
        let mut out = Vec::new();
        let ink = Ink::terminal();
        run(
            &Setup { copies: &[copy("api", &["false"])], trouble: &[], repos_file: "~/v/repos.yml" },
            &ink,
            |_, _| true,
            |_, _, _| Answer::Yes,
            |_, _| ended(1, 0),
            |_| vec![],
            &mut out,
        )
        .unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(out.starts_with(&format!("{}\u{258d}{}", ink.automation, ink.reset)), "{out:?}");
        assert!(out.contains(&format!("{}\u{d7} exit 1", ink.failed)), "{out:?}");
    }

    #[test]
    fn what_is_offered_is_small_files_that_look_like_secrets_or_settings_the_copy_lacks() {
        let listed = concat!(
            ".env\0node_modules/\0config/secrets.yml\0.DS_Store\0npm-debug.log\0wlens/.cache/samples/prod.fct.json\0",
            "whimdash/page_dates.json\0.claude/settings.local.json\0certs/server.PEM\0app.key\0creds.json\0",
            "aws/credentials\0big.env\0.env.local\0has it.env\0gone.env\0"
        );
        let size = |path: &str| match path {
            "big.env" => Some(MAX_OFFERED + 1),
            "gone.env" => None,
            _ => Some(120),
        };
        let in_copy = |path: &str| path == "has it.env";
        let offered = [
            ".env",
            "config/secrets.yml",
            ".claude/settings.local.json",
            "certs/server.PEM",
            "app.key",
            "aws/credentials",
            ".env.local",
        ];
        assert_eq!(missing(listed, size, in_copy), offered, "caches, samples and data never");
        assert_eq!(missing("", size, in_copy), Vec::<String>::new());
        assert_eq!(missing(".env\0", |_| Some(MAX_OFFERED), |_| false), [".env"], "at most, offered");
    }
}
