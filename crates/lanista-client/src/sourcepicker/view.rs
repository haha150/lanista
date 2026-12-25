//! How the picker looks: the source, the search field, the tabs, the rows of the open tab, and the keys.

use chrono::{DateTime, NaiveDateTime, Utc};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::model::{Action, Dependency, Picker, Row, Tab};
use super::{INSTALLED, Scope, UPGRADE_AVAILABLE};

// These colors can be read on light and on dark backgrounds: a program can't ask every terminal which one it has
const GOLD: Style = Style::new().fg(Color::Indexed(136));
const ORANGE: Style = Style::new().fg(Color::Indexed(166));
const GREEN: Style = Style::new().fg(Color::Indexed(28));
const GREY: Style = Style::new().fg(Color::Indexed(243));
const PLAIN: Style = Style::new();
const BOLD: Style = Style::new().add_modifier(Modifier::BOLD);
const DIM: Style = Style::new().add_modifier(Modifier::DIM);
const STRONG_GOLD: Style = GOLD.add_modifier(Modifier::BOLD);
const STRONG_ORANGE: Style = ORANGE.add_modifier(Modifier::BOLD);

const HINT: &str =
    "[/] search · [space] toggle · [a] all in tab · [tab] switch · [enter] install · [q] quit";
const MIN_ROWS: usize = 3;
const VERSION_COLUMN: usize = 18;

type Text = Line<'static>;

fn span(text: impl Into<String>, style: Style) -> Span<'static> {
    Span::styled(text.into(), style)
}

/// All lines, at most `height`. When there is little room, the lines above the rows go first.
pub fn screen(picker: &Picker, width: usize, height: usize) -> Vec<Text> {
    let mut top = header(picker, width);
    let mut bottom = footer(picker);
    if bottom.len() + MIN_ROWS > height {
        bottom.drain(..(bottom.len() + MIN_ROWS - height).min(bottom.len()));
    }
    let room = height - bottom.len();
    let (rows, cursor) = panel(picker, width);
    let rows = window(
        rows,
        cursor,
        room.saturating_sub(top.len()).max(MIN_ROWS.min(room)),
    );
    top.drain(..(top.len() + rows.len()).saturating_sub(room).min(top.len()));
    let lines = top.into_iter().chain(rows).chain(bottom);
    lines.map(|line| truncate(line, width)).collect()
}

fn header(picker: &Picker, width: usize) -> Vec<Text> {
    let catalog = picker.catalog;
    let mut lines = vec![Line::from(span(&catalog.source_name, STRONG_GOLD))];
    let description = catalog.description.trim();
    lines.extend(
        wrap(description, width * 4 / 5, 3)
            .into_iter()
            .map(Line::from),
    );
    if let Some(age) = age(&catalog.last_synced_at, Utc::now()) {
        let verb = if catalog.source_type == "upload" {
            "Uploaded"
        } else {
            "Synced"
        };
        lines.push(span(format!("{verb} {age}"), DIM).into());
    }
    lines.push(Line::default());
    if picker.searching || !picker.filter.is_empty() {
        lines.extend(search_field(picker, width));
        lines.push(Line::default());
    }
    lines.push(tabs(picker));
    lines.push(Line::default());
    lines
}

/// About a third of the width, in a box.
fn search_field(picker: &Picker, width: usize) -> [Text; 3] {
    let inner = (width / 3).min(width.saturating_sub(2)).max(20);
    let room = inner - 5; // a space on both sides, and the sign with its space
    let (border, content) = if picker.searching {
        let (before, under, after) = picker.search.visible(room);
        let empty = before.is_empty() && under == ' ' && after.is_empty();
        let cursor = Style::new().add_modifier(Modifier::REVERSED);
        let content = if empty {
            vec![span("s", cursor.patch(DIM)), span("earch...", DIM)]
        } else {
            vec![span(before, PLAIN), span(under, cursor), span(after, PLAIN)]
        };
        (GOLD, content)
    } else {
        (GREY, vec![span(&picker.filter, DIM)])
    };
    let content = truncate(Line::from(content), room);
    let gap = " ".repeat(room - content.width());
    let edge = |left: &str, right: &str| {
        Line::from(span(format!("{left}{}{right}", "─".repeat(inner)), border))
    };
    let mut line = vec![span("│", border), span(" 🔍 ", PLAIN)];
    line.extend(content.spans);
    line.extend([span(gap + " ", PLAIN), span("│", border)]);
    [edge("┌", "┐"), Line::from(line), edge("└", "┘")]
}

