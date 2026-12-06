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
