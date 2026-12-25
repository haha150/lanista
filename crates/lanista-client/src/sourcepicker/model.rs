//! What the picker knows and what keys do: rows, selection, filter and dependencies.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::input::Input;
use super::{Catalog, INSTALLED, Item, Options, Scope, Selection, UPGRADE_AVAILABLE, is_present};

/// A list of things that can be checked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Section {
    Blueprints,
    Templates,
    Roles,
    Collections,
}

use Section::{Blueprints, Collections, Roles, Templates};

impl Section {
    const ALL: [Section; 4] = [Blueprints, Templates, Roles, Collections];

    pub fn title(self) -> &'static str {
        match self {
            Blueprints => "Blueprints",
            Templates => "Templates",
            Roles => "Roles",
            Collections => "Collections",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tab {
    Blueprints,
    Templates,
    Ansible,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::Blueprints, Tab::Templates, Tab::Ansible];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Blueprints => "Blueprints",
            Tab::Templates => "Templates",
            Tab::Ansible => "Ansible",
        }
    }

    pub fn sections(self) -> &'static [Section] {
        match self {
            Tab::Blueprints => &[Blueprints],
            Tab::Templates => &[Templates],
            Tab::Ansible => &[Roles, Collections],
        }
    }
}

/// One line that can be checked.
pub struct Row<'a> {
    pub section: Section,
    /// The ID of a blueprint, or the name of anything else.
    pub id: &'a str,
    pub label: &'a str,
    pub description: &'a str,
    pub version: &'a str,
    pub state: &'a str,
    pub installed_version: &'a str,
    pub scopes: &'a [Scope],
    pub required_by: &'a [String],
}

/// Something from Ansible Galaxy (or a subscription) that a selected or installed blueprint needs. It comes with the
/// blueprint, so it can't be checked.
pub struct Dependency<'a> {
    pub label: &'a str,
    pub version: Cow<'a, str>,
    pub state: &'a str,
    pub installed_version: &'a str,
    pub scopes: &'a [Scope],
    /// The names of the blueprints that need it.
    pub required_by: Vec<&'a str>,
    /// The blueprints ask for different versions, of which ansible-galaxy will install only one.
    pub conflicting_pins: bool,
    /// A blueprint needs it that is selected now, not only one that is installed already.
    pub selected: bool,
}

/// What installing would do to a dependency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Install,
    /// Only with force.
    Reinstall,
    /// Only with force.
    Upgrade,
    /// Without force, an old copy stays.
    UpgradeAvailable,
}

pub struct Picker<'a> {
    pub catalog: &'a Catalog,
    pub options: Options,
    checked: [BTreeSet<String>; 4],
    cursor: [usize; 4],
    pub tab: Tab,
    /// The section the cursor is in: one of the tab's.
    pub section: Section,
    pub searching: bool,
    pub search: Input,
    /// In lower case.
    pub filter: String,
    committed: Option<bool>,
}

impl<'a> Picker<'a> {
    /// Nothing is checked at the start, not even what is installed: a check means "install this now".
    pub fn new(catalog: &'a Catalog, options: Options) -> Self {
        let mut picker = Picker {
            catalog,
            options,
            checked: Default::default(),
            cursor: [0; 4],
            tab: Tab::Blueprints,
            section: Blueprints,
            searching: false,
            search: Input::default(),
            filter: String::new(),
            committed: None,
        };
        // A source can have templates or roles, but no blueprints
        if let Some(&tab) = picker.visible_tabs().first() {
            picker.switch_tab(tab);
        }
        picker
    }

    pub fn is_done(&self) -> bool {
        self.committed.is_some()
    }

    pub fn is_committed(&self) -> bool {
        self.committed == Some(true)
    }

    pub fn is_checked(&self, section: Section, id: &str) -> bool {
        self.checked[section as usize].contains(id)
    }

    pub fn cursor(&self, section: Section) -> usize {
        self.cursor[section as usize]
    }