/// The tabs with how many of their rows are checked. With a filter, only the rows that match count.
fn tabs(picker: &Picker) -> Text {
    let mut spans = vec![span("  ", PLAIN)];
    for tab in picker.visible_tabs() {
        let rows: Vec<Row> = tab
            .sections()
            .iter()
            .flat_map(|&s| picker.rows(s))
            .collect();
        if spans.len() > 1 {
            spans.push(span(" │ ", DIM));
        }
        let style = if tab == picker.tab { STRONG_GOLD } else { DIM };
        let checked = count_checked(picker, &rows);
        spans.push(span(
            format!("{} {checked}/{}", tab.title(), rows.len()),
            style,
        ));
    }
    spans.into()
}

fn count_checked(picker: &Picker, rows: &[Row]) -> usize {
    let checked = rows
        .iter()
        .filter(|row| picker.is_checked(row.section, row.id));
    checked.count()
}

fn footer(picker: &Picker) -> Vec<Text> {
    let options = picker.options;
    let dependencies = picker.all_dependencies();
    let mut lines = vec![];
    let is_old = |d| {
        matches!(
            picker.action(d),
            Some(Action::Upgrade | Action::UpgradeAvailable)
        )
    };
    if dependencies.iter().any(is_old) {
        let outcome = if options.force {
            "force is on — install will overwrite it"
        } else {
            "force to overwrite it"
        };
        let text = format!(
            " a selected blueprint needs a newer version than your {} install · [f] {outcome}",
            picker.target_scope()
        );
        lines.push(vec![span("△", ORANGE), span(text, DIM)].into());
    }
    if !options.no_deps && dependencies.iter().any(|d| d.conflicting_pins) {
        let text = " conflicting version pins across the responsible blueprints — ansible-galaxy will install only one; \
                    drop a blueprint to disambiguate";
        lines.push(vec![span("△", ORANGE), span(text, DIM)].into());
    }
    lines.push(Line::default());
    lines.push(hint());
    let switch = |on: bool, color: Style| {
        if on {
            span("on", color)
        } else {
            span("off", GREY)
        }
    };
    lines.push(Line::from(vec![
        span("[g]", BOLD),
        span(" global: ", GREY),
        switch(options.global, STRONG_GOLD),
        span(" · ", GREY),
        span("[f]", BOLD),
        span(" force overwrite: ", GREY),
        switch(options.force, STRONG_ORANGE),
        span(" · ", GREY),
        span("[d]", BOLD),
        span(" skip deps: ", GREY),
        switch(options.no_deps, STRONG_ORANGE),
    ]));
    lines
}

/// The keys in bold.
fn hint() -> Text {
    let parts = HINT.split_inclusive(']').flat_map(|part| {
        let (label, key) = part.split_at(part.find('[').unwrap_or(part.len()));
        [span(label, GREY), span(key, BOLD)]
    });
    parts.collect()
}

/// The part of the lines around the cursor that fits, with a note where lines are missing.
fn window(mut lines: Vec<Text>, cursor: usize, height: usize) -> Vec<Text> {
    if lines.len() <= height {
        return lines;
    }
    let below = lines.len() - height;
    let from = cursor.saturating_sub(height / 2).min(below);
    let below = below - from;
    lines.drain(..from);
    lines.truncate(height);
    // With only one or two lines, the row under the cursor is more important
    if height >= MIN_ROWS {
        if from > 0 {
            lines[0] = span(format!("  ↑ {from} more"), DIM).into();
        }
        if below > 0 {
            lines[height - 1] = span(format!("  ↓ {below} more"), DIM).into();
        }
    }
    lines
}

