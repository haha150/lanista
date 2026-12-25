//! Changes YAML that people write by hand, without touching the rest: comments, order, quotes and line ends stay.
//!
//! The caller parses the text, changes the values, and `rewrite` finds out what is different. It looks up in the text
//! where these values are and changes only them. At the end it parses the result: what is not exactly as wanted is
//! never returned. So the scanner here may give up on rare forms of YAML, but it can't damage a config.

use std::ops::Range;

use anyhow::{Result, anyhow};
use serde_yaml::{Mapping, Value};

/// The text with these values. `literals` are names of settings with the text that a new value of them was given as.
pub fn rewrite(text: &str, new: &Value, literals: &[(String, String)]) -> Result<String> {
    let old = parse(text)?;
    let mut edits = Edits {
        text,
        literals,
        list: vec![],
    };
    let root = Scanner { text, at: 0 }.document();
    if let Some(root) = root {
        edits.change(&root, &Slot::Root, &old, new);
        let result = edits.apply();
        if parse(&result).is_ok_and(|result| result == *new) {
            return Ok(result);
        }
    }
    Err(anyhow!(
        "this config is written in a way that this command cannot change without losing something. \
         Change it with `lanista range config edit`"
    ))
}

pub fn parse(text: &str) -> Result<Value> {
    Ok(serde_yaml::from_str(text)?)
}

// Where things are in the text

#[derive(Debug)]
struct Node {
    /// Includes an anchor or a tag. An empty value is where it would start: right after the colon or dash.
    range: Range<usize>,
    content: Content,
}

#[derive(Debug)]
enum Content {
    Scalar,
    /// On lines of their own, in this column.
    Block(usize, Vec<Entry>),
    /// In brackets.
    Flow(Vec<Entry>),
}

/// An entry of a map or a list. Its start is the key or the dash.
#[derive(Debug)]
struct Entry {
    start: usize,
    /// After the colon or dash.
    value_at: usize,
    value: Node,
}

struct Scanner<'a> {
    text: &'a str,
    at: usize,
}

