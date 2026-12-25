//! The parts that the dialogs and the form of the installer share. They use the 16 colors that every terminal has, and
//! work on a small one.

use std::io::{self, IsTerminal};

use anyhow::{Context, Result, bail};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use ratatui::{DefaultTerminal, Frame};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub const GOLD: Style = Style::new().fg(Color::Yellow);
pub const DIM: Style = Style::new().fg(Color::DarkGray);

/// Something that fills the terminal until it has an answer.
pub trait View {
    type Answer;
    fn draw(&mut self, frame: &mut Frame);
    fn key(&mut self, key: KeyEvent) -> Option<Self::Answer>;
}

/// The terminal, which is put back when this goes away.
struct Screen(DefaultTerminal);

impl Drop for Screen {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

/// Shows a view and waits for its answer.
pub fn ask<V: View>(view: &mut V) -> Result<V::Answer> {
    if !io::stdout().is_terminal() {
        bail!(
            "The questions of the installer need a terminal. To install without questions, use --no-prompt"
        );
    }
    let mut screen = Screen(ratatui::try_init().context("could not open the terminal")?);
    loop {
        screen.0.draw(|frame| view.draw(frame))?;
        if let Event::Key(key) = event::read()?
            && key.kind != KeyEventKind::Release
            && let Some(answer) = view.key(key)
        {
            return Ok(answer);
        }
    }
}

pub fn is_ctrl(key: KeyEvent, letter: char) -> bool {
    key.code == KeyCode::Char(letter) && key.modifiers.contains(KeyModifiers::CONTROL)
}

/// Two or more buttons on one line.
pub fn buttons(names: &[&str], selected: usize) -> Line<'static> {
    let mut spans = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let style = match index == selected {
            true => Style::new()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
            false => Style::new().fg(Color::White).bg(Color::DarkGray),
        };
        // The marks show the choice also without colors
        let text = if index == selected {
            format!("> {name} <")
        } else {
            format!("  {name}  ")
        };
        spans.extend([Span::styled(text, style), Span::raw("  ")]);
    }
    spans.pop();
    Line::from(spans)
}

/// Breaks a text into lines of at most `width`. Lines that belong to a list item stay under its text.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    for line in text.lines() {
        let content = line.trim_start();
        let mut indent = line.len() - content.len();
        if content.starts_with("- ") {
            indent += 2;
        }
        let indent = if indent * 2 < width {
            " ".repeat(indent)
        } else {
            String::new()
        };
        let mut current = line[..line.len() - content.len()].to_owned();
        let mut empty = true;
        for word in content.split_whitespace() {
            if !empty && current.width() + 1 + word.width() > width {
                lines.push(std::mem::replace(&mut current, indent.clone()));
                empty = true;
            }
            if !empty {
                current.push(' ');
            }
            for c in word.chars() {
                if current.width() + c.width().unwrap_or(0) > width && !current.trim().is_empty() {
                    lines.push(std::mem::replace(&mut current, indent.clone()));
                }
                current.push(c);
            }
            empty = false;
        }
        lines.push(current);
    }
    lines
}

/// A text with two buttons.
pub struct Dialog {
    title: &'static str,
    text: String,
    /// The first one means yes.
    buttons: [&'static str; 2],
    selected: usize,
    scroll: usize,
    /// The text has to be read to its end before a yes. Holds whether that is still to do.
    unread: bool,
    reminder: bool,
    /// Lines of text on the screen, and the largest value of `scroll`; known after drawing.
    page: usize,
    max_scroll: usize,
}

impl Dialog {
    /// A question with "no" selected.
    pub fn warning(text: impl Into<String>, yes: &'static str, no: &'static str) -> Self {
        Self {
            title: "Warning",
            text: text.into(),
            buttons: [yes, no],
            selected: 1,
            scroll: 0,
            unread: false,
            reminder: false,
            page: 1,
            max_scroll: 0,
        }
    }

    /// Something to agree with. "Yes" is selected, but works only after the end of the text was on the screen.
    pub fn agreement(
        title: &'static str,
        text: impl Into<String>,
        yes: &'static str,
        no: &'static str,
    ) -> Self {
        Self {
            title,
            selected: 0,
            unread: true,
            ..Self::warning(text, yes, no)
        }
    }

    fn draw_reminder(frame: &mut Frame, area: Rect) {
        let width = area.width.min(60);
        let mut lines: Vec<Line> = wrap(
            "Sorry, our lawyers made us force you to at least scroll to the bottom of the agreement",
            usize::from(width.saturating_sub(4)),
        )
        .into_iter()
        .map(Line::from)
        .collect();
        lines.extend([Line::default(), buttons(&["Sigh... Fine..."], 0)]);
        let area = centered(area, width, lines.len() as u16 + 2);
        frame.render_widget(Clear, area);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Color::Red);
        frame.render_widget(Paragraph::new(lines).centered().block(block), area);
    }
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let (width, height) = (width.min(area.width), height.min(area.height));
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

impl View for Dialog {
    type Answer = bool;

