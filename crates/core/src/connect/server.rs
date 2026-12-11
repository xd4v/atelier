//! oyez's MCP server in an agent's own config (docs/plans/registering-mcp.md): an `oyez`
//! entry running `oyez mcp`, added once, recognised as ours by what it runs, and taken out again
//! leaving everything else as it was. A server named `oyez` that is not ours is never touched.
//! Atelier's, the same server under its old name, is ours too: connecting again renames it.

use std::path::Path;

use super::Hooked;
use crate::json::Json;
use crate::renamed;

/// The name the server goes by in every agent.
pub const NAME: &str = "oyez";

/// What a pane's agent passes to the server, which Codex filters out unless told: the pane's task,
/// the vault it is in, the pane itself and the app it is in (the live tools).
pub const PASSED: [&str; 4] = ["TASK_ID", "OYEZ_VAULT", "OYEZ_PANE", "OYEZ_SOCKET"];

/// oyez's tools an agent may use without asking you (David: they change task files, which git
/// keeps, or only read or show: `open_file` opens a tab).
pub const TRUSTED: [&str; 9] = [
    "list_boards",
    "create_board",
    "list_tasks",
    "get_task",
    "create_task",
    "update_task",
    "wait_for_exit",
    "read_pane",
    "open_file",
];

/// oyez's tools an agent asks you for first, as for a shell command of its own: they run
/// commands, open and close panes, start a space (its agents resume).
pub const ASKS: [&str; 4] = ["run", "open_pane", "close_pane", "open_space"];

/// Said when an `oyez` server is not ours.
pub const NOT_OURS: &str = "a server named `oyez` that is not oyez's is there: oyez left it as it is";

/// The entry as an agent's JSON config holds it (pi's `mcp.json`, Claude's `.claude.json`).
pub fn entry(oyez: &Path) -> Json {
    Json::object([("command", Json::str(oyez.to_string_lossy())), ("args", Json::strs(["mcp"]))])
}

/// pi's entry: its tools declared to its model like built-in ones (pi's `direct` exposure), for a
/// small set used all the time, rather than only reachable from `codemode` scripts.
pub fn pi_entry(oyez: &Path) -> Json {
    let Json::Object(mut fields) = entry(oyez) else { unreachable!("an object") };
    fields.push(("exposure".into(), Json::str("direct")));
    Json::Object(fields)
}

/// Whether a server entry is ours: oyez's `oyez` (or Atelier's `atl`), wherever it is, serving MCP.
fn ours(server: &Json) -> bool {
    let command = server.get("command").and_then(Json::as_str).unwrap_or_default();
    super::ours_program(command) && server.get("args") == Some(&Json::strs(["mcp"]))
}

/// A JSON config's servers, if it has any.
fn servers(fields: &[(String, Json)]) -> Option<&Json> {
    fields.iter().find(|(key, _)| key == "mcpServers").map(|(_, servers)| servers)
}

/// Whether a JSON config has a server of ours under `name` (`oyez`, or Atelier's `atelier`).
pub fn has_ours_json(text: &str, name: &str) -> bool {
    let fields = super::fields(Some(text)).unwrap_or_default();
    servers(&fields).and_then(|servers| servers.get(name)).is_some_and(ours)
}

/// A JSON config with the `oyez` server as `entry` says it, added once (ours for another `oyez`
/// replaced).
pub fn add_json(text: Option<&str>, entry: Json) -> Result<String, String> {
    if text.is_some_and(|text| super::fields(Some(text)).is_ok_and(|fields| names_another_json(&fields))) {
        return Err(NOT_OURS.into());
    }
    let mut fields = super::fields(text)?;
    if !fields.iter().any(|(key, _)| key == "mcpServers") {
        fields.push(("mcpServers".into(), Json::Object(Vec::new())));
    }
    let Some((_, Json::Object(servers))) = fields.iter_mut().find(|(key, _)| key == "mcpServers") else {
        return Err("its `mcpServers` is not a JSON object".into());
    };
    // Atelier's, renamed where it is when there is no oyez yet, else taken out.
    let atelier = servers.iter().position(|(name, server)| name == renamed::SERVER && ours(server));
    match (servers.iter().position(|(name, _)| name == NAME), atelier) {
        (Some(at), atelier) => {
            servers[at].1 = entry;
            if let Some(atelier) = atelier {
                servers.remove(atelier);
            }
        }
        (None, Some(at)) => servers[at] = (NAME.into(), entry),
        (None, None) => servers.push((NAME.into(), entry)),
    }
    Ok(super::written(fields))
}

