//! The questions of the installer.

use std::path::Path;

use anyhow::{Result, bail};
use lanista_api::signin::check_new_password;
use lanista_core::Config;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};
use regex::Regex;
use unicode_width::UnicodeWidthChar;

use crate::datastore::{self, Datastore};
use crate::logging::{log, say};
use crate::process::command;
use crate::tui::{DIM, Dialog, GOLD, View, ask, buttons, is_ctrl, wrap};
use crate::{config, file};

const DEBIAN_WARNING: &str =
    "Only run Lanista install on a clean Debian machine that will be dedicated to Lanista";

const PROXMOX_WARNING: &str = "\
You are installing Lanista on an existing Proxmox host

- Lanista will install: ansible, packer, dnsmasq, sshpass, curl, jq, iptables-persistent, gpg-agent, dbus, dbus-user-session, and vim
- Lanista will install python packages: proxmoxer, requests, netaddr, pywinrm, dnspython, and jmespath
- Lanista will replace /etc/dnsmasq.conf (the old one is kept next to it)
- Lanista will create the proxmox groups lanista_users and lanista_admins
- Lanista will create the proxmox pools SHARED and ADMIN
- Lanista will create a wireguard server/interface 'wg0' with IP range 198.51.100.0/24
- Lanista will create an interface 'vmbr1000' with IP range 192.0.2.0/24 that NATs
- Lanista will create user ranges with IPs in the 10.0.0.0/16 network
- Lanista will create user interfaces starting at vmbr1001 incrementing for each user
- Lanista will create the pam user 'lanista' and pam users for all Lanista users added
- Lanista will create the 'lanista-admin' and 'lanista' systemd services
- Lanista will listen on 127.0.0.1:8081 and 0.0.0.0:8080 by default (configurable)

Carefully consider the above list. If all items are compatible with your existing setup, you may continue. Lanista \
comes with NO WARRANTY and no guarantee your existing setup will continue to function. The Lanista install process will \
not reboot your host.";

const LICENSE: &str = "\
Lanista

Lanista is free software, licensed under the GNU Affero General Public License version 3 (AGPL-3.0). Source code and \
copyright notices: https://github.com/haha150/lanista (NOTICE).

- You may use, modify, and redistribute it under the AGPL-3.0.
- If you run a modified version and let others use it over a network, you must offer them the corresponding source code.
- There are no license keys, paid editions, or closed plugins: every feature is included.

No warranty

THERE IS NO WARRANTY FOR THE PROGRAM, TO THE EXTENT PERMITTED BY APPLICABLE LAW. THE PROGRAM IS PROVIDED \"AS IS\" \
WITHOUT WARRANTY OF ANY KIND, EITHER EXPRESSED OR IMPLIED, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF \
MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE. THE ENTIRE RISK AS TO THE QUALITY AND PERFORMANCE OF THE PROGRAM \
IS WITH YOU. (AGPL-3.0, section 15.)

The full license text is in the LICENSE file of the Lanista source repository: https://github.com/haha150/lanista";

/// Not allowed for the initial admin, as in the API.
const RESERVED_USER_IDS: [&str; 5] = ["ADMIN", "ROOT", "CICD", "SHARED", "0"];

type Check = fn(&str, &Form) -> Result<(), String>;

enum Kind {
    Input {
        text: Vec<char>,
        cursor: usize,
        secret: bool,
    },
    /// Values and what is shown for them
    Select {
        options: Vec<(String, String)>,
        index: usize,
    },
    /// The names of yes and no
    Confirm { names: [&'static str; 2], yes: bool },
}

struct Field {
    key: &'static str,
    title: String,
    description: &'static str,
    kind: Kind,
    check: Check,
}

impl Field {
    fn input(
        key: &'static str,
        title: &str,
        description: &'static str,
        value: &str,
        check: Check,
    ) -> Self {
        let text: Vec<char> = value.chars().collect();
        let kind = Kind::Input {
            cursor: text.len(),
            text,
            secret: false,
        };
        Self {
            key,
            title: title.to_owned(),
            description,
            kind,
            check,
        }
    }

    fn secret(key: &'static str, title: &str, description: &'static str, check: Check) -> Self {
        let kind = Kind::Input {
            text: Vec::new(),
            cursor: 0,
            secret: true,
        };
        Self {
            kind,
            ..Self::input(key, title, description, "", check)
        }
    }

    fn select(
        key: &'static str,
        title: &str,
        description: &'static str,
        options: Vec<(String, String)>,
        value: &str,
    ) -> Self {
        let index = options
            .iter()
            .position(|(option, _)| option == value)
            .unwrap_or(0);
        Self {
            kind: Kind::Select { options, index },
            ..Self::input(key, title, description, "", |_, _| Ok(()))
        }
    }

    fn value(&self) -> String {
        match &self.kind {
            Kind::Input { text, .. } => text.iter().collect(),
            Kind::Select { options, index } => options
                .get(*index)
                .map(|(value, _)| value.clone())
                .unwrap_or_default(),
            Kind::Confirm { yes, .. } => yes.to_string(),
        }
    }

    /// The lines on the screen.
    fn lines(&self, focused: bool, width: usize) -> Vec<Line<'static>> {
        let title = if focused {
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)
        } else {
            DIM
        };
        let mut lines: Vec<Line> = wrap(&self.title, width)
            .into_iter()
            .map(|line| Line::styled(line, title))
            .collect();
        lines.extend(
            wrap(self.description, width)
                .into_iter()
                .map(|line| Line::styled(line, DIM)),
        );
        match &self.kind {
            Kind::Input {
                text,
                cursor,
                secret,
            } => {
                lines.push(input_line(text, *cursor, *secret, focused, width));
            }
            Kind::Select { options, index } => {
                for (at, (_, label)) in options.iter().enumerate() {
                    if at == *index {
                        lines.push(Line::styled(format!("> {label}"), Color::Green));
                    } else if focused {
                        lines.push(Line::from(format!("  {label}")));
                    }
                }
            }
            Kind::Confirm { names, yes } => lines.push(buttons(names, usize::from(!yes))),
        }
        lines.push(Line::default());
        lines
    }
}

