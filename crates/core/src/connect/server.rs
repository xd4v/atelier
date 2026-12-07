//! Atelier's MCP server in an agent's own config (docs/plans/registering-mcp.md): an `atelier`
//! entry running `atl mcp`, added once, recognised as ours by what it runs, and taken out again
//! leaving everything else as it was. A server named `atelier` that is not ours is never touched.

use std::path::Path;

use super::Hooked;
use crate::json::Json;

/// The name the server goes by in every agent.
pub const NAME: &str = "atelier";

/// What a pane's agent passes to the server, which Codex filters out unless told: the pane's task,
/// the vault it is in, the pane itself and the app it is in (the live tools).
pub const PASSED: [&str; 4] = ["TASK_ID", "ATELIER_VAULT", "ATELIER_PANE", "ATELIER_SOCKET"];

/// Atelier's tools an agent may use without asking you (David: they change task files, which git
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

/// Atelier's tools an agent asks you for first, as for a shell command of its own: they run
/// commands, open and close panes, start a space (its agents resume).
pub const ASKS: [&str; 4] = ["run", "open_pane", "close_pane", "open_space"];

/// Said when an `atelier` server is not ours.
pub const NOT_OURS: &str = "a server named `atelier` that is not Atelier's is there: Atelier left it as it is";

/// The entry as an agent's JSON config holds it (pi's `mcp.json`, Claude's `.claude.json`).
pub fn entry(atl: &Path) -> Json {
    Json::object([("command", Json::str(atl.to_string_lossy())), ("args", Json::strs(["mcp"]))])
}

/// pi's entry: its tools declared to its model like built-in ones (pi's `direct` exposure), for a
/// small set used all the time, rather than only reachable from `codemode` scripts.
pub fn pi_entry(atl: &Path) -> Json {
    let Json::Object(mut fields) = entry(atl) else { unreachable!("an object") };
    fields.push(("exposure".into(), Json::str("direct")));
    Json::Object(fields)
}

/// Whether a server entry is ours: Atelier's `atl`, wherever it is, serving MCP.
fn ours(server: &Json) -> bool {
    let command = server.get("command").and_then(Json::as_str).unwrap_or_default();
    (command == "atl" || command.ends_with("/atl")) && server.get("args") == Some(&Json::strs(["mcp"]))
}

/// A JSON config with the `atelier` server as `entry` says it, added once (ours for another `atl`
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
    match servers.iter_mut().find(|(name, _)| name == NAME) {
        Some((_, server)) => *server = entry,
        None => servers.push((NAME.into(), entry)),
    }
    Ok(super::written(fields))
}

/// Whether a JSON config's `atelier` server is not ours.
fn names_another_json(fields: &[(String, Json)]) -> bool {
    let servers = fields.iter().find(|(key, _)| key == "mcpServers").map(|(_, servers)| servers);
    servers.and_then(|servers| servers.get(NAME)).is_some_and(|server| !ours(server))
}

/// A JSON config without our `atelier` server, and without the `mcpServers` it was alone in.
pub fn remove_json(text: &str) -> Result<String, String> {
    let mut fields = super::fields(Some(text))?;
    if let Some(at) = fields.iter().position(|(key, _)| key == "mcpServers")
        && let Json::Object(servers) = &mut fields[at].1
        && let Some(ours_at) = servers.iter().position(|(name, server)| name == NAME && ours(server))
    {
        servers.remove(ours_at);
        if servers.is_empty() {
            fields.remove(at);
        }
    }
    Ok(super::written(fields))
}

/// Whether a JSON config has our server exactly as `entry` says it; refused if an `atelier` is not
/// ours.
pub fn json_state(text: Option<&str>, entry: &Json) -> Result<Hooked, String> {
    let fields = super::fields(text)?;
    let server = fields.iter().find(|(key, _)| key == "mcpServers").and_then(|(_, servers)| servers.get(NAME));
    Ok(match server {
        None => Hooked::No,
        Some(server) if !ours(server) => return Err(NOT_OURS.into()),
        Some(server) if server == entry => Hooked::Yes,
        Some(_) => Hooked::Stale,
    })
}

/// The first line of Atelier's table in Codex's `config.toml`: how it is found again.
const MARK: &str =
    "# Atelier's MCP server, for this agent's tools (Settings \u{203a} Agents): disconnecting takes it out.";

