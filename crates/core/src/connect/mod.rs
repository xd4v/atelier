//! Connecting an agent (decisions.md §6 Settings › Agents, `docs/plans/connecting-agents.md`):
//! the hooks that make it report through `oyez status`, merged into its config, and taken out again
//! exactly. Pure here, on text; reading and writing the files, with their backup, is `install`.

use std::path::{Path, PathBuf};

pub use crate::agents::Harness;
use crate::json::Json;

pub mod server;
use crate::quote::{first_word, shell_word};
use crate::renamed;

/// Whether a config has oyez's hooks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hooked {
    No,
    Yes,
    /// Ours, but for an `oyez` somewhere else (the app moved), or not all of them (an older
    /// oyez wrote fewer): to connect again.
    Stale,
}

/// The hooks oyez adds for a harness that takes them in JSON: its event, the tool it matches
/// (for a command run in its own shell), and the word `oyez status` says.
fn hooks(harness: Harness) -> &'static [(&'static str, Option<&'static str>, &'static str)] {
    match harness {
        Harness::Claude => &[
            ("UserPromptSubmit", None, "working"),
            ("Notification", None, "waiting"),
            // The prompt itself: Notification's `permission_prompt` comes 6 s after it shows.
            ("PermissionRequest", None, "waiting"),
            ("Stop", None, "done"),
            ("PreToolUse", Some("Bash"), "running"),
            // After any tool, not only the shell: an approved edit is working again.
            ("PostToolUse", None, "working"),
            // A command that failed: it ends too, with its exit code.
            ("PostToolUseFailure", None, "working"),
        ],
        // Codex's shell tool is not matched by name: `oyez` reads a command from any tool's payload,
        // and a tool without one is only working.
        Harness::Codex => &[
            ("UserPromptSubmit", None, "working"),
            ("PermissionRequest", None, "waiting"),
            ("Stop", None, "done"),
            ("PreToolUse", None, "running"),
            ("PostToolUse", None, "working"),
        ],
        Harness::Pi => &[],
    }
}

/// What connecting adds, as the Agents tab lists it: each hook's event (and the tool it matches)
/// and the `oyez status` it runs, then oyez's MCP server, and how its tools are trusted.
pub fn described(harness: Harness) -> Vec<(String, String)> {
    let said = |left: &str, right: String| (left.to_string(), right);
    let mut lines: Vec<(String, String)> = match harness {
        Harness::Pi => vec![
            ("before_agent_start", "working --turn"),
            ("agent_start", "working"),
            ("agent_settled", "done"),
            ("tool_execution_start \u{b7} bash", "running"),
            ("tool_execution_end \u{b7} bash", "working"),
        ]
        .into_iter()
        .map(|(event, word)| said(event, format!("oyez status {word}")))
        .collect(),
        harness => hooks(harness)
            .iter()
            .map(|(event, matcher, word)| {
                let event = matcher.map_or_else(|| event.to_string(), |matcher| format!("{event} \u{b7} {matcher}"));
                (event, format!("oyez status {word}"))
            })
            .collect(),
    };
    lines.push(said("mcp server oyez", "oyez mcp".into()));
    // pi asks no permissions: its tools, like its own bash, run unasked.
    if harness != Harness::Pi {
        lines.push(said("trusted", "its task tools, wait_for_exit, read_pane".into()));
        lines.push(said("asks you first", server::ASKS.join(", ")));
    }
    lines
}

/// The command a hook runs: oyez's `oyez`, by its full path (an agent's PATH may not have it).
pub fn hook_command(oyez: &Path, word: &str, harness: Harness, resume: &str) -> String {
    let oyez = shell_word(&oyez.to_string_lossy());
    format!("{oyez} status {word} --harness {} --resume {}", harness.name(), shell_word(resume))
}

/// Whether `program` is oyez's command, or Atelier's `atl` before it (decisions.md §2): what either
/// connected is ours, so connecting again moves Atelier's over.
fn ours_program(program: &str) -> bool {
    matches!(program_name(program), "oyez" | renamed::PROGRAM)
}

/// A program's file name, wherever it is.
fn program_name(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

/// Every hook handler in a config, of any event or group.
fn handlers(fields: &[(String, Json)]) -> Vec<&Json> {
    let Some((_, Json::Object(events))) = fields.iter().find(|(key, _)| key == "hooks") else { return Vec::new() };
    let groups = events.iter().flat_map(|(_, groups)| groups.as_array().unwrap_or_default());
    groups.flat_map(|group| group.get("hooks").and_then(Json::as_array).unwrap_or_default()).collect()
}

/// The rules in a config's `permissions.allow`.
fn allowed(fields: &[(String, Json)]) -> Vec<&str> {
    let allow = fields.iter().find(|(key, _)| key == "permissions").and_then(|(_, p)| p.get("allow"));
    allow.and_then(Json::as_array).unwrap_or_default().iter().filter_map(Json::as_str).collect()
}

/// The program a hook handler of ours runs, if it is ours: `<path to oyez> status ... --harness ...`.
fn ours(handler: &Json) -> Option<String> {
    let command = handler.get("command")?.as_str()?;
    let (program, rest) = first_word(command);
    (ours_program(&program) && rest.starts_with("status ") && rest.contains("--harness ")).then_some(program)
}

/// A config's top-level fields: none for a missing or empty file.
fn fields(text: Option<&str>) -> Result<Vec<(String, Json)>, String> {
    match text.map(str::trim) {
        None | Some("") => Ok(Vec::new()),
        Some(text) => match Json::parse(text) {
            Ok(Json::Object(fields)) => Ok(fields),
            Ok(_) => Err("it is not a JSON object".into()),
            Err(e) => Err(format!("it is not valid JSON ({e})")),
        },
    }
}

/// Claude's permissions for oyez's tools it trusts (`server::TRUSTED`), one rule each: never the
/// whole server, whose `run` asks as Claude's own Bash does.
fn trust_rules() -> impl Iterator<Item = String> {
    server::TRUSTED.iter().map(|tool| format!("mcp__{}__{tool}", server::NAME))
}

/// The rules an older oyez wrote: trusting the whole server, and the tools it no longer has
/// (the work log's, revamp item 3). Still its own, so taken out, and read as out of date.
const RETIRED: [&str; 3] = ["mcp__oyez", "mcp__oyez__append_log", "mcp__oyez__add_decision"];

/// Whether a rule is one oyez no longer writes: retired, or Atelier's, for its server's old name.
fn retired(rule: &str) -> bool {
    RETIRED.contains(&rule) || atelier_rule(rule)
}

/// Whether a rule trusts Atelier's server (`mcp__atelier`) or one of its tools.
fn atelier_rule(rule: &str) -> bool {
    let rest = rule.strip_prefix("mcp__").and_then(|rest| rest.strip_prefix(renamed::SERVER));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with("__"))
}

/// Whether a rule in `permissions.allow` is one of oyez's, now or once.
fn ours_rule(rule: &Json) -> bool {
    rule.as_str().is_some_and(|rule| retired(rule) || trust_rules().any(|ours| ours == rule))
}

/// Whether a config's `permissions.allow` trusts oyez's tools as it does now.
fn trusts(fields: &[(String, Json)]) -> bool {
    let rules = allowed(fields);
    !rules.iter().any(|rule| retired(rule)) && trust_rules().all(|ours| rules.contains(&ours.as_str()))
}

/// Takes the trust in oyez's tools out, with the `allow` and `permissions` it leaves empty.
fn distrust(fields: &mut Vec<(String, Json)>) {
    let Some(at) = fields.iter().position(|(key, _)| key == "permissions") else { return };
    let Json::Object(permissions) = &mut fields[at].1 else { return };
    let Some(allow_at) = permissions.iter().position(|(key, _)| key == "allow") else { return };
    let Json::Array(allow) = &mut permissions[allow_at].1 else { return };
    let had = allow.len();
    allow.retain(|rule| !ours_rule(rule));
    if allow.is_empty() && had > 0 {
        permissions.remove(allow_at);
        if permissions.is_empty() {
            fields.remove(at);
        }
    }
}