/// Whether a JSON config's `oyez` server is not ours.
fn names_another_json(fields: &[(String, Json)]) -> bool {
    servers(fields).and_then(|servers| servers.get(NAME)).is_some_and(|server| !ours(server))
}

/// A JSON config without our `oyez` server (nor Atelier's), and without the `mcpServers` it was
/// alone in.
pub fn remove_json(text: &str) -> Result<String, String> {
    let mut fields = super::fields(Some(text))?;
    if let Some(at) = fields.iter().position(|(key, _)| key == "mcpServers")
        && let Json::Object(servers) = &mut fields[at].1
    {
        let had = servers.len();
        servers.retain(|(name, server)| !((name == NAME || name == renamed::SERVER) && ours(server)));
        if servers.is_empty() && had > 0 {
            fields.remove(at);
        }
    }
    Ok(super::written(fields))
}

/// Whether a JSON config has our server exactly as `entry` says it (and no Atelier's left);
/// refused if an `oyez` is not ours.
pub fn json_state(text: Option<&str>, entry: &Json) -> Result<Hooked, String> {
    let fields = super::fields(text)?;
    let server = servers(&fields).and_then(|servers| servers.get(NAME));
    let atelier = servers(&fields).and_then(|servers| servers.get(renamed::SERVER)).is_some_and(ours);
    Ok(match server {
        None if atelier => Hooked::Stale,
        None => Hooked::No,
        Some(server) if !ours(server) => return Err(NOT_OURS.into()),
        Some(server) if server == entry && !atelier => Hooked::Yes,
        Some(_) => Hooked::Stale,
    })
}

/// The first line of oyez's table in Codex's `config.toml`: how it is found again.
const MARK: &str =
    "# oyez's MCP server, for this agent's tools (Settings \u{203a} Agents): disconnecting takes it out.";

/// oyez's table for Codex: the pane's task and vault passed to it (Codex filters what it
/// passes), and its tools trusted (David: they only change task files, which git keeps).
fn table(oyez: &Path) -> String {
    let passed: Vec<String> = PASSED.iter().map(|name| toml_str(name)).collect();
    let mut table = format!(
        "{MARK}\n[mcp_servers.{NAME}]\ncommand = {}\nargs = [\"mcp\"]\nenv_vars = [{}]\ndefault_tools_approval_mode = \"approve\"\n",
        toml_str(&oyez.to_string_lossy()),
        passed.join(", ")
    );
    // What runs commands asks, as the agent's own shell commands do.
    for tool in ASKS {
        table.push_str(&format!("[mcp_servers.{NAME}.tools.{tool}]\napproval_mode = \"prompt\"\n"));
    }
    table
}

