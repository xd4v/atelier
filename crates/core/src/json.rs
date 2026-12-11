//! JSON, written and read: `oyez --json` output, a space's saved layout, and later the socket
//! protocol. Our own, because it is small and a dependency for it is not (CLAUDE.md, keep
//! dependencies to a bare minimum).

use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    /// A number with a fraction or an exponent; whole values are written with `.0` so they read
    /// back as decimals.
    Float(f64),
    Str(String),
    Array(Vec<Json>),
    /// Keys stay in the order given.
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn object<K: Into<String>>(fields: impl IntoIterator<Item = (K, Json)>) -> Json {
        Json::Object(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    pub fn str(text: impl Into<String>) -> Json {
        Json::Str(text.into())
    }

    /// Text, or `null` when absent.
    pub fn opt_str(text: Option<&str>) -> Json {
        text.map_or(Json::Null, Json::str)
    }

    pub fn strs<'a>(items: impl IntoIterator<Item = &'a str>) -> Json {
        Json::Array(items.into_iter().map(Json::str).collect())
    }
}

/// Text that is not JSON, and where it stops being JSON (a byte offset).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonError {
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not valid JSON at byte {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for JsonError {}

/// How deeply arrays and objects may nest: a bound, so no input can exhaust the stack.
pub const MAX_DEPTH: usize = 64;

impl Json {
    /// Reads one JSON value, with nothing after it but whitespace.
    /// The JSON indented two spaces, as JavaScript's `JSON.stringify(value, null, 2)` writes it
    /// (how Claude Code writes its settings): a file we change reads like one it wrote.
    pub fn pretty(&self) -> String {
        let mut out = String::new();
        self.write_pretty(&mut out, 0);
        out
    }

    fn write_pretty(&self, out: &mut String, depth: usize) {
        let indent = |out: &mut String, depth: usize| out.extend(std::iter::repeat_n("  ", depth));
        match self {
            Json::Array(items) if !items.is_empty() => {
                out.push_str("[\n");
                for (i, item) in items.iter().enumerate() {
                    indent(out, depth + 1);
                    item.write_pretty(out, depth + 1);
                    out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
                }
                indent(out, depth);
                out.push(']');
            }
            Json::Object(fields) if !fields.is_empty() => {
                out.push_str("{\n");
                for (i, (key, value)) in fields.iter().enumerate() {
                    indent(out, depth + 1);
                    out.push_str(&Json::Str(key.clone()).to_string());
                    out.push_str(": ");
                    value.write_pretty(out, depth + 1);
                    out.push_str(if i + 1 < fields.len() { ",\n" } else { "\n" });
                }
                indent(out, depth);
                out.push('}');
            }
            // Empty ones, and everything else, as the compact form writes them.
            other => out.push_str(&other.to_string()),
        }
    }

    pub fn parse(text: &str) -> Result<Json, JsonError> {
        let mut reader = Reader { text, at: 0 };
        let value = reader.value(0)?;
        reader.skip_whitespace();
        if reader.at < text.len() {
            return Err(reader.error("unexpected text after the value"));
        }
        Ok(value)
    }

    /// An object's value for `key`.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// A number, integer or not.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Int(n) => Some(*n as f64),
            Json::Float(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }
}

/// Reads JSON from `text`, `at` a byte offset.
struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl Reader<'_> {
    fn error(&self, message: &str) -> JsonError {
        JsonError { offset: self.at, message: message.to_string() }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn expect(&mut self, byte: u8, what: &str) -> Result<(), JsonError> {
        self.skip_whitespace();
        if self.peek() != Some(byte) {
            return Err(self.error(&format!("expected {what}")));
        }
        self.at += 1;
        Ok(())
    }

    fn value(&mut self, depth: usize) -> Result<Json, JsonError> {
        self.skip_whitespace();
        match self.peek() {
            Some(b'{' | b'[') if depth >= MAX_DEPTH => Err(self.error("nested too deeply")),
            Some(b'{') => self.object(depth + 1),
            Some(b'[') => self.array(depth + 1),
            Some(b'"') => self.string().map(Json::Str),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => {
                for (word, value) in [("true", Json::Bool(true)), ("false", Json::Bool(false)), ("null", Json::Null)] {
                    if self.text[self.at..].starts_with(word) {
                        self.at += word.len();
                        return Ok(value);
                    }
                }
                Err(self.error("expected a value"))
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Json, JsonError> {
        self.at += 1;
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.value(depth)?);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(self.error("expected `,` or `]`")),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json, JsonError> {
        self.at += 1;
        let mut fields = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Json::Object(fields));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(self.error("expected a key"));
            }
            let key = self.string()?;
            self.expect(b':', "`:`")?;
            fields.push((key, self.value(depth)?));
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Json::Object(fields));
                }
                _ => return Err(self.error("expected `,` or `}`")),
            }
        }
    }

    fn number(&mut self) -> Result<Json, JsonError> {
        let start = self.at;
        let digits = |reader: &mut Self| {
            let from = reader.at;
            while matches!(reader.peek(), Some(b'0'..=b'9')) {
                reader.at += 1;
            }
            reader.at > from
        };
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        if self.peek() == Some(b'0') {
            self.at += 1;
            if matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("a number does not start with 0"));
            }
        } else if !digits(self) {
            return Err(self.error("expected digits"));
        }
        let mut decimal = false;
        if self.peek() == Some(b'.') {
            self.at += 1;
            decimal = true;
            if !digits(self) {
                return Err(self.error("expected digits after `.`"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            decimal = true;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !digits(self) {
                return Err(self.error("expected digits in the exponent"));
            }
        }
        let text = &self.text[start..self.at];
        match (decimal, text.parse::<i64>()) {
            (false, Ok(n)) => Ok(Json::Int(n)),
            // Too big for an integer: kept as a decimal rather than refused.
            _ => text
                .parse::<f64>()
                .map(Json::Float)
                .map_err(|_| JsonError { offset: start, message: "a number".into() }),
        }
    }

    fn string(&mut self) -> Result<String, JsonError> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let rest = &self.text[self.at..];
            let Some(c) = rest.chars().next() else { return Err(self.error("a string is never closed")) };
            match c {
                '"' => {
                    self.at += 1;
                    return Ok(out);
                }
                '\\' => out.push(self.escape()?),
                c if (c as u32) < 0x20 => return Err(self.error("a control character inside a string")),
                c => {
                    out.push(c);
                    self.at += c.len_utf8();
                }
            }
        }
    }

    /// One escape, `at` its backslash; errors point at the backslash.
    fn escape(&mut self) -> Result<char, JsonError> {
        let start = self.at;
        let fail = |message: &str| JsonError { offset: start, message: message.to_string() };
        let bytes = self.text.as_bytes();
        let unit = |at: usize| -> Option<u32> {
            let hex = self.text.get(at..at + 4)?;
            u32::from_str_radix(hex, 16).ok().filter(|_| hex.bytes().all(|b| b.is_ascii_hexdigit()))
        };
        let simple = match bytes.get(start + 1) {
            Some(b'"') => Some('"'),
            Some(b'\\') => Some('\\'),
            Some(b'/') => Some('/'),
            Some(b'b') => Some('\u{8}'),
            Some(b'f') => Some('\u{c}'),
            Some(b'n') => Some('\n'),
            Some(b'r') => Some('\r'),
            Some(b't') => Some('\t'),
            Some(b'u') => None,
            _ => return Err(fail("an unknown escape")),
        };
        if let Some(c) = simple {
            self.at += 2;
            return Ok(c);
        }
        let high = unit(start + 2).ok_or_else(|| fail("`\\u` takes four hex digits"))?;
        if !(0xD800..0xDC00).contains(&high) {
            self.at += 6;
            return char::from_u32(high).ok_or_else(|| fail("a lone surrogate"));
        }
        // A character beyond the first plane, written as two UTF-16 units.
        let low = (bytes.get(start + 6) == Some(&b'\\') && bytes.get(start + 7) == Some(&b'u'))
            .then(|| unit(start + 8))
            .flatten()
            .filter(|low| (0xDC00..0xE000).contains(low))
            .ok_or_else(|| fail("a lone surrogate"))?;
        self.at += 12;
        char::from_u32(0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00)).ok_or_else(|| fail("a lone surrogate"))
    }
}

impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Json::Null => f.write_str("null"),
            Json::Bool(b) => write!(f, "{b}"),
            Json::Int(n) => write!(f, "{n}"),
            Json::Float(n) if !n.is_finite() => f.write_str("null"),
            Json::Float(n) if n.fract() == 0.0 => write!(f, "{n:.1}"),
            Json::Float(n) => write!(f, "{n}"),
            Json::Str(s) => write_str(f, s),
            Json::Array(items) => {
                f.write_str("[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, "{item}")?;
                }
                f.write_str("]")
            }
            Json::Object(fields) => {
                f.write_str("{")?;
                for (i, (key, value)) in fields.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write_str(f, key)?;
                    write!(f, ":{value}")?;
                }
                f.write_str("}")
            }
        }
    }
}

fn write_str(f: &mut fmt::Formatter<'_>, s: &str) -> fmt::Result {
    f.write_str("\"")?;
    for c in s.chars() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            '\u{8}' => f.write_str("\\b")?,
            '\u{c}' => f.write_str("\\f")?,
            c if (c as u32) < 0x20 => write!(f, "\\u{:04x}", c as u32)?,
            c => write!(f, "{c}")?,
        }
    }
    f.write_str("\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_indented_json_as_javascript_does() {
        let text = "{\"a\":1,\"b\":[true,null,\"x\"],\"c\":{},\"d\":[],\"e\":{\"f\":\"caf\u{e9} \\b\\f\\u0001\"}}";
        let pretty = Json::parse(text).unwrap().pretty();
        assert_eq!(
            pretty,
            "{\n  \"a\": 1,\n  \"b\": [\n    true,\n    null,\n    \"x\"\n  ],\n  \"c\": {},\n  \"d\": [],\n  \"e\": {\n    \"f\": \"caf\u{e9} \\b\\f\\u0001\"\n  }\n}"
        );
        assert_eq!(Json::parse(&pretty).unwrap(), Json::parse(text).unwrap(), "reads back the same");
    }

    #[test]
    fn writes_compact_json_with_keys_in_order() {
        let json = Json::object([
            ("name", Json::str("core")),
            ("count", Json::Int(-3)),
            ("open", Json::Bool(true)),
            ("none", Json::Null),
            ("tags", Json::strs(["a", "b"])),
            ("empty", Json::object(Vec::<(String, Json)>::new())),
        ]);
        assert_eq!(
            json.to_string(),
            r#"{"name":"core","count":-3,"open":true,"none":null,"tags":["a","b"],"empty":{}}"#
        );
    }

    #[test]
    fn whole_decimals_keep_their_point() {
        let json = Json::Array(vec![Json::Float(0.25), Json::Float(1.0), Json::Float(f64::NAN)]);
        assert_eq!(json.to_string(), "[0.25,1.0,null]");
    }

    #[test]
    fn what_is_written_reads_back() {
        let json = Json::object([
            ("name", Json::str("say \"hi\"\n\u{1}\u{1D11E}")),
            ("count", Json::Int(-3)),
            ("ratio", Json::Float(0.3)),
            ("whole", Json::Float(2.0)),
            ("open", Json::Bool(false)),
            ("none", Json::Null),
            ("list", Json::Array(vec![Json::Int(1), Json::object([("deep", Json::strs(["x"]))])])),
        ]);
        assert_eq!(Json::parse(&json.to_string()), Ok(json));
    }

    #[test]
    fn reads_whitespace_escapes_and_numbers() {
        let json = Json::parse(" { \"a\" : [ 1 , -2.5e1 , 1E2, 0 ] , \"b\": \"\\u00e9\\ud834\\udd1e\\/\" } ").unwrap();
        assert_eq!(
            json.get("a").unwrap().as_array().unwrap(),
            &[Json::Int(1), Json::Float(-25.0), Json::Float(100.0), Json::Int(0)]
        );
        assert_eq!(json.get("b").and_then(Json::as_str), Some("\u{e9}\u{1D11E}/"));
        assert_eq!(json.get("a").unwrap().as_array().unwrap()[1].as_f64(), Some(-25.0));
        assert_eq!(Json::Int(3).as_f64(), Some(3.0));
        assert_eq!(json.get("missing"), None);
    }

    #[test]
    fn says_where_text_stops_being_json() {
        let offset = |text: &str| Json::parse(text).unwrap_err().offset;
        assert_eq!(offset("[1, 2] x"), 7);
        assert_eq!(offset("\"open"), 5);
        assert_eq!(offset("{\"a\" 1}"), 5);
        assert_eq!(offset("[01]"), 2);
        assert_eq!(offset("\"\\ud834\""), 1);
        assert_eq!(offset("\"\\q\""), 1);
        assert_eq!(offset(""), 0);
        let deep = "[".repeat(MAX_DEPTH + 1) + &"]".repeat(MAX_DEPTH + 1);
        assert_eq!(offset(&deep), MAX_DEPTH);
        let fine = "[".repeat(MAX_DEPTH) + &"]".repeat(MAX_DEPTH);
        assert!(Json::parse(&fine).is_ok());
    }

    #[test]
    fn escapes_what_json_requires() {
        let json = Json::str("say \"hi\"\\ \n\t\r \u{1} é");
        assert_eq!(json.to_string(), r#""say \"hi\"\\ \n\t\r \u0001 é""#);
    }
}