/// The part of a text around the cursor that fits.
fn input_line(
    text: &[char],
    cursor: usize,
    secret: bool,
    focused: bool,
    width: usize,
) -> Line<'static> {
    let room = width.saturating_sub(3).max(1);
    let shown = |c: char| if secret { '*' } else { c };
    let mut start = cursor;
    let mut used = 0;
    while start > 0 {
        used += shown(text[start - 1]).width().unwrap_or(0);
        if used > room {
            break;
        }
        start -= 1;
    }
    let mut spans = vec![Span::styled("> ", if focused { GOLD } else { DIM })];
    for (index, c) in text.iter().copied().enumerate().skip(start) {
        let style = if focused && index == cursor {
            Modifier::REVERSED.into()
        } else {
            Style::new()
        };
        spans.push(Span::styled(shown(c).to_string(), style));
    }
    if focused && cursor == text.len() {
        spans.push(Span::styled(" ", Modifier::REVERSED));
    }
    Line::from(spans)
}

struct Form {
    pages: Vec<Vec<Field>>,
    page: usize,
    field: usize,
    /// The number of fields that were passed; the settings at the right show only these.
    passed: usize,
    error: Option<String>,
    /// The kind of each storage pool for VMs
    pools: Vec<Datastore>,
}

/// What the installer asks for the first user.
#[derive(Debug, PartialEq, Eq)]
struct InitialAdmin {
    name: String,
    email: String,
    user_id: String,
    password: String,
}

impl InitialAdmin {
    fn yaml(&self) -> Result<String> {
        let fields = [
            ("name", &self.name),
            ("email", &self.email),
            ("userID", &self.user_id),
            ("password", &self.password),
        ];
        let fields: serde_yaml::Mapping = fields
            .into_iter()
            .map(|(name, value)| (name.into(), value.as_str().into()))
            .collect();
        Ok(serde_yaml::to_string(&fields)?)
    }
}

/// A check that something is there, and maybe that it is an IP address.
macro_rules! required {
    ($name:literal) => {
        |value, _| {
            if value.is_empty() {
                Err(concat!($name, " cannot be empty").into())
            } else {
                Ok(())
            }
        }
    };
    ($name:literal, ip) => {
        |value, _| {
            if value.is_empty() {
                Err(concat!($name, " cannot be empty").into())
            } else if value.parse::<std::net::IpAddr>().is_err() {
                Err(concat!($name, " is not a valid IP address").into())
            } else {
                Ok(())
            }
        }
    };
}

fn check_node(value: &str, _: &Form) -> Result<(), String> {
    Err(match value {
        "" => "Proxmox node cannot be empty",
        _ if value.contains(' ') => "Proxmox node cannot contain spaces",
        _ if value.contains('.') => {
            "Proxmox node cannot contain dots, use only the base hostname, not the FQDN"
        }
        _ => return Ok(()),
    }
    .into())
}

fn check_format(value: &str, _: &Form) -> Result<(), String> {
    match value {
        "" => Err("Proxmox VM Storage Format cannot be empty".into()),
        "qcow2" | "raw" | "vmdk" => Ok(()),
        _ => Err("Proxmox VM Storage Format must be 'qcow2', 'raw', or 'vmdk'".into()),
    }
}

fn check_proxy(value: &str, _: &Form) -> Result<(), String> {
    if value.is_empty() {
        return Ok(());
    }
    lanista_core::web_proxy::check(value).map_err(|e| e.to_string())
}

