//! A new task's text (decisions.md §3): the vault's `template.md` when it has one, else the
//! default, its `{title}` and `{spec}` filled in. Yours to refine; what it asks of an agent (its
//! comments) is all an agent is told.

use std::path::Path;

/// Where a vault keeps its template: beside `boards/`, shared with the vault.
pub const FILE: &str = "template.md";

/// The template when a vault has none: the spec, then the agent's summary of the work (and, asked
/// of it, the task moved as its work goes), then what it asks you.
pub const DEFAULT: &str = "# {title}\n\n## Spec\n{spec}\n\n## Implementation\n<!-- the agent moves the task as its work goes, without asking: to ongoing when it starts the work, to review with its summary of the work here (rewritten each time), to done when the person says it is merged, or straight to done with its summary when there is nothing to merge -->\n\n## Open questions\n";

/// The body of a new task from `template`: `{title}` and `{spec}` as given. One without
/// `{title}` gets the title as its heading first; one without `{spec}`, the spec under it.
pub fn body(template: &str, title: &str, spec: &str) -> String {
    let spec = spec.trim_end();
    let mut text = match template.contains("{title}") {
        true => template.to_string(),
        false if template.trim().is_empty() => "# {title}\n".to_string(),
        false => format!("# {{title}}\n\n{}", template.trim_start()),
    };
    // No place for the spec: a paragraph under the title, when there is one.
    if !text.contains("{spec}") && !spec.is_empty() {
        let (first, rest) = text.split_once('\n').unwrap_or((&text, ""));
        let rest = rest.trim_start_matches('\n');
        text = match rest.is_empty() {
            true => format!("{first}\n\n{{spec}}\n"),
            false => format!("{first}\n\n{{spec}}\n\n{rest}"),
        };
    }
    let text = text.replace("{title}", title);
    match spec.is_empty() {
        // An empty spec takes its line with it, so a section keeps one blank line.
        true => text.replace("{spec}\n", "").replace("{spec}", ""),
        false => text.replace("{spec}", spec),
    }
}

/// The heading of the section a template's spec goes under (`Spec`), if it goes under one: the
/// nearest `##` above its `{spec}`, never the title.
pub fn spec_heading(template: &str) -> Option<String> {
    let above = template.split("{spec}").next().filter(|_| template.contains("{spec}"))?;
    let heading = above.lines().rev().find(|line| line.trim_start().starts_with('#'))?.trim();
    let level = heading.bytes().take_while(|byte| *byte == b'#').count();
    (level >= 2).then(|| heading[level..].trim().to_string()).filter(|text| !text.is_empty())
}

/// The vault's template, if it has one.
pub fn load(root: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(root.join(FILE)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_the_spec_then_the_agent_s_summary_then_its_questions() {
        assert_eq!(
            body(DEFAULT, "Undo moves", "Moves undo.\n\n"),
            "# Undo moves\n\n## Spec\nMoves undo.\n\n## Implementation\n<!-- the agent moves the task as its work goes, without asking: to ongoing when it starts the work, to review with its summary of the work here (rewritten each time), to done when the person says it is merged, or straight to done with its summary when there is nothing to merge -->\n\n## Open questions\n"
        );
        assert!(body(DEFAULT, "Undo moves", "").contains("## Spec\n\n## Implementation"), "no spec, the section stays");
        // The agent moves the task as its work goes (David, 9 December 2026): on to ongoing when
        // the work starts, done when you say it is merged; straight to done when there is nothing to
        // merge (David, 9 December 2026: work done needs no review of a merge).
        assert!(DEFAULT.contains("to ongoing when") && DEFAULT.contains("merged"), "{DEFAULT}");
        assert_eq!(spec_heading(DEFAULT).as_deref(), Some("Spec"));
    }

    #[test]
    fn a_template_of_your_own_says_where_the_title_and_the_spec_go() {
        let yours = "# {title}\n\n## Context\n{spec}\n\n## Summary\n<!-- write this before moving it to review -->\n";
        assert_eq!(
            body(yours, "Undo", "Moves undo."),
            "# Undo\n\n## Context\nMoves undo.\n\n## Summary\n<!-- write this before moving it to review -->\n"
        );
        assert_eq!(spec_heading(yours).as_deref(), Some("Context"));
        assert_eq!(spec_heading("# {title}\n\n{spec}\n"), None, "under no section");
    }

    #[test]
    fn a_template_without_its_places_still_makes_a_task() {
        assert_eq!(body("## Notes\n", "Undo", "Moves undo."), "# Undo\n\nMoves undo.\n\n## Notes\n");
        assert_eq!(body("## Notes\n", "Undo", ""), "# Undo\n\n## Notes\n");
        assert_eq!(
            body("# {title}\n\n## Notes\n", "Undo", "x"),
            "# Undo\n\nx\n\n## Notes\n",
            "the spec under the title"
        );
        assert_eq!(body("", "Undo", ""), "# Undo\n");
    }
}
