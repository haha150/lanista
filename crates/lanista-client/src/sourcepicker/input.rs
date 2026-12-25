//! A line of text that the user types: the search field.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const MAX_LENGTH: usize = 64;

#[derive(Default)]
pub struct Input {
    chars: Vec<char>,
    /// Before which character the cursor is.
    cursor: usize,
}

impl Input {
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn clear(&mut self) {
        *self = Input::default();
    }

    /// The part that fits into `width` columns: before the cursor, under it, and after it.
    pub fn visible(&self, width: usize) -> (String, char, String) {
        let from = (self.cursor + 1).saturating_sub(width);
        let to = self.chars.len().min(from + width);
        let part =
            |from: usize, to: usize| self.chars.get(from..to).unwrap_or(&[]).iter().collect();
        (
            part(from, self.cursor),
            self.chars.get(self.cursor).copied().unwrap_or(' '),
            part(self.cursor + 1, to),
        )
    }

    fn word_start(&self) -> usize {
        let before = &self.chars[..self.cursor];
        let word = before.iter().rposition(|c| !c.is_whitespace());
        word.and_then(|end| before[..end].iter().rposition(|c| c.is_whitespace()))
            .map_or(0, |space| space + 1)
    }

    fn word_end(&self) -> usize {
        let after = &self.chars[self.cursor..];
        let start = after.iter().position(|c| !c.is_whitespace()).unwrap_or(0);
        let length = after[start..].iter().position(|c| c.is_whitespace());
        length.map_or(self.chars.len(), |length| self.cursor + start + length)
    }

    fn delete(&mut self, from: usize, to: usize) {
        self.chars.drain(from..to.min(self.chars.len()));
        self.cursor = from;
    }

    /// The keys are those of a shell.
    pub fn press(&mut self, key: KeyEvent) {
        let (cursor, end) = (self.cursor, self.chars.len());
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Left if ctrl || alt => self.cursor = self.word_start(),
            KeyCode::Right if ctrl || alt => self.cursor = self.word_end(),
            KeyCode::Char('b') if alt => self.cursor = self.word_start(),
            KeyCode::Char('f') if alt => self.cursor = self.word_end(),
            KeyCode::Char('d') if alt => self.delete(cursor, self.word_end()),
            KeyCode::Char('w') if ctrl => self.delete(self.word_start(), cursor),
            KeyCode::Backspace if alt => self.delete(self.word_start(), cursor),
            KeyCode::Char('u') if ctrl => self.delete(0, cursor),
            KeyCode::Char('k') if ctrl => self.delete(cursor, end),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = end,
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = end,
            KeyCode::Left => self.cursor = cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = end.min(cursor + 1),
            KeyCode::Char('b') if ctrl => self.cursor = cursor.saturating_sub(1),
            KeyCode::Char('f') if ctrl => self.cursor = end.min(cursor + 1),
            KeyCode::Backspace => self.delete(cursor.saturating_sub(1), cursor),
            KeyCode::Char('h') if ctrl => self.delete(cursor.saturating_sub(1), cursor),
            KeyCode::Delete => self.delete(cursor, cursor + 1),
            KeyCode::Char('d') if ctrl => self.delete(cursor, cursor + 1),
            // Some keyboards make characters like @ with Ctrl and Alt together
            KeyCode::Char(c) if ctrl == alt && end < MAX_LENGTH => {
                self.chars.insert(cursor, c);
                self.cursor += 1;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits() {
        let mut input = Input::default();
        let mut press = |code: KeyCode, modifiers| {
            input.press(KeyEvent::new(code, modifiers));
            input.text()
        };
        let (none, ctrl, alt) = (KeyModifiers::NONE, KeyModifiers::CONTROL, KeyModifiers::ALT);
        for c in "one two  ".chars() {
            press(KeyCode::Char(c), none);
        }
        assert_eq!(press(KeyCode::Char('w'), ctrl), "one ");
        press(KeyCode::Home, none);
        press(KeyCode::Backspace, none);
        press(KeyCode::Char('X'), KeyModifiers::SHIFT);
        assert_eq!(press(KeyCode::Delete, none), "Xne ");
        assert_eq!(press(KeyCode::Char('x'), ctrl), "Xne ");
        press(KeyCode::Right, alt);
        assert_eq!(press(KeyCode::Char('k'), ctrl), "Xne");
        press(KeyCode::Left, none);
        assert_eq!(press(KeyCode::Char('u'), ctrl), "e");
        press(KeyCode::Delete, none);
        assert_eq!(press(KeyCode::Delete, none), "");
        for _ in 0..70 {
            press(KeyCode::Char('ü'), none);
        }
        assert_eq!(input.text().chars().count(), 64);
    }

    #[test]
    fn scrolls() {
        let mut input = Input::default();
        assert_eq!(input.visible(4), (String::new(), ' ', String::new()));
        for c in "abcdef".chars() {
            input.press(KeyCode::Char(c).into());
        }
        assert_eq!(input.visible(4), ("def".into(), ' ', String::new()));
        input.press(KeyCode::Home.into());
        assert_eq!(input.visible(4), (String::new(), 'a', "bcd".into()));
    }
}