/// A TOML basic string.
fn toml_str(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Where oyez's table is in a `config.toml`: from its mark to the first blank line or next
/// table, with the blank line oyez put before it.
fn table_span(text: &str) -> Option<std::ops::Range<usize>> {
    span_of(text, MARK, NAME)
}

/// Where Atelier's table is in a `config.toml`, found as oyez's is.
fn atelier_span(text: &str) -> Option<std::ops::Range<usize>> {
    span_of(text, renamed::CODEX_MARK, renamed::SERVER)
}

/// Whether Codex's `config.toml` still has Atelier's table.
pub fn has_atelier_toml(text: &str) -> bool {
    atelier_span(text).is_some()
}

/// Where the table of server `name` that begins with `mark` is in a `config.toml`.
fn span_of(text: &str, mark: &str, name: &str) -> Option<std::ops::Range<usize>> {
    let tools = format!("[mcp_servers.{name}.tools.");
    let mut at = 0;
    // Where its mark is, and whether its header line has gone by.
    let mut start = None;
    let mut past_header = false;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        match start {
            None if content == mark => start = Some(at),
            None => {}
            Some(_) if !past_header => past_header = true,
            // Its own tables (`.tools.run`) are part of it; any other ends it.
            Some(begun) if content.trim().is_empty() || (content.starts_with('[') && !content.starts_with(&tools)) => {
                return Some(with_blank_before(text, begun)..at);
            }
            Some(_) => {}
        }
        at += line.len();
    }
    start.map(|begun| with_blank_before(text, begun)..text.len())
}

/// `start`, moved back over the one blank line before it, if there is one.
fn with_blank_before(text: &str, start: usize) -> usize {
    if text[..start].ends_with("\n\n") { start - 1 } else { start }
}

/// Whether a `config.toml` names an `oyez` server outside oyez's table.
fn names_another(text: &str) -> bool {
    text.lines().map(str::trim).any(|line| {
        line.starts_with("[mcp_servers.oyez]")
            || line.starts_with("[mcp_servers.oyez.")
            || line.starts_with("[mcp_servers.\"oyez\"]")
            || line.starts_with("mcp_servers.oyez")
    })
}

/// Codex's `config.toml` with oyez's own `[mcp_servers.oyez]` table, added once at its end.
pub fn add_toml(text: Option<&str>, oyez: &Path) -> Result<String, String> {
    let mut out = remove_toml(text.unwrap_or_default());
    if names_another(&out) {
        return Err(NOT_OURS.into());
    }
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        if !out.ends_with("\n\n") {
            out.push('\n');
        }
    }
    out.push_str(&table(oyez));
    Ok(out)
}

/// Codex's `config.toml` without oyez's table, nor Atelier's.
pub fn remove_toml(text: &str) -> String {
    let mut text = text.to_string();
    for span in [table_span, atelier_span] {
        if let Some(span) = span(&text) {
            text.replace_range(span, "");
        }
    }
    text
}

