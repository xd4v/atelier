//! Secrets taken out of a command line before it is written anywhere (decisions.md §8,
//! `docs/plans/command-log.md`): credentials in URLs, tokens by their known shapes, values
//! assigned to secret names, secret flags and headers. What is taken out reads `***`.

/// What stands for what was taken out.
pub const HIDDEN: &str = "***";

/// `command` with its secrets taken out.
pub fn redact(command: &str) -> String {
    let command = url_credentials(command);
    let command = headers(&command);
    let command = flags_and_assignments(&command);
    tokens(&command)
}

/// `scheme://user:password@host` keeps its user and loses its password.
fn url_credentials(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        // The authority runs to the first `/`, `?`, `#`, space or quote; its last `@` ends the
        // credentials (an `@` in a password is written `%40`).
        let authority = after.find(['/', '?', '#', ' ', '\t', '\'', '"']).unwrap_or(after.len());
        match after[..authority].rfind('@').and_then(|at| after[..at].find(':').map(|colon| (colon, at))) {
            Some((colon, at)) => {
                out.push_str(&after[..=colon]);
                out.push_str(HIDDEN);
                rest = &after[at..];
            }
            None => rest = after,
        }
    }
    out.push_str(rest);
    out
}

/// Whether a header's (or a name's) words say it holds a secret.
fn secret_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["auth", "token", "key", "secret", "cookie"].iter().any(|word| name.contains(word))
}

/// `Name: value` with a secret name loses its value, up to the quote the header is in; an
/// `Authorization`'s scheme (`Bearer`) stays.
fn headers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(colon) = text[at..].find(": ").map(|found| at + found) {
        at = colon + 2;
        let name_start = text[..colon]
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .map_or(0, |before| before + 1);
        let name = &text[name_start..colon];
        // A header is the start of a quoted word: `'Authorization: ...'`.
        let quote = name_start.checked_sub(1).map(|q| bytes[q]).filter(|q| *q == b'\'' || *q == b'"');
        let Some(quote) = quote.filter(|_| !name.is_empty() && secret_header(name)) else { continue };
        let end = text[at..].find(quote as char).map_or(text.len(), |end| at + end);
        let mut value_start = at;
        let first = text[at..end].split(' ').next().unwrap_or_default();
        if ["bearer", "basic", "token", "digest"].contains(&first.to_ascii_lowercase().as_str()) {
            value_start = at + first.len() + 1;
        }
        if value_start < end {
            out.push_str(&text[done..value_start]);
            out.push_str(HIDDEN);
            done = end;
            at = end;
        }
    }
    out.push_str(&text[done..]);
    out
}

/// The words of a command line, as the shell splits them: quotes and backslashes keep spaces in.
fn words(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut words = Vec::new();
    let (mut start, mut quote, mut escaped) = (None, None, false);
    for (i, c) in text.char_indices() {
        match (c, quote) {
            _ if escaped => escaped = false,
            ('\\', _) => escaped = true,
            (c, Some(open)) if c == open => quote = None,
            (_, Some(_)) => {}
            ('\'' | '"', None) => quote = Some(c),
            (c, None) if c.is_whitespace() => {
                if let Some(begun) = start.take() {
                    words.push(begun..i);
                }
                continue;
            }
            _ => {}
        }
        start.get_or_insert(i);
    }
    if let Some(begun) = start {
        words.push(begun..text.len());
    }
    // `;`, `&` and `|` outside quotes end a word too, and are one of their own (`&&`).
    words.into_iter().flat_map(|word| split_operators(text, word)).collect()
}

/// A word split where unquoted shell operators (`;`, `&`, `|`) begin and end.
fn split_operators(text: &str, word: std::ops::Range<usize>) -> Vec<std::ops::Range<usize>> {
    let mut parts = Vec::new();
    let (mut start, mut quote, mut escaped, mut in_operator) = (word.start, None, false, false);
    for (offset, c) in text[word.clone()].char_indices() {
        let at = word.start + offset;
        let operator = quote.is_none() && !escaped && matches!(c, ';' | '&' | '|');
        if operator != in_operator && at > start {
            parts.push(start..at);
            start = at;
        }
        in_operator = operator;
        match (c, quote) {
            _ if escaped => escaped = false,
            ('\\', _) => escaped = true,
            (c, Some(open)) if c == open => quote = None,
            ('\'' | '"', None) => quote = Some(c),
            _ => {}
        }
    }
    parts.push(start..word.end);
    parts
}

