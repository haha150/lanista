//! JSON as Go's `encoding/json` reads and writes it.
//!
//! The output of this program is compared and parsed by others, and its messages end up in Ansible's log, so numbers, escapes and error
//! texts have to be the ones of the Go program. serde_json differs in all three, and refuses text that is not clean UTF-8.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Deeper documents are refused: the description of a VM comes from a user and must not exhaust the stack.
const MAX_DEPTH: usize = 1000;

pub type Object = BTreeMap<String, Value>;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// The number as it was written: whether `1.0` is allowed depends on who reads it.
    Number(String),
    String(String),
    Array(Vec<Value>),
    Object(Object),
}

impl Value {
    pub fn string(text: impl Into<String>) -> Self {
        Self::String(text.into())
    }

    /// The name of the type in Go's messages.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Bool(_) => "bool",
            Self::Number(_) => "number",
            Self::String(_) => "string",
            Self::Array(_) => "array",
            Self::Object(_) => "object",
        }
    }

    /// Whether Go can hold all numbers of this value; 1e999 is valid JSON, but not a float64.
    pub fn numbers_fit(&self) -> bool {
        match self {
            Self::Number(raw) => float(raw).is_finite(),
            Self::Array(items) => items.iter().all(Self::numbers_fit),
            Self::Object(members) => members.values().all(Self::numbers_fit),
            _ => true,
        }
    }

    /// The value as Go's `%v` prints it.
    pub fn display(&self) -> String {
        match self {
            Self::Null => "<nil>".into(),
            Self::Bool(value) => value.to_string(),
            Self::Number(raw) => display_float(float(raw)),
            Self::String(text) => text.clone(),
            Self::Array(items) => {
                let items: Vec<_> = items.iter().map(Self::display).collect();
                format!("[{}]", items.join(" "))
            }
            Self::Object(members) => {
                let members: Vec<_> = members
                    .iter()
                    .map(|(key, value)| format!("{key}:{}", value.display()))
                    .collect();
                format!("map[{}]", members.join(" "))
            }
        }
    }

    /// The document with a line break at its end, like Go's `Encoder`.
    pub fn to_document(&self, pretty: bool) -> String {
        let mut out = String::new();
        self.write(&mut out, pretty.then_some(0));
        out.push('\n');
        out
    }

    /// `indent` is the depth when pretty printing.
    fn write(&self, out: &mut String, indent: Option<usize>) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Self::Number(raw) => write_float(out, float(raw)),
            Self::String(text) => write_string(out, text),
            Self::Array(items) => {
                write_list(out, indent, ['[', ']'], items, |out, item, indent| {
                    item.write(out, indent)
                })
            }
            Self::Object(members) => write_list(
                out,
                indent,
                ['{', '}'],
                members,
                |out, (key, value), indent| {
                    write_string(out, key);
                    out.push_str(if indent.is_some() { ": " } else { ":" });
                    value.write(out, indent);
                },
            ),
        }
    }
}

fn write_list<T>(
    out: &mut String,
    indent: Option<usize>,
    brackets: [char; 2],
    items: impl IntoIterator<Item = T>,
    mut write: impl FnMut(&mut String, T, Option<usize>),
) {
    let new_line = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n("  ", depth));
    };
    let inner = indent.map(|depth| depth + 1);
    let mut empty = true;
    out.push(brackets[0]);
    for item in items {
        if !empty {
            out.push(',');
        }
        empty = false;
        if let Some(depth) = inner {
            new_line(out, depth);
        }
        write(out, item, inner);
    }
    if let (Some(depth), false) = (indent, empty) {
        new_line(out, depth);
    }
    out.push(brackets[1]);
}

/// Escapes what Go escapes, which includes the characters that are special in HTML.
fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0'..='\u{1f}' | '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(character));
            }
            _ => out.push(character),
        }
    }
    out.push('"');
}

fn float(raw: &str) -> f64 {
    raw.parse().unwrap_or(f64::NAN)
}

/// Whether Go would leave out this number when it is written with `omitempty`.
pub fn is_zero(raw: &str) -> bool {
    float(raw) == 0.0
}