/// The rows of the open tab, and the line of the cursor.
fn panel(picker: &Picker, width: usize) -> (Vec<Text>, usize) {
    let (mut lines, mut cursor) = (vec![], 0);
    let sections = picker.tab.sections();
    for &section in sections {
        let rows = picker.rows(section);
        if rows.is_empty() {
            continue;
        }
        let is_active = section == picker.section;
        if sections.len() > 1 {
            let checked = count_checked(picker, &rows);
            let title = format!("─ {} ({checked}/{}) ─", section.title(), rows.len());
            lines.push(span(title, if is_active { BOLD } else { DIM }).into());
        }
        for (at, row) in rows.iter().enumerate() {
            let is_current = is_active && at == picker.cursor(section);
            if is_current {
                cursor = lines.len();
            }
            lines.extend(row_lines(picker, row, is_current, width));
        }
        if sections.len() > 1 {
            lines.push(Line::default());
        }
    }
    if lines.is_empty() {
        lines.push(span("  (no matches in this tab)", DIM).into());
    }
    if picker.tab == Tab::Blueprints {
        lines.extend(dependencies(picker));
    }
    (lines, cursor)
}

/// "> [x] name   version   state", and for the row under the cursor its description.
fn row_lines(picker: &Picker, row: &Row, is_current: bool, width: usize) -> Vec<Text> {
    let is_implied = picker.is_implied(row);
    let mark = if is_current { "> " } else { "  " };
    let checkbox = if picker.is_checked(row.section, row.id) {
        span("[x]", GOLD)
    } else if is_implied {
        span("[-]", GOLD)
    } else {
        span("[ ]", PLAIN)
    };
    let prefix = vec![span(mark, STRONG_GOLD), checkbox, span(" ", PLAIN)];
    let mut detail = state(row.state, row.version, row.installed_version, row.scopes);
    if is_implied && let Some(parents) = parents(row.required_by) {
        detail.push(span(format!("  {parents}"), PLAIN));
    }

    let detail_width = Line::from(detail.clone()).width();
    let label_width = width
        .saturating_sub(6 + VERSION_COLUMN + 1 + detail_width + 1)
        .clamp(20, 60);
    let rest = |label: &str| {
        let version = pad(&shown_version(row.version), VERSION_COLUMN);
        let mut spans = vec![span(
            format!("{} {version} ", pad(label, label_width)),
            PLAIN,
        )];
        spans.extend(detail);
        spans
    };
    let mut lines: Vec<Text> = if row.label.width() <= label_width {
        vec![[prefix, rest(row.label)].concat().into()]
    } else {
        // A long name gets a line for itself
        let first = [prefix, vec![span(row.label, PLAIN)]].concat();
        vec![
            first.into(),
            [vec![span("      ", PLAIN)], rest("")].concat().into(),
        ]
    };
    if is_current {
        let room = ((width * 4 / 5).saturating_sub(6) * 4 / 5).max(10);
        let description = wrap(row.description.trim(), room, 5);
        lines.extend(
            description
                .iter()
                .map(|line| span(format!("      {line}"), DIM).into()),
        );
    }
    lines
}

/// What the blueprints need from elsewhere, with what an install would change.
fn dependencies(picker: &Picker) -> Vec<Text> {
    let (roles, collections) = (picker.dependent_roles(), picker.dependent_collections());
    let total = roles.len() + collections.len();
    if total == 0 {
        return vec![];
    }
    let changes = roles
        .iter()
        .chain(&collections)
        .filter(|d| {
            picker
                .action(d)
                .is_some_and(|action| action != Action::UpgradeAvailable)
        })
        .count();
    let mut title = vec![span(format!("ANSIBLE DEPENDENCIES {total}"), PLAIN)];
    if picker.options.no_deps {
        title.extend([
            span(" · ", DIM),
            span("skipped", STRONG_ORANGE),
            span(" — [d] skip deps is on", DIM),
        ]);
    } else if changes > 0 {
        let noun = if changes == 1 { "change" } else { "changes" };
        title.extend([
            span(" · ", DIM),
            span(format!("{changes} {noun} on install"), STRONG_GOLD),
        ]);
    }
    let mut lines = vec![Line::default(), title.into()];
    for (title, list) in [("ROLES", roles), ("COLLECTIONS", collections)] {
        if !list.is_empty() {
            lines.push(span(format!("  {title} {}", list.len()), DIM).into());
            lines.extend(dependency_lines(picker, &list));
        }
    }
    lines
}