/// Adds the trust in oyez's tools to `permissions.allow`, once.
fn trust(fields: &mut Vec<(String, Json)>) -> Result<(), String> {
    if !fields.iter().any(|(key, _)| key == "permissions") {
        fields.push(("permissions".into(), Json::Object(Vec::new())));
    }
    let Some((_, Json::Object(permissions))) = fields.iter_mut().find(|(key, _)| key == "permissions") else {
        return Err("its `permissions` is not a JSON object".into());
    };
    if !permissions.iter().any(|(key, _)| key == "allow") {
        permissions.push(("allow".into(), Json::Array(Vec::new())));
    }
    let Some((_, Json::Array(allow))) = permissions.iter_mut().find(|(key, _)| key == "allow") else {
        return Err("its `permissions.allow` is not a JSON list".into());
    };
    allow.retain(|rule| !rule.as_str().is_some_and(retired));
    for rule in trust_rules() {
        if !allow.iter().any(|known| known.as_str() == Some(&rule)) {
            allow.push(Json::str(rule));
        }
    }
    Ok(())
}

/// Takes oyez's hook handlers out, with the groups, events and `hooks` they leave empty (and
/// only those: an empty list of yours stays), and its trust in oyez's tools.
fn strip(fields: &mut Vec<(String, Json)>) {
    distrust(fields);
    let Some(at) = fields.iter().position(|(key, _)| key == "hooks") else { return };
    let Json::Object(events) = &mut fields[at].1 else { return };
    let mut emptied = false;
    events.retain_mut(|(_, groups)| {
        let Json::Array(groups) = groups else { return true };
        let before = groups.len();
        groups.retain_mut(|group| {
            let Json::Object(group) = group else { return true };
            let Some((_, Json::Array(handlers))) = group.iter_mut().find(|(key, _)| key == "hooks") else {
                return true;
            };
            let had = handlers.len();
            handlers.retain(|handler| ours(handler).is_none());
            !(handlers.is_empty() && had > 0)
        });
        let keep = !(groups.is_empty() && before > 0);
        emptied |= !keep;
        keep
    });
    if events.is_empty() && emptied {
        fields.remove(at);
    }
}

/// Writes a config as the agent does: two-space JSON, a final newline.
fn written(fields: Vec<(String, Json)>) -> String {
    format!("{}\n", Json::Object(fields).pretty())
}

/// A config's text with oyez's hooks for `harness`, added once: any of ours already there
/// (an older `oyez` path) are replaced, and everything else is kept as it was, in its order.
/// Written as the agent writes it (two-space JSON, a final newline).
pub fn add_hooks(text: Option<&str>, oyez: &Path, harness: Harness, resume: &str) -> Result<String, String> {
    let mut fields = fields(text)?;
    strip(&mut fields);
    if !fields.iter().any(|(key, _)| key == "hooks") {
        fields.push(("hooks".into(), Json::Object(Vec::new())));
    }
    let Some((_, Json::Object(events))) = fields.iter_mut().find(|(key, _)| key == "hooks") else {
        return Err("its `hooks` is not a JSON object".into());
    };
    for (event, matcher, word) in hooks(harness) {
        if !events.iter().any(|(key, _)| key == event) {
            events.push((event.to_string(), Json::Array(Vec::new())));
        }
        let Some((_, Json::Array(groups))) = events.iter_mut().find(|(key, _)| key == event) else {
            return Err(format!("its `hooks.{event}` is not a JSON list"));
        };
        let handler = Json::object([
            ("type", Json::str("command")),
            ("command", Json::str(hook_command(oyez, word, harness, resume))),
        ]);
        let mut group = Vec::new();
        if let Some(matcher) = matcher {
            group.push(("matcher".to_string(), Json::str(*matcher)));
        }
        group.push(("hooks".to_string(), Json::Array(vec![handler])));
        groups.push(Json::Object(group));
    }
    if harness == Harness::Claude {
        trust(&mut fields)?;
    }
    Ok(written(fields))
}

/// A config's text without oyez's hooks: only ours come out, with the lists and objects that
/// held nothing else.
pub fn remove_hooks(text: &str) -> Result<String, String> {
    let mut fields = fields(Some(text))?;
    strip(&mut fields);
    Ok(written(fields))
}

/// Whether a config's text has oyez's hooks for `harness`, for this `oyez`.
pub fn hooked(text: Option<&str>, oyez: &Path, harness: Harness, resume: &str) -> Hooked {
    // One of ours saying how to resume otherwise (or not at all, from before): connect again.
    let says = format!("--resume {}", shell_word(resume));
    let Ok(fields) = fields(text) else { return Hooked::No };
    let tag = format!("--harness {}", harness.name());
    let mut found = Vec::new();
    for handler in handlers(&fields) {
        let command = handler.get("command").and_then(Json::as_str).unwrap_or_default();
        if let Some(program) = ours(handler).filter(|_| command.contains(&tag)) {
            found.push((program, command.contains(&says)));
        }
    }
    let here = oyez.to_string_lossy();
    // Claude trusts oyez's tools in the same file; Codex in its config.toml.
    let trusted = harness != Harness::Claude || trusts(&fields);
    match () {
        _ if found.is_empty() && (harness != Harness::Claude || !trusted) => Hooked::No,
        _ if found.len() == hooks(harness).len()
            && trusted
            && found.iter().all(|(program, current)| *program == here && *current) =>
        {
            Hooked::Yes
        }
        // Some of ours missing, or for an `oyez` elsewhere: connecting again makes it whole.
        _ => Hooked::Stale,
    }
}

/// pi's extension: reports to `oyez` from pi's own events, inside an oyez pane only.
pub fn pi_extension(oyez: &Path, resume: &str) -> String {
    let oyez = Json::str(oyez.to_string_lossy()).to_string();
    let resume = Json::str(resume).to_string();
    format!(
        r#"// oyez: tells the oyez pane this pi session runs in what it is doing. Written by
// oyez's Settings › Agents; disconnecting deletes this file.
import {{ spawn }} from "node:child_process";

const OYEZ = {oyez};
// How oyez brings a session back after a relaunch: typed into its pane's shell.
const RESUME = {resume};

export default function (pi: any) {{
  // Outside an oyez pane there is nothing to tell.
  if (!process.env.TASK_ID || !process.env.OYEZ_PANE) return;
  // One call at a time, in pi's order: separate processes would arrive in any order. Awaited only
  // at a turn's start, for what it prints (oyez answers within a fraction of a second).
  let queue: Promise<string> = Promise.resolve("");
  const status = (word: string, ctx: any, more: string[] = []): Promise<string> => {{
    const session = ctx?.sessionManager?.getSessionId?.();
    const args = ["status", word, "--harness", "pi", "--resume", RESUME, ...(session ? ["--session", session] : []), ...more];
    queue = queue.then(() => new Promise<string>((done) => {{
      // Its arguments as a list, never through a shell.
      const call = spawn(OYEZ, args, {{ stdio: ["ignore", "pipe", "ignore"] }});
      let said = "";
      call.stdout.on("data", (chunk: any) => {{ said += chunk; }});
      call.on("close", () => done(said));
      call.on("error", () => done(""));
    }}));
    return queue;
  }};
  // What happened to its task since its last turn (a move, how its hooks went), for the model
  // only: never shown. Not for a turn an extension's own message starts.
  pi.on("before_agent_start", async (event: any, ctx: any) => {{
    if (event.messageType !== "user") return;
    const said = await status("working", ctx, ["--turn"]);
    if (said) return {{ message: {{ customType: "oyez", content: said, display: false }} }};
  }});
  pi.on("agent_start", (_event: any, ctx: any) => status("working", ctx));
  pi.on("agent_settled", (_event: any, ctx: any) => status("done", ctx));
  // Where it runs, and how a command ended: for oyez's command log.
  const where = (ctx: any) => (ctx?.cwd ? ["--cwd", String(ctx.cwd)] : []);
  pi.on("tool_execution_start", (event: any, ctx: any) => {{
    if (event.toolName === "bash") status("running", ctx, ["--command", String(event.args?.command ?? ""), ...where(ctx)]);
  }});
  pi.on("tool_execution_end", (event: any, ctx: any) => {{
    if (event.toolName !== "bash") return;
    const code = event.result?.structuredContent?.exit_code;
    const exit = typeof code === "number" ? ["--exit", String(code)] : [];
    const took = typeof event.durationMs === "number" ? ["--duration-ms", String(Math.round(event.durationMs))] : [];
    status("working", ctx, [...where(ctx), ...exit, ...took]);
  }});
}}
"#
    )
}

/// The marker around the PATH a login shell prints, so whatever else its startup prints is
/// ignored.
pub const PATH_MARK: &str = "__OYEZ_PATH__";