fn write_float(out: &mut String, number: f64) {
    let size = number.abs();
    let _ = if size != 0.0 && size < 1e-6 {
        write!(out, "{number:e}")
    } else if size >= 1e21 {
        write!(out, "{}", format!("{number:e}").replace('e', "e+"))
    } else {
        write!(out, "{number}")
    };
}

fn display_float(number: f64) -> String {
    let scientific = format!("{number:e}");
    let Some((digits, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    match exponent.parse::<i32>() {
        Ok(-4..6) => number.to_string(),
        Ok(exponent) => format!(
            "{digits}e{}{:02}",
            if exponent < 0 { '-' } else { '+' },
            exponent.abs()
        ),
        Err(_) => scientific,
    }
}

/// Reads one document. The error is the text Go gives.
pub fn parse(text: &[u8]) -> Result<Value, String> {
    Parser { text, position: 0 }.document()
}

/// The members of an object with the text of their values, for messages that quote the original.
pub fn raw_members(text: &[u8]) -> Option<BTreeMap<String, &[u8]>> {
    parse(text).ok()?;
    let mut parser = Parser { text, position: 0 };
    parser.skip_space();
    if parser.peek() != Some(b'{') {
        return None;
    }
    let mut members = BTreeMap::new();
    parser
        .members(0, |parser, key, depth| {
            let start = parser.position;
            parser.value(depth)?;
            members.insert(key, &text[start..parser.position]);
            Ok(())
        })
        .ok()?;
    Some(members)
}

struct Parser<'a> {
    text: &'a [u8],
    position: usize,
}

fn unexpected_end() -> String {
    "unexpected end of JSON input".into()
}

impl Parser<'_> {
    fn document(&mut self) -> Result<Value, String> {
        self.skip_space();
        let value = self.value(0)?;
        self.skip_space();
        match self.peek() {
            None => Ok(value),
            Some(_) => Err(self.unexpected("after top-level value")),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.get(self.position).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.position += 1;
        }
    }

    /// The error for the character at the current position.
    fn unexpected(&self, place: &str) -> String {
        let rest = &self.text[self.position..];
        let Some(&first) = rest.first() else {
            return unexpected_end();
        };
        let start = &rest[..rest.len().min(4)];
        let character = start
            .utf8_chunks()
            .next()
            .and_then(|chunk| chunk.valid().chars().next());
        let quoted = match character {
            None => format!("\\x{first:02x}"),
            Some('\'') => "\\'".into(),
            Some('\\') => "\\\\".into(),
            Some('\u{7}') => "\\a".into(),
            Some('\u{8}') => "\\b".into(),
            Some('\u{b}') => "\\v".into(),
            Some('\u{c}') => "\\f".into(),
            Some('\n') => "\\n".into(),
            Some('\r') => "\\r".into(),
            Some('\t') => "\\t".into(),
            Some(c) if c.is_ascii_control() => format!("\\x{:02x}", u32::from(c)),
            Some(c) if c.is_control() || c == '\u{feff}' => format!("\\u{:04x}", u32::from(c)),
            Some(c) => c.into(),
        };
        format!("invalid character '{quoted}' {place}")
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("exceeded max depth".into());
        }
        match self.peek() {
            Some(b'{') => {
                let mut object = Object::new();
                self.members(depth, |parser, key, depth| {
                    let value = parser.value(depth)?;
                    object.insert(key, value);
                    Ok(())
                })?;
                Ok(Value::Object(object))
            }
            Some(b'[') => self.array(depth),
            Some(b'"') => Ok(Value::String(self.string()?)),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'n') => self.literal("null", Value::Null),
            _ => Err(self.unexpected("looking for beginning of value")),
        }
    }

    fn members(
        &mut self,
        depth: usize,
        mut member: impl FnMut(&mut Self, String, usize) -> Result<(), String>,
    ) -> Result<(), String> {
        self.position += 1;
        self.skip_space();
        if self.peek() == Some(b'}') {
            self.position += 1;
            return Ok(());
        }
        loop {
            self.skip_space();
            if self.peek() != Some(b'"') {
                return Err(self.unexpected("looking for beginning of object key string"));
            }
            let key = self.string()?;
            self.skip_space();
            if self.peek() != Some(b':') {
                return Err(self.unexpected("after object key"));
            }
            self.position += 1;
            self.skip_space();
            member(self, key, depth + 1)?;
            self.skip_space();
            match self.peek() {
                Some(b',') => self.position += 1,
                Some(b'}') => {
                    self.position += 1;
                    return Ok(());
                }
                _ => return Err(self.unexpected("after object key:value pair")),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, String> {
        let mut items = Vec::new();
        self.position += 1;
        self.skip_space();
        if self.peek() == Some(b']') {
            self.position += 1;
            return Ok(Value::Array(items));
        }
        loop {
            self.skip_space();
            items.push(self.value(depth + 1)?);
            self.skip_space();
            match self.peek() {
                Some(b',') => self.position += 1,
                Some(b']') => {
                    self.position += 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err(self.unexpected("after array element")),
            }
        }
    }

    fn literal(&mut self, word: &str, value: Value) -> Result<Value, String> {
        for expected in word.bytes() {
            if self.peek() != Some(expected) {
                return Err(self.unexpected(&format!(
                    "in literal {word} (expecting '{}')",
                    char::from(expected)
                )));
            }
            self.position += 1;
        }
        Ok(value)
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.position;
        if self.peek() == Some(b'-') {
            self.position += 1;
        }
        // A number has no leading zero: what follows it is not part of the number.
        if self.peek() == Some(b'0') {
            self.position += 1;
        } else {
            self.digits()?;
        }
        if self.peek() == Some(b'.') {
            self.position += 1;
            self.digits()?;
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.position += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.position += 1;
            }
            self.digits()?;
        }
        Ok(Value::Number(
            String::from_utf8_lossy(&self.text[start..self.position]).into_owned(),
        ))
    }

    fn digits(&mut self) -> Result<(), String> {
        if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            return Err(self.unexpected("in numeric literal"));
        }
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.position += 1;
        }
        Ok(())
    }

    fn string(&mut self) -> Result<String, String> {
        let mut out = String::new();
        self.position += 1;
        loop {
            let start = self.position;
            while self
                .peek()
                .is_some_and(|byte| byte >= 0x20 && byte != b'"' && byte != b'\\')
            {
                self.position += 1;
            }
            push_lossy(&mut out, &self.text[start..self.position]);
            match self.peek() {
                Some(b'"') => {
                    self.position += 1;
                    return Ok(out);
                }
                Some(b'\\') => out.push(self.escape()?),
                _ => return Err(self.unexpected("in string")),
            }
        }
    }

    fn escape(&mut self) -> Result<char, String> {
        let start = self.position;
        let Some(&code) = self.text.get(start + 1) else {
            return Err(unexpected_end());
        };
        self.position += 2;
        Ok(match code {
            b'"' | b'\\' | b'/' => char::from(code),
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                self.position = start;
                let first = self.utf16_unit()?;
                // A character outside the first 65536 is written as a pair; half of a pair means nothing.
                if (0xd800..0xdc00).contains(&first)
                    && self.text[self.position..].starts_with(b"\\u")
                {
                    let after_first = self.position;
                    let second = self.utf16_unit()?;
                    if let Some(Ok(character)) = char::decode_utf16([first, second]).next() {
                        return Ok(character);
                    }
                    self.position = after_first;
                }
                char::from_u32(first.into()).unwrap_or(char::REPLACEMENT_CHARACTER)
            }
            _ => return Err(self.invalid_escape(start, 2)),
        })
    }

    /// Reads `\u1234`.
    fn utf16_unit(&mut self) -> Result<u16, String> {
        let start = self.position;
        let mut unit = 0;
        for offset in 2..6 {
            let Some(&byte) = self.text.get(start + offset) else {
                return Err(unexpected_end());
            };
            let Some(digit) = char::from(byte).to_digit(16) else {
                return Err(self.invalid_escape(start, 6));
            };
            unit = unit * 16 + digit;
        }
        self.position = start + 6;
        Ok(u16::try_from(unit).unwrap_or_default())
    }

    fn invalid_escape(&self, start: usize, length: usize) -> String {
        let end = self.text.len().min(start + length);
        format!(
            "invalid escape sequence `{}` in string",
            String::from_utf8_lossy(&self.text[start..end])
        )
    }
}

