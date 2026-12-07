//! Shell integration (decisions.md §8, `docs/plans/shell-integration.md`): how a pane starts your
//! shell so it marks its prompts and commands, without editing your startup files. The scripts are
//! compiled in; the app writes them to a folder of its own and passes that folder here.

use std::collections::HashMap;
use std::path::Path;

/// The scripts, by path inside the integration folder.
pub const FILES: [(&str, &str); 3] = [
    ("atelier.bash", include_str!("../shell/atelier.bash")),
    ("atelier.zsh", include_str!("../shell/atelier.zsh")),
    ("zsh/.zshenv", include_str!("../shell/zsh/.zshenv")),
];

/// The variable a pane's shell is handed a line in, to run once at its first prompt, after your
/// startup files (a new task's setup, `atl setup`): the integration's scripts run it.
pub const FIRST_PROMPT: &str = "ATELIER_FIRST_PROMPT";

/// How to start a shell: a line for `zsh -fc` (which can set the shell's `argv[0]`, `-zsh` making a
/// login shell, as Terminal does), and what to add to its environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub exec: String,
    pub env: HashMap<String, String>,
    /// Whether the shell reads Atelier's integration script: then it runs `FIRST_PROMPT`.
    pub integrated: bool,
}

/// How to start `shell` (a path) with the integration in `folder`, or without when `folder` is
/// `None` or the shell is not one we integrate with. `bash_major` is the bash's major version;
/// `env` reads the app's environment (the user's `ZDOTDIR`, `ENV`, the opt-out).
pub fn plan(
    shell: &str,
    bash_major: Option<u32>,
    folder: Option<&Path>,
    env: impl Fn(&str) -> Option<String>,
) -> Launch {
    let name = shell.rsplit('/').next().unwrap_or(shell);
    let plain = Launch { exec: format!("exec -a -{name} {}", quote(shell)), env: HashMap::new(), integrated: false };
    let Some(folder) = folder.filter(|_| env("ATELIER_SHELL_INTEGRATION").as_deref() != Some("0")) else {
        return plain;
    };
    let path = |file: &str| folder.join(file).to_string_lossy().into_owned();
    let mut vars = HashMap::new();
    // Each script puts back what it was handed in place of the user's own.
    let mut keep = |ours: &str, theirs: &str, value: String| {
        if let Some(previous) = env(ours) {
            vars.insert(theirs.to_string(), previous);
        }
        vars.insert(ours.to_string(), value);
    };
    match (name, bash_major) {
        ("zsh", _) => {
            keep("ZDOTDIR", "ATELIER_ZSH_ZDOTDIR", path("zsh"));
            Launch { exec: plain.exec, env: vars, integrated: true }
        }
        ("bash", Some(major)) if major >= 4 => {
            keep("ENV", "ATELIER_BASH_ENV", path("atelier.bash"));
            vars.insert("ATELIER_BASH_POSIX".into(), "1".into());
            Launch { exec: format!("{} --posix", plain.exec), env: vars, integrated: true }
        }
        // Bash 3.2 reads `ENV` only when it is not a login shell (tested), so it is not one.
        ("bash", Some(_)) => Launch {
            exec: format!("exec -a bash {} --rcfile {}", quote(shell), quote(&path("atelier.bash"))),
            env: vars,
            integrated: true,
        },
        _ => plain,
    }
}

/// `text` as one word of a shell line, whatever it holds.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The major version of the bash at `path`, asking it; `None` if it does not answer.
pub fn bash_major(path: &str) -> Option<u32> {
    let output = std::process::Command::new(path)
        .args(["-c", "echo \"${BASH_VERSINFO[0]}\""])
        // A non-interactive bash would read BASH_ENV first.
        .env_remove("BASH_ENV")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    std::str::from_utf8(&output.stdout).ok()?.trim().parse().ok()
}