/// The PATH out of a login shell's output, between `PATH_MARK`s.
pub fn marked_path(output: &str) -> Option<&str> {
    let start = output.find(PATH_MARK)? + PATH_MARK.len();
    let length = output[start..].find(PATH_MARK)?;
    Some(&output[start..start + length])
}

/// An agent's version, as its `--version` says it (`2.1.335 (Claude Code)`, `codex-cli 0.173.0`).
pub fn parse_version(output: &str) -> Option<String> {
    output.split_whitespace().find_map(|word| {
        let word = word.trim_start_matches('v');
        let numeric = word.contains('.')
            && word.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
        numeric.then(|| word.to_string())
    })
}

/// The first `name` in a PATH that `is_program` says is one.
pub fn find_in_path(path: &str, name: &str, is_program: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    path.split(':')
        .map(Path::new)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(name))
        .find(|candidate| is_program(candidate))
}

/// The PATH your login shell sets (where your terminal finds programs), else the app's own. Runs
/// your shell: off the UI thread.
pub fn login_path(shell: &Path) -> String {
    let mut login = std::process::Command::new(shell);
    login.args(["-l", "-i", "-c", &format!("printf '%s%s%s' {PATH_MARK} \"$PATH\" {PATH_MARK}")]);
    let output = crate::process::output_within(login, FIND_TIMEOUT).ok().flatten();
    let shell_path = output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    let path = shell_path.as_deref().and_then(marked_path).map(String::from).or_else(|| std::env::var("PATH").ok());
    path.unwrap_or_default()
}

/// An agent as found on this Mac: where, and its version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub harness: Harness,
    pub program: Option<PathBuf>,
    pub version: Option<String>,
}

/// How long a login shell, or an agent's `--version`, may take before it is given up on.
pub const FIND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Finds each agent where your terminal would (your login shell's PATH), and asks its version.
/// Runs your shell and the agents: off the UI thread, a few hundred milliseconds.
pub fn find_agents(shell: &Path) -> Vec<Found> {
    let path = login_path(shell);
    let is_program = |candidate: &Path| candidate.is_file();
    // Each asked its version at the same time: a slow one (pi starts Node) does not hold the others.
    std::thread::scope(|scope| {
        let asking: Vec<_> = [Harness::Claude, Harness::Pi, Harness::Codex]
            .into_iter()
            .map(|harness| {
                let program = find_in_path(&path, harness.name(), is_program);
                scope.spawn(move || {
                    let version = program.as_ref().and_then(|program| {
                        let mut asked = std::process::Command::new(program);
                        asked.arg("--version");
                        let output = crate::process::output_within(asked, FIND_TIMEOUT).ok().flatten()?;
                        parse_version(&String::from_utf8_lossy(&output.stdout))
                    });
                    Found { harness, program, version }
                })
            })
            .collect();
        asking.into_iter().filter_map(|asked| asked.join().ok()).collect()
    })
}

/// A config folder of an agent: `~/.claude`, `~/.claude-personal`, `~/.pi/agent`, `~/.codex`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub harness: Harness,
    pub folder: PathBuf,
}

/// What connecting puts in an agent's config, a file each: its hooks (the dot), and oyez's MCP
/// server (its tools), which Claude Code is given through its own command instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Piece {
    Hooks,
    Server,
}

/// How long Claude's own `claude mcp` may take.
const CLAUDE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

impl Profile {
    /// Its name beside the agent's when not the default: `personal` for `~/.claude-personal`.
    pub fn label(&self) -> Option<String> {
        let default = self.harness.default_folder(Path::new("/"));
        let default = default.file_name()?.to_string_lossy().into_owned();
        let name = self.folder.file_name()?.to_string_lossy().into_owned();
        name.strip_prefix(&default)?.strip_prefix('-').map(String::from)
    }

    /// How its hooks say to bring one of its sessions back: the harness's own resume command,
    /// `{session}` for the session, in this profile when it is not the default. The one place
    /// oyez knows it: what the hooks say is all the app reads.
    pub fn resume_template(&self) -> String {
        let command = match self.harness {
            Harness::Claude => "claude --resume {session}",
            Harness::Pi => "pi --session {session}",
            Harness::Codex => "codex resume {session}",
        };
        let default = self.harness.default_folder(Path::new("/"));
        match self.folder.file_name() == default.file_name() {
            true => command.to_string(),
            false => {
                let folder = shell_word(&self.folder.to_string_lossy());
                format!("{}={folder} {command}", self.harness.profile_var())
            }
        }
    }

    /// The file its hooks are in.
    pub fn file(&self) -> PathBuf {
        self.file_of(Piece::Hooks)
    }

    /// Every file connecting writes in, or has the agent write in: for the Agents tab.
    pub fn files(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = self.pieces().iter().map(|piece| self.file_of(*piece)).collect();
        if self.harness == Harness::Claude {
            files.push(self.claude_json());
        }
        files
    }

