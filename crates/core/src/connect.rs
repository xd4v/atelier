//! Connecting an agent (decisions.md §6 Settings › Agents, `docs/plans/connecting-agents.md`):
//! the hooks that make it report through `atl status`, merged into its config, and taken out again
//! exactly. Pure here, on text; reading and writing the files, with their backup, is `install`.

use std::path::Path;

use crate::json::Json;
use crate::quote::{first_word, shell_word};

/// An agent Atelier can connect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Harness {
    Claude,
    Pi,
    Codex,
}

impl Harness {
    /// Its name in `atl status --harness` and in a space file.
    pub fn name(self) -> &'static str {
        match self {
            Harness::Claude => "claude",
            Harness::Pi => "pi",
            Harness::Codex => "codex",
        }
    }
}

/// Whether a config has Atelier's hooks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hooked {
    No,
    Yes,
    /// Ours, but for an `atl` somewhere else (the app moved): to connect again.
    Stale,
}

/// The hooks Atelier adds for a harness that takes them in JSON: its event, the tool it matches
/// (for a command run in its own shell), and the word `atl status` says.
fn hooks(harness: Harness) -> &'static [(&'static str, Option<&'static str>, &'static str)] {
    match harness {
        Harness::Claude => &[
            ("UserPromptSubmit", None, "working"),
            ("Notification", None, "waiting"),
            ("Stop", None, "done"),
            ("PreToolUse", Some("Bash"), "running"),
            ("PostToolUse", Some("Bash"), "working"),
        ],
        // Codex's shell tool is not matched by name: `atl` reads a command from any tool's payload,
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

/// The command a hook runs: Atelier's `atl`, by its full path (an agent's PATH may not have it).
pub fn hook_command(atl: &Path, word: &str, harness: Harness) -> String {
    format!("{} status {word} --harness {}", shell_word(&atl.to_string_lossy()), harness.name())
}

/// The `atl` a hook handler of ours runs, if it is ours: `<path to atl> status ... --harness ...`.
fn ours(handler: &Json) -> Option<String> {
    let command = handler.get("command")?.as_str()?;
    let (program, rest) = first_word(command);
    let atl = program == "atl" || program.ends_with("/atl");
    (atl && rest.starts_with("status ") && rest.contains("--harness ")).then_some(program)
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

/// Takes Atelier's hook handlers out, with the groups, events and `hooks` they leave empty (and
/// only those: an empty list of yours stays).
fn strip(fields: &mut Vec<(String, Json)>) {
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

/// A config's text with Atelier's hooks for `harness`, added once: any of ours already there
/// (an older `atl` path) are replaced, and everything else is kept as it was, in its order.
/// Written as the agent writes it (two-space JSON, a final newline).
pub fn add_hooks(text: Option<&str>, atl: &Path, harness: Harness) -> Result<String, String> {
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
        let handler =
            Json::object([("type", Json::str("command")), ("command", Json::str(hook_command(atl, word, harness)))]);
        let mut group = Vec::new();
        if let Some(matcher) = matcher {
            group.push(("matcher".to_string(), Json::str(*matcher)));
        }
        group.push(("hooks".to_string(), Json::Array(vec![handler])));
        groups.push(Json::Object(group));
    }
    Ok(written(fields))
}

/// A config's text without Atelier's hooks: only ours come out, with the lists and objects that
/// held nothing else.
pub fn remove_hooks(text: &str) -> Result<String, String> {
    let mut fields = fields(Some(text))?;
    strip(&mut fields);
    Ok(written(fields))
}

/// Whether a config's text has Atelier's hooks for `harness`, for this `atl`.
pub fn hooked(text: Option<&str>, atl: &Path, harness: Harness) -> Hooked {
    let Ok(fields) = fields(text) else { return Hooked::No };
    let tag = format!("--harness {}", harness.name());
    let mut found = Vec::new();
    if let Some((_, Json::Object(events))) = fields.iter().find(|(key, _)| key == "hooks") {
        for (_, groups) in events {
            for group in groups.as_array().unwrap_or_default() {
                for handler in group.get("hooks").and_then(Json::as_array).unwrap_or_default() {
                    let command = handler.get("command").and_then(Json::as_str).unwrap_or_default();
                    if let Some(program) = ours(handler).filter(|_| command.contains(&tag)) {
                        found.push(program);
                    }
                }
            }
        }
    }
    let here = atl.to_string_lossy();
    match () {
        _ if found.is_empty() => Hooked::No,
        _ if found.len() == hooks(harness).len() && found.iter().all(|program| *program == here) => Hooked::Yes,
        // Some of ours missing, or for an `atl` elsewhere: connecting again makes it whole.
        _ => Hooked::Stale,
    }
}

/// pi's extension: reports to `atl` from pi's own events, inside an Atelier pane only.
pub fn pi_extension(atl: &Path) -> String {
    let atl = Json::str(atl.to_string_lossy()).to_string();
    format!(
        r#"// Atelier: tells the Atelier pane this pi session runs in what it is doing. Written by
// Atelier's Settings › Agents; disconnecting deletes this file.
import {{ spawn }} from "node:child_process";

const ATL = {atl};

export default function (pi: any) {{
  // Outside an Atelier pane there is nothing to tell.
  if (!process.env.TASK_ID || !process.env.ATELIER_PANE) return;
  const status = (word: string, ctx: any, more: string[] = []) => {{
    const session = ctx?.sessionManager?.getSessionId?.();
    const args = ["status", word, "--harness", "pi", ...(session ? ["--session", session] : []), ...more];
    // Its arguments as a list, never through a shell; it never holds pi up.
    spawn(ATL, args, {{ stdio: "ignore" }}).on("error", () => {{}});
  }};
  pi.on("agent_start", (_event: any, ctx: any) => status("working", ctx));
  pi.on("agent_settled", (_event: any, ctx: any) => status("done", ctx));
  pi.on("tool_execution_start", (event: any, ctx: any) => {{
    if (event.toolName === "bash") status("running", ctx, ["--command", String(event.args?.command ?? "")]);
  }});
  pi.on("tool_execution_end", (event: any, ctx: any) => {{
    if (event.toolName === "bash") status("working", ctx);
  }});
}}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATL: &str = "/Applications/Atelier.app/Contents/MacOS/atl";

    fn atl() -> &'static Path {
        Path::new(ATL)
    }

    fn json(text: &str) -> Json {
        Json::parse(text).unwrap()
    }

    #[test]
    fn a_hook_runs_atelier_s_own_atl_by_its_full_path() {
        assert_eq!(hook_command(atl(), "working", Harness::Claude), format!("{ATL} status working --harness claude"));
        let spaced = Path::new("/Users/me/my apps/atl");
        assert_eq!(hook_command(spaced, "done", Harness::Codex), "'/Users/me/my apps/atl' status done --harness codex");
    }

    #[test]
    fn hooks_go_into_an_empty_or_missing_config_as_the_agent_would_write_it() {
        let added = add_hooks(None, atl(), Harness::Claude).unwrap();
        assert!(added.starts_with("{\n  \"hooks\": {\n    \"UserPromptSubmit\": [\n"), "{added}");
        assert!(added.ends_with("}\n"));
        let hooks = json(&added);
        let stop = &hooks.get("hooks").unwrap().get("Stop").unwrap().as_array().unwrap()[0];
        let command = &stop.get("hooks").unwrap().as_array().unwrap()[0];
        assert_eq!(command.get("type").and_then(Json::as_str), Some("command"));
        assert_eq!(
            command.get("command").and_then(Json::as_str),
            Some(hook_command(atl(), "done", Harness::Claude).as_str())
        );
        let pre = &hooks.get("hooks").unwrap().get("PreToolUse").unwrap().as_array().unwrap()[0];
        assert_eq!(pre.get("matcher").and_then(Json::as_str), Some("Bash"));
        assert_eq!(add_hooks(Some(""), atl(), Harness::Claude).unwrap(), added, "an empty file is an empty config");
        let codex = json(&add_hooks(None, atl(), Harness::Codex).unwrap());
        let codex_pre = &codex.get("hooks").unwrap().get("PreToolUse").unwrap().as_array().unwrap()[0];
        assert_eq!(codex_pre.get("matcher"), None, "every tool: atl reads the command from the payload");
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
        let added = add_hooks(Some(yours), atl(), Harness::Claude).unwrap();
        let config = json(&added);
        let keys: Vec<&str> = match &config {
            Json::Object(fields) => fields.iter().map(|(key, _)| key.as_str()).collect(),
            _ => panic!(),
        };
        assert_eq!(keys, ["model", "hooks", "env"]);
        let stop = config.get("hooks").unwrap().get("Stop").unwrap().as_array().unwrap();
        assert_eq!(stop.len(), 2, "yours first, then ours");
        assert_eq!(stop[0], json(r#"{ "hooks": [ { "type": "command", "command": "say done" } ] }"#));
        assert_eq!(add_hooks(Some(&added), atl(), Harness::Claude).unwrap(), added, "twice is once");
        assert_eq!(json(&remove_hooks(&added).unwrap()), json(yours), "out again, only ours");
        // A group of yours stays, even empty; an event list that only ours filled goes with them
        // (an empty `"Stop": []` of yours with it: it ran nothing). The exact undo is the backup.
        let empties = r#"{"hooks": {"Stop": [], "PreToolUse": [{"matcher": "Edit", "hooks": []}]}}"#;
        let round = remove_hooks(&add_hooks(Some(empties), atl(), Harness::Claude).unwrap()).unwrap();
        assert_eq!(json(&round), json(r#"{"hooks": {"PreToolUse": [{"matcher": "Edit", "hooks": []}]}}"#));
    }

    #[test]
    fn a_moved_atl_is_seen_and_reconnecting_replaces_it() {
        let old = add_hooks(None, Path::new("/old/place/atl"), Harness::Claude).unwrap();
        assert_eq!(hooked(Some(&old), atl(), Harness::Claude), Hooked::Stale);
        let again = add_hooks(Some(&old), atl(), Harness::Claude).unwrap();
        assert_eq!(again, add_hooks(None, atl(), Harness::Claude).unwrap(), "replaced, not added beside");
        assert_eq!(hooked(Some(&again), atl(), Harness::Claude), Hooked::Yes);
        assert_eq!(hooked(None, atl(), Harness::Claude), Hooked::No);
        assert_eq!(hooked(Some("{\"model\":\"opus\"}"), atl(), Harness::Claude), Hooked::No);
        assert_eq!(remove_hooks(&again).unwrap(), "{}\n", "nothing but ours: nothing left");
    }

    #[test]
    fn a_config_that_is_not_json_or_not_an_object_is_refused() {
        assert!(add_hooks(Some("{ broken"), atl(), Harness::Claude).unwrap_err().contains("not valid JSON"));
        assert!(add_hooks(Some("[]"), atl(), Harness::Claude).unwrap_err().contains("not a JSON object"));
        let hooks_not_an_object = r#"{"hooks": []}"#;
        assert!(add_hooks(Some(hooks_not_an_object), atl(), Harness::Claude).is_err());
    }

    #[test]
    fn pi_s_extension_reports_from_pi_s_own_events_only_inside_atelier() {
        let extension = pi_extension(Path::new("/Users/me/my apps/atl"));
        for event in ["agent_start", "agent_settled", "tool_execution_start", "tool_execution_end"] {
            assert!(extension.contains(&format!("\"{event}\"")), "{event}");
        }
        assert!(extension.contains("\"/Users/me/my apps/atl\""), "atl by its full path, as a JS string");
        assert!(extension.contains("process.env.TASK_ID") && extension.contains("process.env.ATELIER_PANE"));
        assert!(extension.contains("getSessionId"));
        assert!(extension.contains("--harness") && extension.contains("\"pi\""));
    }
}