    pub fn selection(&self) -> Selection {
        let list = |section: Section| self.checked[section as usize].iter().cloned().collect();
        Selection {
            blueprints: list(Blueprints),
            templates: list(Templates),
            local_roles: list(Roles),
            local_collections: list(Collections),
        }
    }

    // Keys

    pub fn press(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.committed = Some(false);
        } else if self.searching {
            self.press_in_search(key);
        } else if key.modifiers.difference(KeyModifiers::SHIFT).is_empty() {
            self.press_in_list(key.code);
        }
    }

    fn press_in_search(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.searching = false;
                self.search.clear();
            }
            KeyCode::Enter | KeyCode::Down => self.searching = false,
            _ => self.search.press(key),
        }
        self.filter = self.search.text().trim().to_lowercase();
        self.clamp_cursors();
        if key.code == KeyCode::Down {
            // To the first match, so that the next key moves through the matches
            self.switch_tab(self.tab);
            self.cursor[self.section as usize] = 0;
        }
    }

    fn press_in_list(&mut self, key: KeyCode) {
        match key {
            KeyCode::Char('q') | KeyCode::Esc => self.committed = Some(false),
            KeyCode::Enter => self.committed = Some(true),
            KeyCode::Char('/') => {
                self.searching = true;
                self.search.clear();
            }
            KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => self.cycle_tab(1),
            KeyCode::BackTab | KeyCode::Left | KeyCode::Char('h') => self.cycle_tab(-1),
            KeyCode::Char('1') => self.jump_to(Tab::Blueprints),
            KeyCode::Char('2') => self.jump_to(Tab::Templates),
            KeyCode::Char('3') => self.jump_to(Tab::Ansible),
            KeyCode::Char('k') => {
                self.cursor_up();
            }
            // From the top into the search field. Not with k: who holds that key would start typing there
            KeyCode::Up => self.searching = !self.cursor_up(),
            KeyCode::Down | KeyCode::Char('j') => self.cursor_down(),
            KeyCode::Char(' ') => self.toggle(),
            KeyCode::Char('a') => self.toggle_all(self.tab.sections()),
            KeyCode::Char('A') => self.toggle_all(&Section::ALL),
            KeyCode::Char('g') => self.options.global = !self.options.global,
            KeyCode::Char('f') => self.options.force = !self.options.force,
            KeyCode::Char('d') => self.options.no_deps = !self.options.no_deps,
            _ => {}
        }
    }

    fn toggle(&mut self) {
        let rows = self.rows(self.section);
        let Some(row) = rows.get(self.cursor(self.section)) else {
            return;
        };
        if self.is_implied(row) {
            return;
        }
        let checked = &mut self.checked[row.section as usize];
        if !checked.remove(row.id) {
            checked.insert(row.id.to_owned());
        }
    }

    /// Checks all visible rows, or none if all are checked already. Leaves out what a blueprint brings along.
    fn toggle_all(&mut self, sections: &[Section]) {
        let rows: Vec<(Section, &str)> = sections
            .iter()
            .flat_map(|&section| self.rows(section))
            .filter(|row| !self.is_implied(row))
            .map(|row| (row.section, row.id))
            .collect();
        let check = rows
            .iter()
            .any(|&(section, id)| !self.is_checked(section, id));
        for (section, id) in rows {
            let checked = &mut self.checked[section as usize];
            if check {
                checked.insert(id.to_owned());
            } else {
                checked.remove(id);
            }
        }
    }

    /// The tabs with something in them. A filter does not hide a tab.
    pub fn visible_tabs(&self) -> Vec<Tab> {
        let has_rows = |tab: &Tab| tab.sections().iter().any(|&s| !self.all_rows(s).is_empty());
        Tab::ALL.into_iter().filter(has_rows).collect()
    }

    fn jump_to(&mut self, tab: Tab) {
        if self.visible_tabs().contains(&tab) {
            self.switch_tab(tab);
        }
    }

    fn switch_tab(&mut self, tab: Tab) {
        self.tab = tab;
        let sections = tab.sections();
        let first = sections.iter().find(|&&s| !self.rows(s).is_empty());
        self.section = *first.unwrap_or(&sections[0]);
    }

    fn cycle_tab(&mut self, step: isize) {
        let tabs = self.visible_tabs();
        let now = tabs.iter().position(|&t| t == self.tab).unwrap_or(0);
        let next = (now as isize + step).rem_euclid(tabs.len().max(1) as isize);
        if let Some(&tab) = tabs.get(next as usize).filter(|_| tabs.len() > 1) {
            self.switch_tab(tab);
        }
    }

    /// False: it was at the top already.
    fn cursor_up(&mut self) -> bool {
        if self.cursor(self.section) > 0 {
            self.cursor[self.section as usize] -= 1;
            return true;
        }
        let before = self.tab.sections().iter().rev();
        let mut before = before.skip_while(|&&s| s != self.section).skip(1);
        let Some(&section) = before.find(|&&s| !self.rows(s).is_empty()) else {
            return false;
        };
        self.section = section;
        self.cursor[section as usize] = self.rows(section).len() - 1;
        true
    }

    fn cursor_down(&mut self) {
        if self.cursor(self.section) + 1 < self.rows(self.section).len() {
            self.cursor[self.section as usize] += 1;
            return;
        }
        let after = self.tab.sections().iter();
        let mut after = after.skip_while(|&&s| s != self.section).skip(1);
        if let Some(&section) = after.find(|&&s| !self.rows(s).is_empty()) {
            self.section = section;
            self.cursor[section as usize] = 0;
        }
    }

    /// A filter can make the lists shorter.
    fn clamp_cursors(&mut self) {
        for section in Section::ALL {
            let last = self.rows(section).len().saturating_sub(1);
            let cursor = &mut self.cursor[section as usize];
            *cursor = last.min(*cursor);
        }
    }

    // Rows

    fn all_rows(&self, section: Section) -> Vec<Row<'a>> {
        let item = |item: &'a Item| Row {
            section,
            id: &item.name,
            label: &item.name,
            description: &item.description,
            version: &item.version,
            state: &item.state,
            installed_version: &item.installed_version,
            scopes: &item.scopes,
            required_by: &item.required_by,
        };
        let catalog = self.catalog;
        match section {
            Blueprints => (catalog.blueprints.items.iter())
                .map(|b| Row {
                    section,
                    id: &b.id,
                    label: &b.name,
                    description: &b.description,
                    version: &b.version,
                    state: &b.state,
                    installed_version: &b.installed_version,
                    scopes: &[],
                    required_by: &[],
                })
                .collect(),
            Templates => (catalog.templates.iter())
                .map(|template| Row {
                    scopes: &[],
                    ..item(template)
                })
                .collect(),
            Roles => catalog.local_roles.iter().map(item).collect(),
            Collections => catalog.local_collections.iter().map(item).collect(),
        }
    }

    /// The rows that match the filter.
    pub fn rows(&self, section: Section) -> Vec<Row<'a>> {
        let mut rows = self.all_rows(section);
        rows.retain(|row| self.matches(&[row.id, row.label, row.description]));
        rows
    }

    /// Whether each word of the filter is found in one of the texts.
    fn matches(&self, texts: &[&str]) -> bool {
        let mut words = self.filter.split_whitespace();
        words.all(|word| texts.iter().any(|text| fuzzy_match(word, text)))
    }

    /// Whether a checked blueprint brings the row along, so that it is not checked itself.
    pub fn is_implied(&self, row: &Row) -> bool {
        let checked = &self.checked[Blueprints as usize];
        let blueprints = &self.catalog.blueprints.items;
        !self.is_checked(row.section, row.id)
            && blueprints
                .iter()
                .filter(|b| checked.contains(&b.id))
                .any(|b| {
                    let brings = match row.section {
                        Blueprints => return false,
                        Templates => &b.required_templates,
                        Roles => &b.required_local_roles,
                        // Also names those from Ansible Galaxy, which are no rows here
                        Collections => &b.required_collections,
                    };
                    brings.iter().any(|name| name == row.id)
                })
    }

    // Dependencies

    pub fn dependent_roles(&self) -> Vec<Dependency<'a>> {
        let blueprints = &self.catalog.blueprints;
        let mut roles = self.dependencies(&blueprints.required_roles);
        roles.extend(self.dependencies(&blueprints.subscription_roles));
        roles
    }

    pub fn dependent_collections(&self) -> Vec<Dependency<'a>> {
        self.dependencies(&self.catalog.blueprints.required_collections)
    }

    pub fn all_dependencies(&self) -> Vec<Dependency<'a>> {
        let mut all = self.dependent_roles();
        all.extend(self.dependent_collections());
        all
    }

    /// The items that blueprints need which are selected or installed. The others would only distract.
    fn dependencies(&self, items: &'a [Item]) -> Vec<Dependency<'a>> {
        items
            .iter()
            .filter_map(|item| self.dependency(item))
            .filter(|(id, dependency)| self.matches(&[id, dependency.label]))
            .map(|(_, dependency)| dependency)
            .collect()
    }

    fn dependency(&self, item: &'a Item) -> Option<(&'a str, Dependency<'a>)> {
        let blueprint = |id: &str| self.catalog.blueprints.items.iter().find(|b| b.id == id);
        let parents: Vec<&'a String> = item
            .required_by
            .iter()
            .filter(|id| {
                self.is_checked(Blueprints, id)
                    || blueprint(id).is_some_and(|b| is_present(&b.state))
            })
            .collect();
        if parents.is_empty() {
            return None;
        }
        // A blueprint that names no version takes any: the version of another one does not count for it
        let mut seen = HashSet::new();
        let pins: Vec<&str> = (parents.iter())
            .filter_map(|&id| item.version_by_blueprint.get(id))
            .map(String::as_str)
            .filter(|pin| !pin.is_empty() && seen.insert(*pin))
            .collect();
        let name = |id: &&'a String| match blueprint(id) {
            Some(b) if !b.name.is_empty() => b.name.as_str(),
            _ => id.as_str(),
        };
        let dependency = Dependency {
            // Collections from Git have their address as the name
            label: if item.fqcn.is_empty() {
                &item.name
            } else {
                &item.fqcn
            },
            conflicting_pins: pins.len() > 1,
            version: pins.join(" / ").into(),
            state: &item.state,
            installed_version: &item.installed_version,
            scopes: &item.scopes,
            required_by: parents.iter().map(name).collect(),
            selected: parents.iter().any(|id| self.is_checked(Blueprints, id)),
        };
        Some((&item.name, dependency))
    }

    /// Where an install puts roles and collections.
    pub fn target_scope(&self) -> &'static str {
        if self.options.global {
            "global"
        } else {
            "user"
        }
    }

    /// What installing would do to a dependency, in the scope it installs to. None: nothing.
    pub fn action(&self, dependency: &Dependency) -> Option<Action> {
        if self.options.no_deps || !dependency.selected {
            return None;
        }
        let target = self.target_scope();
        let copy = dependency.scopes.iter().find(|s| s.scope == target);
        let state = match copy {
            // Whatever the state of a copy is, it is there
            Some(copy) if copy.state != UPGRADE_AVAILABLE => INSTALLED,
            Some(copy) => &copy.state,
            None if dependency.scopes.is_empty() => dependency.state,
            None => "",
        };
        match (state, self.options.force) {
            (UPGRADE_AVAILABLE, true) => Some(Action::Upgrade),
            (UPGRADE_AVAILABLE, false) => Some(Action::UpgradeAvailable),
            (INSTALLED, true) => Some(Action::Reinstall),
            (INSTALLED, false) => None,
            _ => Some(Action::Install),
        }
    }
}