/// `PATH` for a pane: the folder holding Atelier's own `atl` first, so you can type `atl` in any of
/// its terminals, then what it was handed; once, however often it is asked.
pub fn path_with(bin: &Path, inherited: Option<&str>) -> String {
    let bin = bin.to_string_lossy();
    // A Mac's own, as a GUI app is handed when nothing says more.
    let inherited = inherited.filter(|path| !path.is_empty()).unwrap_or("/usr/bin:/bin:/usr/sbin:/sbin");
    match inherited.split(':').any(|dir| dir == bin) {
        true => inherited.to_string(),
        false => format!("{bin}:{inherited}"),
    }
}

/// `program`, a pane's shell start, with `line` run first, in the same session, before the shell
/// takes over (a new task's setup, before your prompt). A start that ends in a shell line
/// (`login ... zsh -fc <line>`) runs it before that line; any other is run after it by `sh`.
pub fn before(program: &(String, Vec<String>), line: &str) -> (String, Vec<String>) {
    let (name, args) = program;
    if let [.., flag, shell_line] = args.as_slice()
        && flag.starts_with('-')
        && flag.ends_with('c')
    {
        let mut args = args.clone();
        *args.last_mut().expect("it has a last") = format!("{line}; {shell_line}");
        return (name.clone(), args);
    }
    let started: Vec<String> = std::iter::once(name).chain(args).map(|word| quote(word)).collect();
    ("/bin/sh".to_string(), vec!["-c".to_string(), format!("{line}; exec {}", started.join(" "))])
}

/// A program and its arguments, as a pane starts it.
pub type Program = (String, Vec<String>);

/// How a pane starts `program`, its shell, with `line` run first: handed to its first prompt
/// (`FIRST_PROMPT`) when the shell is `integrated`, after your startup files, as if typed there;
/// else ahead of the shell's start (`before`), which knows only your login files. The program,
/// and what to add to its environment.
pub fn first(program: &Program, integrated: bool, line: &str) -> (Program, Option<(String, String)>) {
    match integrated {
        true => (program.clone(), Some((FIRST_PROMPT.to_string(), line.to_string()))),
        false => (before(program, line), None),
    }
}