/// Whether Codex's `config.toml` has oyez's table for this `oyez` (and no Atelier's left).
pub fn toml_state(text: Option<&str>, oyez: &Path) -> Result<Hooked, String> {
    let text = text.unwrap_or_default();
    if names_another(&remove_toml(text)) {
        return Err(NOT_OURS.into());
    }
    let atelier = has_atelier_toml(text);
    Ok(match table_span(text) {
        None if atelier => Hooked::Stale,
        None => Hooked::No,
        Some(span) if text[span.clone()].trim_start_matches('\n') == table(oyez) && !atelier => Hooked::Yes,
        Some(_) => Hooked::Stale,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OYEZ: &str = "/Applications/oyez.app/Contents/MacOS/oyez";

    fn oyez() -> &'static Path {
        Path::new(OYEZ)
    }

    fn json(text: &str) -> Json {
        Json::parse(text).unwrap()
    }

    #[test]
    fn a_json_config_gets_the_server_once_and_loses_only_it() {
        let yours = "{\n  \"mcpServers\": {\n    \"figma\": {\n      \"url\": \"https://figma\"\n    }\n  },\n  \"theme\": \"dark\"\n}\n";
        assert_eq!(json_state(Some(yours), &entry(oyez())), Ok(Hooked::No));
        let added = add_json(Some(yours), entry(oyez())).unwrap();
        let servers = json(&added).get("mcpServers").cloned().unwrap();
        assert!(servers.get("figma").is_some(), "yours kept");
        assert_eq!(servers.get("oyez"), Some(&entry(oyez())));
        assert_eq!(entry(oyez()).get("command").and_then(Json::as_str), Some(OYEZ));
        assert_eq!(entry(oyez()).get("args"), Some(&Json::strs(["mcp"])));
        assert_eq!(json_state(Some(&added), &entry(oyez())), Ok(Hooked::Yes));
        assert_eq!(add_json(Some(&added), entry(oyez())).unwrap(), added, "twice is once");
        assert_eq!(json(&remove_json(&added).unwrap()), json(yours), "out again, only ours");
        // None at all: made, and gone again with the object it was alone in.
        let alone = add_json(None, entry(oyez())).unwrap();
        assert_eq!(json_state(Some(&alone), &entry(oyez())), Ok(Hooked::Yes));
        assert_eq!(remove_json(&alone).unwrap(), "{}\n");
    }

    #[test]
    fn a_json_server_for_another_oyez_is_replaced_and_one_not_ours_is_left_alone() {
        // Ours, but not as it is written now (an older oyez's): to connect again.
        let older = add_json(None, entry(oyez())).unwrap();
        assert_eq!(json_state(Some(&older), &pi_entry(oyez())), Ok(Hooked::Stale));
        let moved = add_json(None, entry(Path::new("/old/oyez"))).unwrap();
        assert_eq!(json_state(Some(&moved), &entry(oyez())), Ok(Hooked::Stale));
        assert_eq!(json_state(Some(&add_json(Some(&moved), entry(oyez())).unwrap()), &entry(oyez())), Ok(Hooked::Yes));
        let theirs = r#"{"mcpServers": {"oyez": {"command": "npx", "args": ["oyez-mcp"]}}}"#;
        assert_eq!(json_state(Some(theirs), &entry(oyez())), Err(NOT_OURS.to_string()));
        assert_eq!(add_json(Some(theirs), entry(oyez())), Err(NOT_OURS.to_string()));
        assert_eq!(json(&remove_json(theirs).unwrap()), json(theirs), "never ours to take out");
        assert!(add_json(Some("[1]"), entry(oyez())).is_err(), "not an object");
    }

    /// What Atelier wrote where oyez writes `text`.
    fn atelier_s(text: &str) -> String {
        text.replace(OYEZ, "/Applications/Atelier.app/Contents/MacOS/atl")
            .replace("mcp_servers.oyez", "mcp_servers.atelier")
            .replace("OYEZ_", "ATELIER_")
            .replace("# oyez's MCP server", "# Atelier's MCP server")
            .replace("\"oyez\"", "\"atelier\"")
    }

    #[test]
    fn atelier_s_server_is_ours_under_its_old_name_and_one_not_atelier_s_is_left_alone() {
        let yours = "{\n  \"mcpServers\": {\n    \"figma\": {\n      \"url\": \"https://figma\"\n    }\n  }\n}\n";
        let atelier = atelier_s(&add_json(Some(yours), entry(oyez())).unwrap());
        assert!(has_ours_json(&atelier, renamed::SERVER));
        assert_eq!(json_state(Some(&atelier), &entry(oyez())), Ok(Hooked::Stale), "to connect again");
        let moved = add_json(Some(&atelier), entry(oyez())).unwrap();
        assert_eq!(moved, add_json(Some(yours), entry(oyez())).unwrap(), "renamed, nothing else");
        assert_eq!(json(&remove_json(&atelier).unwrap()), json(yours), "out with ours");
        // Another tool's `atelier`: not ours, never touched, and no reason to connect again.
        let theirs = r#"{"mcpServers": {"atelier": {"command": "npx", "args": ["atelier-mcp"]}}}"#;
        assert!(!has_ours_json(theirs, renamed::SERVER));
        assert_eq!(json_state(Some(theirs), &entry(oyez())), Ok(Hooked::No));
        assert!(add_json(Some(theirs), entry(oyez())).unwrap().contains("atelier-mcp"));
    }

    #[test]
    fn codex_loses_atelier_s_table_exactly_for_oyez_s() {
        let yours = "model = \"gpt-5.5\"\n";
        let later = "\n[mcp_servers.linear]\nurl = \"https://linear\"\n";
        let atelier = format!("{}{later}", atelier_s(&add_toml(Some(yours), oyez()).unwrap()));
        assert!(has_atelier_toml(&atelier) && atelier.contains("[mcp_servers.atelier.tools.run]"), "{atelier}");
        assert_eq!(toml_state(Some(&atelier), oyez()), Ok(Hooked::Stale));
        assert_eq!(remove_toml(&atelier), format!("{yours}{later}"), "byte for byte, yours after it kept");
        let moved = add_toml(Some(&atelier), oyez()).unwrap();
        assert!(!has_atelier_toml(&moved) && !moved.contains("atelier"), "{moved}");
        assert_eq!(toml_state(Some(&moved), oyez()), Ok(Hooked::Yes));
    }

    #[test]
    fn codex_gets_a_table_of_ours_at_the_end_and_loses_exactly_it() {
        let yours = "model = \"gpt-5.5\"\n\n[mcp_servers.figma]\nurl = \"https://figma\"\n";
        assert_eq!(toml_state(Some(yours), oyez()), Ok(Hooked::No));
        let added = add_toml(Some(yours), oyez()).unwrap();
        assert!(added.starts_with(yours), "yours untouched, ours after");
        let ours = &added[yours.len()..];
        assert!(ours.contains("[mcp_servers.oyez]\n"), "{ours}");
        assert!(ours.contains(&format!("command = \"{OYEZ}\"\n")), "{ours}");
        assert!(ours.contains("args = [\"mcp\"]\n"));
        assert!(
            ours.contains("env_vars = [\"TASK_ID\", \"OYEZ_VAULT\", \"OYEZ_PANE\", \"OYEZ_SOCKET\"]\n"),
            "the pane's task, vault, pane and app reach it"
        );
        assert!(ours.contains("default_tools_approval_mode = \"approve\"\n"), "trusted (David)");
        for asks in ASKS {
            let table = format!("[mcp_servers.oyez.tools.{asks}]\napproval_mode = \"prompt\"\n");
            assert!(ours.contains(&table), "{asks} asks, as a command of its own would: {ours}");
        }
        assert_eq!(toml_state(Some(&added), oyez()), Ok(Hooked::Yes));
        assert_eq!(add_toml(Some(&added), oyez()).unwrap(), added, "twice is once");
        assert_eq!(remove_toml(&added), yours, "byte for byte");
        // Something of yours added after ours stays.
        let later = format!("{added}\n[mcp_servers.linear]\nurl = \"https://linear\"\n");
        assert_eq!(remove_toml(&later), format!("{yours}\n[mcp_servers.linear]\nurl = \"https://linear\"\n"));
        assert_eq!(add_toml(None, oyez()).map(|text| remove_toml(&text)), Ok(String::new()));
        assert!(add_toml(Some("model = \"x\""), oyez()).unwrap().starts_with("model = \"x\"\n\n"), "a last line ended");
    }

    #[test]
    fn a_codex_table_for_another_oyez_is_replaced_and_one_not_ours_is_left_alone() {
        let moved = add_toml(Some("model = \"x\"\n"), Path::new("/old/oyez")).unwrap();
        assert_eq!(toml_state(Some(&moved), oyez()), Ok(Hooked::Stale));
        let again = add_toml(Some(&moved), oyez()).unwrap();
        assert_eq!(again, add_toml(Some("model = \"x\"\n"), oyez()).unwrap(), "replaced, not added beside");
        let theirs = "[mcp_servers.oyez]\ncommand = \"npx\"\n";
        assert_eq!(toml_state(Some(theirs), oyez()), Err(NOT_OURS.to_string()));
        assert_eq!(add_toml(Some(theirs), oyez()), Err(NOT_OURS.to_string()));
        assert_eq!(remove_toml(theirs), theirs);
        // A path with a quote or a backslash is still one TOML string.
        let odd = add_toml(None, Path::new("/Apps/A \"b\" \\c/oyez")).unwrap();
        assert!(odd.contains(r#"command = "/Apps/A \"b\" \\c/oyez""#), "{odd}");
    }
}