fn dependency_lines(picker: &Picker, list: &[Dependency]) -> Vec<Text> {
    let name = |d: &Dependency| match shown_version(&d.version) {
        version if version.is_empty() => d.label.to_owned(),
        version if d.conflicting_pins => format!("{} △ {version}", d.label),
        version => format!("{} {version}", d.label),
    };
    let widest = list
        .iter()
        .map(|d| name(d).width())
        .max()
        .unwrap_or(0)
        .min(60);
    let mut lines = vec![];
    for dependency in list {
        let copies = copies(picker, dependency);
        let mut line = vec![span(format!("    · {}", name(dependency)), PLAIN)];
        if copies.is_empty() {
            line[0] = span(format!("    · {}  ", pad(&name(dependency), widest)), PLAIN);
            line.extend(state(
                dependency.state,
                &dependency.version,
                dependency.installed_version,
                &[],
            ));
        }
        if let Some(parents) = parents(&dependency.required_by) {
            line.push(span(format!("  {parents}"), PLAIN));
        }
        lines.push(line.into());
        lines.extend(copies.into_iter().map(|copy| {
            let indent = vec![span("        ", PLAIN)];
            Line::from([indent, copy].concat())
        }));
    }
    lines
}

/// One line for each installed copy, and one for a copy that an install would add. The copy that an install would
/// replace says so.
fn copies(picker: &Picker, dependency: &Dependency) -> Vec<Vec<Span<'static>>> {
    let action = picker.action(dependency);
    let target = picker.target_scope();
    let version = shown_version(&dependency.version);
    let mut lines: Vec<Vec<Span>> = dependency
        .scopes
        .iter()
        .map(|copy| {
            let mut line = tag(copy);
            let needs = span(format!(" (needs {version})"), DIM);
            match action.filter(|_| copy.scope == target) {
                Some(Action::Reinstall) => {
                    line.extend([span(" · ", DIM), span("WILL REINSTALL", STRONG_GOLD)]);
                }
                Some(Action::Upgrade) => {
                    line.extend([span(" · ", DIM), span("WILL UPGRADE", STRONG_ORANGE)]);
                    if !version.is_empty() {
                        line.push(span(format!(" → {version}"), DIM));
                    }
                }
                other => {
                    if copy.state == UPGRADE_AVAILABLE && !version.is_empty() {
                        line.push(needs);
                    }
                    if other == Some(Action::UpgradeAvailable) {
                        line.extend([span(" · ", DIM), span("UPGRADE AVAILABLE", ORANGE)]);
                    }
                }
            }
            line
        })
        .collect();
    if action == Some(Action::Install) {
        let mut line = vec![
            span(format!("○ {target} · "), DIM),
            span("WILL INSTALL", STRONG_GOLD),
        ];
        if !version.is_empty() {
            line.push(span(format!(" {version}"), DIM));
        }
        lines.push(line);
    }
    lines
}

/// One installed copy: "● global v1.6.0".
fn tag(copy: &Scope) -> Vec<Span<'static>> {
    let (sign, color) = if copy.state == UPGRADE_AVAILABLE {
        ("△", ORANGE)
    } else {
        ("●", GREEN)
    };
    let mut spans = vec![span(format!("{sign} {}", copy.scope), color)];
    if !copy.version.is_empty() {
        spans.push(span(format!(" {}", shown_version(&copy.version)), DIM));
    }
    spans
}

/// Whether something is installed. Where it matters, for each copy.
fn state(state: &str, version: &str, installed: &str, scopes: &[Scope]) -> Vec<Span<'static>> {
    if !scopes.is_empty() {
        let tags: Vec<_> = scopes.iter().map(tag).collect();
        return tags.join(&span(" · ", DIM));
    }
    match state {
        INSTALLED => vec![span("● installed", GREEN)],
        UPGRADE_AVAILABLE => {
            let text = format!("↑ installed {}", shown_version(installed));
            let mut spans = vec![span(text.trim_end(), ORANGE)];
            if !version.is_empty() {
                spans.push(span(format!(" (needs {})", shown_version(version)), DIM));
            }
            spans
        }
        _ => vec![span("○ not installed", DIM)],
    }
}

/// "v1.2.0" for a number. A Git branch or a condition such as ">=1.0" stays as it is.
fn shown_version(version: &str) -> String {
    if version.starts_with(|c: char| c.is_ascii_digit()) {
        format!("v{version}")
    } else {
        version.to_owned()
    }
}