/// Flags whose value is a secret: `--token X` or `--token=X`.
const SECRET_FLAGS: [&str; 11] = [
    "--password",
    "--passwd",
    "--pass",
    "--token",
    "--access-token",
    "--auth-token",
    "--api-key",
    "--apikey",
    "--secret",
    "--client-secret",
    "--secret-key",
];

/// Flags whose value is `user:password`: the user stays.
const USER_FLAGS: [&str; 2] = ["-u", "--user"];

/// Words that start a command, after which a word may be an assignment.
const ASSIGNING: [&str; 6] = ["export", "env", "declare", "local", "readonly", "typeset"];

/// Whether an assigned name says it holds a secret: one of its words (split at `_`) does, and it
/// does not name where one is (`KEY_FILE`, `TOKEN_PATH`, `SECRETS_DIR`). `PWD` is the folder.
fn secret_name(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    if ["PWD", "OLDPWD"].contains(&name.as_str()) || ["_FILE", "_PATH", "_DIR"].iter().any(|end| name.ends_with(end)) {
        return false;
    }
    const SECRET: [&str; 14] = [
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "PASS",
        "PWD",
        "KEY",
        "APIKEY",
        "AUTH",
        "CREDENTIAL",
        "CREDENTIALS",
        "PRIVATE",
        "COOKIE",
        "ACCESSTOKEN",
    ];
    name.split('_').any(|word| SECRET.contains(&word))
}