/// The user on this host comes from the display name, so that must be free.
fn check_admin_name(value: &str, _: &Form) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err("Initial admin name cannot be empty".into());
    }
    let user = value.trim().to_lowercase().replace(' ', "-");
    if command("id")
        .arg("--")
        .arg(&user)
        .output()
        .is_ok_and(|output| output.status.success())
    {
        return Err(format!(
            "username {user} already exists on this host (derived from display name)"
        ));
    }
    Ok(())
}

fn check_email(value: &str, _: &Form) -> Result<(), String> {
    if value.is_empty() {
        return Err("Initial admin email cannot be empty".into());
    }
    const EMAIL: &str = r"(?x)^
        [\w!\#$%&'*+/=?^`{|}~-]+ (\.[\w!\#$%&'*+/=?^`{|}~-]+)*
        @ ([\p{L}\p{N}] ([\p{L}\p{N}-]* [\p{L}\p{N}])? \.)+ \p{L} ([\p{L}\p{N}-]* [\p{L}\p{N}])? $";
    if !Regex::new(EMAIL).is_ok_and(|email| email.is_match(value)) {
        return Err("Initial admin email must be a valid email address".into());
    }
    Ok(())
}

fn check_user_id(value: &str, _: &Form) -> Result<(), String> {
    if value.is_empty() {
        return Err("User ID cannot be empty".into());
    }
    let good = value.starts_with(|c: char| c.is_ascii_alphabetic())
        && value.chars().all(|c| c.is_ascii_alphanumeric())
        && value.len() <= 21;
    if !good {
        return Err("User ID must match ^[A-Za-z][A-Za-z0-9]{0,20}$".into());
    }
    if RESERVED_USER_IDS.contains(&value.to_uppercase().as_str()) {
        return Err(format!("{value} is a reserved user ID"));
    }
    Ok(())
}

fn pool_field(
    key: &'static str,
    title: &str,
    what: [&'static str; 3],
    stores: &[Datastore],
    known: bool,
    value: &str,
    check: Check,
) -> Field {
    let [filtered, none, default] = what;
    if stores.is_empty() {
        return Field::input(key, title, if known { none } else { default }, value, check);
    }
    let options = stores
        .iter()
        .map(|store| (store.name.clone(), store.label()))
        .collect();
    Field::select(key, title, filtered, options, value)
}

impl Form {
    /// `stores` are the storage pools of an existing Proxmox; `None` when they are not known. Without an existing Proxmox
    /// there are no questions about storage.
    fn new(config: &Config, existing_proxmox: bool, stores: Option<&[Datastore]>) -> Self {
        let known = stores.is_some();
        let stores = stores.unwrap_or_default();
        let pools = datastore::with_content(stores, "images");
        const USUAL: &str = "The suggestion is usually correct";

        let host = vec![
            Field::input(
                "proxmox_node",
                "Pick a name for this Lanista (Proxmox) node",
                "This will also be the hostname",
                &config.proxmox_node,
                check_node,
            ),
            Field::input(
                "proxmox_interface",
                "Which interface has internet connectivity?",
                USUAL,
                &config.proxmox_interface,
                required!("Proxmox Interface"),
            ),
            Field::input(
                "proxmox_local_ip",
                "What is the local IP of this host?",
                USUAL,
                &config.proxmox_local_ip,
                required!("Proxmox local IP", ip),
            ),
            Field::input(
                "proxmox_public_ip",
                "What is the public IP of this host",
                "This is used as the WireGuard endpoint",
                &config.proxmox_public_ip,
                required!("Proxmox Public IP", ip),
            ),
        ];

        let mut network = vec![
            Field::input(
                "proxmox_gateway",
                "What is the gateway IP for this host?",
                USUAL,
                &config.proxmox_gateway,
                required!("Proxmox gateway", ip),
            ),
            Field::input(
                "proxmox_netmask",
                &format!(
                    "What is the netmask for interface {}",
                    config.proxmox_interface
                ),
                USUAL,
                &config.proxmox_netmask,
                required!("Proxmox netmask", ip),
            ),
        ];
        let mut rules = Vec::new();
        if existing_proxmox {
            network.push(pool_field(
                "proxmox_vm_storage_pool",
                "What pool will store VMs?",
                [
                    "Filtered to datastores that allow VM images (use arrow keys to select)",
                    "No active datastores found that accept VM images — enter a name manually",
                    "The default is 'local'",
                ],
                &pools,
                known,
                &config.proxmox_vm_storage_pool,
                required!("Proxmox VM Storage Pool"),
            ));
            const FORMAT: &str = "In what format should VMs be stored?";
            network.push(if pools.is_empty() {
                Field::input(
                    "proxmox_vm_storage_format",
                    FORMAT,
                    "Use 'qcow2' for dir storage (local), 'raw' for ZFS",
                    &config.proxmox_vm_storage_format,
                    check_format,
                )
            } else {
                Field::select(
                    "proxmox_vm_storage_format",
                    FORMAT,
                    "Pre-selected from the VM pool's backend type; override if needed",
                    ["qcow2", "raw", "vmdk"]
                        .map(|format| (format.to_owned(), format.to_owned()))
                        .into(),
                    &config.proxmox_vm_storage_format,
                )
            });
            rules.push(pool_field(
                "proxmox_iso_storage_pool",
                "What pool will store ISO files?",
                [
                    "Filtered to datastores that allow ISOs (use arrow keys to select)",
                    "No active datastores found that accept ISOs — enter a name manually",
                    "The default is 'local'",
                ],
                &datastore::with_content(stores, "iso"),
                known,
                &config.proxmox_iso_storage_pool,
                required!("Proxmox ISO Storage Pool"),
            ));
        }
        rules.push(Field {
            kind: Kind::Confirm {
                names: ["Deny", "Allow"],
                yes: config.prevent_user_ansible_add,
            },
            // The names are the other way round, because the setting is called prevent_user_ansible_add
            ..Field::input(
                "prevent_user_ansible_add",
                "Should users be allowed to add ansible roles?",
                "Admins can always add ansible roles",
                "",
                |_, _| Ok(()),
            )
        });
        rules.push(Field::input(
            "http_proxy",
            "Web proxy to the internet (empty: none)",
            "Only for networks without a direct way, e.g. http://proxy.example.com:3128",
            &config.http_proxy,
            check_proxy,
        ));

        let admin = vec![
            Field::input(
                "initial_admin_name",
                "Initial admin display name",
                "e.g. John Doe - used for the first admin user",
                "",
                check_admin_name,
            ),
            Field::input(
                "initial_admin_email",
                "Initial admin email",
                "Used for web UI login",
                "",
                check_email,
            ),
            Field::input(
                "initial_admin_userid",
                "Initial admin user ID",
                "Short ID for CLI/API (e.g. JD). Letters and numbers only, 1-20 chars",
                "",
                check_user_id,
            ),
            Field::secret(
                "initial_admin_password",
                "Initial admin password",
                "8 to 71 characters - for web UI and Proxmox",
                |value, _| check_new_password(value).map_err(|err| err.to_string()),
            ),
            Field::secret(
                "initial_admin_password_confirm",
                "Confirm initial admin password",
                "Must match the password above",
                |value, form| match value {
                    "" => Err("Please confirm the password".into()),
                    _ if value != form.get("initial_admin_password") => {
                        Err("Passwords do not match".into())
                    }
                    _ => Ok(()),
                },
            ),
        ];
        let ready = vec![Field {
            kind: Kind::Confirm {
                names: ["Install", "Wait, no"],
                yes: false,
            },
            ..Field::input("done", "Ready?", "", "", |value, _| match value {
                "true" => Ok(()),
                _ => Err("Go back with Shift+Tab".into()),
            })
        }];

        let pages = vec![host, network, rules, admin, ready];
        let mut form = Self {
            pages,
            page: 0,
            field: 0,
            passed: 0,
            error: None,
            pools,
        };
        form.choose_format();
        form
    }

    fn fields(&self) -> impl Iterator<Item = &Field> {
        self.pages.iter().flatten()
    }

    fn get(&self, key: &str) -> String {
        self.fields()
            .find(|field| field.key == key)
            .map(Field::value)
            .unwrap_or_default()
    }

    /// Selects the best format for the chosen pool.
    fn choose_format(&mut self) {
        let pool = self.get("proxmox_vm_storage_pool");
        let format = self
            .pools
            .iter()
            .find(|store| store.name == pool)
            .and_then(|store| datastore::format_for(&store.kind));
        let field = self
            .pages
            .iter_mut()
            .flatten()
            .find(|field| field.key == "proxmox_vm_storage_format");
        if let (
            Some(format),
            Some(Field {
                kind: Kind::Select { options, index },
                ..
            }),
        ) = (format, field)
        {
            *index = options
                .iter()
                .position(|(option, _)| option == format)
                .unwrap_or(*index);
        }
    }

    /// Goes to the next field when this one is right. True after the last one.
    fn next(&mut self) -> bool {
        let field = &self.pages[self.page][self.field];
        self.error = (field.check)(&field.value(), self).err();
        if self.error.is_some() {
            return false;
        }
        self.field += 1;
        if self.field == self.pages[self.page].len() {
            if self.page + 1 == self.pages.len() {
                self.field -= 1;
                return true;
            }
            self.page += 1;
            self.field = 0;
        }
        let position = self.pages[..self.page].iter().map(Vec::len).sum::<usize>() + self.field;
        self.passed = self.passed.max(position);
        false
    }

    fn previous(&mut self) {
        self.error = None;
        if self.field > 0 {
            self.field -= 1;
        } else if self.page > 0 {
            self.page -= 1;
            self.field = self.pages[self.page].len() - 1;
        }
    }

    /// Changes the configuration to the answers.
    fn apply(&self, config: &mut Config) -> InitialAdmin {
        for field in self.fields() {
            let target = match field.key {
                "proxmox_node" => &mut config.proxmox_node,
                "proxmox_interface" => &mut config.proxmox_interface,
                "proxmox_local_ip" => &mut config.proxmox_local_ip,
                "proxmox_public_ip" => &mut config.proxmox_public_ip,
                "proxmox_gateway" => &mut config.proxmox_gateway,
                "proxmox_netmask" => &mut config.proxmox_netmask,
                "proxmox_vm_storage_pool" => &mut config.proxmox_vm_storage_pool,
                "proxmox_vm_storage_format" => &mut config.proxmox_vm_storage_format,
                "proxmox_iso_storage_pool" => &mut config.proxmox_iso_storage_pool,
                "http_proxy" => &mut config.http_proxy,
                _ => continue,
            };
            *target = field.value();
        }
        config.prevent_user_ansible_add = self.get("prevent_user_ansible_add") == "true";
        config.proxmox_hostname.clone_from(&config.proxmox_node);
        InitialAdmin {
            name: self.get("initial_admin_name").trim().to_owned(),
            email: self.get("initial_admin_email"),
            user_id: self.get("initial_admin_userid"),
            password: self.get("initial_admin_password"),
        }
    }

    /// The settings so far, for the box at the right.
    fn settings(&self) -> Vec<Line<'static>> {
        let known = self.fields().enumerate().filter(|(index, field)| {
            let is_setting = field.key.starts_with("proxmox_")
                || ["prevent_user_ansible_add", "http_proxy"].contains(&field.key);
            is_setting && (*index < 6 || *index < self.passed)
        });
        known
            .map(|(_, field)| (field.key, field.value()))
            .filter(|(_, value)| !value.is_empty())
            .flat_map(|(key, value)| [Line::styled(key, DIM), Line::from(format!("  {value}"))])
            .collect()
    }
}

impl View for Form {
    /// Whether it was filled in to the end.
    type Answer = bool;

    fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let row = |y: u16, height: u16| {
            Rect::new(area.x, area.y + y, area.width, height).intersection(area)
        };
        let header = match &self.error {
            Some(error) => Line::styled(
                format!(" {error}"),
                Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
            ),
            None => Line::styled(
                " Lanista Interactive Installer",
                GOLD.add_modifier(Modifier::BOLD),
            ),
        };
        frame.render_widget(header, row(0, 1));
        let help = match self.pages[self.page][self.field].kind {
            Kind::Input { .. } => " Enter/Tab: Next  Shift+Tab: Back  Esc: Quit",
            Kind::Select { .. } => " ↑↓: Choose  Enter/Tab: Next  Shift+Tab: Back  Esc: Quit",
            Kind::Confirm { .. } => " ←→: Choose  Enter/Tab: Next  Shift+Tab: Back  Esc: Quit",
        };
        frame.render_widget(
            Line::styled(help, DIM),
            row(area.height.saturating_sub(1), 1),
        );

        // The box with the settings only when there is room for it
        let mut body = row(2, area.height.saturating_sub(4));
        if area.height < 8 {
            body = row(1, area.height.saturating_sub(2));
        }
        if area.width >= 90 {
            let side = Rect {
                x: body.right() - 36,
                width: 36,
                ..body
            };
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(GOLD)
                .title(" Server Settings ");
            frame.render_widget(Paragraph::new(self.settings()).block(block), side);
            body.width = (body.width - 38).min(60);
        }
        body.x += 1.min(body.width);
        body.width = body.width.saturating_sub(2);

        let mut lines = Vec::new();
        let mut focus = 0..0;
        for (index, field) in self.pages[self.page].iter().enumerate() {
            let start = lines.len();
            lines.extend(field.lines(index == self.field, body.width.into()));
            if index == self.field {
                focus = start..lines.len() - 1; // without the empty line under it
            }
        }
        // On a small terminal the current question must be on the screen, above all its end, where the answer is
        let height = usize::from(body.height);
        let scroll = if lines.len() - 1 <= height {
            0
        } else {
            focus.end.saturating_sub(height)
        };
        frame.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)), body);
    }

    fn key(&mut self, key: KeyEvent) -> Option<bool> {
        match key.code {
            _ if is_ctrl(key, 'c') => return Some(false),
            KeyCode::Esc => return Some(false),
            KeyCode::Enter | KeyCode::Tab => return self.next().then_some(true),
            KeyCode::BackTab => self.previous(),
            _ => {}
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let field = &mut self.pages[self.page][self.field];
        match &mut field.kind {
            Kind::Input { text, cursor, .. } => match key.code {
                KeyCode::Up => self.previous(),
                KeyCode::Down => return self.next().then_some(true),
                KeyCode::Left => *cursor = cursor.saturating_sub(1),
                KeyCode::Right => *cursor = (*cursor + 1).min(text.len()),
                KeyCode::Home => *cursor = 0,
                KeyCode::End => *cursor = text.len(),
                KeyCode::Backspace if *cursor > 0 => {
                    *cursor -= 1;
                    text.remove(*cursor);
                }
                KeyCode::Delete if *cursor < text.len() => {
                    text.remove(*cursor);
                }
                KeyCode::Char('a') if control => *cursor = 0,
                KeyCode::Char('e') if control => *cursor = text.len(),
                KeyCode::Char('u') if control => {
                    text.drain(..*cursor);
                    *cursor = 0;
                }
                KeyCode::Char(c) if !control && !c.is_control() => {
                    text.insert(*cursor, c);
                    *cursor += 1;
                }
                _ => {}
            },
            Kind::Select { options, index } => {
                let old = *index;
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => *index = index.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => {
                        *index = (*index + 1).min(options.len().saturating_sub(1))
                    }
                    _ => {}
                }
                if *index != old && field.key == "proxmox_vm_storage_pool" {
                    self.choose_format();
                }
            }
            Kind::Confirm { yes, .. } => match key.code {
                KeyCode::Up => self.previous(),
                KeyCode::Left | KeyCode::Char('h') => *yes = true,
                KeyCode::Right | KeyCode::Char('l') => *yes = false,
                KeyCode::Char(answer @ ('y' | 'n')) => {
                    *yes = answer == 'y';
                    return self.next().then_some(true);
                }
                _ => {}
            },
        }
        None
    }
}

