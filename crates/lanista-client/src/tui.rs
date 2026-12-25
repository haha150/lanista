//! Full-screen views: the source picker and the built-in editor.

use anyhow::{Context, Result};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyEvent, KeyEventKind};

/// Gives the terminal back as it was, also when a view ends with an error. For a panic, ratatui's hook does that before
/// the message is printed.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

/// Runs a view that uses the whole terminal, until it returns.
pub fn full_screen<T>(view: impl FnOnce(&mut DefaultTerminal) -> Result<T>) -> Result<T> {
    let restore = Restore; // before anything is changed: starting can fail half way
    let mut terminal = ratatui::try_init().context("cannot use the terminal")?;
    let result = view(&mut terminal);
    drop(restore);
    result
}

/// Waits for a key. None: something else happened, such as a new size, and the view must be drawn again.
pub fn next_key() -> Result<Option<KeyEvent>> {
    Ok(match event::read()? {
        // Windows also reports when a key is released
        Event::Key(key) if key.kind != KeyEventKind::Release => Some(key),
        _ => None,
    })
}

/// Whether `next_key` would return at once.
pub fn is_event_waiting() -> Result<bool> {
    Ok(event::poll(std::time::Duration::ZERO)?)
}