/// The name of an assignment word (`NAME=value`), if it is one.
fn assigned(word: &str) -> Option<&str> {
    let (name, _) = word.split_once('=')?;
    let mut chars = name.chars();
    let first = chars.next()?;
    ((first.is_ascii_alphabetic() || first == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .then_some(name)
}

/// Secret flags' values, and values assigned to secret names where the shell assigns (at the
/// start of a command, or after `export`, `env`, ...).
fn flags_and_assignments(text: &str) -> String {
    let words = words(text);
    // Each range of `text` to hide, and what to keep of it.
    let mut hide: Vec<std::ops::Range<usize>> = Vec::new();
    let mut command_start = true;
    let mut i = 0;
    while i < words.len() {
        let word = &text[words[i].clone()];
        let next = words.get(i + 1).cloned();
        if let Some((flag, value)) = word.split_once('=').filter(|(flag, _)| flag.starts_with("--")) {
            if SECRET_FLAGS.contains(&flag) && !value.is_empty() {
                hide.push(words[i].start + flag.len() + 1..words[i].end);
            }
            if USER_FLAGS.contains(&flag)
                && let Some(colon) = value.find(':')
            {
                hide.push(words[i].start + flag.len() + 2 + colon..words[i].end);
            }
        } else if SECRET_FLAGS.contains(&word)
            && let Some(next) = &next
        {
            hide.push(next.clone());
            i += 1;
        } else if USER_FLAGS.contains(&word)
            && let Some(next) = &next
        {
            if let Some(colon) = text[next.clone()].find(':') {
                hide.push(next.start + colon + 1..next.end);
            }
            i += 1;
        } else if command_start && let Some(name) = assigned(word) {
            if secret_name(name) {
                hide.push(words[i].start + name.len() + 1..words[i].end);
            }
            // Another assignment, or the command, may follow.
            i += 1;
            continue;
        }
        command_start = ASSIGNING.contains(&word) || [";", "&&", "||", "|"].contains(&word) || word.ends_with(';');
        i += 1;
    }
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for range in hide {
        out.push_str(&text[done..range.start]);
        out.push_str(HIDDEN);
        done = range.end;
    }
    out.push_str(&text[done..]);
    out
}

/// Tokens by their known shapes: a prefix, then at least so many token characters. The prefix
/// stays, so the line still reads.
const SHAPES: [(&str, usize); 22] = [
    ("github_pat_", 20),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("ghr_", 20),
    ("glpat-", 16),
    ("sk_live_", 16),
    ("sk_test_", 16),
    ("rk_live_", 16),
    ("rk_test_", 16),
    ("sk-", 20),
    ("xoxb-", 10),
    ("xoxp-", 10),
    ("xoxa-", 10),
    ("xoxr-", 10),
    ("xoxs-", 10),
    ("AKIA", 16),
    ("ASIA", 16),
    ("AIza", 30),
    ("npm_", 30),
    ("hf_", 30),
];

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Tokens by their shapes, and JWTs (`eyJ...` in three dotted parts), wherever they are.
fn tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let at_boundary = text[..i].chars().next_back().is_none_or(|c| !c.is_ascii_alphanumeric());
        if at_boundary {
            let rest = &text[i..];
            // A JWT: three dotted parts of base64url, the first two JSON (`eyJ`).
            if rest.starts_with("eyJ") {
                let len = rest.find(|c: char| !(token_char(c) || c == '.')).unwrap_or(rest.len());
                let jwt = &rest[..len];
                if jwt.split('.').count() == 3 && jwt.split('.').all(|part| !part.is_empty()) && len >= 20 {
                    out.push_str(HIDDEN);
                    i += len;
                    continue;
                }
            }
            let shape = SHAPES.iter().find(|(prefix, least)| {
                rest.strip_prefix(prefix)
                    .is_some_and(|tail| tail.chars().take_while(|c| token_char(*c)).count() >= *least)
            });
            if let Some((prefix, _)) = shape {
                let tail = &rest[prefix.len()..];
                let len = tail.find(|c: char| !token_char(c)).unwrap_or(tail.len());
                out.push_str(prefix);
                out.push_str(HIDDEN);
                i += prefix.len() + len;
                continue;
            }
        }
        let c = text[i..].chars().next().expect("i is on a char boundary");
        out.push(c);
        i += c.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Command lines with secrets, and what they read as once redacted.
    const SECRETS: &[(&str, &str)] = &[
        // URLs with credentials.
        (
            "git clone https://david:hunter2@github.com/org/api.git",
            "git clone https://david:***@github.com/org/api.git",
        ),
        ("psql postgres://app:s3cr%40t@db.local:5432/app", "psql postgres://app:***@db.local:5432/app"),
        (
            "git remote add o https://x-access-token:gh\u{73}_abcdefghijklmnopqrstuvwxyz0123456789@github.com/o/r",
            "git remote add o https://x-access-token:***@github.com/o/r",
        ),
        // Tokens by their shapes.
        (
            "gh auth login --with-token gh\u{70}_aB3dE5fG7hI9jK1lM3nO5pQ7rS9tU1vW3xY5",
            "gh auth login --with-token ghp_***",
        ),
        ("curl -d token=github_\u{70}at_11ABCDEFG0abcdefghijklmnopqrstuvwxyz api", "curl -d token=github_pat_*** api"),
        ("OPENAI_KEY_FILE=x run s\u{6b}-proj-abcdefghijklmnopqrstuvwx1234", "OPENAI_KEY_FILE=x run sk-***"),
        ("echo s\u{6b}-ant-api03-abcdefghijklmnopqrstuvwxyz-0123456789", "echo sk-***"),
        ("stripe charges list --api-key sk_\u{6c}ive_51Habcdefghijklmnopqrstuv", "stripe charges list --api-key ***"),
        (
            "aws configure set aws_access_key_id AKI\u{41}IOSFODNN7EXAMPLE",
            "aws configure set aws_access_key_id AKIA***",
        ),
        (
            "curl 'https://maps.googleapis.com/x?key=AI\u{7a}aSyA1234567890abcdefghijklmnopqrstuv'",
            "curl 'https://maps.googleapis.com/x?key=AIza***'",
        ),
        ("slack-cli post xox\u{62}-123456789012-1234567890123-AbCdEfGhIjKlMnOpQrStUvWx", "slack-cli post xoxb-***"),
        (
            "npm config set //registry.npmjs.org/:_authToken np\u{6d}_abcdefghijklmnopqrstuvwxyz0123456789",
            "npm config set //registry.npmjs.org/:_authToken npm_***",
        ),
        ("glab auth login --token glpa\u{74}-abcdefghij0123456789", "glab auth login --token ***"),
        ("http GET api ey\u{4a}hbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.c2lnbmF0dXJlX2hlcmU", "http GET api ***"),
        // Assignments to secret names.
        ("export GITHUB_TOKEN=abc123def456", "export GITHUB_TOKEN=***"),
        ("export DB_PASSWORD='p a s s'", "export DB_PASSWORD=***"),
        ("API_KEY=\"xyz\" npm run deploy", "API_KEY=*** npm run deploy"),
        ("env AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMI cargo run", "env AWS_SECRET_ACCESS_KEY=*** cargo run"),
        ("SESSION_COOKIE=abc ./bench", "SESSION_COOKIE=*** ./bench"),
        // A value ends where the shell ends it: at `;`, `&`, `|`.
        ("export API_TOKEN=s3cret; exit 3", "export API_TOKEN=***; exit 3"),
        ("cd api&&GH_TOKEN=x gh pr create", "cd api&&GH_TOKEN=*** gh pr create"),
        ("mysql --password=pw|tee out", "mysql --password=***|tee out"),
        // Secret flags.
        ("mysql --password=hunter2 -u root", "mysql --password=*** -u root"),
        ("vault login --token s.abcdef123", "vault login --token ***"),
        ("tool --client-secret \"a b\" --verbose", "tool --client-secret *** --verbose"),
        ("curl -u david:hunter2 https://api.example.com", "curl -u david:*** https://api.example.com"),
        ("curl --user admin:pa55 https://x", "curl --user admin:*** https://x"),
        ("echo '\u{e9}t\u{e9}' --token=\u{65e5}\u{672c}", "echo '\u{e9}t\u{e9}' --token=***"),
        // Secret headers.
        ("curl -H 'Authorization: Bearer abc.def.ghi' https://api", "curl -H 'Authorization: Bearer ***' https://api"),
        ("curl -H \"X-Api-Key: 12345\" https://api", "curl -H \"X-Api-Key: ***\" https://api"),
        (
            "curl --header 'PRIVATE-TOKEN: glpa\u{74}-zzzzzzzzzzzzzzzzzzzz' https://gitlab",
            "curl --header 'PRIVATE-TOKEN: ***' https://gitlab",
        ),
    ];

    /// Command lines that hold no secret, and stay as they are.
    const KEPT: &[&str] = &[
        "cargo test --workspace",
        "git commit -m \"fix the password reset flow\"",
        "export PATH=/usr/local/bin:$PATH",
        "echo $GITHUB_TOKEN",
        "cargo test --test token_parsing",
        "rm -rf ~/desk-backup",
        "git log --format=%H -1",
        "ls ~/.ssh",
        "kubectl get secrets",
        "curl https://example.com/path?page=2",
        "git push origin task/fix-auth",
        "MONKEY=1 ./run",
        "grep -r password_hash src/",
        "git checkout 4f1c2a9b8e7d6c5b4a39281706f5e4d3c2b1a098",
        "echo 'caf\u{e9} \u{fc}ber \u{65e5}\u{672c}' : done",
    ];

    #[test]
    fn secrets_are_taken_out_and_the_line_still_reads() {
        for (command, redacted) in SECRETS {
            assert_eq!(redact(command), *redacted, "{command}");
        }
    }

    #[test]
    fn a_line_without_a_secret_is_left_as_it_is() {
        for command in KEPT {
            assert_eq!(redact(command), *command);
        }
    }

    #[test]
    fn redacting_twice_is_redacting_once() {
        for (command, _) in SECRETS {
            let once = redact(command);
            assert_eq!(redact(&once), once, "{command}");
        }
    }
}