/// Whether the letters of the word are in the text, in this order. The word is in lower case.
fn fuzzy_match(word: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    let mut letters = text.chars();
    word.chars().all(|wanted| letters.any(|c| c == wanted))
}

#[cfg(test)]
mod tests {
    use super::super::testing::catalog;
    use super::*;

    fn press(picker: &mut Picker, keys: &str) {
        for key in keys.chars() {
            let code = match key {
                '\n' => KeyCode::Enter,
                '\t' => KeyCode::Tab,
                '↑' => KeyCode::Up,
                '↓' => KeyCode::Down,
                '⎋' => KeyCode::Esc,
                other => KeyCode::Char(other),
            };
            picker.press(code.into());
        }
    }

    fn after(catalog: &Catalog, keys: &str) -> Selection {
        let mut picker = Picker::new(catalog, Options::default());
        press(&mut picker, keys);
        picker.selection()
    }

    #[test]
    fn selects() {
        let catalog = catalog();
        assert!(after(&catalog, "").is_empty());
        assert_eq!(after(&catalog, " j ").blueprints, ["elk", "goad"]);
        assert!(after(&catalog, "  ").is_empty());
        assert_eq!(after(&catalog, "a").blueprints, ["elk", "goad", "mini"]);
        assert!(after(&catalog, "aa").is_empty());
        // The first blueprint brings a template, a role and a collection along: they can't be checked
        let selection = after(&catalog, " 2 ");
        assert!(selection.templates.is_empty());
        let selection = after(&catalog, " A");
        assert_eq!(selection.templates, ["ubuntu"]);
        assert!(selection.local_roles.is_empty());
        assert_eq!(selection.local_collections, ["own.more"]);
        // What was checked before stays checked
        let selection = after(&catalog, "2 1 ");
        assert_eq!(selection.templates, ["win2019"]);
    }

