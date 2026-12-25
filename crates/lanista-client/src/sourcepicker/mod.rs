//! The interactive picker for what to install from a source: blueprints, templates, and the roles and collections it
//! brings along. `model` is what the picker knows and does, `view` how that looks; neither needs a terminal.

use std::collections::HashMap;

use anyhow::{Context, Result};
use ratatui::text::Text;
use serde::{Deserialize, Serialize};

use crate::tui;

mod input;
mod model;
mod view;

use model::Picker;

pub const INSTALLED: &str = "installed";
pub const UPGRADE_AVAILABLE: &str = "upgrade_available";

/// What a source offers, and what of it is installed.
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Catalog {
    #[serde(rename = "sourceID")]
    pub source_id: String,
    pub source_name: String,
    pub description: String,
    /// "git" or "upload"
    pub source_type: String,
    pub last_synced_at: String,
    pub blueprints: Blueprints,
    pub templates: Vec<Item>,
    pub local_roles: Vec<Item>,
    pub local_collections: Vec<Item>,
}

/// The blueprints of a source, and everything they need from elsewhere.
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Blueprints {
    pub items: Vec<Blueprint>,
    pub required_roles: Vec<Item>,
    pub required_collections: Vec<Item>,
    pub subscription_roles: Vec<Item>,
    pub undeclared_dependencies: Vec<Undeclared>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Blueprint {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub state: String,
    pub installed_version: String,
    pub required_templates: Vec<String>,
    pub required_local_roles: Vec<String>,
    pub required_collections: Vec<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Item {
    pub name: String,
    pub description: String,
    pub version: String,
    pub state: String,
    pub installed_version: String,
    pub scopes: Vec<Scope>,
    pub fqcn: String,
    pub required_by: Vec<String>,
    pub version_by_blueprint: HashMap<String, String>,
}

/// One installed copy of a role or collection. There can be one for all users ("global") and one for this user ("user").
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Scope {
    pub scope: String,
    pub version: String,
    pub state: String,
}

/// A role in the range config of a blueprint that its requirements.yml does not name.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Undeclared {
    #[serde(rename = "blueprintID")]
    pub blueprint_id: String,
    pub role: String,
    /// "missing_role" or "missing_collection"
    pub kind: String,
    #[serde(rename = "parentCollection")]
    pub parent_collection: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blueprints: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub local_roles: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub local_collections: Vec<String>,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.blueprints.is_empty()
            && self.templates.is_empty()
            && self.local_roles.is_empty()
            && self.local_collections.is_empty()
    }
}

/// How to install. The keys at the bottom of the picker change these.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Options {
    /// For all users. Only admins may; the server checks that.
    pub global: bool,
    pub force: bool,
    /// Without the roles and collections that the blueprints need from Ansible Galaxy.
    pub no_deps: bool,
}

/// Whether an item is on the server, in this or an older version.
pub fn is_present(state: &str) -> bool {
    state == INSTALLED || state == UPGRADE_AVAILABLE
}

/// Shows the picker until the user has chosen. Returns the checked items and the options, or None if the user left.
pub fn run(catalog: &Catalog, options: Options) -> Result<Option<(Selection, Options)>> {
    let mut picker = Picker::new(catalog, options);
    tui::full_screen(|terminal| {
        while !picker.is_done() {
            terminal.draw(|frame| {
                let area = frame.area();
                let lines = view::screen(&picker, area.width.into(), area.height.into());
                frame.render_widget(Text::from(lines), area);
            })?;
            if let Some(key) = tui::next_key()? {
                picker.press(key);
            }
        }
        Ok(())
    })
    .context("picker")?;
    Ok(picker
        .is_committed()
        .then(|| (picker.selection(), picker.options)))
}

#[cfg(test)]
pub mod testing {
    use super::Catalog;

    pub fn catalog() -> Catalog {
        serde_json::from_str(include_str!("testdata.json")).unwrap()
    }
}