    /// What connecting writes in files of its own: Claude Code's server goes through `claude`.
    fn pieces(&self) -> &'static [Piece] {
        match self.harness {
            Harness::Claude => &[Piece::Hooks],
            Harness::Pi | Harness::Codex => &[Piece::Hooks, Piece::Server],
        }
    }

    fn file_of(&self, piece: Piece) -> PathBuf {
        match (self.harness, piece) {
            (Harness::Claude, _) => self.folder.join("settings.json"),
            (Harness::Codex, Piece::Hooks) => self.folder.join("hooks.json"),
            (Harness::Codex, Piece::Server) => self.folder.join("config.toml"),
            (Harness::Pi, Piece::Hooks) => self.folder.join("extensions").join("oyez.ts"),
            (Harness::Pi, Piece::Server) => self.folder.join("mcp.json"),
        }
    }

    /// Where a file's bytes are: through a link to it (a config kept in a dotfiles repo), the
    /// file linked to, so a write leaves the link a link.
    fn target(&self, piece: Piece) -> PathBuf {
        let file = self.file_of(piece);
        std::fs::canonicalize(&file).unwrap_or(file)
    }

    /// A file's text; `None` when there is none.
    fn read(&self, piece: Piece) -> Result<Option<String>, String> {
        read_text(&self.file_of(piece))
    }

    /// Whether a file of it has what connecting puts there, for this `oyez`.
    fn state_of(&self, piece: Piece, text: Option<&str>, oyez: &Path) -> Result<Hooked, String> {
        let state = match (self.harness, piece) {
            (Harness::Pi, Piece::Hooks) => Ok(match text {
                None => Hooked::No,
                Some(text) if text == pi_extension(oyez, &self.resume_template()) => Hooked::Yes,
                Some(_) => Hooked::Stale,
            }),
            (harness, Piece::Hooks) => Ok(hooked(text, oyez, harness, &self.resume_template())),
            (Harness::Codex, Piece::Server) => server::toml_state(text, oyez),
            (_, Piece::Server) => server::json_state(text, &server::pi_entry(oyez)),
        };
        state.map_err(|why| format!("{}: {why}", self.file_of(piece).display()))
    }

    /// A file's text with what connecting puts there.
    fn added(&self, piece: Piece, text: Option<&str>, oyez: &Path) -> Result<String, String> {
        let added = match (self.harness, piece) {
            (Harness::Pi, Piece::Hooks) => Ok(pi_extension(oyez, &self.resume_template())),
            (harness, Piece::Hooks) => add_hooks(text, oyez, harness, &self.resume_template()),
            (Harness::Codex, Piece::Server) => server::add_toml(text, oyez),
            (_, Piece::Server) => server::add_json(text, server::pi_entry(oyez)),
        };
        added.map_err(|why| format!("{} was left as it is: {why}", self.file_of(piece).display()))
    }

    /// A file's text without what connecting put there: `None`, the file goes (pi's extension).
    fn removed(&self, piece: Piece, text: &str) -> Result<Option<String>, String> {
        let removed = match (self.harness, piece) {
            (Harness::Pi, Piece::Hooks) => Ok(None),
            (_, Piece::Hooks) => remove_hooks(text).map(Some),
            (Harness::Codex, Piece::Server) => Ok(Some(server::remove_toml(text))),
            (_, Piece::Server) => server::remove_json(text).map(Some),
        };
        removed.map_err(|why| format!("{} was left as it is: {why}", self.file_of(piece).display()))
    }

    /// Whether anything Atelier connected is still in its files: its hooks, its trust in its tools,
    /// its pi extension, its server. Reads the disk.
    pub fn atelier_left(&self) -> bool {
        let text = |path: &Path| read_text(path).ok().flatten().unwrap_or_default();
        let hooks = match self.harness {
            Harness::Pi => self.atelier_extension().is_some(),
            _ => atelier_hooks(&text(&self.file())),
        };
        hooks
            || match self.harness {
                Harness::Claude => server::has_ours_json(&text(&self.claude_json()), renamed::SERVER),
                Harness::Pi => server::has_ours_json(&text(&self.file_of(Piece::Server)), renamed::SERVER),
                Harness::Codex => server::has_atelier_toml(&text(&self.file_of(Piece::Server))),
            }
    }

    /// Atelier's own pi extension, if it is still there beside where oyez's goes. A file of that
    /// name Atelier did not write is not ours.
    fn atelier_extension(&self) -> Option<PathBuf> {
        let file = self.folder.join("extensions").join(renamed::PI_EXTENSION);
        let text = read_text(&file).ok().flatten()?;
        (self.harness == Harness::Pi && text.starts_with(renamed::PI_EXTENSION_START)).then_some(file)
    }

    /// Takes Atelier's pi extension out, once oyez's is in or on disconnect.
    fn drop_atelier_extension(&self) -> Result<(), String> {
        match self.atelier_extension().map(std::fs::remove_file) {
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("cannot remove Atelier's {}: {e}", renamed::PI_EXTENSION))
            }
            _ => Ok(()),
        }
    }

    /// Whether its files have what connecting writes in them, for this `oyez`. Reads the disk.
    pub fn state(&self, oyez: &Path) -> Result<Hooked, String> {
        let states = self.pieces().iter().map(|piece| self.state_of(*piece, self.read(*piece)?.as_deref(), oyez));
        let mut states = states.collect::<Result<Vec<_>, _>>()?;
        // Atelier's pi extension beside oyez's would report every event twice.
        if self.atelier_extension().is_some() {
            states.push(Hooked::Stale);
        }
        Ok(together(states))
    }

    /// Writes its hooks, and for pi and Codex oyez's tools, in their files. Before the first
    /// write of each, the file as it was (or that there was none) is kept in `backups`, with what
    /// was written; connecting again changes nothing.
    pub fn connect(&self, oyez: &Path, backups: &Path) -> Result<(), String> {
        self.connect_with(oyez, backups, &mut || {})
    }

    /// `connect`, with `meanwhile` run between each read of a file and its write: where an agent
    /// rewriting its own config lands, for tests.
    fn connect_with(&self, oyez: &Path, backups: &Path, meanwhile: &mut dyn FnMut()) -> Result<(), String> {
        // Each file read first, and nothing written if one of them refuses (a server not ours).
        for piece in self.pieces() {
            self.state_of(*piece, self.read(*piece)?.as_deref(), oyez)?;
        }
        for piece in self.pieces() {
            self.connect_piece(*piece, oyez, backups, meanwhile)?;
        }
        self.drop_atelier_extension()
    }

    fn connect_piece(
        &self,
        piece: Piece,
        oyez: &Path,
        backups: &Path,
        meanwhile: &mut dyn FnMut(),
    ) -> Result<(), String> {
        if self.state_of(piece, self.read(piece)?.as_deref(), oyez)? == Hooked::Yes {
            return Ok(());
        }
        let file = self.file_of(piece);
        let record = self.record(piece, backups);
        // A backup kept by an earlier connect (an oyez since moved, or Atelier's): the one to go back
        // to while the file is still what that connect wrote.
        let earlier = Record::load(&record)?;
        let folder = file.parent().unwrap_or(&self.folder);
        let made_folder = earlier.as_ref().map_or(!folder.exists(), |earlier| earlier.made_folder);
        // The agent may rewrite its config while we do (a `/model` switch): written only over what
        // was read, else read again, a few times.
        let mut attempt = || -> Result<bool, String> {
            let current = self.read(piece)?;
            let written = self.added(piece, current.as_deref(), oyez)?;
            let original = match (&earlier, &current) {
                // Untouched since the earlier connect: its backup is still the exact undo.
                (Some(earlier), Some(now)) if *now == earlier.written => earlier.original.clone(),
                // Changed since (a `/model` switch, a server of yours): going back to before the
                // earlier connect would undo that too, so back to now, without ours.
                (Some(_), Some(now)) => self.removed(piece, now)?,
                (Some(earlier), None) => earlier.original.clone(),
                (None, _) => current.clone(),
            };
            // The backup first: a config is never changed without it.
            private_backups(backups, &record)?;
            let kept = Record { file: file.clone(), original, made_folder, written: written.clone() };
            write_file(&record, &kept.to_json())?;
            let target = self.target(piece);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("cannot make {}: {e}", parent.display()))?;
            }
            meanwhile();
            crate::fs::write_if_unchanged(&target, current.as_deref(), written.as_bytes())
                .map_err(|e| format!("cannot write {}: {e}", file.display()))
        };
        let mut failed = format!("{} kept changing while oyez wrote to it: try again", file.display());
        for _ in 0..ATTEMPTS {
            match attempt() {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(why) => {
                    failed = why;
                    break;
                }
            }
        }
        // The config was not changed, so the backup goes back to what it was: none (one of the
        // file as it no longer is would undo the agent's own writes on a later disconnect), or
        // the earlier connect's, whose `written` is what the config still holds.
        let restored = match &earlier {
            None => match std::fs::remove_file(&record) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            },
            Some(earlier) => write_file(&record, &earlier.to_json()),
        };
        if let Err(e) = restored {
            failed = format!("{failed}; and oyez's backup {} could not be put back: {e}", record.display());
        }
        Err(failed)
    }

    /// Takes out what connecting wrote. A file still exactly as oyez wrote it goes back as it
    /// was, byte for byte (or goes, if there was none); one something changed since keeps the
    /// change, and only what oyez put there comes out.
    pub fn disconnect(&self, backups: &Path) -> Result<(), String> {
        self.disconnect_with(backups, &mut || {})
    }

    /// `disconnect`, with `meanwhile` run between each read of a file and its write.
    fn disconnect_with(&self, backups: &Path, meanwhile: &mut dyn FnMut()) -> Result<(), String> {
        // Each file on its own: one that cannot be given back does not keep the others.
        let mut failed: Vec<String> =
            self.pieces().iter().filter_map(|piece| self.disconnect_piece(*piece, backups, meanwhile).err()).collect();
        failed.extend(self.drop_atelier_extension().err());
        if failed.is_empty() { Ok(()) } else { Err(failed.join("; ")) }
    }

    fn disconnect_piece(&self, piece: Piece, backups: &Path, meanwhile: &mut dyn FnMut()) -> Result<(), String> {
        let file = self.file_of(piece);
        let record = self.record(piece, backups);
        let kept = Record::load(&record)?;
        let remove = |path: &Path| match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("cannot remove {}: {e}", path.display())),
            _ => Ok(()),
        };
        let mut done = false;
        for _ in 0..ATTEMPTS {
            let current = self.read(piece)?;
            let next = match (&kept, &current) {
                (Some(kept), Some(current)) if *current == kept.written => kept.original.clone(),
                (_, None) => None,
                (_, Some(current)) => self.removed(piece, current)?,
            };
            meanwhile();
            done = match (next, &current) {
                (Some(text), _) => {
                    crate::fs::write_if_unchanged(&self.target(piece), current.as_deref(), text.as_bytes())
                }
                (None, Some(current)) => crate::fs::remove_if_unchanged(&self.target(piece), current),
                (None, None) => Ok(true),
            }
            .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
            if done {
                break;
            }
        }
        if !done {
            return Err(format!("{} kept changing while oyez wrote to it: try again", file.display()));
        }
        // A folder oyez made for its file goes with it, if nothing else is in it.
        if kept.as_ref().is_some_and(|kept| kept.made_folder)
            && let Some(folder) = file.parent()
        {
            let _ = std::fs::remove_dir(folder);
        }
        remove(&record)
    }

    /// Where Claude Code keeps its MCP servers: `~/.claude.json` for the default profile, else
    /// `.claude.json` in the profile's folder.
    fn claude_json(&self) -> PathBuf {
        match self.label() {
            None => self.folder.parent().unwrap_or(&self.folder).join(".claude.json"),
            Some(_) => self.folder.join(".claude.json"),
        }
    }

    /// Whether Claude Code has oyez's server, for this `oyez` (only read: that file is
    /// Claude's own, rewritten as it runs). Other agents have it in their files (`state`).
    fn registered(&self, oyez: &Path) -> Result<Hooked, String> {
        let path = self.claude_json();
        server::json_state(read_text(&path)?.as_deref(), &server::entry(oyez))
            .map_err(|why| format!("{}: {why}", path.display()))
    }

    /// The servers of ours Claude Code has, by name: oyez's, and Atelier's from before.
    fn claude_servers(&self) -> Result<Vec<&'static str>, String> {
        let text = read_text(&self.claude_json())?.unwrap_or_default();
        Ok([server::NAME, renamed::SERVER].into_iter().filter(|name| server::has_ours_json(&text, name)).collect())
    }

    /// Runs Claude Code's own `claude` on this profile.
    fn claude(&self, program: &Path, args: &[&str]) -> Result<(), String> {
        let mut command = std::process::Command::new(program);
        command.args(args);
        match self.label() {
            None => command.env_remove(Harness::Claude.profile_var()),
            Some(_) => command.env(Harness::Claude.profile_var(), &self.folder),
        };
        let said = format!("claude {}", args[..2].join(" "));
        match crate::process::output_within(command, CLAUDE_TIMEOUT) {
            Ok(Some(out)) if out.status.success() => Ok(()),
            Ok(Some(out)) => Err(format!("{said} failed: {}", String::from_utf8_lossy(&out.stderr).trim())),
            Ok(None) => Err(format!("{said} did not answer within {}s", CLAUDE_TIMEOUT.as_secs())),
            Err(e) => Err(format!("cannot run {}: {e}", program.display())),
        }
    }

    /// Whether it has everything connecting gives: its hooks, and oyez's tools.
    pub fn linked(&self, oyez: &Path) -> Result<Hooked, String> {
        let files = self.state(oyez)?;
        Ok(match self.harness {
            Harness::Claude => together(vec![files, self.registered(oyez)?]),
            _ => files,
        })
    }

    /// Connects everything: its hooks, and oyez's tools (Claude Code's through its own
    /// `program`, found where your shell finds it). Nothing at all if an `oyez` server is not
    /// ours.
    pub fn link(&self, oyez: &Path, backups: &Path, program: Option<&Path>) -> Result<(), String> {
        if self.harness != Harness::Claude {
            return self.connect(oyez, backups);
        }
        let registered = self.registered(oyez)?;
        self.connect(oyez, backups)?;
        let Some(program) = program else {
            return Err("Claude Code was not found where your shell looks, so it cannot be given oyez's tools: \
                        connect again once it is"
                .into());
        };
        let entry = server::entry(oyez).to_string();
        // Atelier's server first, under its old name; then how oyez's stands without it.
        let registered = match self.claude_servers()?.contains(&renamed::SERVER) {
            true => {
                self.claude(program, &["mcp", "remove", "--scope", "user", renamed::SERVER])?;
                self.registered(oyez)?
            }
            false => registered,
        };
        if registered == Hooked::Stale {
            self.claude(program, &["mcp", "remove", "--scope", "user", server::NAME])?;
        }
        if registered != Hooked::Yes {
            self.claude(program, &["mcp", "add-json", "--scope", "user", server::NAME, &entry])?;
        }
        Ok(())
    }

    /// Disconnects everything `link` connected; what cannot be taken out is said, and the rest is.
    pub fn unlink(&self, backups: &Path, program: Option<&Path>) -> Result<(), String> {
        let mut failed: Vec<String> = self.disconnect(backups).err().into_iter().collect();
        if self.harness == Harness::Claude {
            // Ours for any `oyez`, the one connected may have moved since; and Atelier's.
            let ours = self.claude_servers().unwrap_or_default();
            match program {
                Some(program) => {
                    for name in ours {
                        failed.extend(self.claude(program, &["mcp", "remove", "--scope", "user", name]).err());
                    }
                }
                None if !ours.is_empty() => failed.push(format!(
                    "Claude Code was not found where your shell looks, so its `{}` server stays in {}",
                    ours.join("` and `"),
                    self.claude_json().display()
                )),
                None => {}
            }
        }
        if failed.is_empty() { Ok(()) } else { Err(failed.join("; ")) }
    }

    /// Where a file's backup is kept: named after the harness and the folder (and the server's
    /// file, after them).
    fn record(&self, piece: Piece, backups: &Path) -> PathBuf {
        let folder: String =
            self.folder.to_string_lossy().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let piece = if piece == Piece::Server { "-server" } else { "" };
        backups.join(format!("{}{folder}{piece}.json", self.harness.name()))
    }
}