/// `launch` started the way macOS terminals start a shell: through `login`, so it is a tty session
/// (and says "Last login"); `-q` when your home has a `.hushlogin`.
pub fn login_command(launch: &Launch, user: &str, hushlogin: bool) -> (String, Vec<String>) {
    // -f: no password for the user already logged in; -l: no `cd` home and no `-` added to the
    // shell's name (the line sets it); -p: the environment kept; -q: as if `.hushlogin` were there.
    let flags = if hushlogin { "-qflp" } else { "-flp" };
    let args = [flags, user, "/bin/zsh", "-fc", &launch.exec].map(String::from).to_vec();
    ("/usr/bin/login".to_string(), args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_runs_before_the_shell_in_the_same_session() {
        let login = login_command(&plan("/bin/zsh", None, None, |_| None), "me", false);
        let (program, args) = before(&login, "'/A/atl' setup");
        assert_eq!(program, "/usr/bin/login");
        assert_eq!(args[..4], login.1[..4], "the same login");
        assert_eq!(args[4], "'/A/atl' setup; exec -a -zsh '/bin/zsh'", "then your shell takes over");
        let plain = ("/bin/sh".to_string(), Vec::new());
        assert_eq!(
            before(&plain, "atl setup"),
            ("/bin/sh".to_string(), vec!["-c".into(), "atl setup; exec '/bin/sh'".into()])
        );
    }

    #[test]
    fn an_integrated_shell_runs_the_line_at_its_first_prompt_else_before_it() {
        let login = login_command(&plan("/bin/zsh", None, Some(Path::new(DIR)), |_| None), "me", false);
        let (program, var) = first(&login, true, "'/A/atl' setup");
        assert_eq!(program, login, "your shell starts as always");
        assert_eq!(var, Some((FIRST_PROMPT.to_string(), "'/A/atl' setup".to_string())), "after your .zshrc");
        assert_eq!(first(&login, false, "atl setup"), (before(&login, "atl setup"), None));
    }

    #[test]
    fn a_pane_s_path_has_atelier_s_atl_first() {
        let bin = Path::new("/Applications/Atelier.app/Contents/MacOS");
        assert_eq!(path_with(bin, Some("/usr/bin:/bin")), "/Applications/Atelier.app/Contents/MacOS:/usr/bin:/bin");
        assert_eq!(
            path_with(bin, None),
            "/Applications/Atelier.app/Contents/MacOS:/usr/bin:/bin:/usr/sbin:/sbin",
            "a Mac's own when none"
        );
        let already = "/Applications/Atelier.app/Contents/MacOS:/usr/bin";
        assert_eq!(path_with(bin, Some(already)), already, "once");
    }

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| vars.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
    }

    fn vars(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    const DIR: &str = "/Users/me/Library/Application Support/Atelier/shell";

    #[test]
    fn zsh_reads_our_zshenv_first_and_gets_its_zdotdir_back() {
        let folder = Some(Path::new(DIR));
        let launch = plan("/bin/zsh", None, folder, env(&[]));
        assert_eq!(launch.exec, "exec -a -zsh '/bin/zsh'");
        assert_eq!(launch.env, vars(&[("ZDOTDIR", &format!("{DIR}/zsh"))]));
        assert!(launch.integrated);
        let theirs = plan("/bin/zsh", None, folder, env(&[("ZDOTDIR", "/Users/me/.config/zsh")]));
        assert_eq!(theirs.env["ATELIER_ZSH_ZDOTDIR"], "/Users/me/.config/zsh");
    }

    #[test]
    fn bash_4_and_later_stays_a_login_shell_in_posix_mode() {
        let launch =
            plan("/opt/homebrew/bin/bash", Some(5), Some(Path::new(DIR)), env(&[("ENV", "/Users/me/.shinit")]));
        assert_eq!(launch.exec, "exec -a -bash '/opt/homebrew/bin/bash' --posix");
        assert!(launch.integrated);
        assert_eq!(
            launch.env,
            vars(&[
                ("ENV", &format!("{DIR}/atelier.bash")),
                ("ATELIER_BASH_POSIX", "1"),
                ("ATELIER_BASH_ENV", "/Users/me/.shinit"),
            ])
        );
    }

    #[test]
    fn bash_3_reads_our_rcfile_as_a_shell_that_is_not_a_login_one() {
        let launch = plan("/bin/bash", Some(3), Some(Path::new(DIR)), env(&[]));
        assert_eq!(launch.exec, format!("exec -a bash '/bin/bash' --rcfile '{DIR}/atelier.bash'"));
        assert!(launch.env.is_empty());
        assert!(launch.integrated);
    }

    #[test]
    fn otherwise_the_shell_starts_as_it_always_did() {
        let plain = |shell: &str| Launch {
            exec: format!("exec -a -{} '{shell}'", shell.rsplit('/').next().unwrap()),
            env: HashMap::new(),
            integrated: false,
        };
        let folder = Some(Path::new(DIR));
        assert_eq!(plan("/opt/homebrew/bin/fish", None, folder, env(&[])), plain("/opt/homebrew/bin/fish"));
        assert_eq!(plan("/bin/zsh", None, None, env(&[])), plain("/bin/zsh"), "no folder: the scripts are not there");
        assert_eq!(
            plan("/bin/bash", None, folder, env(&[])),
            plain("/bin/bash"),
            "a bash that did not say its version"
        );
        let off = env(&[("ATELIER_SHELL_INTEGRATION", "0")]);
        assert_eq!(plan("/bin/zsh", None, folder, off), plain("/bin/zsh"));
    }

    #[test]
    fn paths_are_quoted_for_the_line() {
        let launch = plan("/Users/o'neil/bin/zsh", None, None, env(&[]));
        assert_eq!(launch.exec, "exec -a -zsh '/Users/o'\\''neil/bin/zsh'");
    }

    #[test]
    fn login_starts_the_line_without_touching_the_environment_or_folder() {
        let launch = Launch { exec: "exec -a -zsh '/bin/zsh'".into(), env: HashMap::new(), integrated: false };
        let (program, args) = login_command(&launch, "me", false);
        assert_eq!(program, "/usr/bin/login");
        assert_eq!(args, ["-flp", "me", "/bin/zsh", "-fc", "exec -a -zsh '/bin/zsh'"]);
        assert_eq!(login_command(&launch, "me", true).1[0], "-qflp");
    }
}