/// None everywhere: not a form that this scanner knows.
impl Scanner<'_> {
    fn byte(&self, at: usize) -> u8 {
        self.text.as_bytes().get(at).copied().unwrap_or(b'\n')
    }

    fn is_end(&self) -> bool {
        self.at >= self.text.len()
    }

    fn column(&self) -> usize {
        self.at - line_start(self.text, self.at)
    }

    /// Whether the byte is a sign with a meaning, which it only has before a space or a line end.
    fn is_sign(&self, at: usize, sign: u8) -> bool {
        self.byte(at) == sign && self.byte(at + 1).is_ascii_whitespace() && at < self.text.len()
    }

    fn is_marker(&self) -> bool {
        let rest = &self.text[self.at..];
        self.column() == 0
            && (rest.starts_with("---") || rest.starts_with("..."))
            && self.byte(self.at + 3).is_ascii_whitespace()
    }

    /// Goes to the next thing that is not a space, line end or comment.
    fn skip(&mut self) {
        while !self.is_end() {
            let is_separate = self.at == 0 || self.byte(self.at - 1).is_ascii_whitespace();
            match self.byte(self.at) {
                b'#' if is_separate => self.at = line_end(self.text, self.at),
                c if c.is_ascii_whitespace() => self.at += 1,
                _ => break,
            }
        }
    }

    fn document(&mut self) -> Option<Node> {
        if self.text.starts_with('\u{feff}') {
            return None;
        }
        self.skip();
        while self.byte(self.at) == b'%' {
            self.at = line_end(self.text, self.at);
            self.skip();
        }
        if self.is_marker() && self.byte(self.at) == b'-' {
            self.at += 3;
        } else {
            self.at = 0;
        }
        let root = self.block(None, false)?;
        self.skip();
        (self.is_end() || self.is_marker()).then_some(root)
    }

    /// The value after a colon (`in_map`), after a dash, or the document. `parent` is the column of the key or dash.
    fn block(&mut self, parent: Option<usize>, in_map: bool) -> Option<Node> {
        let from = self.at;
        self.skip();
        let start = self.at;
        let mut is_new_line = self.text[from..start].contains('\n');
        let is_inside = |scanner: &Self, is_new_line: bool| {
            let column = scanner.column();
            let is_deeper = parent.is_none_or(|parent| {
                column > parent || (column == parent && in_map && scanner.is_sign(scanner.at, b'-'))
            });
            !scanner.is_end() && !scanner.is_marker() && (!is_new_line || is_deeper)
        };
        if !is_inside(self, is_new_line) {
            self.at = from;
            return Some(scalar(from..from));
        }
        let mut has_mark = false; // an anchor or tag, on the same line
        while matches!(self.byte(self.at), b'&' | b'!') {
            while !self.byte(self.at).is_ascii_whitespace() {
                self.at += 1;
            }
            let end = self.at;
            self.skip();
            has_mark = true;
            if self.text[end..self.at].contains('\n') {
                has_mark = false;
                is_new_line = true;
                if !is_inside(self, true) {
                    self.at = end;
                    return Some(scalar(start..end));
                }
            }
        }
        let content = if self.is_sign(self.at, b'-') {
            self.list()?
        } else if self.is_sign(self.at, b'?') {
            return None;
        } else if let Some(end) = self.key_end().filter(|_| !in_map || is_new_line) {
            if has_mark {
                return None; // the anchor is one of the key
            }
            self.map(end)?
        } else {
            match self.byte(self.at) {
                b'[' | b'{' => self.flow()?.content,
                b'|' | b'>' => {
                    self.at = self.literal_end(parent);
                    Content::Scalar
                }
                b'"' | b'\'' => {
                    self.at = self.quote_end()?;
                    Content::Scalar
                }
                _ => {
                    self.at = self.plain_end(parent);
                    Content::Scalar
                }
            }
        };
        Some(Node {
            range: start..self.at,
            content,
        })
    }

    fn list(&mut self) -> Option<Content> {
        let column = self.column();
        let mut entries = vec![];
        loop {
            let start = self.at;
            self.at += 1;
            let value_at = self.at;
            let value = self.block(Some(column), false)?;
            entries.push(Entry {
                start,
                value_at,
                value,
            });
            let end = self.at;
            if !self.next_in(column) {
                break;
            }
            if !self.is_sign(self.at, b'-') {
                self.at = end; // the next key of the map that this list is in
                break;
            }
        }
        Some(Content::Block(column, entries))
    }

    fn map(&mut self, first_key_end: usize) -> Option<Content> {
        let column = self.column();
        let mut entries = vec![];
        let mut key_end = Some(first_key_end);
        loop {
            let start = self.at;
            self.at = key_end?;
            let value_at = self.at;
            let value = self.block(Some(column), true)?;
            entries.push(Entry {
                start,
                value_at,
                value,
            });
            if !self.next_in(column) {
                return Some(Content::Block(column, entries));
            }
            key_end = self.key_end();
        }
    }

    /// Goes to the next entry in this column. False: there is none, and it stays.
    fn next_in(&mut self, column: usize) -> bool {
        let from = self.at;
        self.skip();
        let is_next = !self.is_end()
            && !self.is_marker()
            && self.column() == column
            && self.text[from..self.at].contains('\n');
        if !is_next {
            self.at = from;
        }
        is_next
    }

    /// If there is a key here: the place after its colon.
    fn key_end(&self) -> Option<usize> {
        let mut at = self.at;
        match self.byte(at) {
            b'"' | b'\'' => {
                at = self.quote_end()?;
                while self.byte(at) == b' ' {
                    at += 1;
                }
                return self.is_sign(at, b':').then_some(at + 1);
            }
            b'[' | b'{' | b'|' | b'>' => return None,
            _ => {}
        }
        while self.byte(at) != b'\n' {
            if self.is_sign(at, b':') {
                return Some(at + 1);
            }
            if self.byte(at) == b' ' && self.byte(at + 1) == b'#' {
                return None;
            }
            at += 1;
        }
        None
    }

    fn quote_end(&self) -> Option<usize> {
        let quote = self.byte(self.at);
        let bytes = self.text.as_bytes();
        let mut at = self.at + 1;
        loop {
            match *bytes.get(at)? {
                b'\\' if quote == b'"' => at += 2,
                b'\'' if quote == b'\'' && bytes.get(at + 1) == Some(&b'\'') => at += 2,
                c if c == quote => return Some(at + 1),
                _ => at += 1,
            }
        }
    }

    /// Text without quotes can go on in the next lines.
    fn plain_end(&self, parent: Option<usize>) -> usize {
        let mut at = self.at;
        loop {
            let line = &self.text[at..line_end(self.text, at)];
            let comment = line.find(" #").or_else(|| line.find("\t#"));
            let end = at + line[..comment.unwrap_or(line.len())].trim_end().len();
            let mut next = Scanner {
                text: self.text,
                at: end,
            };
            while next.byte(next.at).is_ascii_whitespace() && !next.is_end() {
                next.at += 1;
            }
            let goes_on = comment.is_none()
                && !next.is_end()
                && next.byte(next.at) != b'#'
                && !next.is_marker()
                && parent.is_none_or(|parent| next.column() > parent);
            if !goes_on {
                return end;
            }
            at = next.at;
        }
    }

    /// The end of a text after | or >.
    fn literal_end(&self, parent: Option<usize>) -> usize {
        let first = line_end(self.text, self.at);
        let keeps_empty_lines = self.text[self.at..first]
            .split('#')
            .next()
            .is_some_and(|h| h.contains('+'));
        let (mut at, mut end) = (first, first);
        while at < self.text.len() {
            let line = &self.text[at + 1..line_end(self.text, at + 1)];
            let is_empty = line.trim().is_empty();
            let indent = line.len() - line.trim_start_matches(' ').len();
            if !is_empty && parent.is_some_and(|parent| indent <= parent) {
                break;
            }
            at += 1 + line.len();
            if !is_empty || keeps_empty_lines {
                end = at;
            }
        }
        end
    }

    /// A value in brackets, or in a list or map in brackets.
    fn flow(&mut self) -> Option<Node> {
        let start = self.at;
        while matches!(self.byte(self.at), b'&' | b'!') {
            while !self.byte(self.at).is_ascii_whitespace() {
                self.at += 1;
            }
            self.skip();
        }
        let open = self.byte(self.at);
        let close = match open {
            b'[' => b']',
            b'{' => b'}',
            _ => {
                self.at = self.flow_scalar_end()?;
                return Some(scalar(start..self.at));
            }
        };
        self.at += 1;
        let mut entries = vec![];
        loop {
            self.skip();
            if self.is_end() {
                return None;
            }
            if self.byte(self.at) == close {
                self.at += 1;
                break;
            }
            let start = self.at;
            if open == b'{' {
                self.at = self.flow_scalar_end()?;
                let key_end = self.at;
                self.skip();
                if self.byte(self.at) != b':' {
                    self.at = key_end; // a key without a value
                    return None;
                }
                self.at += 1;
            }
            let value_at = self.at;
            self.skip();
            let value = if matches!(self.byte(self.at), b',' | b'}') {
                self.at = value_at;
                scalar(value_at..value_at)
            } else {
                self.flow()?
            };
            entries.push(Entry {
                start,
                value_at,
                value,
            });
            self.skip();
            match self.byte(self.at) {
                b',' => self.at += 1,
                c if c == close => {}
                _ => return None,
            }
        }
        Some(Node {
            range: start..self.at,
            content: Content::Flow(entries),
        })
    }

    fn flow_scalar_end(&self) -> Option<usize> {
        if matches!(self.byte(self.at), b'"' | b'\'') {
            return self.quote_end();
        }
        let mut end = self.at;
        loop {
            let c = self.byte(end);
            let next = self.byte(end + 1);
            if matches!(c, b',' | b'[' | b']' | b'{' | b'}' | b'\n')
                || (c == b':' && (next.is_ascii_whitespace() || b",[]{}".contains(&next)))
                || (c == b' ' && next == b'#')
            {
                break;
            }
            end += 1;
        }
        let end = self.at + self.text[self.at..end].trim_end().len();
        (end > self.at).then_some(end)
    }
}