/// The blueprints that something comes with: "← GOAD +2".
fn parents<S: AsRef<str>>(names: &[S]) -> Option<String> {
    let first = names.first()?.as_ref();
    Some(match names.len() - 1 {
        0 => format!("← {first}"),
        more => format!("← {first} +{more}"),
    })
}

/// How long ago a time of the server was. None: there is no time.
fn age(time: &str, now: DateTime<Utc>) -> Option<String> {
    let time = DateTime::parse_from_rfc3339(time)
        .map(|time| time.to_utc())
        .or_else(|_| {
            NaiveDateTime::parse_from_str(time, "%Y-%m-%d %H:%M:%S%.3fZ").map(|time| time.and_utc())
        })
        .ok()?;
    let minutes = (now - time).num_minutes();
    Some(match minutes {
        ..1 => "just now".to_owned(),
        1..60 => format!("{minutes}m ago"),
        60..1440 => format!("{}h ago", minutes / 60),
        1440..43200 => format!("{}d ago", minutes / 1440),
        _ => time.format("%Y-%m-%d").to_string(),
    })
}

fn pad(text: &str, width: usize) -> String {
    text.to_owned() + &" ".repeat(width.saturating_sub(text.width()))
}

fn truncate(line: Text, width: usize) -> Text {
    if line.width() <= width {
        return line;
    }
    let mut room = width.saturating_sub(1);
    let mut spans = vec![];
    for part in line.spans {
        let mut fits = String::new();
        for c in part.content.chars() {
            let needs = c.width().unwrap_or(0);
            if needs > room {
                fits.extend((width > 0).then_some('…'));
                spans.push(span(fits, part.style));
                return spans.into();
            }
            room -= needs;
            fits.push(c);
        }
        spans.push(span(fits, part.style));
    }
    spans.into()
}