/// Asks everything and writes config.yml and the first user, who is made at the end of the installation.
pub fn ask_everything(root: &Path, existing_proxmox: bool, in_cluster: bool) -> Result<()> {
    let mut warning = match existing_proxmox {
        true => Dialog::warning(
            PROXMOX_WARNING,
            "I have read and accept the above statement",
            "Bail",
        ),
        false => Dialog::warning(DEBIAN_WARNING, "I Understand", "Bail"),
    };
    if !ask(&mut warning)? {
        bail!("Exiting");
    }
    if !ask(&mut Dialog::agreement(
        "License Agreement",
        LICENSE,
        "Accept",
        "Decline",
    ))? {
        bail!("License not accepted. Exiting.");
    }

    let path = root.join("config.yml");
    let mut config = if file::is_file(&path) {
        config::load(&path)?
    } else {
        config::generate(None, in_cluster)?
    };
    let mut stores = None;
    if existing_proxmox {
        say!("Enumerating existing data pools, please wait...");
        stores = datastore::list().unwrap_or_else(|err| {
            log!("warning: datastore enumeration failed: {err:#} — falling back to manual entry");
            None
        });
        if in_cluster {
            say!(
                "This is a cluster. Lanista will be installed on this node, and can put VMs on all nodes."
            );
            stores = stores.map(datastore::for_cluster);
            if !stores.iter().flatten().any(|store| store.shared) {
                say!("WARNING: the nodes share no storage, so all VMs will stay on this node.");
                say!(
                    "Add a shared storage in Proxmox (Datacenter, Storage) before you go on, for example NFS or Ceph."
                );
            }
        }
    } else {
        config.proxmox_vm_storage_pool = "local".into();
        config.proxmox_iso_storage_pool = "local".into();
        config.proxmox_vm_storage_format = "qcow2".into();
    }

    let mut form = Form::new(&config, existing_proxmox, stores.as_deref());
    if !ask(&mut form)? {
        bail!("Exiting");
    }
    let admin = form.apply(&mut config);
    config::save(&config, &path)?;
    file::make_dir(&root.join("install"), 0o700)?;
    let admin_path = root.join("install/initial-admin.yml");
    file::remove(&admin_path)?; // so that the mode of a new file counts
    file::write(&admin_path, admin.yaml()?, 0o600)?;

    let status = "- Check the progress of the install by running 'lanista-install-status' from a root shell.";
    if existing_proxmox {
        say!("- Lanista install has started.\n{status}");
    } else {
        say!("- Lanista install will cause the machine to reboot twice.");
        say!("- Install will continue automatically after each reboot.\n{status}");
    }
    say!("\nStarting install now!\n");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::tests::{press, screen};

    fn example() -> Config {
        Config {
            proxmox_node: "lanista".into(),
            proxmox_interface: "ens18".into(),
            proxmox_local_ip: "192.0.2.5".into(),
            proxmox_public_ip: "192.0.2.5".into(),
            proxmox_gateway: "192.0.2.1".into(),
            proxmox_netmask: "255.255.255.0".into(),
            ..Config::default()
        }
    }

    fn store(name: &str, kind: &str, content: &str) -> Datastore {
        Datastore {
            name: name.into(),
            kind: kind.into(),
            content: vec![content.into()],
            avail_kb: 1 << 30,
            shared: false,
        }
    }

    fn enter(form: &mut Form, text: &str) -> Option<bool> {
        for c in text.chars() {
            press(form, KeyCode::Char(c));
        }
        press(form, KeyCode::Enter)
    }

    fn clear(form: &mut Form) {
        form.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    }

    fn error(form: &Form) -> &str {
        form.error.as_deref().unwrap_or_default()
    }

    /// Answers the questions about the first user, which are the same everywhere.
    fn fill_admin(form: &mut Form) {
        for text in [
            "No Such-User ",
            "a.b@example.com",
            "JD",
            "correct horse",
            "correct horse",
        ] {
            assert_eq!(enter(form, text), None);
            assert_eq!(error(form), "");
        }
    }

    #[test]
    fn fresh_server() {
        let mut form = Form::new(&example(), false, None);
        assert!(form.fields().all(|field| !field.key.contains("storage")));
        assert_eq!(form.fields().count(), 14);
        clear(&mut form);
        enter(&mut form, "lab1");
        for _ in 0..6 {
            enter(&mut form, "");
            assert_eq!(error(&form), "");
        }
        enter(&mut form, "http://proxy:3128");
        fill_admin(&mut form);
        assert!(screen(&mut form, 80, 24).contains("> Wait, no <"));
        assert_eq!(enter(&mut form, ""), None);
        assert_eq!(error(&form), "Go back with Shift+Tab");
        press(&mut form, KeyCode::Left);
        assert_eq!(enter(&mut form, ""), Some(true));

        let mut config = example();
        let admin = form.apply(&mut config);
        assert_eq!(
            (
                config.proxmox_node.as_str(),
                config.proxmox_hostname.as_str()
            ),
            ("lab1", "lab1")
        );
        assert_eq!(config.proxmox_netmask, "255.255.255.0");
        assert_eq!(config.http_proxy, "http://proxy:3128");
        assert!(!config.prevent_user_ansible_add);
        assert_eq!(admin.name, "No Such-User");
        assert_eq!(
            admin.yaml().unwrap(),
            "name: No Such-User\nemail: a.b@example.com\nuserID: JD\npassword: correct horse\n"
        );
        let number = InitialAdmin {
            password: "12345678".into(),
            ..admin
        };
        assert!(
            number.yaml().unwrap().contains("password: '12345678'"),
            "must stay a text"
        );
    }

    #[test]
    fn existing_proxmox() {
        let stores = [
            store("local", "dir", "iso"),
            store("ssd", "dir", "images"),
            store("tank", "zfspool", "images"),
            store("isos", "nfs", "iso"),
        ];
        let mut form = Form::new(&example(), true, Some(&stores));
        assert_eq!(form.fields().count(), 17);
        for _ in 0..6 {
            enter(&mut form, "");
        }
        assert_eq!(
            form.get("proxmox_vm_storage_pool"),
            "ssd",
            "local has no images"
        );
        press(&mut form, KeyCode::Down);
        assert_eq!(
            (
                form.get("proxmox_vm_storage_pool"),
                form.get("proxmox_vm_storage_format")
            ),
            ("tank".into(), "raw".into())
        );
        enter(&mut form, "");
        press(&mut form, KeyCode::Down);
        enter(&mut form, "");
        enter(&mut form, "");
        press(&mut form, KeyCode::Char('y'));
        enter(&mut form, "");
        fill_admin(&mut form);
        let mut config = example();
        form.apply(&mut config);
        assert_eq!(
            config.proxmox_vm_storage_format, "vmdk",
            "an own choice stays"
        );
        assert_eq!(
            (
                config.proxmox_vm_storage_pool.as_str(),
                config.proxmox_iso_storage_pool.as_str()
            ),
            ("tank", "local")
        );
        assert!(config.prevent_user_ansible_add);

        // Without a list the names are typed
        for (known, text) in [
            (None, "The default is 'local'"),
            (Some(&[][..]), "No active datastores"),
        ] {
            let mut form = Form::new(&example(), true, known);
            for _ in 0..6 {
                enter(&mut form, "");
            }
            assert!(screen(&mut form, 80, 24).contains(text));
            clear(&mut form);
            enter(&mut form, "");
            assert_eq!(error(&form), "Proxmox VM Storage Pool cannot be empty");
            enter(&mut form, "tank");
            clear(&mut form);
            enter(&mut form, "img");
            assert!(error(&form).contains("must be 'qcow2', 'raw', or 'vmdk'"));
        }
    }

    #[test]
    fn wrong_answers() {
        let form = Form::new(&example(), false, None);
        let check = |key: &str, value: &str| {
            let field = form.fields().find(|field| field.key == key).unwrap();
            (field.check)(value, &form).err().unwrap_or_default()
        };
        for (key, value, want) in [
            ("proxmox_node", "", "empty"),
            ("proxmox_node", "a b", "spaces"),
            ("proxmox_node", "a.b", "dots"),
            ("proxmox_node", "pve", ""),
            ("proxmox_interface", "", "empty"),
            ("proxmox_local_ip", "", "empty"),
            ("proxmox_local_ip", "1.2.3", "not a valid IP"),
            ("proxmox_public_ip", "2001:db8::1", ""),
            ("proxmox_gateway", "x", "not a valid IP"),
            ("proxmox_netmask", "24", "not a valid IP"),
            ("http_proxy", "", ""),
            ("http_proxy", "proxy:3128", "must look like"),
            ("http_proxy", "http://proxy:3128", ""),
            ("initial_admin_name", " ", "empty"),
            ("initial_admin_name", "Root", "username root already exists"),
            ("initial_admin_email", "", "empty"),
            ("initial_admin_email", "a@b", "valid email"),
            ("initial_admin_email", "a b@example.com", "valid email"),
            ("initial_admin_email", "a..b@example.com", "valid email"),
            ("initial_admin_email", "a+b_c@sub.example.org", ""),
            ("initial_admin_userid", "", "empty"),
            ("initial_admin_userid", "1a", "must match"),
            ("initial_admin_userid", "a-b", "must match"),
            (
                "initial_admin_userid",
                "aaaaaaaaaaaaaaaaaaaaaa",
                "must match",
            ),
            ("initial_admin_userid", "Admin", "reserved"),
            ("initial_admin_password", "1234567", "8 to 71"),
            ("initial_admin_password", &"a".repeat(71), ""),
            ("initial_admin_password", &"a".repeat(72), "8 to 71"),
            ("initial_admin_password_confirm", "", "confirm"),
            ("initial_admin_password_confirm", "other", "do not match"),
        ] {
            let got = check(key, value);
            assert!(
                if want.is_empty() {
                    got.is_empty()
                } else {
                    got.contains(want)
                },
                "{key} {value:?}: {got:?}"
            );
        }
    }

    #[test]
    fn typing() {
        let mut form = Form::new(&example(), false, None);
        for key in [
            KeyCode::Backspace,
            KeyCode::Home,
            KeyCode::Delete,
            KeyCode::Char('é'),
            KeyCode::Right,
        ] {
            press(&mut form, key);
        }
        press(&mut form, KeyCode::Char('x'));
        assert_eq!(form.get("proxmox_node"), "éaxnist");
        press(&mut form, KeyCode::BackTab);
        assert_eq!((form.page, form.field), (0, 0));
        press(&mut form, KeyCode::Enter);
        press(&mut form, KeyCode::BackTab);
        assert_eq!((form.page, form.field), (0, 0));
        assert_eq!(press(&mut form, KeyCode::Esc), Some(false));
    }

    #[test]
    fn small_screens() {
        // The question with its answer must be there on every page
        for (width, height) in [(120, 40), (80, 24), (40, 10), (30, 8)] {
            let stores: Vec<_> = (0..3)
                .map(|n| store(&format!("pool{n}"), "dir", "images"))
                .collect();
            let mut form = Form::new(&example(), true, Some(&stores));
            while !form.next() {
                let field = &form.pages[form.page][form.field];
                let (answer, key) = (field.value(), field.key);
                let text = screen(&mut form, width, height);
                if key.starts_with("proxmox_") {
                    assert!(
                        text.contains(&format!("> {answer}")),
                        "{width}x{height} {key}:\n{text}"
                    );
                }
                match key {
                    "initial_admin_name" => [
                        "No Such-User",
                        "a@example.com",
                        "JD",
                        "12345678",
                        "12345678",
                    ]
                    .iter()
                    .for_each(|text| assert_eq!(enter(&mut form, text), None)),
                    "done" => assert!(text.contains("> Wait, no <"), "{text}"),
                    _ => {}
                }
                if form.page == 4 {
                    break;
                }
            }
            assert_eq!(form.page, 4);
            assert!(!screen(&mut form, width, height).contains("12345678"));
        }
        for width in 1..100 {
            for height in 1..12 {
                let mut form = Form::new(&example(), true, None);
                screen(&mut form, width, height);
            }
        }
    }
}