fn scalar(range: Range<usize>) -> Node {
    Node {
        range,
        content: Content::Scalar,
    }
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |end| end + 1)
}

/// The place of the line end, or of the end of the text.
fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |end| at + end)
}

// Changing

/// What a value belongs to.
enum Slot {
    Root,
    /// The column of the key, and the place after its colon.
    Key(usize, usize),
    /// The same for the dash of a list.
    Dash(usize, usize),
    Flow,
}

struct Edit {
    range: Range<usize>,
    text: String,
    /// The text is whole lines.
    is_lines: bool,
}

struct Edits<'a> {
    text: &'a str,
    literals: &'a [(String, String)],
    list: Vec<Edit>,
}

impl Edits<'_> {
    fn replace(&mut self, range: Range<usize>, text: impl Into<String>) {
        self.list.push(Edit {
            range,
            text: text.into(),
            is_lines: false,
        });
    }

    fn insert_lines(&mut self, at: usize, indent: usize, lines: &[String]) {
        self.list.push(Edit {
            range: at..at,
            text: indented(lines, indent) + "\n",
            is_lines: true,
        });
    }

    fn apply(mut self) -> String {
        // Text that is put before something else at the same place comes first
        self.list
            .sort_by_key(|edit| (edit.range.start, edit.range.end));
        let line_end = if self.text.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let (mut out, mut at) = (String::new(), 0);
        for edit in self.list {
            out += self.text.get(at..edit.range.start).unwrap_or_default();
            if edit.is_lines && !out.is_empty() && !out.ends_with('\n') {
                out += line_end;
            }
            out += &edit.text.replace('\n', line_end);
            at = at.max(edit.range.end);
        }
        out + &self.text[at..]
    }

    /// The end of the lines of an entry, with comments that are indented like something in it.
    fn lines_end(&self, entry: &Entry, column: usize) -> usize {
        let mut end = (line_end(self.text, entry.value.range.end) + 1).min(self.text.len());
        while end < self.text.len() {
            let line = &self.text[end..line_end(self.text, end)];
            let content = line.trim_start_matches(' ');
            if !content.starts_with('#') || line.len() - content.len() <= column {
                break;
            }
            end = (end + line.len() + 1).min(self.text.len());
        }
        end
    }

    /// The start of the lines of an entry, with the comment right above it. None: it does not start a line.
    fn lines_start(&self, entry: &Entry, column: usize, with_comment: bool) -> Option<usize> {
        let mut start = line_start(self.text, entry.start);
        if start + column != entry.start || !self.text[start..entry.start].trim().is_empty() {
            return None;
        }
        while with_comment && start > 0 {
            let above = line_start(self.text, start - 1);
            let line = &self.text[above..start];
            if line.find(|c| c != ' ') != Some(column) || line.as_bytes()[column] != b'#' {
                break;
            }
            start = above;
        }
        Some(start)
    }

    /// The start of the line, or of the comments above it that belong to the same key.
    fn comments_above(&self, at: usize, column: usize) -> usize {
        let mut start = line_start(self.text, at);
        while start > 0 {
            let above = line_start(self.text, start - 1);
            let line = self.text[above..start].trim_end_matches(' ');
            let content = line.trim_start_matches(' ');
            if !content.starts_with('#') || line.len() - content.len() <= column {
                break;
            }
            start = above;
        }
        start
    }

    fn change(&mut self, node: &Node, slot: &Slot, old: &Value, new: &Value) {
        if old == new {
            return;
        }
        let done = match (&node.content, old, new) {
            (Content::Block(column, entries), Value::Mapping(old), Value::Mapping(new)) => {
                self.change_map(entries, Some(*column), matches!(slot, Slot::Root), old, new)
            }
            (Content::Flow(entries), Value::Mapping(old), Value::Mapping(new)) => {
                self.change_map(entries, None, false, old, new)
            }
            (Content::Block(column, entries), Value::Sequence(old), Value::Sequence(new)) => {
                self.change_list(entries, Some(*column), old, new)
            }
            (Content::Flow(entries), Value::Sequence(old), Value::Sequence(new)) => {
                self.change_list(entries, None, old, new)
            }
            _ => false,
        };
        if !done {
            self.replace_value(node, slot, new);
        }
    }

    /// False, here and below: the whole value has to be replaced.
    fn change_map(
        &mut self,
        entries: &[Entry],
        column: Option<usize>,
        is_root: bool,
        old: &Mapping,
        new: &Mapping,
    ) -> bool {
        let is_kept: Vec<bool> = old.keys().map(|key| new.contains_key(key)).collect();
        if entries.len() != old.len() || !is_kept.contains(&true) {
            return false;
        }
        if !self.remove(entries, column, is_root, &is_kept) {
            return false;
        }
        for (entry, (key, value)) in entries.iter().zip(old) {
            let Some(new) = new.get(key) else { continue };
            let slot = column.map_or(Slot::Flow, |column| Slot::Key(column, entry.value_at));
            self.change(&entry.value, &slot, value, new);
        }
        let last = &entries[entries.len() - 1];
        for (key, value) in new.iter().filter(|(key, _)| !old.contains_key(*key)) {
            let one = Mapping::from_iter([(key.clone(), value.clone())]);
            if let Some(column) = column {
                let at = self.lines_end(last, column);
                self.insert_lines(
                    at,
                    column,
                    &block_lines(&Value::Mapping(one), self.literals),
                );
            } else {
                let text = in_brackets(&Value::Mapping(one), self.literals);
                let end = last.value.range.end;
                self.replace(end..end, format!(", {}", &text[1..text.len() - 1]));
            }
        }
        true
    }

    fn change_list(
        &mut self,
        entries: &[Entry],
        column: Option<usize>,
        old: &[Value],
        new: &[Value],
    ) -> bool {
        if entries.len() != old.len() || old.is_empty() || new.is_empty() {
            return false;
        }
        let differs = |at: &usize| old[*at] != new[*at];
        let is_moved = |at: usize| new.contains(&old[at]);
        if old.len() == new.len() && !(0..old.len()).filter(differs).any(is_moved) {
            for (at, entry) in entries.iter().enumerate() {
                let slot = column.map_or(Slot::Flow, |column| Slot::Dash(column, entry.value_at));
                self.change(&entry.value, &slot, &old[at], &new[at]);
            }
            return true;
        }
        let kept = common(old, new);
        let is_kept: Vec<bool> = (0..old.len())
            .map(|at| kept.iter().any(|k| k.0 == at))
            .collect();
        if kept.is_empty() || !self.remove(entries, column, false, &is_kept) {
            return false;
        }
        for (at, value) in new.iter().enumerate() {
            if kept.iter().any(|k| k.1 == at) {
                continue;
            }
            let before = kept.iter().rfind(|k| k.1 < at).map(|k| &entries[k.0]);
            let list = Value::Sequence(vec![value.clone()]);
            if let Some(column) = column {
                let place = match before {
                    Some(entry) => Some(self.lines_end(entry, column)),
                    None => self.lines_start(&entries[0], column, false),
                };
                let Some(place) = place else { return false };
                self.insert_lines(place, column, &block_lines(&list, self.literals));
            } else {
                let text = in_brackets(value, self.literals);
                match before.map(|entry| entry.value.range.end) {
                    Some(end) => self.replace(end..end, format!(", {text}")),
                    None => self.replace(entries[0].start..entries[0].start, format!("{text}, ")),
                }
            }
        }
        true
    }

    /// Takes out the entries that are not kept. At least one is.
    fn remove(
        &mut self,
        entries: &[Entry],
        column: Option<usize>,
        is_root: bool,
        is_kept: &[bool],
    ) -> bool {
        let first = is_kept.iter().position(|kept| *kept).unwrap_or(0);
        let last = is_kept.iter().rposition(|kept| *kept).unwrap_or(0);
        let mut ranges = vec![];
        for at in (0..entries.len()).filter(|&at| !is_kept[at]) {
            let entry = &entries[at];
            let Some(column) = column else {
                // With one of the commas around it
                if at < last {
                    ranges.push(entry.start..entries[at + 1].start);
                } else if at == entries.len() - 1 {
                    ranges.push(entries[last].value.range.end..entry.value.range.end);
                }
                continue;
            };
            // What is above the first setting can be about the whole config
            let with_comment = !(is_root && at == 0);
            match self.lines_start(entry, column, with_comment) {
                Some(start) => ranges.push(start..self.lines_end(entry, column)),
                // "- key: value", where the next key moves up to the dash
                None if at == 0 => ranges.push(entry.start..entries[first].start),
                None => return false,
            }
        }
        for range in ranges {
            self.replace(range, "");
        }
        true
    }

    fn replace_value(&mut self, node: &Node, slot: &Slot, new: &Value) {
        let Range { start, end } = node.range.clone();
        let is_block = is_filled(new);
        match *slot {
            Slot::Flow => {
                let space = if start == end { " " } else { "" };
                self.replace(
                    start..end,
                    format!("{space}{}", in_brackets(new, self.literals)),
                );
            }
            Slot::Root if start == end && is_block => {
                self.insert_lines(self.text.len(), 0, &block_lines(new, self.literals));
            }
            Slot::Root if is_block => {
                let lines = block_lines(new, self.literals);
                self.replace(start..end, indented(&lines, 0));
            }
            Slot::Root => self.replace(start..end, inline(new, false)),
            Slot::Dash(column, value_at) if is_block => {
                let lines = block_lines(new, self.literals);
                let text = indented(&lines, column + 2);
                self.replace(value_at..end, format!(" {}", text.trim_start()));
            }
            Slot::Key(column, value_at) => {
                let is_same_line = !self.text[value_at..start].contains('\n');
                if is_same_line {
                    self.replace(value_at..end, "");
                } else {
                    let to = (line_end(self.text, end) + 1).min(self.text.len());
                    self.replace(self.comments_above(start, column)..to, "");
                }
                if is_block {
                    // Under the line of the key, so that a comment behind it stays there
                    let from = if is_same_line { end } else { value_at };
                    let at = (line_end(self.text, from) + 1).min(self.text.len());
                    self.insert_lines(at, column + 2, &block_lines(new, self.literals));
                } else {
                    self.replace(value_at..value_at, format!(" {}", inline(new, false)));
                }
            }
            Slot::Dash(_, value_at) => {
                self.replace(value_at..end, format!(" {}", inline(new, false)));
            }
        }
    }
}