/// Like `from_utf8_lossy`, but with one replacement character for each broken byte, as in Go.
fn push_lossy(out: &mut String, bytes: &[u8]) {
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
        out.extend(std::iter::repeat_n(
            char::REPLACEMENT_CHARACTER,
            chunk.invalid().len(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(text: &str) -> String {
        parse(text.as_bytes())
            .unwrap()
            .to_document(false)
            .trim_end()
            .to_owned()
    }

    #[test]
    fn writes_like_go() {
        assert_eq!(round_trip(r#"{"b":1,"a":2,"b":3}"#), r#"{"a":2,"b":3}"#);
        assert_eq!(
            round_trip(r#""<>&\u2028\b\f\u0001\/\u0000""#),
            r#""\u003c\u003e\u0026\u2028\b\f\u0001/\u0000""#
        );
        assert_eq!(
            round_trip(r#""\ud83d\ude00\ud800x\udc00""#),
            "\"\u{1f600}\u{fffd}x\u{fffd}\""
        );
        assert_eq!(
            round_trip(
                "[1.0,1e21,1e20,123456789012345678901234,1e-6,1e-7,-0,0.1,1.5e300,1073741824]"
            ),
            "[1,1e+21,100000000000000000000,1.2345678901234569e+23,0.000001,1e-7,-0,0.1,1.5e+300,1073741824]"
        );
        let value = parse(b"\"\xff\xe2\x82\"").unwrap();
        assert_eq!(value, Value::string("\u{fffd}\u{fffd}\u{fffd}"));
    }

    #[test]
    fn pretty_printing() {
        let value = parse(br#"{"a":{},"b":[],"c":[1,{"d":null}]}"#).unwrap();
        let want = "{\n  \"a\": {},\n  \"b\": [],\n  \"c\": [\n    1,\n    {\n      \"d\": null\n    }\n  ]\n}\n";
        assert_eq!(value.to_document(true), want);
    }

    #[test]
    fn displays_like_go() {
        let value = parse(br#"["a",null,true,1000000,999999,0.00001,20,1.5,{"b":[2]}]"#).unwrap();
        assert_eq!(
            value.display(),
            "[a <nil> true 1e+06 999999 1e-05 20 1.5 map[b:[2]]]"
        );
    }

    #[test]
    fn errors_like_go() {
        for (text, want) in [
            ("", "unexpected end of JSON input"),
            ("nul", "unexpected end of JSON input"),
            (r#"{"a":"abc\"#, "unexpected end of JSON input"),
            (
                "<html>",
                "invalid character '<' looking for beginning of value",
            ),
            (
                r#"{"data":[]} x"#,
                "invalid character 'x' after top-level value",
            ),
            (
                r#"{"data":[],}"#,
                "invalid character '}' looking for beginning of object key string",
            ),
            (r#"{"data" 1}"#, "invalid character '1' after object key"),
            (
                r#"{"a":tru}"#,
                "invalid character '}' in literal true (expecting 'e')",
            ),
            (r#"{"a":-}"#, "invalid character '}' in numeric literal"),
            (
                r#"{"a":01}"#,
                "invalid character '1' after object key:value pair",
            ),
            ("[1 2]", "invalid character '2' after array element"),
            ("\"\u{1}\"", "invalid character '\\x01' in string"),
            (
                "\u{feff}{}",
                "invalid character '\\ufeff' looking for beginning of value",
            ),
            (
                "'",
                "invalid character '\\'' looking for beginning of value",
            ),
            (r#""\x""#, "invalid escape sequence `\\x` in string"),
            (r#""\u12g4""#, "invalid escape sequence `\\u12g4` in string"),
        ] {
            assert_eq!(parse(text.as_bytes()).unwrap_err(), want, "{text}");
        }
        assert!(parse("[".repeat(100_000).as_bytes()).is_err());
    }

    #[test]
    fn raw_text_of_members() {
        let members = raw_members(br#" {"errors": {"a": 1.0 }, "message":"x"} "#).unwrap();
        assert_eq!(members["errors"], br#"{"a": 1.0 }"#);
        assert!(raw_members(b"[1]").is_none());
        assert!(raw_members(b"{} x").is_none());
    }
}
