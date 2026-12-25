//! The built-in text editor, for changing a config on computers without another one.

use std::ops::Range;

use anyhow::Result;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthChar;

use crate::tui;

const HELP: &str = "Ctrl-S: Save and Exit | Ctrl-Q: Quit without saving";
const TAB_WIDTH: usize = 4;
/// Older changes can't be undone.
const MAX_UNDO: usize = 1000;

/// A line, and a character in it: the cursor is before that one.
type Place = (usize, usize);

/// A part of a line that fits on the screen.
struct Row {
    line: usize,
    chars: Range<usize>,
}

#[derive(Clone)]
struct State {
    lines: Vec<Vec<char>>,
    cursor: Place,
}

#[derive(PartialEq)]
enum End {
    Save,
    Quit,
}

struct Editor {
    state: State,
    /// Where the selection started.
    anchor: Option<Place>,
    clipboard: String,
    undo: Vec<State>,
    redo: Vec<State>,
    /// Letters that are typed one after another are undone together.
    typing: bool,
    /// The column that the cursor goes to when it moves up and down past shorter rows.
    column: Option<usize>,
    width: usize,
    height: usize,
    /// The first row on the screen.
    top: usize,
}

/// Lets the user change the text. None: the user quit without saving.
pub fn run(text: &str) -> Result<Option<String>> {
    let mut editor = Editor::new(text);
    let end = tui::full_screen(|terminal| {
        loop {
            terminal.draw(|frame| {
                let area = frame.area();
                let cursor = editor.draw(area, frame.buffer_mut());
                frame.set_cursor_position(cursor);
            })?;
            // Pasted text comes as many keys: draw only once
            loop {
                if let Some(key) = tui::next_key()?
                    && let Some(end) = editor.press(key)
                {
                    return Ok(end);
                }
                if !tui::is_event_waiting()? {
                    break;
                }
            }
        }
    })?;
    Ok((end == End::Save).then(|| editor.text(text)))
}

impl Editor {
    fn new(text: &str) -> Self {
        let line = |line: &str| line.strip_suffix('\r').unwrap_or(line).chars().collect();
        Editor {
            state: State {
                lines: text.split('\n').map(line).collect(),
                cursor: (0, 0),
            },
            anchor: None,
            clipboard: String::new(),
            undo: vec![],
            redo: vec![],
            typing: false,
            column: None,
            width: 80,
            height: 24,
            top: 0,
        }
    }