    fn draw(&mut self, frame: &mut Frame) {
        let screen = frame.area();
        let width = screen.width.min(100);
        let inner = usize::from(width.saturating_sub(4));
        let lines = wrap(&self.text, inner);
        // Under the text: an empty line, the buttons, the help. Around everything: the border
        let area = centered(
            screen,
            width,
            u16::try_from(lines.len() + 5).unwrap_or(u16::MAX),
        );
        self.page = usize::from(area.height.saturating_sub(5)).max(1);
        self.max_scroll = lines.len().saturating_sub(self.page);
        self.scroll = self.scroll.min(self.max_scroll);
        if self.scroll == self.max_scroll {
            self.unread = false;
        }

        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(GOLD);
        frame.render_widget(
            block.title(Line::styled(format!(" {} ", self.title), GOLD)),
            area,
        );
        let row = |y: u16, height: u16| {
            Rect::new(area.x + 2, area.y + y, area.width.saturating_sub(4), height)
                .intersection(area)
        };
        let text: Vec<Line> = lines
            .into_iter()
            .skip(self.scroll)
            .take(self.page)
            .map(Line::from)
            .collect();
        frame.render_widget(Paragraph::new(text), row(1, self.page as u16));
        if self.scroll < self.max_scroll {
            let more = Line::styled(
                format!("↓ {} more lines", self.max_scroll - self.scroll),
                GOLD,
            );
            frame.render_widget(more, row(area.height.saturating_sub(4), 1));
        }
        frame.render_widget(
            buttons(&self.buttons, self.selected).centered(),
            row(area.height.saturating_sub(3), 1),
        );
        let help = "Tab/←→: Switch  Enter: Confirm  Esc: Quit  ↑↓/PgUp/PgDn: Scroll";
        frame.render_widget(
            Line::styled(help, DIM),
            row(area.height.saturating_sub(2), 1),
        );
        if self.reminder {
            Self::draw_reminder(frame, screen);
        }
    }

    fn key(&mut self, key: KeyEvent) -> Option<bool> {
        if is_ctrl(key, 'c') {
            return Some(false);
        }
        if self.reminder {
            self.reminder = !matches!(key.code, KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Esc);
            return None;
        }
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.scroll += 1,
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(self.page),
            KeyCode::PageDown => self.scroll += self.page,
            KeyCode::Home => self.scroll = 0,
            KeyCode::End => self.scroll = self.max_scroll,
            KeyCode::Tab | KeyCode::BackTab => self.selected = 1 - self.selected,
            KeyCode::Left | KeyCode::Char('h') => self.selected = 0,
            KeyCode::Right | KeyCode::Char('l') => self.selected = 1,
            KeyCode::Esc | KeyCode::Char('q') => return Some(false),
            KeyCode::Enter | KeyCode::Char(' ') if self.selected == 1 => return Some(false),
            KeyCode::Enter | KeyCode::Char(' ') if self.unread => self.reminder = true,
            KeyCode::Enter | KeyCode::Char(' ') => return Some(true),
            _ => {}
        }
        None
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    /// Draws a view and returns what is on the screen.
    pub fn screen(view: &mut impl View, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| view.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        let row = |y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        };
        (0..height).map(row).collect::<Vec<_>>().join("\n")
    }

    pub fn press<V: View>(view: &mut V, code: KeyCode) -> Option<V::Answer> {
        view.key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn wrapping() {
        assert_eq!(wrap("one two three", 8), ["one two", "three"]);
        assert_eq!(
            wrap("- one two three\n\nx", 9),
            ["- one two", "  three", "", "x"]
        );
        assert_eq!(wrap("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!(wrap("", 5), Vec::<String>::new());
        for width in 1..40 {
            let lines = wrap("  - a list item with averyveryverylongword in it", width);
            assert!(
                lines.iter().all(|line| line.width() <= width.max(4)),
                "{width}: {lines:?}"
            );
        }
    }

    #[test]
    fn warning() {
        let mut dialog = Dialog::warning("Only on a clean machine", "I Understand", "Bail");
        let text = screen(&mut dialog, 80, 24);
        assert!(
            text.contains("Only on a clean machine") && text.contains("> Bail <"),
            "{text}"
        );
        assert_eq!(
            press(&mut dialog, KeyCode::Enter),
            Some(false),
            "no is the default"
        );
        assert_eq!(press(&mut dialog, KeyCode::Left), None);
        assert_eq!(press(&mut dialog, KeyCode::Enter), Some(true));
        assert_eq!(press(&mut dialog, KeyCode::Esc), Some(false));
        assert_eq!(
            dialog.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(false)
        );
    }

    #[test]
    fn agreement_must_be_read() {
        let text: String = (0..50).map(|n| format!("line {n}\n")).collect();
        let mut dialog = Dialog::agreement("License", text, "Accept", "Decline");
        assert!(screen(&mut dialog, 80, 24).contains("more lines"));
        assert_eq!(press(&mut dialog, KeyCode::Enter), None);
        assert!(screen(&mut dialog, 80, 24).contains("Sigh"));
        assert_eq!(
            press(&mut dialog, KeyCode::Enter),
            None,
            "closes the reminder"
        );
        assert_eq!(press(&mut dialog, KeyCode::End), None);
        assert!(screen(&mut dialog, 80, 24).contains("line 49"));
        assert_eq!(press(&mut dialog, KeyCode::Enter), Some(true));

        let mut short = Dialog::agreement("License", "short", "Accept", "Decline");
        screen(&mut short, 80, 24);
        assert_eq!(press(&mut short, KeyCode::Enter), Some(true));
    }

    #[test]
    fn every_size_works() {
        for width in 1..60 {
            for height in 1..15 {
                let mut dialog =
                    Dialog::agreement("Title", "a text\n".repeat(20), "Accept", "Decline");
                screen(&mut dialog, width, height);
                press(&mut dialog, KeyCode::Enter);
                screen(&mut dialog, width, height);
            }
        }
    }
}