/// The longest list of values that are in both lists in the same order, as pairs of places.
fn common(old: &[Value], new: &[Value]) -> Vec<(usize, usize)> {
    let mut best = vec![vec![0; new.len() + 1]; old.len() + 1];
    for o in (0..old.len()).rev() {
        for n in (0..new.len()).rev() {
            best[o][n] = if old[o] == new[n] {
                best[o + 1][n + 1] + 1
            } else {
                best[o + 1][n].max(best[o][n + 1])
            };
        }
    }
    let (mut o, mut n, mut pairs) = (0, 0, vec![]);
    while o < old.len() && n < new.len() {
        if old[o] == new[n] {
            pairs.push((o, n));
            (o, n) = (o + 1, n + 1);
        } else if best[o + 1][n] >= best[o][n + 1] {
            o += 1;
        } else {
            n += 1;
        }
    }
    pairs
}

// Writing values

fn is_filled(value: &Value) -> bool {
    match value {
        Value::Sequence(list) => !list.is_empty(),
        Value::Mapping(map) => !map.is_empty(),
        _ => false,
    }
}

fn indented(lines: &[String], indent: usize) -> String {
    let lines: Vec<String> = lines.iter().map(|line| " ".repeat(indent) + line).collect();
    lines.join("\n")
}

/// A list or map with something in it, on lines of its own.
fn block_lines(value: &Value, literals: &[(String, String)]) -> Vec<String> {
    let mut lines = vec![];
    match value {
        Value::Sequence(list) => {
            for value in list {
                if is_filled(value) {
                    for (number, line) in block_lines(value, literals).iter().enumerate() {
                        lines.push(format!("{} {line}", if number == 0 { "-" } else { " " }));
                    }
                } else {
                    lines.push(format!("- {}", inline(value, false)));
                }
            }
        }
        Value::Mapping(map) => {
            for (key, value) in map {
                let name = inline(key, false);
                if let Some(literal) = literal(literals, key, value, false) {
                    lines.push(format!("{name}: {literal}"));
                } else if is_filled(value) {
                    lines.push(format!("{name}:"));
                    lines.extend(
                        block_lines(value, literals)
                            .iter()
                            .map(|line| format!("  {line}")),
                    );
                } else {
                    lines.push(format!("{name}: {}", inline(value, false)));
                }
            }
        }
        other => lines.push(inline(other, false)),
    }
    lines
}

