//! Plain text tables for the terminal.

use std::sync::LazyLock;

use regex::Regex;
use unicode_width::UnicodeWidthStr;

/// How the text of a column is placed. The default puts numbers on the right and text on the left.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Align {
    #[default]
    Auto,
    Center,
    Left,
}

pub const BOLD: u8 = 1;
pub const BLACK: u8 = 30;
pub const GREEN: u8 = 32;
pub const YELLOW: u8 = 33;
pub const BRIGHT_RED: u8 = 91;
pub const ON_BLACK: u8 = 40;
pub const ON_GREEN: u8 = 42;

/// The color codes of one cell; none leaves the text as it is.
pub type Colors = &'static [u8];

/// Longer text is spread over several lines, unless `no_wrap` is used.
const WRAP_WIDTH: usize = 30;

static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^-?(\d{1,3}(,\d{3})+|\d+)(\.\d+)?%?$").expect("fixed pattern"));
static ESCAPES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1b(\[[0-9;:?]*[ -/]*[@-~]|\][^\x07\x1b]*(\x07|\x1b\\))").expect("fixed pattern")
});

/// The width on the screen, without color codes.
pub fn width(text: &str) -> usize {
    ESCAPES.replace_all(text, "").width()
}

struct Row {
    cells: Vec<String>,
    colors: Vec<Colors>,
}

/// Collects rows; `print` shows them.
pub struct Table {
    header: Vec<String>,
    rows: Vec<Row>,
    align: Align,
    aligns: Vec<Align>,
    wrap: bool,
}

impl Table {
    pub fn new<S: Into<String>>(header: impl IntoIterator<Item = S>) -> Self {
        Table {
            header: header.into_iter().map(Into::into).collect(),
            rows: vec![],
            align: Align::Auto,
            aligns: vec![],
            wrap: true,
        }
    }

    /// For all columns that `aligns` does not set.
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    pub fn aligns(mut self, aligns: &[Align]) -> Self {
        self.aligns = aligns.to_vec();
        self
    }

    /// Keeps cells as they are; a line break in the text starts a new line.
    pub fn no_wrap(mut self) -> Self {
        self.wrap = false;
        self
    }

    pub fn row<S: Into<String>>(&mut self, cells: impl IntoIterator<Item = S>) {
        self.colored_row(cells, &[]);
    }

    pub fn colored_row<S: Into<String>>(
        &mut self,
        cells: impl IntoIterator<Item = S>,
        colors: &[Colors],
    ) {
        self.rows.push(Row {
            cells: cells.into_iter().map(Into::into).collect(),
            colors: colors.to_vec(),
        });
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn lines(&self, cell: &str) -> Vec<String> {
        if !self.wrap {
            return cell.split('\n').map(str::to_owned).collect();
        }
        // Never break inside a word, such as a path
        let longest = cell
            .split_whitespace()
            .map(width)
            .max()
            .unwrap_or(0)
            .max(WRAP_WIDTH);
        let (mut out, mut line) = (vec![], String::new());
        for word in cell.split_whitespace() {
            if !line.is_empty() {
                if width(&line) + 1 + width(word) > longest {
                    out.push(std::mem::take(&mut line));
                } else {
                    line.push(' ');
                }
            }
            line += word;
        }
        out.push(line);
        out
    }

    pub fn render(&self) -> String {
        let columns = self
            .rows
            .iter()
            .map(|r| r.cells.len())
            .max()
            .unwrap_or(0)
            .max(self.header.len());
        if columns == 0 {
            return String::new();
        }
        let header: Vec<String> = self
            .header
            .iter()
            .map(|name| name.replace('_', " ").to_uppercase())
            .collect();
        let mut widths = vec![0; columns];
        for (w, name) in widths.iter_mut().zip(&header) {
            *w = width(name);
        }
        let rows: Vec<Vec<Vec<String>>> = self
            .rows
            .iter()
            .map(|r| r.cells.iter().map(|cell| self.lines(cell)).collect())
            .collect();
        for row in &rows {
            for (w, cell) in widths.iter_mut().zip(row) {
                *w = cell
                    .iter()
                    .map(|line| width(line))
                    .max()
                    .unwrap_or(0)
                    .max(*w);
            }
        }

        let border = widths
            .iter()
            .fold("+".to_owned(), |b, w| b + &"-".repeat(w + 2) + "+")
            + "\n";
        let mut out = border.clone();
        if !header.is_empty() {
            for (c, w) in widths.iter().enumerate() {
                let name = header.get(c).map_or("", String::as_str);
                out += &format!("| {} ", place(name, *w, Align::Center));
            }
            out += "|\n";
            out += &border;
        }
        for (cells, row) in rows.iter().zip(&self.rows) {
            for n in 0..cells.iter().map(Vec::len).max().unwrap_or(0).max(1) {
                for (c, w) in widths.iter().enumerate() {
                    let text = cells
                        .get(c)
                        .and_then(|lines| lines.get(n))
                        .map_or("", String::as_str);
                    let align = self.aligns.get(c).copied().unwrap_or(self.align);
                    let colors = row.colors.get(c).copied().unwrap_or_default();
                    out += &format!("| {} ", tint(&place(text, *w, align), colors));
                }
                out += "|\n";
            }
        }
        if !rows.is_empty() {
            out += &border;
        }
        out
    }

    pub fn print(&self) {
        crate::out!("{}", self.render());
    }
}

fn place(text: &str, to: usize, align: Align) -> String {
    let gap = to.saturating_sub(width(text));
    let left = match align {
        Align::Center => gap / 2,
        Align::Auto if NUMBER.is_match(text.trim()) => gap,
        _ => 0,
    };
    " ".repeat(left) + text + &" ".repeat(gap - left)
}

fn tint(text: &str, colors: Colors) -> String {
    if colors.is_empty() {
        return text.to_owned();
    }
    let codes: Vec<String> = colors.iter().map(u8::to_string).collect();
    format!("\x1b[{}m{text}\x1b[0m", codes.join(";"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table() {
        let mut table = Table::new(["id", "vm_name"]);
        table.row(["101", "a name with so many words that it wraps"]);
        table.colored_row(["7%", "é"], &[&[BLACK, BOLD, ON_GREEN], &[]]);
        let want = "+-----+--------------------------------+\n| ID  |            VM NAME             |\n+-----+--------------------------------+\n\
            | 101 | a name with so many words that |\n|     | it wraps                       |\n\
            | \x1b[30;1;42m 7%\x1b[0m | é                              |\n+-----+--------------------------------+\n";
        assert_eq!(table.render(), want);
    }

    #[test]
    fn widths_and_empty_tables() {
        assert_eq!(width("\x1b[31m✅ BUILT\x1b[0m"), 8);
        assert_eq!(Table::new(["A"]).render(), "+---+\n| A |\n+---+\n");
        assert_eq!(Table::new([""; 0]).render(), "");
    }
}