    /// The text, with the line ends of the original.
    fn text(&self, original: &str) -> String {
        let lines: Vec<String> = self
            .state
            .lines
            .iter()
            .map(|line| line.iter().collect())
            .collect();
        lines.join(if original.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        })
    }

    // Moving

    fn length(&self, line: usize) -> usize {
        self.state.lines[line].len()
    }

    fn end(&self) -> Place {
        let last = self.state.lines.len() - 1;
        (last, self.length(last))
    }

    fn left_of(&self, (line, at): Place) -> Place {
        match (line, at) {
            (0, 0) => (0, 0),
            (line, 0) => (line - 1, self.length(line - 1)),
            (line, at) => (line, at - 1),
        }
    }

    fn right_of(&self, (line, at): Place) -> Place {
        if at < self.length(line) {
            (line, at + 1)
        } else if line + 1 < self.state.lines.len() {
            (line + 1, 0)
        } else {
            (line, at)
        }
    }

    fn is_word(&self, (line, at): Place) -> bool {
        let c = self.state.lines[line].get(at);
        c.is_some_and(|c| c.is_alphanumeric() || *c == '_')
    }

    fn word_left(&self, from: Place) -> Place {
        let mut place = self.left_of(from);
        while place != (0, 0) && (!self.is_word(place) || self.is_word_before(place)) {
            place = self.left_of(place);
        }
        place
    }

    fn is_word_before(&self, (line, at): Place) -> bool {
        at > 0 && self.is_word((line, at - 1))
    }

    fn word_right(&self, from: Place) -> Place {
        let mut place = self.right_of(from);
        while place != self.end() && (!self.is_word_before(place) || self.is_word(place)) {
            place = self.right_of(place);
        }
        place
    }

    /// All lines, broken where the screen ends, if possible after a space.
    fn rows(&self) -> Vec<Row> {
        let mut rows = vec![];
        for (number, line) in self.state.lines.iter().enumerate() {
            let (mut from, mut width, mut space) = (0, 0, None);
            for (at, &c) in line.iter().enumerate() {
                if width + columns(c) > self.width && at > from {
                    let to = space.take().unwrap_or(at);
                    rows.push(Row {
                        line: number,
                        chars: from..to,
                    });
                    from = to;
                    width = line[from..at].iter().map(|&c| columns(c)).sum();
                }
                width += columns(c);
                if c == ' ' {
                    space = Some(at + 1);
                }
            }
            // The cursor at the end of a full row needs one more
            if width >= self.width && line.len() > from {
                rows.push(Row {
                    line: number,
                    chars: from..line.len(),
                });
                from = line.len();
            }
            rows.push(Row {
                line: number,
                chars: from..line.len(),
            });
        }
        rows
    }

    fn row_of_cursor(&self, rows: &[Row]) -> usize {
        let (line, at) = self.state.cursor;
        let is_before = |row: &Row| (row.line, row.chars.start) <= (line, at);
        rows.iter().rposition(is_before).unwrap_or(0)
    }

    fn column_of(&self, row: &Row, at: usize) -> usize {
        let chars = &self.state.lines[row.line][row.chars.start..at];
        chars.iter().map(|&c| columns(c)).sum()
    }

    fn move_rows(&mut self, by: isize) -> Place {
        let rows = self.rows();
        let now = self.row_of_cursor(&rows);
        let next = now.saturating_add_signed(by).min(rows.len() - 1);
        let wanted = self
            .column
            .unwrap_or_else(|| self.column_of(&rows[now], self.state.cursor.1));
        self.column = Some(wanted);
        let row = &rows[next];
        // The place after the last character of a broken line is the start of the next row
        let is_broken = rows.get(next + 1).is_some_and(|r| r.line == row.line);
        let last = if is_broken {
            row.chars.end - 1
        } else {
            row.chars.end
        };
        let mut at = row.chars.start;
        while at < last && self.column_of(row, at + 1) <= wanted {
            at += 1;
        }
        (row.line, at)
    }

    fn selection(&self) -> Option<(Place, Place)> {
        let anchor = self.anchor.filter(|&anchor| anchor != self.state.cursor)?;
        Some((anchor.min(self.state.cursor), anchor.max(self.state.cursor)))
    }

    // Changing

    fn remember(&mut self) {
        self.undo.push(self.state.clone());
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn selected_text(&self) -> String {
        let Some((from, to)) = self.selection() else {
            return String::new();
        };
        let lines = (from.0..=to.0).map(|line| {
            let start = if line == from.0 { from.1 } else { 0 };
            let end = if line == to.0 {
                to.1
            } else {
                self.length(line)
            };
            self.state.lines[line][start..end]
                .iter()
                .collect::<String>()
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    /// Replaces what is between two places, and puts the cursor after the new text.
    fn replace(&mut self, from: Place, to: Place, text: &str) {
        let rest = self.state.lines[to.0].split_off(to.1);
        self.state.lines.drain(from.0 + 1..=to.0);
        self.state.lines[from.0].truncate(from.1);
        let mut line = from.0;
        for (number, part) in text.split('\n').enumerate() {
            if number > 0 {
                line += 1;
                self.state.lines.insert(line, vec![]);
            }
            self.state.lines[line].extend(part.chars());
        }
        self.state.cursor = (line, self.length(line));
        self.state.lines[line].extend(rest);
        self.anchor = None;
    }

    /// Deletes the selection, or what is between the two places when nothing is selected.
    fn delete(&mut self, from: Place, to: Place) {
        let (from, to) = self.selection().unwrap_or((from, to));
        if from != to {
            self.remember();
            self.replace(from, to, "");
        }
    }

    fn insert(&mut self, text: &str) {
        let cursor = self.state.cursor;
        let (from, to) = self.selection().unwrap_or((cursor, cursor));
        self.remember();
        self.replace(from, to, text);
    }

    fn travel(from: &mut Vec<State>, to: &mut Vec<State>, state: &mut State) {
        if let Some(other) = from.pop() {
            to.push(std::mem::replace(state, other));
        }
    }

    // Keys

    fn go(&mut self, to: Place, select: bool) {
        self.anchor = if select {
            self.anchor.or(Some(self.state.cursor))
        } else {
            None
        };
        self.state.cursor = to;
    }

    fn press(&mut self, key: KeyEvent) -> Option<End> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let cursor = self.state.cursor;
        let (was_typing, column) = (std::mem::take(&mut self.typing), self.column.take());
        match key.code {
            KeyCode::Char('s') if ctrl => return Some(End::Save),
            KeyCode::Char('q') if ctrl => return Some(End::Quit),
            KeyCode::Char('c') if ctrl => {
                // Where it can only mean "copy", it does that
                if self.selection().is_none() {
                    return Some(End::Quit);
                }
                self.clipboard = self.selected_text();
            }

            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                self.column = column;
                let page = self.height.saturating_sub(1).max(1) as isize;
                let to = self.move_rows(match key.code {
                    KeyCode::Up => -1,
                    KeyCode::Down => 1,
                    KeyCode::PageUp => -page,
                    _ => page,
                });
                self.go(to, shift);
            }
            KeyCode::Left if ctrl || alt => self.go(self.word_left(cursor), shift),
            KeyCode::Right if ctrl || alt => self.go(self.word_right(cursor), shift),
            KeyCode::Left => self.go(self.left_of(cursor), shift),
            KeyCode::Right => self.go(self.right_of(cursor), shift),
            KeyCode::Home if ctrl => self.go((0, 0), shift),
            KeyCode::End if ctrl => self.go(self.end(), shift),
            KeyCode::Home => self.go((cursor.0, 0), shift),
            KeyCode::End => self.go((cursor.0, self.length(cursor.0)), shift),
            KeyCode::Char('a') if ctrl => self.go((cursor.0, 0), shift),
            KeyCode::Char('e') if ctrl => self.go((cursor.0, self.length(cursor.0)), shift),
            KeyCode::Char('b') if alt => self.go(self.word_left(cursor), shift),
            KeyCode::Char('f') if alt => self.go(self.word_right(cursor), shift),
            KeyCode::Char('l') if ctrl => {
                self.anchor = Some((0, 0));
                self.state.cursor = self.end();
            }

            KeyCode::Backspace if alt => self.delete(self.word_left(cursor), cursor),
            KeyCode::Char('w') if ctrl => self.delete(self.word_left(cursor), cursor),
            KeyCode::Backspace => self.delete(self.left_of(cursor), cursor),
            KeyCode::Char('h') if ctrl => self.delete(self.left_of(cursor), cursor),
            KeyCode::Delete => self.delete(cursor, self.right_of(cursor)),
            KeyCode::Char('d') if ctrl => self.delete(cursor, self.right_of(cursor)),
            KeyCode::Char('k') if ctrl => self.delete(cursor, (cursor.0, self.length(cursor.0))),
            KeyCode::Char('u') if ctrl => {
                self.anchor = None;
                let is_last = cursor.0 + 1 == self.state.lines.len();
                let end = if is_last {
                    self.end()
                } else {
                    (cursor.0 + 1, 0)
                };
                self.delete((cursor.0, 0), end);
            }
            KeyCode::Char('x') if ctrl => {
                if self.selection().is_some() {
                    self.clipboard = self.selected_text();
                    self.delete(cursor, cursor);
                }
            }
            KeyCode::Char('v') if ctrl => self.insert(&self.clipboard.clone()),
            KeyCode::Char('z') if ctrl => {
                Self::travel(&mut self.undo, &mut self.redo, &mut self.state);
                self.anchor = None;
            }
            KeyCode::Char('y') if ctrl => {
                Self::travel(&mut self.redo, &mut self.undo, &mut self.state);
                self.anchor = None;
            }
            KeyCode::Enter => self.insert("\n"),
            KeyCode::Char('j') if ctrl => self.insert("\n"), // a line end in pasted text
            KeyCode::Tab => self.insert("  "),               // YAML does not allow tabs
            // Some keyboards make characters like @ with Ctrl and Alt together
            KeyCode::Char(c) if ctrl == alt => {
                if was_typing && self.selection().is_none() {
                    self.replace(cursor, cursor, c.encode_utf8(&mut [0; 4]));
                } else {
                    self.insert(c.encode_utf8(&mut [0; 4]));
                }
                self.typing = true;
            }
            _ => {}
        }
        None
    }

    /// Draws the text and returns where the cursor is.
    fn draw(&mut self, area: Rect, screen: &mut Buffer) -> Position {
        self.width = usize::from(area.width).max(1);
        self.height = usize::from(area.height.saturating_sub(1)).max(1);
        let rows = self.rows();
        let current = self.row_of_cursor(&rows);
        self.top = self
            .top
            .min(current)
            .max((current + 1).saturating_sub(self.height));
        let selection = self.selection();
        let mut cursor = area.as_position();
        for (y, (number, row)) in (area.top()..area.bottom())
            .zip(rows.iter().enumerate().skip(self.top).take(self.height))
        {
            let mut x = usize::from(area.left());
            for at in row.chars.clone() {
                if number == current && at == self.state.cursor.1 {
                    cursor = Position::new(x as u16, y);
                }
                let place = (row.line, at);
                let is_selected = selection.is_some_and(|(from, to)| from <= place && place < to);
                let style = if is_selected {
                    Style::new().add_modifier(Modifier::REVERSED)
                } else {
                    Style::new()
                };
                let c = self.state.lines[row.line][at];
                let shown = if c == '\t' {
                    " ".repeat(TAB_WIDTH)
                } else if c.width().is_none() {
                    "\u{fffd}".to_owned() // would move the cursor of the terminal
                } else {
                    c.to_string()
                };
                screen.set_stringn(x as u16, y, shown, self.width, style);
                x += columns(c);
            }
            if number == current && self.state.cursor.1 == row.chars.end {
                cursor = Position::new(x.min(usize::from(area.right()) - 1) as u16, y);
            }
        }
        if area.height > 1 {
            let y = area.bottom() - 1;
            screen.set_stringn(area.left(), y, HELP, self.width, Style::new());
        }
        cursor
    }
}

fn columns(c: char) -> usize {
    if c == '\t' {
        TAB_WIDTH
    } else {
        c.width().unwrap_or(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: KeyModifiers = KeyModifiers::NONE;
    const CTRL: KeyModifiers = KeyModifiers::CONTROL;
    const SHIFT: KeyModifiers = KeyModifiers::SHIFT;

    fn press(editor: &mut Editor, keys: &[(KeyCode, KeyModifiers)]) -> String {
        for &(code, modifiers) in keys {
            assert!(editor.press(KeyEvent::new(code, modifiers)).is_none());
        }
        editor.text("")
    }

    fn typed(editor: &mut Editor, text: &str) -> String {
        for c in text.chars() {
            press(
                editor,
                &[(
                    if c == '\n' {
                        KeyCode::Enter
                    } else {
                        KeyCode::Char(c)
                    },
                    NONE,
                )],
            );
        }
        editor.text("")
    }

    #[test]
    fn keeps_the_text() {
        for text in ["", "a", "a\n", "a\r\nb\r\n", "\n\n", "tab\tä 🔍"] {
            assert_eq!(Editor::new(text).text(text), text);
        }
    }

    #[test]
    fn edits() {
        let mut editor = Editor::new("one two\nthree\n");
        assert_eq!(typed(&mut editor, "a\nb"), "a\nbone two\nthree\n");
        let undo = (KeyCode::Char('z'), CTRL);
        assert_eq!(press(&mut editor, &[undo]), "a\none two\nthree\n");
        assert_eq!(press(&mut editor, &[undo, undo, undo]), "one two\nthree\n");
        let redo = (KeyCode::Char('y'), CTRL);
        assert_eq!(
            press(&mut editor, &[redo, redo, redo, redo]),
            "a\nbone two\nthree\n"
        );
        press(&mut editor, &[undo, undo, undo]);
        assert_eq!(
            press(&mut editor, &[(KeyCode::Backspace, NONE)]),
            "one two\nthree\n"
        );
        assert_eq!(
            press(&mut editor, &[(KeyCode::Delete, NONE)]),
            "ne two\nthree\n"
        );
        press(&mut editor, &[(KeyCode::End, NONE)]);
        assert_eq!(
            press(&mut editor, &[(KeyCode::Char('w'), CTRL)]),
            "ne \nthree\n"
        );
        assert_eq!(press(&mut editor, &[(KeyCode::Delete, NONE)]), "ne three\n");
        assert_eq!(press(&mut editor, &[(KeyCode::Char('k'), CTRL)]), "ne \n");
        assert_eq!(press(&mut editor, &[(KeyCode::Char('u'), CTRL)]), "");
        assert_eq!(press(&mut editor, &[(KeyCode::Tab, NONE)]), "  ");
    }

    #[test]
    fn selects() {
        let mut editor = Editor::new("one\ntwo\nthree");
        let down = (KeyCode::Down, SHIFT);
        assert_eq!(
            press(
                &mut editor,
                &[(KeyCode::Right, NONE), down, (KeyCode::Char('x'), CTRL)]
            ),
            "owo\nthree"
        );
        let paste = (KeyCode::Char('v'), CTRL);
        assert_eq!(
            press(&mut editor, &[(KeyCode::End, CTRL), paste]),
            "owo\nthreene\nt"
        );
        press(
            &mut editor,
            &[
                (KeyCode::Char('l'), CTRL),
                (KeyCode::Char('c'), CTRL),
                (KeyCode::Right, NONE),
            ],
        );
        assert_eq!(press(&mut editor, &[(KeyCode::Char('l'), CTRL)]).len(), 13);
        assert_eq!(typed(&mut editor, "x"), "x");
        assert_eq!(press(&mut editor, &[paste]), "xowo\nthreene\nt");
    }

    #[test]
    fn ends() {
        let mut editor = Editor::new("one");
        for (key, end) in [('s', End::Save), ('q', End::Quit), ('c', End::Quit)] {
            assert!(editor.press(KeyEvent::new(KeyCode::Char(key), CTRL)) == Some(end));
        }
    }

    #[test]
    fn moves_and_draws() {
        let mut editor = Editor::new("one two three\nx\n0123456789\nlast");
        let area = Rect::new(0, 0, 10, 4);
        let mut show = |keys: &[(KeyCode, KeyModifiers)]| {
            press(&mut editor, keys);
            let mut buffer = Buffer::empty(area);
            let cursor = editor.draw(area, &mut buffer);
            let text: String = buffer.content.iter().map(|cell| cell.symbol()).collect();
            let rows: Vec<&str> = (0..3).map(|y| text[y * 10..][..10].trim_end()).collect();
            (rows.join("|"), (cursor.x, cursor.y))
        };
        let (up, down) = ((KeyCode::Up, NONE), (KeyCode::Down, NONE));
        assert_eq!(show(&[]), ("one two|three|x".into(), (0, 0)));
        assert_eq!(show(&[(KeyCode::Right, CTRL)]).1, (3, 0));
        assert_eq!(show(&[down]).1, (3, 1));
        assert_eq!(show(&[down]).1, (1, 2));
        assert_eq!(show(&[down]), ("three|x|0123456789".into(), (3, 2)));
        assert_eq!(
            show(&[(KeyCode::End, NONE)]),
            ("x|0123456789|".into(), (0, 2))
        );
        assert_eq!(show(&[(KeyCode::PageDown, NONE)]).0, "0123456789||last");
        assert_eq!(
            show(&[up, up, up, up, up, up]),
            ("one two|three|x".into(), (0, 0))
        );
        assert_eq!(
            show(&[(KeyCode::End, CTRL), (KeyCode::Left, CTRL)]).1,
            (0, 2)
        );
        for (width, height) in [(1, 1), (2, 5), (0, 0), (3, 1)] {
            let area = Rect::new(0, 0, width, height);
            editor.draw(area, &mut Buffer::empty(area));
        }
    }
}
