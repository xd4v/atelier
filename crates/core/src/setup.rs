//! Setting up a task's copies of its repos (`docs/plans/repo-setup.md`): the script the setup tab
//! runs, each repo's `repos.yml` commands in its copy, one after another, before your eyes.

use std::path::PathBuf;

use crate::board::Hook;

/// One copy of a repo in a task's folder, and how it is set up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    /// How it is said (`api`): its folder's name in the task folder.
    pub name: String,
    /// The copy: the task's worktree of the repo.
    pub dir: PathBuf,
    /// This Mac's checkout of the repo, as `MAIN_CHECKOUT`.
    pub main_checkout: PathBuf,
    /// Its commands, from `repos.yml`.
    pub setup: Vec<Hook>,
}

/// The largest file "Link it?" offers: secrets and configs are small; caches and databases are not.
pub const MAX_OFFERED: u64 = 64 * 1024;

/// What "Link it?" offers (`docs/plans/repo-setup.md`), from `listed`, `git ls-files --others
/// --ignored --exclude-standard --directory -z` in your checkout: the files git ignores there that
/// are small (`size`, none for one that cannot be read), not noise (`.DS_Store`, logs), missing
/// from the copy (`in_copy`) and not declined. Folders (`node_modules/`) are what setup commands
/// make again: never offered. In git's order.
pub fn missing(
    listed: &str,
    size: impl Fn(&str) -> Option<u64>,
    in_copy: impl Fn(&str) -> bool,
    declined: &[String],
) -> Vec<String> {
    let noise = |path: &str| {
        let name = path.rsplit('/').next().unwrap_or(path);
        name == ".DS_Store" || name.ends_with(".log")
    };
    listed
        .split('\0')
        .filter(|path| !path.is_empty() && !path.ends_with('/') && !noise(path))
        .filter(|path| size(path).is_some_and(|size| size <= MAX_OFFERED))
        .filter(|path| !in_copy(path) && !declined.iter().any(|declined| declined == path))
        .map(String::from)
        .collect()
}

/// What "Link it?" offers for a copy: `missing`, read from the checkout at `main` (git, then the
/// files' sizes) and the copy at `copy`. Disk and git: off the UI thread.
pub fn missing_in(main: &std::path::Path, copy: &std::path::Path, declined: &[String]) -> Result<Vec<String>, String> {
    let args = ["ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z"];
    let listed = crate::git::run_untrimmed(main, &args)?;
    let size =
        |path: &str| std::fs::metadata(main.join(path)).ok().filter(|file| file.is_file()).map(|file| file.len());
    // A link already there counts, wherever it points.
    let in_copy = |path: &str| copy.join(path).symlink_metadata().is_ok();
    Ok(missing(&listed, size, in_copy, declined))
}

/// The words the script ends on.
pub const DONE: &str = "setup done";
pub const FAILED: &str = "setup failed";

/// The script that sets `copies` up, for a login shell to run (`zsh -l -c`, as hooks run): each
/// copy's commands in it, announced (`api · npm install`), `MAIN_CHECKOUT` and `REPO` set; a copy
/// stops at its first failure, said with its exit code, and the others still run. It ends on
/// `setup done`, or `setup failed` and a non-zero exit. None when no copy has a command.
pub fn script(copies: &[Copy]) -> Option<String> {
    use crate::quote::shell_word as word;
    let copies: Vec<&Copy> = copies.iter().filter(|copy| !copy.setup.is_empty()).collect();
    if copies.is_empty() {
        return None;
    }
    // Plain POSIX, read the same by zsh and bash. Each command in a shell of its own, as each hook
    // is: its `exit`, or a line that does not parse, ends only it. Dim for what runs, red for what failed (the terminal's colours, the theme's).
    let mut script = String::from("atelier_failed=0\n");
    for copy in copies {
        let (dir, main) = (copy.dir.to_string_lossy(), copy.main_checkout.to_string_lossy());
        script.push_str(&format!(
            "(\ncd {} || exit 1\nexport MAIN_CHECKOUT={} REPO={}\n",
            word(&dir),
            word(&main),
            word(&copy.name)
        ));
        for hook in &copy.setup {
            let said = format!("{} \u{b7} {}", copy.name, hook.title());
            script.push_str(&format!(
                "printf '\\n\\033[2m%s\\033[0m\\n' {said}\n(eval {cmd})\natelier_code=$?\n\
                 if [ $atelier_code -ne 0 ]; then printf '\\033[31m%s (exit %s)\\033[0m\\n' {failed} \"$atelier_code\"; exit $atelier_code; fi\n",
                said = word(&said),
                cmd = word(&hook.cmd),
                failed = word(&format!("{said} failed")),
            ));
        }
        script.push_str(") || atelier_failed=1\n");
    }
    script.push_str(&format!(
        "if [ $atelier_failed -eq 0 ]; then printf '\\n%s\\n' {DONE:?}; else printf '\\n\\033[31m%s\\033[0m\\n' {FAILED:?}; exit 1; fi\n"
    ));
    Some(script)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_offered_is_small_ignored_files_the_copy_lacks() {
        let listed =
            ".env\0node_modules/\0config/secrets.yml\0.DS_Store\0npm-debug.log\0data.db\0.env.local\0has it\0gone\0";
        let size = |path: &str| match path {
            "data.db" => Some(MAX_OFFERED + 1),
            "gone" => None,
            _ => Some(120),
        };
        let in_copy = |path: &str| path == "has it";
        let declined = [".env.local".to_string()];
        assert_eq!(missing(listed, size, in_copy, &declined), [".env", "config/secrets.yml"]);
        assert_eq!(missing("", size, in_copy, &[]), Vec::<String>::new());
        assert_eq!(missing(".env\0", |_| Some(MAX_OFFERED), |_| false, &[]), [".env"], "at most, offered");
    }
}