/// How the user wrote this value, if it can be written like that here.
fn literal<'a>(
    literals: &'a [(String, String)],
    key: &Value,
    value: &Value,
    in_flow: bool,
) -> Option<&'a str> {
    let (_, text) = literals
        .iter()
        .rfind(|(name, _)| key.as_str() == Some(name))?;
    let sample = if in_flow {
        format!("{{k: {text}}}")
    } else {
        format!("k: {text}")
    };
    let is_same = parse(&sample)
        .is_ok_and(|v| v.get("k") == Some(value) && v.as_mapping().is_some_and(|m| m.len() == 1));
    (!text.contains('\n') && is_same).then_some(text)
}

fn in_brackets(value: &Value, literals: &[(String, String)]) -> String {
    match value {
        Value::Sequence(list) => {
            let list: Vec<String> = list
                .iter()
                .map(|value| in_brackets(value, literals))
                .collect();
            format!("[{}]", list.join(", "))
        }
        Value::Mapping(map) => {
            let entry = |(key, value): (&Value, &Value)| {
                let text = literal(literals, key, value, true)
                    .map_or_else(|| in_brackets(value, literals), str::to_owned);
                format!("{}: {text}", inline(key, true))
            };
            format!(
                "{{{}}}",
                map.iter().map(entry).collect::<Vec<_>>().join(", ")
            )
        }
        other => inline(other, true),
    }
}

