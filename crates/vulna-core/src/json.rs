//! A JSON tree that writes back exactly what it read, apart from whitespace:
//! numbers keep their text (`1.0`, `12345678901234567890123`), and objects keep
//! their key order and duplicate keys. Used by the Mutate module, which must
//! not change anything it did not mean to.

use std::{borrow::Cow, fmt::Write as _};

/// Nesting deeper than this is refused rather than risking the stack.
pub const MAX_DEPTH: usize = 128;
/// [`ParseError::reason`] for a document nested deeper than [`MAX_DEPTH`].
pub const TOO_DEEP: &str = "nested too deeply";

/// Strings and numbers borrow from the input where they can, so a large
/// document costs little more than its tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Json<'a> {
    Null,
    Bool(bool),
    /// The number as written in the source.
    Number(Cow<'a, str>),
    String(Cow<'a, str>),
    Array(Vec<Json<'a>>),
    /// Members in source order; duplicates are kept.
    Object(Vec<(Cow<'a, str>, Json<'a>)>),
    /// An object member that was removed; skipped when writing.
    Removed,
}

impl<'a> Json<'a> {
    pub fn parse(input: &'a [u8]) -> Result<Self, ParseError> {
        let mut parser = Parser { input, at: 0 };
        parser.skip_whitespace();
        let value = parser.value(0)?;
        parser.skip_whitespace();
        if parser.at != input.len() {
            return Err(parser.error("trailing characters"));
        }
        Ok(value)
    }

    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    /// Compact JSON. Removed members are left out.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, None, 0);
        out
    }

    /// JSON indented by two spaces.
    #[must_use]
    pub fn to_json_pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, Some(2), 0);
        out
    }

    fn write(&self, out: &mut String, indent: Option<usize>, level: usize) {
        let newline = |out: &mut String, level: usize| {
            if let Some(width) = indent {
                out.push('\n');
                out.extend(std::iter::repeat_n(' ', width * level));
            }
        };
        match self {
            Self::Null | Self::Removed => out.push_str("null"),
            Self::Bool(b) => {
                let _ = write!(out, "{b}");
            }
            Self::Number(n) => out.push_str(n),
            Self::String(s) => write_string(out, s),
            Self::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    newline(out, level + 1);
                    item.write(out, indent, level + 1);
                }
                if !items.is_empty() {
                    newline(out, level);
                }
                out.push(']');
            }
            Self::Object(members) => {
                out.push('{');
                let mut first = true;
                for (key, value) in members {
                    if matches!(value, Self::Removed) {
                        continue;
                    }
                    if !first {
                        out.push(',');
                    }
                    first = false;
                    newline(out, level + 1);
                    write_string(out, key);
                    out.push(':');
                    if indent.is_some() {
                        out.push(' ');
                    }
                    value.write(out, indent, level + 1);
                }
                if !first {
                    newline(out, level);
                }
                out.push('}');
            }
        }
    }
}

fn write_string(out: &mut String, s: &str) {
    // serde_json escapes exactly what JSON requires.
    out.push_str(&serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_owned()));
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{reason} at byte {at}")]
pub struct ParseError {
    pub reason: &'static str,
    pub at: usize,
}

struct Parser<'a> {
    input: &'a [u8],
    at: usize,
}

impl<'a> Parser<'a> {
    fn error(&self, reason: &'static str) -> ParseError {
        ParseError {
            reason,
            at: self.at,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.at).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn literal(&mut self, word: &'static [u8], value: Json<'a>) -> Result<Json<'a>, ParseError> {
        if self.input[self.at..].starts_with(word) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.error("invalid literal"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json<'a>, ParseError> {
        if depth > MAX_DEPTH {
            return Err(self.error(TOO_DEEP));
        }
        match self.peek() {
            Some(b'n') => self.literal(b"null", Json::Null),
            Some(b't') => self.literal(b"true", Json::Bool(true)),
            Some(b'f') => self.literal(b"false", Json::Bool(false)),
            Some(b'"') => self.string().map(Json::String),
            Some(b'[') => self.array(depth),
            Some(b'{') => self.object(depth),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.error("unexpected character")),
            None => Err(self.error("unexpected end")),
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        self.at - start
    }

    fn number(&mut self) -> Result<Json<'a>, ParseError> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return Err(self.error("invalid number")),
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if self.digits() == 0 {
                return Err(self.error("invalid number"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                return Err(self.error("invalid number"));
            }
        }
        // Only ASCII digits and signs were consumed.
        let text = std::str::from_utf8(&self.input[start..self.at])
            .map_err(|_| self.error("invalid number"))?;
        Ok(Json::Number(Cow::Borrowed(text)))
    }

    fn string(&mut self) -> Result<Cow<'a, str>, ParseError> {
        let start = self.at;
        self.at += 1;
        loop {
            match self.peek() {
                None => return Err(self.error("unterminated string")),
                Some(b'"') => break,
                Some(b'\\') => self.at += 2,
                Some(_) => self.at += 1,
            }
        }
        self.at += 1;
        let raw = self
            .input
            .get(start..self.at)
            .ok_or_else(|| self.error("unterminated string"))?;
        let invalid = ParseError {
            reason: "invalid string",
            at: start,
        };
        let inner = &raw[1..raw.len() - 1];
        if !inner.iter().any(|&b| b == b'\\' || b < 0x20) {
            return std::str::from_utf8(inner)
                .map(Cow::Borrowed)
                .map_err(|_| invalid);
        }
        // serde_json handles escapes, surrogate pairs, control characters and
        // UTF-8 validation the way the spec wants.
        serde_json::from_slice::<String>(raw)
            .map(Cow::Owned)
            .map_err(|_| invalid)
    }