/// Atelier's table for Codex: the pane's task and vault passed to it (Codex filters what it
/// passes), and its tools trusted (David: they only change task files, which git keeps).
fn table(atl: &Path) -> String {
    let passed: Vec<String> = PASSED.iter().map(|name| toml_str(name)).collect();
    let mut table = format!(
        "{MARK}\n[mcp_servers.{NAME}]\ncommand = {}\nargs = [\"mcp\"]\nenv_vars = [{}]\ndefault_tools_approval_mode = \"approve\"\n",
        toml_str(&atl.to_string_lossy()),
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

/// Where Atelier's table is in a `config.toml`: from its mark to the first blank line or next
/// table, with the blank line Atelier put before it.
fn table_span(text: &str) -> Option<std::ops::Range<usize>> {
    let mut at = 0;
    // Where its mark is, and whether its header line has gone by.
    let mut start = None;
    let mut past_header = false;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        match start {
            None if content == MARK => start = Some(at),
            None => {}
            Some(_) if !past_header => past_header = true,
            // Its own tables (`.tools.run`) are part of it; any other ends it.
            Some(begun)
                if content.trim().is_empty()
                    || (content.starts_with('[') && !content.starts_with("[mcp_servers.atelier.tools.")) =>
            {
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

/// Whether a `config.toml` names an `atelier` server outside Atelier's table.
fn names_another(text: &str) -> bool {
    text.lines().map(str::trim).any(|line| {
        line.starts_with("[mcp_servers.atelier]")
            || line.starts_with("[mcp_servers.atelier.")
            || line.starts_with("[mcp_servers.\"atelier\"]")
            || line.starts_with("mcp_servers.atelier")
    })
}

/// Codex's `config.toml` with Atelier's own `[mcp_servers.atelier]` table, added once at its end.
pub fn add_toml(text: Option<&str>, atl: &Path) -> Result<String, String> {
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
    out.push_str(&table(atl));
    Ok(out)
}

/// Codex's `config.toml` without Atelier's table.
pub fn remove_toml(text: &str) -> String {
    match table_span(text) {
        Some(span) => format!("{}{}", &text[..span.start], &text[span.end..]),
        None => text.to_string(),
    }
}

/// Whether Codex's `config.toml` has Atelier's table for this `atl`.
pub fn toml_state(text: Option<&str>, atl: &Path) -> Result<Hooked, String> {
    let text = text.unwrap_or_default();
    if names_another(&remove_toml(text)) {
        return Err(NOT_OURS.into());
    }
    Ok(match table_span(text) {
        None => Hooked::No,
        Some(span) if text[span.clone()].trim_start_matches('\n') == table(atl) => Hooked::Yes,
        Some(_) => Hooked::Stale,
    })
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
    fn a_json_config_gets_the_server_once_and_loses_only_it() {
        let yours = "{\n  \"mcpServers\": {\n    \"figma\": {\n      \"url\": \"https://figma\"\n    }\n  },\n  \"theme\": \"dark\"\n}\n";
        assert_eq!(json_state(Some(yours), &entry(atl())), Ok(Hooked::No));
        let added = add_json(Some(yours), entry(atl())).unwrap();
        let servers = json(&added).get("mcpServers").cloned().unwrap();
        assert!(servers.get("figma").is_some(), "yours kept");
        assert_eq!(servers.get("atelier"), Some(&entry(atl())));
        assert_eq!(entry(atl()).get("command").and_then(Json::as_str), Some(ATL));
        assert_eq!(entry(atl()).get("args"), Some(&Json::strs(["mcp"])));
        assert_eq!(json_state(Some(&added), &entry(atl())), Ok(Hooked::Yes));
        assert_eq!(add_json(Some(&added), entry(atl())).unwrap(), added, "twice is once");
        assert_eq!(json(&remove_json(&added).unwrap()), json(yours), "out again, only ours");
        // None at all: made, and gone again with the object it was alone in.
        let alone = add_json(None, entry(atl())).unwrap();
        assert_eq!(json_state(Some(&alone), &entry(atl())), Ok(Hooked::Yes));
        assert_eq!(remove_json(&alone).unwrap(), "{}\n");
    }

    #[test]
    fn a_json_server_for_another_atl_is_replaced_and_one_not_ours_is_left_alone() {
        // Ours, but not as it is written now (an older Atelier's): to connect again.
        let older = add_json(None, entry(atl())).unwrap();
        assert_eq!(json_state(Some(&older), &pi_entry(atl())), Ok(Hooked::Stale));
        let moved = add_json(None, entry(Path::new("/old/atl"))).unwrap();
        assert_eq!(json_state(Some(&moved), &entry(atl())), Ok(Hooked::Stale));
        assert_eq!(json_state(Some(&add_json(Some(&moved), entry(atl())).unwrap()), &entry(atl())), Ok(Hooked::Yes));
        let theirs = r#"{"mcpServers": {"atelier": {"command": "npx", "args": ["atelier-mcp"]}}}"#;
        assert_eq!(json_state(Some(theirs), &entry(atl())), Err(NOT_OURS.to_string()));
        assert_eq!(add_json(Some(theirs), entry(atl())), Err(NOT_OURS.to_string()));
        assert_eq!(json(&remove_json(theirs).unwrap()), json(theirs), "never ours to take out");
        assert!(add_json(Some("[1]"), entry(atl())).is_err(), "not an object");
    }

    #[test]
    fn codex_gets_a_table_of_ours_at_the_end_and_loses_exactly_it() {
        let yours = "model = \"gpt-5.5\"\n\n[mcp_servers.figma]\nurl = \"https://figma\"\n";
        assert_eq!(toml_state(Some(yours), atl()), Ok(Hooked::No));
        let added = add_toml(Some(yours), atl()).unwrap();
        assert!(added.starts_with(yours), "yours untouched, ours after");
        let ours = &added[yours.len()..];
        assert!(ours.contains("[mcp_servers.atelier]\n"), "{ours}");
        assert!(ours.contains(&format!("command = \"{ATL}\"\n")), "{ours}");
        assert!(ours.contains("args = [\"mcp\"]\n"));
        assert!(
            ours.contains("env_vars = [\"TASK_ID\", \"ATELIER_VAULT\", \"ATELIER_PANE\", \"ATELIER_SOCKET\"]\n"),
            "the pane's task, vault, pane and app reach it"
        );
        assert!(ours.contains("default_tools_approval_mode = \"approve\"\n"), "trusted (David)");
        for asks in ASKS {
            let table = format!("[mcp_servers.atelier.tools.{asks}]\napproval_mode = \"prompt\"\n");
            assert!(ours.contains(&table), "{asks} asks, as a command of its own would: {ours}");
        }
        assert_eq!(toml_state(Some(&added), atl()), Ok(Hooked::Yes));
        assert_eq!(add_toml(Some(&added), atl()).unwrap(), added, "twice is once");
        assert_eq!(remove_toml(&added), yours, "byte for byte");
        // Something of yours added after ours stays.
        let later = format!("{added}\n[mcp_servers.linear]\nurl = \"https://linear\"\n");
        assert_eq!(remove_toml(&later), format!("{yours}\n[mcp_servers.linear]\nurl = \"https://linear\"\n"));
        assert_eq!(add_toml(None, atl()).map(|text| remove_toml(&text)), Ok(String::new()));
        assert!(add_toml(Some("model = \"x\""), atl()).unwrap().starts_with("model = \"x\"\n\n"), "a last line ended");
    }

    #[test]
    fn a_codex_table_for_another_atl_is_replaced_and_one_not_ours_is_left_alone() {
        let moved = add_toml(Some("model = \"x\"\n"), Path::new("/old/atl")).unwrap();
        assert_eq!(toml_state(Some(&moved), atl()), Ok(Hooked::Stale));
        let again = add_toml(Some(&moved), atl()).unwrap();
        assert_eq!(again, add_toml(Some("model = \"x\"\n"), atl()).unwrap(), "replaced, not added beside");
        let theirs = "[mcp_servers.atelier]\ncommand = \"npx\"\n";
        assert_eq!(toml_state(Some(theirs), atl()), Err(NOT_OURS.to_string()));
        assert_eq!(add_toml(Some(theirs), atl()), Err(NOT_OURS.to_string()));
        assert_eq!(remove_toml(theirs), theirs);
        // A path with a quote or a backslash is still one TOML string.
        let odd = add_toml(None, Path::new("/Apps/A \"b\" \\c/atl")).unwrap();
        assert!(odd.contains(r#"command = "/Apps/A \"b\" \\c/atl""#), "{odd}");
    }
}