fn inline(value: &Value, in_flow: bool) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(on) => on.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => string(text, in_flow),
        Value::Tagged(tagged) => format!("{} {}", tagged.tag, inline(&tagged.value, in_flow)),
        other => in_brackets(other, &[]),
    }
}

/// With quotes only where they are needed.
fn string(text: &str, in_flow: bool) -> String {
    if text.contains(char::is_control) {
        return serde_json::Value::from(text).to_string(); // also right in YAML
    }
    let sample = if in_flow {
        format!("{{k: {text}}}")
    } else {
        format!("k: {text}")
    };
    let is_same = parse(&sample).is_ok_and(|value| {
        value.as_mapping().is_some_and(|map| map.len() == 1)
            && value.get("k").and_then(Value::as_str) == Some(text)
    });
    if is_same && !is_special_for_ansible(text) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "''"))
    }
}

/// Ansible reads YAML 1.1, where some words are yes or no, and 1:30 and 2026-01-31 are not text either.
fn is_special_for_ansible(text: &str) -> bool {
    let word = text.to_lowercase();
    ["y", "n", "yes", "no", "on", "off"].contains(&word.as_str())
        || (text.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c))
            && text
                .chars()
                .all(|c| c.is_ascii_hexdigit() || "+-.:_xobTZ ".contains(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Changes the values and returns the new text.
    fn changed(text: &str, change: impl FnOnce(&mut Value)) -> String {
        let mut value = parse(text).unwrap();
        change(&mut value);
        rewrite(text, &value, &[]).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn map(value: &mut Value) -> &mut Mapping {
        value.as_mapping_mut().unwrap()
    }

    fn list(value: &mut Value) -> &mut Vec<Value> {
        value.as_sequence_mut().unwrap()
    }

    fn yaml(text: &str) -> Value {
        parse(text).unwrap()
    }

    #[test]
    fn nothing_changes() {
        for text in [
            "",
            "# x\n",
            "a: 1 # b\n",
            "a:   [1,2 ]\r\n",
            "--- \na: {b: c}\n...\n",
            "a: |\n  x\n\n\n",
        ] {
            assert_eq!(changed(text, |_| {}), text);
        }
    }

    #[test]
    fn scalars() {
        let text = "# top\na: 1   # one\nb: \"x\" # two\nc:\nd: 'it''s'\ne: plain text\n  goes on\nf: |\n  text\n  more\ng: *x\n"
            .replace("*x", "&x y");
        let new = changed(&text, |v| {
            for (key, value) in [
                ("a", "2"),
                ("b", "z"),
                ("c", "[]"),
                ("d", "'1'"),
                ("e", "e"),
                ("f", "f"),
                ("g", "g"),
            ] {
                v[key] = yaml(value);
            }
        });
        assert_eq!(
            new,
            "# top\na: 2   # one\nb: z # two\nc: []\nd: '1'\ne: e\nf: f\ng: g\n"
        );
    }

    #[test]
    fn maps() {
        let text = "a:\n  # about b\n  b: 1 # one\n  # about c\n  c:\n    - x\n    # still c\n\n  # about d\n  d: 2\n# end";
        let remove = |keys: &[&str]| {
            changed(text, |v| {
                for key in keys {
                    map(&mut v["a"]).shift_remove(*key);
                }
            })
        };
        assert_eq!(
            remove(&["c"]),
            "a:\n  # about b\n  b: 1 # one\n\n  # about d\n  d: 2\n# end"
        );
        assert_eq!(
            remove(&["b", "d"]),
            "a:\n  # about c\n  c:\n    - x\n    # still c\n\n# end"
        );
        assert_eq!(remove(&["b", "c", "d"]), "a: {}\n# end");
        let new = changed(text, |v| {
            v["a"]["e"] = yaml("{f: [1, {g: h, i: j}], k: []}");
            v["l"] = yaml("m");
        });
        let added = "  e:\n    f:\n      - 1\n      - g: h\n        i: j\n    k: []\nl: m\n";
        assert_eq!(new, text.replace("# end", added) + "# end");
    }

    #[test]
    fn maps_in_lists() {
        let text = "- a: 1 # x\n  b: 2\n  c: 3\n-   a: 1\n    b: 2\n";
        let new = changed(text, |v| {
            map(&mut v[0]).shift_remove("a");
            map(&mut v[1]).shift_remove("a");
            v[1]["d"] = yaml("{e: f}");
        });
        assert_eq!(new, "- b: 2\n  c: 3\n-   b: 2\n    d:\n      e: f\n");
        let new = changed(text, |v| {
            map(&mut v[0]).shift_remove("a");
            map(&mut v[0]).shift_remove("b");
        });
        assert_eq!(new, "- c: 3\n-   a: 1\n    b: 2\n");
        let new = changed(text, |v| {
            map(&mut v[0]).shift_remove("a");
            map(&mut v[0]).shift_remove("c");
        });
        assert_eq!(new, "- b: 2\n-   a: 1\n    b: 2\n");
    }

    #[test]
    fn lists() {
        let text = "l:\n# first\n- a # A\n- {b: 1}\n- c # C\n";
        assert_eq!(
            changed(text, |v| {
                list(&mut v["l"]).remove(0);
            }),
            "l:\n- {b: 1}\n- c # C\n"
        );
        assert_eq!(
            changed(text, |v| {
                list(&mut v["l"]).remove(2);
            }),
            "l:\n# first\n- a # A\n- {b: 1}\n"
        );
        assert_eq!(
            changed(text, |v| {
                let list = list(&mut v["l"]);
                list.insert(0, yaml("x"));
                list.insert(2, yaml("{w: 1, z: 2}"));
                list.push(yaml("[p]"));
            }),
            "l:\n# first\n- x\n- a # A\n- w: 1\n  z: 2\n- {b: 1}\n- c # C\n- - p\n"
        );
        // Moved, not changed: comments go with the entry that stays
        assert_eq!(
            changed("- a # A\n- b # B\n", |v| list(v).reverse()),
            "- b # B\n- a\n"
        );
        assert_eq!(
            changed("- a # A\n- b\n", |v| v[0] = yaml("{c: 1, d: 2}")),
            "- c: 1\n  d: 2 # A\n- b\n"
        );
        assert_eq!(
            changed("- a: 1\n  b: 1\n-\n", |v| {
                v[0] = yaml("x");
                v[1] = yaml("z");
            }),
            "- x\n- z\n"
        );
        assert_eq!(
            changed(text, |v| list(&mut v["l"]).clear()),
            "l: []\n# first\n"
        );
    }

    #[test]
    fn brackets() {
        let text = "a: {b: 1, 'c': [x, \"y\"], d: }  # end\n";
        let new = changed(text, |v| {
            map(&mut v["a"]).shift_remove("b");
            v["a"]["d"] = yaml("'a, b'");
            v["a"]["e"] = yaml("{f: g}");
            list(&mut v["a"]["c"]).insert(1, yaml("m"));
        });
        assert_eq!(
            new,
            "a: {'c': [x, m, \"y\"], d: 'a, b', e: {f: g} }  # end\n"
        );
        for (remove, want) in [
            (0..1, "[2, 3, 4,]"),
            (1..3, "[1, 4,]"),
            (2..4, "[1, 2,]"),
            (0..4, "[]"),
        ] {
            let new = changed("[1, 2, 3, 4,]", |v| {
                list(v).drain(remove);
            });
            assert_eq!(new, want);
        }
        let text = "[ # numbers\n  1, # one\n  2 # two\n]\n";
        assert_eq!(
            changed(text, |v| list(v).push(yaml("3"))),
            "[ # numbers\n  1, # one\n  2, 3 # two\n]\n"
        );
        assert_eq!(
            changed("a: {}\nb: 1\n", |v| v["a"]["c"] = yaml("[1]")),
            "a:\n  c:\n    - 1\nb: 1\n"
        );
        assert_eq!(changed("{}", |v| v["a"] = yaml("1")), "a: 1");
    }

    #[test]
    fn from_simple_to_list_and_back() {
        let text = "a: true # why\nb:\n  c: 1\n  d: 2 # D\n# e\ne:\n- 1\n- 2\nf:\n";
        let new = changed(text, |v| {
            v["a"] = yaml("{x: 1, w: [2]}");
            v["b"] = yaml("true");
            v["e"] = yaml("{z: 1}");
            v["f"] = yaml("[1]");
        });
        assert_eq!(
            new,
            "a: # why\n  x: 1\n  w:\n    - 2\nb: true\n# e\ne:\n  z: 1\nf:\n  - 1\n"
        );
    }

    #[test]
    fn line_ends_and_missing_ones() {
        assert_eq!(
            changed("a: 1 # x\r\nb:\r\n  c: 1\r\n", |v| {
                v["a"] = yaml("2");
                v["b"]["d"] = yaml("3");
            }),
            "a: 2 # x\r\nb:\r\n  c: 1\r\n  d: 3\r\n"
        );
        assert_eq!(
            changed("a:\n  b: 1", |v| {
                v["a"]["c"] = yaml("2");
                v["d"] = yaml("3");
            }),
            "a:\n  b: 1\n  c: 2\nd: 3\n"
        );
        for (text, want) in [
            ("", "a: 1\n"),
            ("# x", "# x\na: 1\n"),
            ("---\n# x\n", "---\n# x\na: 1\n"),
            ("\n\n", "\n\na: 1\n"),
        ] {
            assert_eq!(rewrite(text, &yaml("a: 1"), &[]).unwrap(), want);
        }
    }

    #[test]
    fn anchors() {
        let text = "a: &x\n  b: 1\nc: *x\nd:\n  <<: *x\n  e: 1\n";
        assert_eq!(
            changed(text, |v| v["d"]["e"] = yaml("2")),
            text.replace("e: 1", "e: 2")
        );
        assert_eq!(
            changed(text, |v| v["c"]["b"] = yaml("2")),
            text.replace("c: *x", "c:\n  b: 2")
        );
        // Would change the other places too, or leave them without the anchor
        for change in [
            |v: &mut Value| v["a"]["b"] = yaml("2"),
            |v: &mut Value| v["a"] = yaml("1"),
        ] {
            let mut value = yaml(text);
            change(&mut value);
            assert!(
                rewrite(text, &value, &[])
                    .unwrap_err()
                    .to_string()
                    .contains("range config edit")
            );
        }
    }

    #[test]
    fn rare_forms() {
        for (text, want) in [
            (
                "\"a b\": 1\n'c:d' : x\nn: 1\n",
                "\"a b\": 1\n'c:d' : x\nn: 2\n",
            ),
            ("http://x: a#b\nn: 1\n", "http://x: a#b\nn: 2\n"),
            ("t: !!str\n  5\nn: 1\n", "t: !!str\n  5\nn: 2\n"),
            ("t: >+\n  a: b\n\nn: 1\n", "t: >+\n  a: b\n\nn: 2\n"),
            ("t: \"a\n  n: 1\"\nn: 1 #\n", "t: \"a\n  n: 1\"\nn: 2 #\n"),
            (
                "%YAML 1.1\n---\nt: 'ü'\nn:    1\n",
                "%YAML 1.1\n---\nt: 'ü'\nn: 2\n",
            ),
            ("- - 1\n  - 2\n", "- - 1\n  - 2\n"),
        ] {
            let new = changed(text, |v| {
                if v.is_mapping() {
                    v["n"] = yaml("2");
                }
            });
            assert_eq!(new, want.replace("n:    2", "n: 2"));
        }
        // Refused, not damaged
        assert!(rewrite("? a\n: 1\n", &yaml("a: 2"), &[]).is_err());
    }

    #[test]
    fn strings() {
        for (text, want) in [
            ("a b", "a b"),
            ("{{ range_id }}-x", "'{{ range_id }}-x'"),
            ("it's", "it's"),
            ("", "''"),
            ("1", "'1'"),
            ("true", "'true'"),
            ("yes", "'yes'"),
            ("Off", "'Off'"),
            ("1:30", "'1:30'"),
            ("2026-01-31", "'2026-01-31'"),
            ("a: b", "'a: b'"),
            ("a #b", "'a #b'"),
            ("- a", "'- a'"),
            (" a ", "' a '"),
            ("7zip", "7zip"),
            ("a\nb", "\"a\\nb\""),
            ("*a", "'*a'"),
            ("a,b", "a,b"),
        ] {
            assert_eq!(string(text, false), want);
            for sample in [format!("[{}]", string(text, true)), format!("- {want}")] {
                assert_eq!(yaml(&sample)[0].as_str(), Some(text), "{sample}");
            }
        }
        assert_eq!(string("a,b", true), "'a,b'");
    }

    #[test]
    fn literals() {
        let literals = [
            ("a".to_owned(), "0x1F".to_owned()),
            ("b".to_owned(), "[x, 'y']".to_owned()),
            ("c".to_owned(), "d: e".to_owned()),
        ];
        let new = yaml("{a: 31, b: [x, y], c: {d: e}}");
        assert_eq!(
            rewrite("", &new, &literals).unwrap(),
            "a: 0x1F\nb: [x, 'y']\nc:\n  d: e\n"
        );
        let new = yaml("{o: 1, a: 31, b: [x, y]}");
        assert_eq!(
            rewrite("{o: 1}", &new, &literals).unwrap(),
            "{o: 1, a: 0x1F, b: [x, 'y']}"
        );
    }
}