/// How several files stand together: connected only if all are, not if none is.
fn together(states: Vec<Hooked>) -> Hooked {
    match () {
        _ if states.iter().all(|state| *state == Hooked::Yes) => Hooked::Yes,
        _ if states.iter().all(|state| *state == Hooked::No) => Hooked::No,
        _ => Hooked::Stale,
    }
}

/// A file's text; `None` when there is none.
fn read_text(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

/// How many times a write is tried while the agent keeps rewriting its config.
const ATTEMPTS: usize = 3;

/// Makes the backups folder and a record's file private before anything is written in them: a
/// backup holds what the config holds (an `env` may have secrets).
fn private_backups(backups: &Path, record: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(backups)
        .map_err(|e| format!("cannot make {}: {e}", backups.display()))?;
    if !record.exists() {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(record)
            .map_err(|e| format!("cannot write {}: {e}", record.display()))?;
    }
    Ok(())
}

/// Writes a file atomically, keeping the permissions of the one it replaces.
fn write_file(path: &Path, text: &str) -> Result<(), String> {
    crate::fs::write_atomic(path, text.as_bytes()).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// What a connect kept: the file as it was (`None`: there was none), whether oyez made its
/// folder, and what it wrote, to tell whether anything changed it since.
struct Record {
    file: PathBuf,
    original: Option<String>,
    made_folder: bool,
    written: String,
}

impl Record {
    fn to_json(&self) -> String {
        let json = Json::object([
            ("file", Json::str(self.file.to_string_lossy())),
            ("original", Json::opt_str(self.original.as_deref())),
            ("made_folder", Json::Bool(self.made_folder)),
            ("written", Json::str(&self.written)),
        ]);
        format!("{}\n", json.pretty())
    }

    fn load(path: &Path) -> Result<Option<Record>, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("cannot read oyez's backup {}: {e}", path.display())),
        };
        // Made private, then cut off before a byte of it: the config was never touched (the
        // backup is always written first), so there is nothing to go back to.
        if text.is_empty() {
            return Ok(None);
        }
        let unreadable = || format!("oyez's backup {} is unreadable", path.display());
        let json = Json::parse(&text).map_err(|_| unreadable())?;
        Ok(Some(Record {
            file: PathBuf::from(json.get("file").and_then(Json::as_str).ok_or_else(unreadable)?),
            original: json.get("original").and_then(Json::as_str).map(String::from),
            made_folder: json.get("made_folder") == Some(&Json::Bool(true)),
            written: json.get("written").and_then(Json::as_str).ok_or_else(unreadable)?.to_string(),
        }))
    }
}

/// Whether any agent's profile in `home` has oyez's hooks (current or from before: either
/// reports): what the status bar's `no agents connected` waits on. Reads their files.
pub fn any_connected(home: &Path, oyez: &Path) -> bool {
    profiles(home).iter().any(|profile| matches!(profile.state(oyez), Ok(Hooked::Yes | Hooked::Stale)))
}

/// Moves every profile Atelier connected over to oyez, as a connect does (backed up, merged, its
/// first backup kept for an exact undo): how many were, or what could not be. A profile with
/// nothing of Atelier's is not touched. Reads and writes the agents' files, and runs `claude`:
/// off the UI thread.
pub fn migrate(home: &Path, oyez: &Path, backups: &Path, claude: Option<&Path>) -> Result<usize, String> {
    let mut moved = 0;
    let mut failed = Vec::new();
    for profile in profiles(home).iter().filter(|profile| profile.atelier_left()) {
        match profile.link(oyez, backups, claude) {
            Ok(()) => moved += 1,
            Err(why) => failed.push(why),
        }
    }
    if failed.is_empty() { Ok(moved) } else { Err(failed.join("; ")) }
}