    #[test]
    fn ends() {
        let catalog = catalog();
        for (keys, done, committed) in [
            ("", false, false),
            ("\n", true, true),
            ("q", true, false),
            ("⎋", true, false),
            ("/q⎋", false, false),
            ("/q\n", false, false),
        ] {
            let mut picker = Picker::new(&catalog, Options::default());
            press(&mut picker, keys);
            assert_eq!(
                (picker.is_done(), picker.is_committed()),
                (done, committed),
                "{keys:?}"
            );
        }
        for before in ["", "/x"] {
            let mut picker = Picker::new(&catalog, Options::default());
            press(&mut picker, before);
            picker.press(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
            assert!(picker.is_done() && !picker.is_committed());
        }
    }

    #[test]
    fn moves() {
        let catalog = catalog();
        let mut picker = Picker::new(&catalog, Options::default());
        let mut place = |keys: &str| {
            press(&mut picker, keys);
            (
                picker.section,
                picker.cursor(picker.section),
                picker.searching,
            )
        };
        assert_eq!(place("kk"), (Blueprints, 0, false));
        assert_eq!(place("jjjj"), (Blueprints, 2, false));
        assert_eq!(place("3"), (Roles, 0, false));
        assert_eq!(place("j"), (Collections, 0, false));
        assert_eq!(place("j↓"), (Collections, 1, false));
        assert_eq!(place("kk"), (Roles, 0, false));
        assert_eq!(place("\t"), (Blueprints, 2, false));
        assert_eq!(place("h"), (Roles, 0, false));
        assert_eq!(place("↑"), (Roles, 0, true));
        assert_eq!(place("own↓"), (Collections, 0, false));
        assert_eq!(place("j"), (Collections, 1, false));
        assert_eq!(place("/tools"), (Collections, 0, true));
    }

    #[test]
    fn empty_tabs() {
        let mut catalog = catalog();
        catalog.blueprints.items.clear();
        catalog.local_roles.clear();
        let mut picker = Picker::new(&catalog, Options::default());
        assert_eq!(picker.tab, Tab::Templates);
        press(&mut picker, "1");
        assert_eq!(picker.tab, Tab::Templates);
        press(&mut picker, "\t");
        assert_eq!((picker.tab, picker.section), (Tab::Ansible, Collections));
        let nothing = Catalog::default();
        let mut picker = Picker::new(&nothing, Options::default());
        press(&mut picker, "\tjk aA↑x\n\n");
        assert!(picker.is_committed() && picker.selection().is_empty());
    }

    #[test]
    fn filters() {
        let catalog = catalog();
        let mut picker = Picker::new(&catalog, Options::default());
        press(&mut picker, "jj/ACTIVE gd\n");
        assert_eq!(picker.rows(Blueprints).len(), 1);
        assert_eq!(picker.cursor(Blueprints), 0);
        assert_eq!(picker.visible_tabs().len(), 3);
        press(&mut picker, "a");
        assert_eq!(picker.selection().blueprints, ["goad"]);
        press(&mut picker, "/⎋");
        assert_eq!(picker.rows(Blueprints).len(), 3);
        assert!(fuzzy_match("gad", "GOAD") && !fuzzy_match("dag", "GOAD"));
    }

    #[test]
    fn dependencies() {
        let catalog = catalog();
        let mut picker = Picker::new(&catalog, Options::default());
        let labels = |picker: &Picker| -> Vec<String> {
            let all = picker.all_dependencies();
            all.iter()
                .map(|d| format!("{} {} {:?}", d.label, d.version, d.required_by))
                .collect()
        };
        // Those of installed blueprints, which an install does not touch
        assert_eq!(
            labels(&picker),
            [
                "geerlingguy.docker 6.0.0 [\"Elastic\"]",
                "paid.role  [\"Mini lab\"]"
            ]
        );
        assert!(
            picker
                .all_dependencies()
                .iter()
                .all(|d| picker.action(d).is_none())
        );
        press(&mut picker, " ");
        assert_eq!(
            labels(&picker),
            [
                "geerlingguy.docker 7.0.0 / 6.0.0 [\"GOAD\", \"Elastic\"]",
                "paid.role  [\"Mini lab\"]",
                "community.windows  [\"GOAD\"]"
            ]
        );
        let docker = |picker: &Picker| picker.action(&picker.dependent_roles()[0]);
        assert!(picker.dependent_roles()[0].conflicting_pins);
        assert_eq!(docker(&picker), Some(Action::UpgradeAvailable));
        press(&mut picker, "f");
        assert_eq!(docker(&picker), Some(Action::Upgrade));
        press(&mut picker, "g");
        assert_eq!(docker(&picker), Some(Action::Install));
        press(&mut picker, "d");
        assert_eq!(docker(&picker), None);
    }

    #[test]
    fn actions() {
        let catalog = Catalog::default();
        let scope = |scope: &str, state: &str| Scope {
            scope: scope.into(),
            state: state.into(),
            ..Scope::default()
        };
        let action = |scopes: &[Scope], state: &str, force: bool| {
            let options = Options {
                force,
                ..Options::default()
            };
            Picker::new(&catalog, options).action(&Dependency {
                label: "x",
                version: "".into(),
                state,
                installed_version: "",
                scopes,
                required_by: vec![],
                conflicting_pins: false,
                selected: true,
            })
        };
        let user = [scope("user", INSTALLED)];
        assert_eq!(action(&user, INSTALLED, false), None);
        assert_eq!(action(&user, INSTALLED, true), Some(Action::Reinstall));
        assert_eq!(
            action(&[scope("global", INSTALLED)], INSTALLED, false),
            Some(Action::Install)
        );
        assert_eq!(action(&[], INSTALLED, false), None);
        assert_eq!(action(&[], INSTALLED, true), Some(Action::Reinstall));
        assert_eq!(
            action(&[], UPGRADE_AVAILABLE, false),
            Some(Action::UpgradeAvailable)
        );
        assert_eq!(action(&[], "not_installed", true), Some(Action::Install));
    }
}