    fn array(&mut self, depth: usize) -> Result<Json<'a>, ParseError> {
        self.at += 1;
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Json::Array(items));
        }
        loop {
            self.skip_whitespace();
            items.push(self.value(depth + 1)?);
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

    fn object(&mut self, depth: usize) -> Result<Json<'a>, ParseError> {
        self.at += 1;
        let mut members = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Json::Object(members));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(self.error("expected a key"));
            }
            let key = self.string()?;
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return Err(self.error("expected `:`"));
            }
            self.at += 1;
            self.skip_whitespace();
            members.push((key, self.value(depth + 1)?));
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Json::Object(members));
                }
                _ => return Err(self.error("expected `,` or `}`")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn writes_back_what_it_read() {
        for text in [
            r#"{"z":1,"a":12345678901234567890123,"m":1.0,"e":-2.5E+10,"d":{"k":1,"k":2}}"#,
            r#"[null,true,false,"esc \" \\ \n \u00e9 😀",[],{}]"#,
            "0",
            r#""""#,
        ] {
            let parsed = Json::parse(text.as_bytes()).unwrap();
            let written = parsed.to_json();
            let reparsed: serde_json::Value = serde_json::from_str(&written).unwrap();
            let original: serde_json::Value = serde_json::from_str(text).unwrap();
            assert_eq!(reparsed, original, "{text}");
        }
        assert_eq!(
            Json::parse(br#" { "a" : [ 1.50 , 2e3 ] } "#)
                .unwrap()
                .to_json(),
            r#"{"a":[1.50,2e3]}"#
        );
    }

    #[test]
    fn pretty_output_is_indented() {
        let doc = Json::parse(br#"{"a":[1,{}],"b":{}}"#).unwrap();
        assert_eq!(
            doc.to_json_pretty(),
            "{\n  \"a\": [\n    1,\n    {}\n  ],\n  \"b\": {}\n}"
        );
    }

    #[test]
    fn removed_members_are_left_out() {
        let doc = Json::Object(vec![
            ("a".into(), Json::Removed),
            ("b".into(), Json::Null),
            ("c".into(), Json::Removed),
        ]);
        assert!(matches!(
            Json::parse(br#"{"plain":"x","esc":"\n"}"#).unwrap(),
            Json::Object(m) if matches!(m[0].1, Json::String(Cow::Borrowed("x")))
                && matches!(&m[1].1, Json::String(Cow::Owned(s)) if s == "\n")
        ));
        assert_eq!(doc.to_json(), r#"{"b":null}"#);
        assert_eq!(
            Json::Object(vec![("a".into(), Json::Removed)]).to_json_pretty(),
            "{}"
        );
    }

    #[test]
    fn rejects_what_json_rejects() {
        for bad in [
            "",
            "{",
            "[1,]",
            "{\"a\"}",
            "01",
            "1.",
            "-",
            "1e",
            "\"\\x\"",
            "nul",
            "[1] 2",
            "\"\u{1}\"",
            "{\"a\":1,}",
            "\"\\ud800\"",
        ] {
            assert!(Json::parse(bad.as_bytes()).is_err(), "{bad:?}");
            assert!(
                serde_json::from_str::<serde_json::Value>(bad).is_err(),
                "{bad:?}"
            );
        }
        let deep = "[".repeat(MAX_DEPTH + 2) + &"]".repeat(MAX_DEPTH + 2);
        assert!(Json::parse(deep.as_bytes()).is_err());
    }

    proptest! {
        #[test]
        fn agrees_with_serde_json(input in "[\\[\\]{}\":,0-9eE.+\\-a-z \\\\]{0,40}") {
            let ours = Json::parse(input.as_bytes());
            let theirs = serde_json::from_str::<serde_json::Value>(&input);
            // JSON allows `1e999`; serde_json refuses numbers an f64 can't hold.
            let out_of_range = theirs
                .as_ref()
                .is_err_and(|e| e.to_string().contains("out of range"));
            if !out_of_range {
                prop_assert_eq!(ours.is_ok(), theirs.is_ok(), "{:?}", input);
            }
            if let (Ok(ours), Ok(theirs)) = (ours, theirs) {
                let back: serde_json::Value = serde_json::from_str(&ours.to_json()).unwrap();
                prop_assert_eq!(back, theirs);
            }
        }

        #[test]
        fn never_panics(input in prop::collection::vec(any::<u8>(), 0..128)) {
            let _ = Json::parse(&input);
        }
    }
}