/// Whether a hooks config still has Atelier's hooks, or its trust in Atelier's tools.
fn atelier_hooks(text: &str) -> bool {
    let Ok(fields) = fields(Some(text)) else { return false };
    let atelier = |handler: &&Json| ours(handler).is_some_and(|program| program_name(&program) == renamed::PROGRAM);
    handlers(&fields).iter().any(atelier) || allowed(&fields).into_iter().any(atelier_rule)
}

/// The agents' config folders in a home folder: the default of each, then its other profiles
/// (`~/.claude-personal`), folders only.
pub fn profiles(home: &Path) -> Vec<Profile> {
    let mut found = Vec::new();
    for harness in Harness::ALL {
        let default = harness.default_folder(home);
        let (Some(parent), Some(name)) = (default.parent(), default.file_name()) else { continue };
        let name = name.to_string_lossy();
        let mut others: Vec<PathBuf> = std::fs::read_dir(parent)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(&format!("{name}-")))
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        others.sort();
        let folders = default.is_dir().then_some(default).into_iter().chain(others);
        found.extend(folders.map(|folder| Profile { harness, folder }));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Claude Code profile in a fresh folder, holding `settings`; and where its backups go.
    fn claude_profile(settings: &str) -> (Profile, PathBuf) {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("oyez-connect-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".claude")).unwrap();
        std::fs::write(dir.join(".claude/settings.json"), settings).unwrap();
        (Profile { harness: Harness::Claude, folder: dir.join(".claude") }, dir.join("backups"))
    }

    const BEFORE: &str = "{\n  \"model\": \"opus\"\n}\n";
    /// What the agent writes meanwhile: a `/model` switch.
    const SWITCHED: &str = "{\n  \"model\": \"sonnet\"\n}\n";

    #[test]
    fn atelier_s_rules_and_programs_are_its_server_s_and_its_atl_only() {
        for rule in ["mcp__atelier", "mcp__atelier__update_task"] {
            assert!(atelier_rule(rule) && retired(rule), "{rule}");
        }
        for rule in ["mcp__atelierx__run", "mcp__atelier_run", "mcp__oyez__update_task", "Bash(atl:*)"] {
            assert!(!atelier_rule(rule), "{rule}");
        }
        assert!(retired("mcp__oyez__append_log") && !atelier_rule("mcp__oyez__append_log"), "oyez's own retired");
        assert_eq!(program_name("/Applications/Atelier.app/Contents/MacOS/atl"), "atl");
        assert_eq!(program_name("oyez"), "oyez");
        assert!(ours_program("/x/atl") && ours_program("/x/oyez") && !ours_program("/x/atlas"));
    }

    #[test]
    fn an_agent_s_own_write_during_a_connect_is_kept_and_merged() {
        let (profile, backups) = claude_profile(BEFORE);
        let mut writes = 0;
        let file = profile.file();
        profile
            .connect_with(oyez(), &backups, &mut || {
                if writes == 0 {
                    std::fs::write(&file, SWITCHED).unwrap();
                }
                writes += 1;
            })
            .unwrap();
        let now = std::fs::read_to_string(&file).unwrap();
        assert!(now.contains("sonnet"), "the agent's switch survives: {now}");
        assert_eq!(profile.state(oyez()).unwrap(), Hooked::Yes, "and ours is in");
        profile.disconnect(&backups).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SWITCHED, "undone to the switch, not before it");
        let _ = std::fs::remove_dir_all(backups.parent().unwrap());
    }

    #[test]
    fn an_agent_that_keeps_writing_wins_and_nothing_is_kept_for_it() {
        let (profile, backups) = claude_profile(BEFORE);
        let file = profile.file();
        let mut n = 0;
        let why = profile
            .connect_with(oyez(), &backups, &mut || {
                n += 1;
                std::fs::write(&file, format!("{{\"model\": \"m{n}\"}}\n")).unwrap();
            })
            .unwrap_err();
        assert!(why.contains("kept changing"), "{why}");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!("{{\"model\": \"m{n}\"}}\n"),
            "its last write stands"
        );
        // No backup of a file never changed: a later connect keeps the file as it is then.
        assert_eq!(std::fs::read_dir(&backups).map_or(0, |dir| dir.count()), 0);
        let _ = std::fs::remove_dir_all(backups.parent().unwrap());
    }

    #[test]
    fn a_connect_that_fails_to_write_keeps_no_backup() {
        use std::os::unix::fs::PermissionsExt;
        let (profile, backups) = claude_profile(BEFORE);
        let folder = profile.folder.clone();
        let lock = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
        // The config's folder turns read-only before the write: nothing can be put beside it.
        let why = profile.connect_with(oyez(), &backups, &mut || lock(0o500)).unwrap_err();
        lock(0o700);
        assert!(why.contains("cannot write"), "{why}");
        assert_eq!(std::fs::read_to_string(profile.file()).unwrap(), BEFORE, "untouched");
        assert_eq!(std::fs::read_dir(&backups).map_or(0, |dir| dir.count()), 0, "no backup of a change never made");
        let _ = std::fs::remove_dir_all(backups.parent().unwrap());
    }

    #[test]
    fn a_reconnect_that_fails_keeps_the_exact_undo() {
        use std::os::unix::fs::PermissionsExt;
        // Formatted your way: only the backup gives these bytes back.
        let yours = r#"{"model":"opus"}"#;
        let (profile, backups) = claude_profile(yours);
        profile.connect(Path::new("/old/place/oyez"), &backups).unwrap();
        let folder = profile.folder.clone();
        let lock = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
        profile.connect_with(oyez(), &backups, &mut || lock(0o500)).unwrap_err();
        lock(0o700);
        profile.disconnect(&backups).unwrap();
        assert_eq!(std::fs::read_to_string(profile.file()).unwrap(), yours, "byte for byte");
        let _ = std::fs::remove_dir_all(backups.parent().unwrap());
    }

    #[test]
    fn a_config_oyez_made_is_not_removed_over_an_agent_s_write() {
        let (profile, backups) = claude_profile(BEFORE);
        let file = profile.file();
        std::fs::remove_file(&file).unwrap();
        profile.connect(oyez(), &backups).unwrap();
        let mut once = true;
        profile
            .disconnect_with(&backups, &mut || {
                if std::mem::take(&mut once) {
                    let ours = std::fs::read_to_string(&file).unwrap();
                    std::fs::write(&file, ours.replacen('{', "{\n  \"model\": \"sonnet\",", 1)).unwrap();
                }
            })
            .unwrap();
        let now = std::fs::read_to_string(&file).expect("the agent's file stays");
        assert!(now.contains("sonnet"), "{now}");
        assert_eq!(profile.state(oyez()).unwrap(), Hooked::No);
        let _ = std::fs::remove_dir_all(backups.parent().unwrap());
    }

    #[test]
    fn an_agent_s_own_write_during_a_disconnect_is_kept() {
        let (profile, backups) = claude_profile(BEFORE);
        profile.connect(oyez(), &backups).unwrap();
        let file = profile.file();
        let mut once = true;
        profile
            .disconnect_with(&backups, &mut || {
                if std::mem::take(&mut once) {
                    let ours = std::fs::read_to_string(&file).unwrap();
                    std::fs::write(&file, ours.replace("opus", "sonnet")).unwrap();
                }
            })
            .unwrap();
        let now = std::fs::read_to_string(&file).unwrap();
        assert!(now.contains("sonnet"), "the switch survives: {now}");
        assert_eq!(profile.state(oyez()).unwrap(), Hooked::No, "and ours is out");
        let _ = std::fs::remove_dir_all(backups.parent().unwrap());
    }

    const OYEZ: &str = "/Applications/oyez.app/Contents/MacOS/oyez";

    fn oyez() -> &'static Path {
        Path::new(OYEZ)
    }

    fn json(text: &str) -> Json {
        Json::parse(text).unwrap()
    }

    #[test]
    fn an_agent_is_found_in_the_path_your_shell_has() {
        let output = format!("Welcome back!\n{PATH_MARK}/Users/me/.local/bin:/opt/homebrew/bin:/usr/bin{PATH_MARK}\n");
        let path = marked_path(&output).unwrap();
        assert_eq!(path, "/Users/me/.local/bin:/opt/homebrew/bin:/usr/bin");
        assert_eq!(marked_path("no marks here"), None);
        let installed = |p: &Path| p == Path::new("/opt/homebrew/bin/codex") || p == Path::new("/usr/bin/codex");
        assert_eq!(find_in_path(path, "codex", installed), Some(PathBuf::from("/opt/homebrew/bin/codex")), "the first");
        assert_eq!(find_in_path(path, "pi", installed), None);
        assert_eq!(find_in_path("relative:/usr/bin", "codex", |p| p.is_relative()), None, "only full paths");
    }

    #[test]
    fn an_agent_s_version_is_the_number_it_says() {
        assert_eq!(parse_version("2.1.335 (Claude Code)\n").as_deref(), Some("2.1.335"));
        assert_eq!(parse_version("1.7.0").as_deref(), Some("1.7.0"));
        assert_eq!(parse_version("codex-cli 0.173.0\n").as_deref(), Some("0.173.0"));
        assert_eq!(parse_version("v2.0").as_deref(), Some("2.0"));
        assert_eq!(parse_version("command not found"), None);
    }

    #[test]
    fn the_agents_tab_lists_each_hook_and_names_each_profile() {
        let line = |left: &str, right: &str| (left.to_string(), right.to_string());
        let claude = described(Harness::Claude);
        assert_eq!(claude[0], line("UserPromptSubmit", "oyez status working"));
        assert!(claude.contains(&line("PreToolUse \u{b7} Bash", "oyez status running")));
        // A prompt is a wait the moment it shows; after any tool (an approved edit), it works again.
        assert!(claude.contains(&line("PermissionRequest", "oyez status waiting")));
        assert!(claude.contains(&line("PostToolUse", "oyez status working")));
        // A command that failed ends too, with its exit code.
        assert!(claude.contains(&line("PostToolUseFailure", "oyez status working")));
        // Its tools, and their trust.
        assert!(claude.contains(&line("mcp server oyez", "oyez mcp")));
        assert!(claude.contains(&line("asks you first", "run, open_pane, close_pane, open_space")));
        assert!(described(Harness::Codex).contains(&line("asks you first", "run, open_pane, close_pane, open_space")));
        let pi = described(Harness::Pi);
        assert_eq!(pi[0], line("before_agent_start", "oyez status working --turn"), "its task's news, read");
        assert_eq!(pi[2], line("agent_settled", "oyez status done"));
        assert_eq!(pi.last(), Some(&line("mcp server oyez", "oyez mcp")), "pi asks no permissions");
        let profile = |harness, folder: &str| Profile { harness, folder: PathBuf::from(folder) };
        assert_eq!(profile(Harness::Claude, "/Users/me/.claude").label(), None);
        assert_eq!(profile(Harness::Claude, "/Users/me/.claude-personal").label().as_deref(), Some("personal"));
        assert_eq!(profile(Harness::Pi, "/Users/me/.pi/agent-personal").label().as_deref(), Some("personal"));
        assert_eq!(profile(Harness::Codex, "/Users/me/.codex").label(), None);
    }

    const CLAUDE: &str = "claude --resume {session}";
    const CODEX: &str = "codex resume {session}";
    const PI: &str = "pi --session {session}";

    #[test]
    fn a_hook_runs_oyez_s_own_oyez_by_its_full_path_saying_how_to_resume() {
        assert_eq!(
            hook_command(oyez(), "working", Harness::Claude, CLAUDE),
            format!("{OYEZ} status working --harness claude --resume 'claude --resume {{session}}'")
        );
        let spaced = Path::new("/Users/me/my apps/oyez");
        assert_eq!(
            hook_command(spaced, "done", Harness::Codex, CODEX),
            "'/Users/me/my apps/oyez' status done --harness codex --resume 'codex resume {session}'"
        );
    }

    #[test]
    fn a_profile_s_hooks_say_how_to_resume_its_sessions_there() {
        let template = |harness, folder: &str| Profile { harness, folder: PathBuf::from(folder) }.resume_template();
        assert_eq!(template(Harness::Claude, "/Users/me/.claude"), CLAUDE);
        assert_eq!(
            template(Harness::Claude, "/Users/me/.claude-personal"),
            "CLAUDE_CONFIG_DIR=/Users/me/.claude-personal claude --resume {session}"
        );
        assert_eq!(template(Harness::Pi, "/Users/me/.pi/agent"), PI);
        assert_eq!(
            template(Harness::Pi, "/Users/me/.pi/agent-my work"),
            "PI_CODING_AGENT_DIR='/Users/me/.pi/agent-my work' pi --session {session}",
            "quoted for the shell"
        );
        assert_eq!(template(Harness::Codex, "/Users/me/.codex"), CODEX);
        let personal = template(Harness::Claude, "/Users/me/.claude-personal");
        assert_eq!(
            crate::agents::fill(&personal, Some("x; rm -rf ~")).as_deref(),
            Some("CLAUDE_CONFIG_DIR=/Users/me/.claude-personal claude --resume 'x; rm -rf ~'"),
            "a session is never run as code"
        );
        let before = add_hooks(None, oyez(), Harness::Claude, CLAUDE)
            .unwrap()
            .replace(" --resume 'claude --resume {session}'", "");
        assert_eq!(
            hooked(Some(&before), oyez(), Harness::Claude, CLAUDE),
            Hooked::Stale,
            "hooks from before: connect again"
        );
        let extension = pi_extension(oyez(), PI);
        assert!(extension.contains(r#"const RESUME = "pi --session {session}";"#), "{extension}");
        assert!(extension.contains(r#""--resume", RESUME"#), "{extension}");
    }

    #[test]
    fn hooks_go_into_an_empty_or_missing_config_as_the_agent_would_write_it() {
        let added = add_hooks(None, oyez(), Harness::Claude, CLAUDE).unwrap();
        assert!(added.starts_with("{\n  \"hooks\": {\n    \"UserPromptSubmit\": [\n"), "{added}");
        assert!(added.ends_with("}\n"));
        let hooks = json(&added);
        let stop = &hooks.get("hooks").unwrap().get("Stop").unwrap().as_array().unwrap()[0];
        let command = &stop.get("hooks").unwrap().as_array().unwrap()[0];
        assert_eq!(command.get("type").and_then(Json::as_str), Some("command"));
        assert_eq!(
            command.get("command").and_then(Json::as_str),
            Some(hook_command(oyez(), "done", Harness::Claude, CLAUDE).as_str())
        );
        let pre = &hooks.get("hooks").unwrap().get("PreToolUse").unwrap().as_array().unwrap()[0];
        assert_eq!(pre.get("matcher").and_then(Json::as_str), Some("Bash"));
        assert_eq!(
            add_hooks(Some(""), oyez(), Harness::Claude, CLAUDE).unwrap(),
            added,
            "an empty file is an empty config"
        );
        let codex = json(&add_hooks(None, oyez(), Harness::Codex, CODEX).unwrap());
        let codex_pre = &codex.get("hooks").unwrap().get("PreToolUse").unwrap().as_array().unwrap()[0];
        assert_eq!(codex_pre.get("matcher"), None, "every tool: oyez reads the command from the payload");
        assert!(codex.get("hooks").unwrap().get("PermissionRequest").is_some());
    }

    #[test]
    fn everything_else_stays_as_it_was_and_in_its_order() {
        let yours = r#"{
  "model": "opus",
  "hooks": {
    "Stop": [
      {
        "hooks": [
          { "type": "command", "command": "say done" }
        ]
      }
    ]
  },
  "env": { "A": "1" }
}"#;
        let added = add_hooks(Some(yours), oyez(), Harness::Claude, CLAUDE).unwrap();
        let config = json(&added);
        let keys: Vec<&str> = match &config {
            Json::Object(fields) => fields.iter().map(|(key, _)| key.as_str()).collect(),
            _ => panic!(),
        };
        assert_eq!(keys, ["model", "hooks", "env", "permissions"], "yours in order, a new one of ours after");
        let stop = config.get("hooks").unwrap().get("Stop").unwrap().as_array().unwrap();
        assert_eq!(stop.len(), 2, "yours first, then ours");
        assert_eq!(stop[0], json(r#"{ "hooks": [ { "type": "command", "command": "say done" } ] }"#));
        assert_eq!(add_hooks(Some(&added), oyez(), Harness::Claude, CLAUDE).unwrap(), added, "twice is once");
        assert_eq!(json(&remove_hooks(&added).unwrap()), json(yours), "out again, only ours");
        // A group of yours stays, even empty; an event list that only ours filled goes with them
        // (an empty `"Stop": []` of yours with it: it ran nothing). The exact undo is the backup.
        let empties = r#"{"hooks": {"Stop": [], "PreToolUse": [{"matcher": "Edit", "hooks": []}]}}"#;
        let round = remove_hooks(&add_hooks(Some(empties), oyez(), Harness::Claude, CLAUDE).unwrap()).unwrap();
        assert_eq!(json(&round), json(r#"{"hooks": {"PreToolUse": [{"matcher": "Edit", "hooks": []}]}}"#));
    }

    #[test]
    fn hooks_connected_by_an_older_oyez_are_seen_and_reconnecting_brings_them_up_to_date() {
        // As M3.3 first wrote them: no PermissionRequest, PostToolUse for the shell only.
        let hook = |word: &str| format!(r#"{{"type": "command", "command": "{OYEZ} status {word} --harness claude"}}"#);
        let older = format!(
            r#"{{"model": "opus", "hooks": {{
                "UserPromptSubmit": [{{"hooks": [{}]}}],
                "Notification": [{{"hooks": [{}]}}],
                "Stop": [{{"hooks": [{}]}}],
                "PreToolUse": [{{"matcher": "Bash", "hooks": [{}]}}],
                "PostToolUse": [{{"matcher": "Bash", "hooks": [{}]}}]}}}}"#,
            hook("working"),
            hook("waiting"),
            hook("done"),
            hook("running"),
            hook("working")
        );
        assert_eq!(
            hooked(Some(&older), oyez(), Harness::Claude, CLAUDE),
            Hooked::Stale,
            "offered again, not connected"
        );
        let now = add_hooks(Some(&older), oyez(), Harness::Claude, CLAUDE).unwrap();
        assert_eq!(hooked(Some(&now), oyez(), Harness::Claude, CLAUDE), Hooked::Yes);
        assert_eq!(
            json(&now),
            json(&add_hooks(Some(r#"{"model": "opus"}"#), oyez(), Harness::Claude, CLAUDE).unwrap())
        );
    }

    #[test]
    fn claude_trusts_oyez_s_tools_beside_yours_and_forgets_only_that() {
        let yours = r#"{"permissions": {"allow": ["Bash(git status)"], "defaultMode": "auto"}}"#;
        let added = add_hooks(Some(yours), oyez(), Harness::Claude, CLAUDE).unwrap();
        let allow = json(&added).get("permissions").and_then(|p| p.get("allow")).cloned().unwrap();
        let rules: Vec<&str> = allow.as_array().unwrap().iter().filter_map(Json::as_str).collect();
        assert_eq!(rules[0], "Bash(git status)", "yours first");
        assert!(rules.contains(&"mcp__oyez__update_task") && rules.contains(&"mcp__oyez__read_pane"));
        assert!(!rules.contains(&"mcp__oyez__run"), "a command asks, as Claude's own Bash does");
        assert!(!rules.contains(&"mcp__oyez"), "never the whole server");
        // An older oyez trusted the whole server: out of date, and replaced.
        let legacy = r#"{"permissions": {"allow": ["mcp__oyez"]}}"#;
        let legacy = add_hooks(Some(legacy), oyez(), Harness::Claude, CLAUDE)
            .unwrap()
            .replace("mcp__oyez__list_boards", "mcp__oyez");
        assert_eq!(hooked(Some(&legacy), oyez(), Harness::Claude, CLAUDE), Hooked::Stale);
        let mended = add_hooks(Some(&legacy), oyez(), Harness::Claude, CLAUDE).unwrap();
        assert!(!mended.contains("\"mcp__oyez\""), "{mended}");
        assert_eq!(hooked(Some(&mended), oyez(), Harness::Claude, CLAUDE), Hooked::Yes);
        // A tool oyez no longer has (the work log's, revamp item 3): out of date, its rule
        // taken out by connecting again and by disconnecting, never left behind.
        let retired = added.replace("mcp__oyez__list_boards", "mcp__oyez__append_log\", \"mcp__oyez__list_boards");
        assert!(retired.contains("mcp__oyez__append_log"), "{retired}");
        assert_eq!(hooked(Some(&retired), oyez(), Harness::Claude, CLAUDE), Hooked::Stale);
        assert!(!add_hooks(Some(&retired), oyez(), Harness::Claude, CLAUDE).unwrap().contains("append_log"));
        assert_eq!(json(&remove_hooks(&retired).unwrap()), json(yours), "ours out, the retired one too");
        assert_eq!(add_hooks(Some(&added), oyez(), Harness::Claude, CLAUDE).unwrap(), added, "once");
        assert_eq!(json(&remove_hooks(&added).unwrap()), json(yours), "yours kept, ours out");
        // Hooked, but not trusting the tools: an older oyez's, to connect again.
        let mut fields = super::fields(Some(&added)).unwrap();
        fields.retain(|(key, _)| key != "permissions");
        assert_eq!(hooked(Some(&written(fields)), oyez(), Harness::Claude, CLAUDE), Hooked::Stale);
        // Codex trusts them in its own config.toml table: none here.
        let codex = add_hooks(None, oyez(), Harness::Codex, CODEX).unwrap();
        assert!(json(&codex).get("permissions").is_none());
        assert_eq!(hooked(Some(&codex), oyez(), Harness::Codex, CODEX), Hooked::Yes);
    }

    #[test]
    fn a_moved_oyez_is_seen_and_reconnecting_replaces_it() {
        let old = add_hooks(None, Path::new("/old/place/oyez"), Harness::Claude, CLAUDE).unwrap();
        assert_eq!(hooked(Some(&old), oyez(), Harness::Claude, CLAUDE), Hooked::Stale);
        let again = add_hooks(Some(&old), oyez(), Harness::Claude, CLAUDE).unwrap();
        assert_eq!(again, add_hooks(None, oyez(), Harness::Claude, CLAUDE).unwrap(), "replaced, not added beside");
        assert_eq!(hooked(Some(&again), oyez(), Harness::Claude, CLAUDE), Hooked::Yes);
        assert_eq!(hooked(None, oyez(), Harness::Claude, CLAUDE), Hooked::No);
        assert_eq!(hooked(Some("{\"model\":\"opus\"}"), oyez(), Harness::Claude, CLAUDE), Hooked::No);
        assert_eq!(remove_hooks(&again).unwrap(), "{}\n", "nothing but ours: nothing left");
    }

    #[test]
    fn a_config_that_is_not_json_or_not_an_object_is_refused() {
        assert!(add_hooks(Some("{ broken"), oyez(), Harness::Claude, CLAUDE).unwrap_err().contains("not valid JSON"));
        assert!(add_hooks(Some("[]"), oyez(), Harness::Claude, CLAUDE).unwrap_err().contains("not a JSON object"));
        let hooks_not_an_object = r#"{"hooks": []}"#;
        assert!(add_hooks(Some(hooks_not_an_object), oyez(), Harness::Claude, CLAUDE).is_err());
    }

    #[test]
    fn pi_s_extension_reports_from_pi_s_own_events_only_inside_oyez() {
        let extension = pi_extension(Path::new("/Users/me/my apps/oyez"), PI);
        for event in ["agent_start", "agent_settled", "tool_execution_start", "tool_execution_end"] {
            assert!(extension.contains(&format!("\"{event}\"")), "{event}");
        }
        assert!(extension.contains("\"/Users/me/my apps/oyez\""), "oyez by its full path, as a JS string");
        assert!(extension.contains("process.env.TASK_ID") && extension.contains("process.env.OYEZ_PANE"));
        assert!(extension.contains("getSessionId"));
        assert!(extension.contains("--harness") && extension.contains("\"pi\""));
        // One at a time, in pi's order: separate processes would arrive in any order.
        assert!(extension.contains("queue = queue.then("), "{extension}");
        assert!(extension.contains("on(\"close\", () => done(said))"), "done once what it printed is read");
        // A prompt's turn: its task's news, for the model only (never shown), and none for a turn
        // an extension's own message starts.
        assert!(extension.contains("pi.on(\"before_agent_start\""), "{extension}");
        assert!(extension.contains("event.messageType !== \"user\"") && extension.contains("\"--turn\""));
        assert!(extension.contains("display: false"));
        // How a command ended (pi names none: an exit or a time says it), and where (no longer
        // read, said by extensions already written).
        for flag in ["--cwd", "--exit", "--duration-ms"] {
            assert!(extension.contains(flag), "{flag}");
        }
        assert!(extension.contains("exit_code") && extension.contains("durationMs") && extension.contains("ctx?.cwd"));
    }
}