/// Breaks a text between words into at most `max` lines.
fn wrap(text: &str, width: usize, max: usize) -> Vec<String> {
    let mut lines = vec![];
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            if !line.is_empty() && line.width() + 1 + word.width() > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line += word;
        }
        lines.push(line);
    }
    if lines.len() > max {
        lines.truncate(max);
        if let Some(last) = lines.last_mut() {
            last.push('…');
            *last = truncate(Line::from(std::mem::take(last)), width).to_string();
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::KeyCode;

    use super::super::Options;
    use super::super::testing::catalog;
    use super::*;

    fn shown(keys: &str, width: usize, height: usize) -> String {
        let catalog = catalog();
        let mut picker = Picker::new(&catalog, Options::default());
        for key in keys.chars() {
            picker.press(
                if key == '\n' {
                    KeyCode::Enter
                } else {
                    KeyCode::Char(key)
                }
                .into(),
            );
        }
        let lines = screen(&picker, width, height);
        assert!(lines.len() <= height && lines.iter().all(|line| line.width() <= width));
        let lines: Vec<String> = (lines.iter())
            .map(|line| line.to_string().trim_end().to_owned())
            .collect();
        lines.join("\n")
    }

    #[test]
    fn blueprints() {
        let want = "\
Community
Blueprints and templates that people share.

  Blueprints 1/3 │ Templates 0/2 │ Ansible 0/3

> [x] GOAD                                                        v3.0.0             ○ not installed
      Game of Active Directory
  [ ] Elastic                                   v1.2.0             ↑ installed v1.1.0 (needs v1.2.0)
  [ ] Mini lab                                                                        ● installed

ANSIBLE DEPENDENCIES 3 · 1 change on install
  ROLES 2
    · geerlingguy.docker △ v7.0.0 / 6.0.0  ← GOAD +1
        △ user v6.0.0 (needs v7.0.0 / 6.0.0) · UPGRADE AVAILABLE
    · paid.role                            ● installed  ← Mini lab
  COLLECTIONS 1
    · community.windows  ← GOAD
        ○ user · WILL INSTALL
△ a selected blueprint needs a newer version than your user install · [f] force to overwrite it
△ conflicting version pins across the responsible blueprints — ansible-galaxy will install only one…

[/] search · [space] toggle · [a] all in tab · [tab] switch · [enter] install · [q] quit
[g] global: off · [f] force overwrite: off · [d] skip deps: off";
        assert_eq!(shown(" ", 100, 50), want);
        let force = shown(" f", 100, 50);
        assert!(
            force.contains("△ user v6.0.0 · WILL UPGRADE → v7.0.0 / 6.0.0"),
            "{force}"
        );
        assert!(
            force.contains("DEPENDENCIES 3 · 2 changes on install"),
            "{force}"
        );
        let skipped = shown(" d", 100, 50);
        assert!(skipped.contains("skipped — [d] skip deps is on") && !skipped.contains("WILL"));
        assert!(!skipped.contains("conflicting"), "{skipped}");
    }

    #[test]
    fn ansible() {
        let all = shown(" 3", 100, 50);
        for want in [
            "─ Roles (0/1) ─\n> [-] ad_setup ",
            "● global v1.6.0 · △ user v1.5.0\n      Prepares a domain\n",
            "─ Collections (0/2) ─\n  [-] own.tools ",
            "  [ ] own.more ",
        ] {
            assert!(all.contains(want), "{want}\n{all}");
        }
        assert!(
            shown(" 2", 100, 50).contains("[-] win2019") && shown(" 2", 100, 50).contains("← goad")
        );
    }

    #[test]
    fn search() {
        let typing = shown("/goad", 90, 50);
        assert!(
            typing.contains(&format!(
                "\n┌{0}┐\n│ 🔍 goad{1}│\n└{0}┘\n",
                "─".repeat(30),
                " ".repeat(22)
            )),
            "{typing}"
        );
        assert!(
            typing.contains("Blueprints 0/1 │ Templates 0/0 │ Ansible 0/0"),
            "{typing}"
        );
        assert!(shown("/", 90, 50).contains("🔍 search..."));
        let done = shown("/zzz\n", 90, 50);
        assert!(
            done.contains("│ 🔍 zzz ") && done.contains("(no matches in this tab)"),
            "{done}"
        );
    }

    #[test]
    fn small_terminals() {
        for width in [1, 7, 20, 40] {
            for height in 0..30 {
                shown(" fg", width, height);
                shown("3/o", width, height);
            }
        }
        for height in [1, 2, 3, 4, 6, 12] {
            let small = shown("jj", 80, height);
            assert!(small.contains("> [ ] Mini lab"), "{height}:\n{small}");
        }
        let small = shown("jj", 80, 12);
        assert!(
            small.starts_with("Community\n") && small.ends_with("skip deps: off"),
            "{small}"
        );
        assert!(small.contains("↓ "), "{small}");
        let narrow = shown("", 40, 50);
        assert!(narrow.contains("> [ ] GOAD"), "{narrow}");
    }

    #[test]
    fn long_names() {
        let mut catalog = catalog();
        catalog.templates[0].name = "a-template-with-a-very-long-name".into();
        let mut picker = Picker::new(&catalog, Options::default());
        picker.press(KeyCode::Char('2').into());
        let lines = screen(&picker, 62, 30);
        let at = lines
            .iter()
            .position(|line| line.to_string().ends_with("very-long-name"))
            .unwrap();
        assert!(lines[at + 1].to_string().trim() == "○ not installed");
    }

    #[test]
    fn ages() {
        let now = DateTime::parse_from_rfc3339("2026-03-01T12:00:00Z")
            .unwrap()
            .to_utc();
        for (time, want) in [
            ("", None),
            ("yesterday", None),
            ("2026-03-01T11:59:30Z", Some("just now")),
            ("2026-03-01T12:05:00Z", Some("just now")),
            ("2026-03-01 11:15:00.123Z", Some("44m ago")),
            ("2026-03-01T08:00:00+01:00", Some("5h ago")),
            ("2026-02-20T12:00:00Z", Some("9d ago")),
            ("2025-12-24T12:00:00Z", Some("2025-12-24")),
        ] {
            assert_eq!(age(time, now).as_deref(), want, "{time}");
        }
    }

    #[test]
    fn wraps() {
        assert_eq!(wrap("a bc def g", 5, 3), ["a bc", "def g"]);
        assert_eq!(wrap("one two three four", 5, 2), ["one", "two…"]);
        assert_eq!(wrap("one\ntwo", 10, 3), ["one", "two"]);
        assert!(wrap("", 5, 3).is_empty());
        assert_eq!(truncate(Line::from("🔍🔍🔍"), 4).to_string(), "🔍…");
    }
}
