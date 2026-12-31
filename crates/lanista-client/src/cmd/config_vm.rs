//! `lanista range config add-vm`, `edit-vm`, `rm-vm`, `traffic` and `router`: change the range config without writing
//! YAML. The web UI's Builder does the same (webui/src/builder.ts): keep the defaults equal.

use std::collections::HashSet;
use std::sync::LazyLock;

use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use serde::Deserialize;
use serde_yaml::{Mapping, Value};

use crate::cli::{Args, Command, Flag, Matches, quote};
use crate::cmd::config_rules;
use crate::cmd::edit::config_in;
use crate::root::Ctx;
use crate::utils::{decode, is_rejected};
use crate::{outln, yaml_edit};

const RANGE_ID: &str = "{{ range_id }}-";
pub(super) const FORCE: Flag =
    Flag::bool("force", "change the config even while testing mode is on");

static RANGE_ID_START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\{\{\s*range_id\s*\}\}-").expect("fixed pattern"));
static SERVER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^win.*server|^win20\d\d").expect("fixed pattern"));
static BASE_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(win\d+|[a-z]+)").expect("fixed pattern"));

pub fn register(root: &mut Command) {
    let config = root.at(&["range", "config"]);
    let mut template = vm_flags();
    template[0] = template[0].clone().required();
    config.add(
        Command::new("add-vm [name]", "Add a VM to the range config")
            .long(
                "Adds a VM to the saved range config. Only the template is needed; the rest has defaults.\n\
                 This deploys nothing. The Builder page of the web UI does the same.",
            )
            .example(
                "  lanista range config add-vm web01 -t debian-13-x64-server\n  \
                 lanista range config add-vm dc01 -t win2022-server-x64-standard --domain corp.lab --domain-role primary-dc\n  \
                 lanista range config add-vm pc01 -t win11-25h2-x64-pro --domain corp.lab --office 2021 --packages firefox,7zip",
            )
            .args(Args::AtMost(1))
            .flags(template)
            .run(|ctx, m| {
                change_saved(ctx, m, |ctx, config| {
                    let mut wanted = given(ctx, m)?;
                    wanted.name = m.args.first().cloned();
                    Ok(format!("Added {}.", config.add(wanted)?))
                })
            }),
    );
    config.add(
        Command::new("edit-vm <name>", "Change a VM in the range config")
            .long(
                "Changes a VM in the saved range config. Only what you give changes. --domain \"\", --packages \"\",\n\
                 --roles \"\", --dns \"\", --autologon-user \"\", --office 0 and --visual-studio 0 remove the setting.\n\n\
                 A deploy does not change the template, CPU, RAM or network of a VM that already exists: destroy the VM first.",
            )
            .example(
                "  lanista range config edit-vm web01 --cpus 4 --ram 8\n  \
                 lanista range config edit-vm pc01 --vlan 20 --name pc02\n  \
                 lanista range config edit-vm web01 --roles geerlingguy.docker --role-var docker_edition=ce --role-var 'docker_users=[debian]'",
            )
            .args(Args::Exact(1))
            .flags(vm_flags())
            .flag(Flag::str("name", "a new name"))
            .run(|ctx, m| {
                change_saved(ctx, m, |ctx, config| {
                    let mut wanted = given(ctx, m)?;
                    wanted.name = m.changed("name").then(|| m.str("name").to_owned());
                    if wanted.is_empty() {
                        bail!("say what to change, for example --ram 8");
                    }
                    let at = config.find(&m.args[0], &ctx.read_range()?.range_id)?;
                    let old = config.address(at);
                    config.change(at, &wanted)?;
                    let mut message = format!("Changed {}.", m.args[0]);
                    if let (Some(old), Some(new)) = (old, config.address(at)) {
                        let rules = config.follow(old, new)?;
                        if !rules.is_empty() {
                            message += &format!(
                                "\nThese firewall rules use its new address too: {}",
                                rules.join(", ")
                            );
                        }
                    }
                    Ok(message)
                })
            }),
    );
    config.add(
        Command::new("rm-vm <name>", "Remove a VM from the range config")
            .long(
                "Removes a VM from the saved range config, or with --all everything in it, to start empty.\n\
                 A VM that is already deployed keeps running: delete it with `lanista vm destroy`.",
            )
            .args(Args::Custom(|m| {
                if m.args.len() == usize::from(!m.bool("all")) {
                    Ok(())
                } else {
                    Err("give the name of one VM, or --all".to_owned())
                }
            }))
            .flags([
                Flag::bool("all", "remove all VMs and firewall rules, to start empty"),
                FORCE,
            ])
            .run(|ctx, m| {
                change_saved(ctx, m, |ctx, config| {
                    let Some(name) = m.args.first() else {
                        *config = Config::open("lanista: []\n")?;
                        return Ok(
                            "The range config is empty now. Add VMs with `lanista range config add-vm`."
                                .to_owned(),
                        );
                    };
                    let at = config.find(name, &ctx.read_range()?.range_id)?;
                    let address = config.address(at);
                    config.vms_mut()?.remove(at);
                    let mut message = format!("Removed {name} from the config.");
                    let rules = address.map(|address| config.rules_of(address));
                    if let Some(rules) = rules.filter(|rules| !rules.is_empty()) {
                        message += &format!(
                            "\nThese firewall rules still name its address: {}. Remove one with `lanista range config rule rm`.",
                            rules.join(", ")
                        );
                    }
                    Ok(message)
                })
            }),
    );
    config.add(
        Command::new(
            "traffic",
            "Allow or block traffic between the range's networks and to the internet",
        )
        .long("Sets what happens to traffic that no firewall rule in the range config names.")
        .example("  lanista range config traffic --between-networks block --internet allow")
        .args(Args::None)
        .flags([
            FORCE,
            Flag::str("between-networks", "allow or block"),
            Flag::str("internet", "allow or block"),
        ])
        .run(|ctx, m| {
            let given = [
                ("inter_vlan_default", m.str("between-networks")),
                ("external_default", m.str("internet")),
            ];
            if given.iter().all(|(_, value)| value.is_empty()) {
                bail!("Give --between-networks, --internet or both, with allow or block");
            }
            change_saved(ctx, m, |_, config| {
                for (key, value) in given.iter().filter(|(_, value)| !value.is_empty()) {
                    config.set_traffic(key, value)?;
                }
                Ok("Changed the firewall defaults.".to_owned())
            })
        }),
    );
    config.add(config_rules::command());
    config.add(
        Command::new("router", "Set the CPU, RAM and node of the range's router")
            .long(
                "Every range has a router, which a deploy makes first: 2 CPU cores and 2 GB RAM if you don't change it.\n\
                 A router that is already deployed keeps its CPU, RAM and node.",
            )
            .example("  lanista range config router --cpus 4 --ram 4")
            .args(Args::None)
            .flags([
                Flag::int("cpus", "CPU cores"),
                Flag::int("ram", "RAM in GB"),
                Flag::str("node", "in a cluster: the node for a new router. \"\" removes it"),
                FORCE,
            ])
            .run(|ctx, m| {
                change_saved(ctx, m, |_, config| {
                    let node = m.changed("node").then(|| m.str("node"));
                    config.set_router(m.int("cpus"), m.int("ram"), node)?;
                    Ok("Changed the router.".to_owned())
                })
            }),
    );
}

fn vm_flags() -> [Flag; 22] {
    [
        Flag::str(
            "template",
            "the template, with or without \"-template\" at the end (see 'lanista templates list')",
        )
        .short('t'),
        Flag::int("vlan", "the network, 2 to 255 (default for a new VM: 10)"),
        Flag::int(
            "ip",
            "the last number of the IP address, 1 to 253 (default: a free one)",
        ),
        Flag::int(
            "cpus",
            "CPU cores (default for a new VM: 2 for a Linux server, else 4)",
        ),
        Flag::int(
            "ram",
            "RAM in GB (default for a new VM: 2 for a Linux server, else 8)",
        ),
        Flag::str(
            "node",
            "in a cluster: the node for a new VM (default: the one with the most free resources). \"\" removes it",
        ),
        Flag::str(
            "domain",
            "Windows: the Active Directory domain, for example corp.lab",
        ),
        Flag::str(
            "domain-role",
            "Windows: primary-dc, alt-dc or member (default member)",
        ),
        Flag::slice(
            "packages",
            "programs to install, separated by commas (Windows: Chocolatey names)",
        ),
        Flag::slice(
            "roles",
            "Ansible roles, separated by commas (see 'lanista ansible role list')",
        ),
        Flag::array(
            "role-var",
            "a setting for the roles, as KEY=VALUE. Can be repeated. KEY= removes it",
        ),
        Flag::int(
            "office",
            "Windows: Microsoft Office 2013, 2016, 2019 or 2021",
        ),
        Flag::int("visual-studio", "Windows: Visual Studio 2017, 2019 or 2022"),
        Flag::bool(
            "additional-tools",
            "Windows: install Firefox, Chrome, VS Code, 7-Zip, Burp Suite and other tools",
        ),
        Flag::str(
            "autologon-user",
            "Windows: sign in this user when the VM starts (default: localuser, or the domain user)",
        ),
        Flag::str("autologon-password", "Windows: the password of that user"),
        Flag::bool(
            "sysprep",
            "Windows: run Sysprep first, which gives the VM an identity of its own",
        ),
        Flag::slice(
            "dns",
            "more names for the VM in the range, separated by commas, for example www.corp.lab",
        ),
        Flag::bool(
            "testing-snapshot",
            "snapshot the VM when testing starts, and go back to it at the end",
        )
        .default("true"),
        Flag::bool(
            "testing-block-internet",
            "cut the VM off from the internet while testing",
        )
        .default("true"),
        Flag::bool(
            "keep",
            "leave the VM when 'lanista range rm' deletes the others",
        ),
        FORCE,
    ]
}

/// What add-vm and edit-vm were asked for. None: that option was not given.
#[derive(Clone, Default, PartialEq)]
struct Wanted {
    name: Option<String>,
    /// Its name and system.
    template: Option<(String, String)>,
    vlan: Option<i64>,
    ip: Option<i64>,
    cpus: Option<i64>,
    ram: Option<i64>,
    node: Option<String>,
    domain: Option<String>,
    domain_role: Option<String>,
    // 0 or an empty list removes the setting
    office: Option<i64>,
    visual_studio: Option<i64>,
    additional_tools: Option<bool>,
    /// Empty: remove both.
    autologon_user: Option<String>,
    autologon_password: Option<String>,
    sysprep: Option<bool>,
    dns: Option<Vec<String>>,
    testing_snapshot: Option<bool>,
    testing_block_internet: Option<bool>,
    keep: Option<bool>,
    packages: Option<Vec<String>>,
    roles: Option<Vec<String>>,
    role_vars: Vec<String>,
}

impl Wanted {
    fn is_empty(&self) -> bool {
        *self == Wanted::default()
    }
}

fn given(ctx: &Ctx, m: &Matches) -> Result<Wanted> {
    let number = |name: &str| m.changed(name).then(|| m.int(name));
    let text = |name: &str| m.changed(name).then(|| m.str(name).to_owned());
    let switch = |name: &str| m.changed(name).then(|| m.bool(name));
    let names = |name: &str| {
        let mut seen = HashSet::new();
        let list = m.list(name).iter().map(|item| item.trim());
        let list = list.filter(|item| !item.is_empty() && seen.insert(*item));
        m.changed(name).then(|| list.map(str::to_owned).collect())
    };
    let template = text("template")
        .map(|name| find_template(ctx, &name))
        .transpose()?;
    Ok(Wanted {
        name: None,
        template,
        vlan: number("vlan"),
        ip: number("ip"),
        cpus: number("cpus"),
        ram: number("ram"),
        node: text("node"),
        domain: text("domain"),
        domain_role: text("domain-role"),
        office: number("office"),
        visual_studio: number("visual-studio"),
        additional_tools: switch("additional-tools"),
        autologon_user: text("autologon-user"),
        autologon_password: text("autologon-password"),
        sysprep: switch("sysprep"),
        dns: names("dns"),
        testing_snapshot: switch("testing-snapshot"),
        testing_block_internet: switch("testing-block-internet"),
        keep: switch("keep"),
        packages: names("packages"),
        roles: names("roles"),
        role_vars: m.list("role-var").to_vec(),
    })
}

/// Accepts a template with or without "-template" at the end, and returns its name and system.
fn find_template(ctx: &Ctx, name: &str) -> Result<(String, String)> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Template {
        name: String,
        built: bool,
        os: String,
    }
    let body = ctx.client()?.get(&ctx.path("/templates")).map_err(|e| {
        if is_rejected(&e) {
            anyhow!("unable to read the templates")
        } else {
            e
        }
    })?;
    let templates: Vec<Template> = decode(&body)?;
    let long_name = format!("{name}-template");
    let Some(found) = templates
        .iter()
        .find(|t| t.name == name || t.name == long_name)
    else {
        let built = templates
            .iter()
            .filter(|t| t.built)
            .map(|t| t.name.as_str());
        bail!(
            "no template {name}. Built templates: {}",
            built.collect::<Vec<_>>().join(", ")
        );
    };
    if !found.built {
        bail!(
            "the template is not built yet: run `lanista templates build -n {}`",
            found.name
        );
    }
    let os = match found.os.as_str() {
        os @ ("windows" | "macos") => os,
        _ => "linux",
    };
    Ok((found.name.clone(), os.to_owned()))
}

pub(super) fn read_saved(ctx: &mut Ctx) -> Result<Config> {
    let body = ctx.quietly(|ctx| ctx.get("/range/config"))?;
    Config::open(&config_in(&body)?).context("Unable to read the range config")
}

/// Reads the range's config, changes it, and saves it. The server checks it like `range config set`.
pub(super) fn change_saved(
    ctx: &mut Ctx,
    m: &Matches,
    change: impl FnOnce(&Ctx, &mut Config) -> Result<String>,
) -> Result<()> {
    let mut config = read_saved(ctx)?;
    let message = change(ctx, &mut config)?;
    ctx.save_config(&config.text()?, m.bool("force"))?;
    outln!("{message}");
    if !config.vms().is_empty() {
        outln!(
            "Saved. See what a deploy would do with `lanista range plan`, then run `lanista range deploy`."
        );
    }
    Ok(())
}

/// A range config with changes, which keeps the comments and settings that these commands do not know.
pub(super) struct Config {
    original: String,
    pub(super) values: Value,
    /// Role variables that were set, as the user wrote them: 0x10 is not to become 16.
    literals: Vec<(String, String)>,
}

impl Config {
    pub(super) fn open(text: &str) -> Result<Self> {
        let mut values = yaml_edit::parse(text)?;
        if values.is_null() {
            values = Value::Mapping(Mapping::new()); // nothing, or only comments
        }
        let settings = values
            .as_mapping_mut()
            .context("the range config is not a list of settings")?;
        if settings.get("lanista").is_none_or(Value::is_null) {
            settings.insert("lanista".into(), Value::Sequence(vec![]));
        }
        let vms = settings["lanista"].as_sequence();
        if !vms.is_some_and(|vms| vms.iter().all(Value::is_mapping)) {
            bail!("\"lanista\" in the range config is not a list of VMs");
        }
        Ok(Config {
            original: text.to_owned(),
            values,
            literals: vec![],
        })
    }

    pub(super) fn text(&self) -> Result<String> {
        yaml_edit::rewrite(&self.original, &self.values, &self.literals)
    }

    pub(super) fn vms(&self) -> &[Value] {
        self.values["lanista"]
            .as_sequence()
            .map_or(&[], Vec::as_slice)
    }

    fn vms_mut(&mut self) -> Result<&mut Vec<Value>> {
        self.values["lanista"]
            .as_sequence_mut()
            .context("no list of VMs")
    }

    /// Accepts the full name (JD-web01), the part after the range ID, or the name as written in the config.
    pub(super) fn find(&self, name: &str, range_id: &str) -> Result<usize> {
        let is_it = |vm: &Value| {
            let raw = text(vm, "vm_name");
            let short = short_name(&raw);
            same(name, &raw)
                || same(name, short)
                || (short != raw && same(name, &format!("{range_id}-{short}")))
        };
        self.vms().iter().position(is_it).ok_or_else(|| {
            let names: Vec<String> = self.vms().iter().map(|vm| text(vm, "vm_name")).collect();
            let names: Vec<&str> = names.iter().map(|name| short_name(name)).collect();
            anyhow!(
                "no VM {name} in the range config. VMs: {}",
                names.join(", ")
            )
        })
    }

    /// A last number of an address that no other VM of the network has.
    fn free_address(&self, vlan: i64, except: Option<usize>) -> Result<i64> {
        let others = self
            .vms()
            .iter()
            .enumerate()
            .filter(|(at, _)| Some(*at) != except);
        let used: HashSet<i64> = others
            .filter(|(_, vm)| text(vm, "vlan") == vlan.to_string())
            .filter_map(|(_, vm)| text(vm, "ip_last_octet").parse().ok())
            .collect();
        let mut free = (11..=253).chain(1..=10).filter(|n| !used.contains(n));
        free.next()
            .with_context(|| format!("network {vlan} is full"))
    }

    /// Adds a VM and returns its name.
    fn add(&mut self, mut wanted: Wanted) -> Result<String> {
        let (template, os) = wanted
            .template
            .clone()
            .context("a new VM needs a template")?;
        let taken: HashSet<String> = (self.vms().iter())
            .flat_map(|vm| [text(vm, "vm_name"), text(vm, "hostname")])
            .map(|name| short_name(&name).to_lowercase())
            .collect();
        let name = match wanted.name.take().filter(|name| !name.is_empty()) {
            Some(name) if taken.contains(&name.to_lowercase()) => {
                bail!("there is already a VM {name}")
            }
            Some(name) => name,
            None => {
                let base = if SERVER.is_match(&template) {
                    "srv"
                } else {
                    BASE_NAME
                        .find(&template)
                        .map_or("vm", |found| found.as_str())
                };
                let numbered = (1..).map(|n| match (base, n) {
                    ("kali", 1) => base.to_owned(),
                    _ => format!("{base}-{n}"),
                });
                let mut free = numbered.filter(|name| !taken.contains(name));
                free.next().context("no free name")?
            }
        };
        let is_small = os == "linux" && !template.contains("desktop") && !template.contains("kali");
        let (cpus, ram) = if is_small { (2, 2) } else { (4, 8) };
        let vlan = wanted.vlan.take().unwrap_or(10);
        let mut vm = Mapping::new();
        vm.insert("vm_name".into(), format!("{RANGE_ID}{name}").into());
        vm.insert("hostname".into(), format!("{RANGE_ID}{name}").into());
        vm.insert("template".into(), template.into());
        vm.insert("vlan".into(), vlan.into());
        vm.insert(
            "ip_last_octet".into(),
            self.free_address(vlan, None)?.into(),
        );
        vm.insert("ram_gb".into(), ram.into());
        vm.insert("cpus".into(), cpus.into());
        self.vms_mut()?.push(vm.into());
        self.change(self.vms().len() - 1, &wanted)?;
        Ok(name)
    }

    fn change(&mut self, at: usize, wanted: &Wanted) -> Result<()> {
        if let Some(name) = &wanted.name {
            self.rename(at, name)?;
        }
        if let Some(vlan) = wanted.vlan {
            // The end of the address stays if it is free on the new network
            let ip = text(&self.vms()[at], "ip_last_octet");
            let is_taken = self.vms().iter().enumerate().any(|(other, vm)| {
                other != at
                    && text(vm, "vlan") == vlan.to_string()
                    && text(vm, "ip_last_octet") == ip
            });
            let free = (is_taken && wanted.ip.is_none()).then(|| self.free_address(vlan, Some(at)));
            let vm = self.vm(at)?;
            vm.insert("vlan".into(), vlan.into());
            if let Some(free) = free {
                vm.insert("ip_last_octet".into(), free?.into());
            }
        }
        let vm = self.vm(at)?;
        if let Some((template, os)) = &wanted.template {
            vm.insert("template".into(), template.as_str().into());
            set_os(vm, os);
        }
        for (key, value) in [
            ("ip_last_octet", wanted.ip),
            ("cpus", wanted.cpus),
            ("ram_gb", wanted.ram),
        ] {
            if let Some(value) = value {
                vm.insert(key.into(), value.into());
            }
        }
        if let Some(node) = &wanted.node {
            set_node(vm, node);
        }
        set_domain(vm, wanted)?;
        if let Some(packages) = &wanted.packages {
            set_packages(vm, packages)?;
        }
        if wanted.office.is_some() || wanted.visual_studio.is_some() {
            if os(vm) != "windows" {
                bail!("--office and --visual-studio are only for Windows");
            }
            let windows = sub_map(vm, "windows");
            let arch = wanted.office.map(|office| {
                if office == 0 {
                    Value::Null
                } else {
                    "64bit".into()
                }
            });
            let number = |n: i64| if n == 0 { Value::Null } else { n.into() };
            for (key, value) in [
                ("visual_studio_version", wanted.visual_studio.map(number)),
                ("office_version", wanted.office.map(number)),
                ("office_arch", arch),
            ] {
                match value {
                    Some(Value::Null) => drop(windows.shift_remove(key)),
                    Some(value) => drop(windows.insert(key.into(), value)),
                    None => {}
                }
            }
        }
        set_windows(vm, wanted)?;
        match &wanted.dns {
            Some(names) if names.is_empty() => drop(vm.shift_remove("dns_rewrites")),
            Some(names) => drop(vm.insert("dns_rewrites".into(), names.clone().into())),
            None => {}
        }
        set_testing(vm, wanted);
        match wanted.keep {
            Some(true) => drop(vm.insert("keep".into(), true.into())),
            Some(false) => drop(vm.shift_remove("keep")),
            None => {}
        }
        if let Some(roles) = &wanted.roles {
            set_roles(vm, roles);
        }
        let literals = set_role_vars(vm, &wanted.role_vars)?;
        self.literals.extend(literals);
        Ok(())
    }

    fn vm(&mut self, at: usize) -> Result<&mut Mapping> {
        self.vms_mut()?
            .get_mut(at)
            .and_then(Value::as_mapping_mut)
            .context("no such VM")
    }

    fn rename(&mut self, at: usize, name: &str) -> Result<()> {
        let is_taken = self.vms().iter().enumerate();
        let mut is_taken = is_taken.filter(|(other, _)| *other != at);
        if is_taken.any(|(_, vm)| same(short_name(&text(vm, "vm_name")), name)) {
            bail!("there is already a VM {name}");
        }
        let old = text(&self.vms()[at], "vm_name");
        let prefix = RANGE_ID_START.find(&old).map_or("", |found| found.as_str());
        let new = Value::from(format!("{prefix}{name}"));
        let vm = self.vm(at)?;
        for key in ["hostname", "vm_name"] {
            if key == "vm_name" || vm.get(key).and_then(Value::as_str) == Some(&old) {
                vm.insert(key.into(), new.clone());
            }
        }
        // Roles of other VMs can wait for a role on this one
        for vm in self.vms_mut()? {
            for role in items_mut(vm.get_mut("roles")) {
                for waits in items_mut(role.get_mut("depends_on")) {
                    if text(waits, "vm_name") == old {
                        waits["vm_name"] = new.clone();
                    }
                }
            }
        }
        Ok(())
    }

    fn set_traffic(&mut self, key: &str, value: &str) -> Result<()> {
        let action = match value.to_lowercase().as_str() {
            "allow" => "ACCEPT",
            "block" => "REJECT",
            _ => bail!("use allow or block, not {}", quote(value)),
        };
        self.section("network")?.insert(key.into(), action.into());
        Ok(())
    }

    fn set_router(&mut self, cpus: i64, ram: i64, node: Option<&str>) -> Result<()> {
        if cpus < 0 || ram < 0 || (cpus + ram == 0 && node.is_none()) {
            bail!("give --cpus, --ram (1 or more) or --node");
        }
        let router = self.section("router")?;
        for (key, value) in [("cpus", cpus), ("ram_gb", ram)] {
            if value > 0 {
                router.insert(key.into(), value.into());
            }
        }
        if let Some(node) = node {
            set_node(router, node);
        }
        Ok(())
    }

    pub(super) fn section(&mut self, name: &str) -> Result<&mut Mapping> {
        let settings = self.values.as_mapping_mut().context("no settings")?;
        Ok(sub_map(settings, name))
    }
}

fn set_node(vm: &mut Mapping, node: &str) {
    if node.is_empty() {
        vm.shift_remove("target_node");
    } else {
        vm.insert("target_node".into(), node.into());
    }
}

fn items_mut(list: Option<&mut Value>) -> impl Iterator<Item = &mut Value> {
    list.and_then(Value::as_sequence_mut).into_iter().flatten()
}

/// A setting as text. Empty: there is none, or it is a list.
pub(super) fn text(map: &Value, key: &str) -> String {
    match map.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(on)) => on.to_string(),
        _ => String::new(),
    }
}

/// A name without the range ID.
pub(super) fn short_name(name: &str) -> &str {
    &name[RANGE_ID_START.find(name).map_or(0, |found| found.end())..]
}

pub(super) fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The map under a key. Makes one if there is none.
fn sub_map<'a>(map: &'a mut Mapping, key: &str) -> &'a mut Mapping {
    let value = map.entry(key.into()).or_insert(Value::Null);
    if !value.is_mapping() {
        *value = Value::Mapping(Mapping::new());
    }
    match value {
        Value::Mapping(map) => map,
        _ => unreachable!("it was just made one"),
    }
}

fn os(vm: &Mapping) -> &'static str {
    let systems = ["macos", "linux", "windows"];
    systems
        .into_iter()
        .find(|os| vm.contains_key(*os))
        .unwrap_or_default()
}

fn set_os(vm: &mut Mapping, new: &str) {
    if os(vm) == new {
        return;
    }
    for key in ["windows", "linux", "macos"] {
        vm.shift_remove(key);
    }
    if new == "windows" {
        sub_map(vm, "windows").insert("sysprep".into(), false.into());
    } else {
        vm.shift_remove("domain");
        vm.insert(new.into(), true.into());
    }
}

fn set_domain(vm: &mut Mapping, wanted: &Wanted) -> Result<()> {
    if wanted.domain.is_none() && wanted.domain_role.is_none() {
        return Ok(());
    }
    if os(vm) != "windows" {
        bail!("--domain and --domain-role are only for Windows");
    }
    let remove_gpos = |vm: &mut Mapping| {
        if let Some(windows) = vm.get_mut("windows").and_then(Value::as_mapping_mut) {
            windows.shift_remove("gpos");
        }
    };
    if wanted.domain.as_deref() == Some("") {
        vm.shift_remove("domain");
        remove_gpos(vm);
        return Ok(());
    }
    let now = |key: &str| {
        vm.get("domain")
            .map(|domain| text(domain, key))
            .unwrap_or_default()
    };
    let fqdn = wanted.domain.clone().unwrap_or_else(|| now("fqdn"));
    let mut role = wanted.domain_role.clone().unwrap_or_else(|| now("role"));
    if role.is_empty() {
        role = "member".to_owned();
    }
    if fqdn.is_empty() {
        bail!("--domain-role needs --domain, for example --domain corp.lab");
    }
    if !["primary-dc", "alt-dc", "member"].contains(&role.as_str()) {
        bail!(
            "--domain-role must be primary-dc, alt-dc or member, not {}",
            quote(&role)
        );
    }
    let template = vm
        .get("template")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if role != "member" && !SERVER.is_match(template) {
        bail!("a domain controller needs a Windows Server template");
    }
    if role != "primary-dc" {
        remove_gpos(vm); // only a primary domain controller may have them
    }
    let domain = sub_map(vm, "domain");
    domain.insert("fqdn".into(), fqdn.into());
    domain.insert("role".into(), role.into());
    Ok(())
}

fn set_windows(vm: &mut Mapping, wanted: &Wanted) -> Result<()> {
    let login = [
        ("autologon_user", &wanted.autologon_user),
        ("autologon_password", &wanted.autologon_password),
    ];
    let changes_login = login.iter().any(|(_, value)| value.is_some());
    if !changes_login && wanted.additional_tools.is_none() && wanted.sysprep.is_none() {
        return Ok(());
    }
    if os(vm) != "windows" {
        bail!("--additional-tools, --autologon-… and --sysprep are only for Windows");
    }
    let windows = sub_map(vm, "windows");
    match wanted.additional_tools {
        Some(true) => drop(windows.insert("install_additional_tools".into(), true.into())),
        Some(false) => drop(windows.shift_remove("install_additional_tools")),
        None => {}
    }
    if changes_login {
        let removes = login.iter().any(|(_, value)| value.as_deref() == Some(""));
        for (key, value) in login {
            match value {
                _ if removes => drop(windows.shift_remove(key)),
                Some(value) => drop(windows.insert(key.into(), value.as_str().into())),
                None if !windows.contains_key(key) => {
                    bail!("give --autologon-user and --autologon-password together")
                }
                None => {}
            }
        }
    }
    if let Some(sysprep) = wanted.sysprep {
        windows.insert("sysprep".into(), sysprep.into());
    }
    if windows.is_empty() {
        windows.insert("sysprep".into(), false.into());
    }
    Ok(())
}

/// Both are on without this setting, and it has to have both.
fn set_testing(vm: &mut Mapping, wanted: &Wanted) {
    if wanted.testing_snapshot.is_none() && wanted.testing_block_internet.is_none() {
        return;
    }
    let value = |given: Option<bool>, key: &str| {
        let now = vm.get("testing").and_then(|testing| testing.get(key));
        given.unwrap_or_else(|| now.and_then(Value::as_bool).unwrap_or(true))
    };
    let snapshot = value(wanted.testing_snapshot, "snapshot");
    let block = value(wanted.testing_block_internet, "block_internet");
    if snapshot && block {
        vm.shift_remove("testing");
        return;
    }
    let testing = sub_map(vm, "testing");
    testing.insert("snapshot".into(), snapshot.into());
    testing.insert("block_internet".into(), block.into());
}

fn set_packages(vm: &mut Mapping, packages: &[String]) -> Result<()> {
    let list = || Value::from(packages.to_vec());
    match os(vm) {
        "windows" => {
            let windows = sub_map(vm, "windows");
            if packages.is_empty() {
                windows.shift_remove("chocolatey_packages");
            } else {
                windows.insert("chocolatey_packages".into(), list());
            }
        }
        "linux" if !packages.is_empty() => {
            sub_map(vm, "linux").insert("packages".into(), list());
        }
        "linux" => {
            if let Some(Value::Mapping(linux)) = vm.get_mut("linux") {
                linux.shift_remove("packages");
                if linux.is_empty() {
                    vm.insert("linux".into(), true.into());
                }
            }
        }
        _ => bail!("--packages is only for Windows and Linux"),
    }
    Ok(())
}

fn set_roles(vm: &mut Mapping, names: &[String]) {
    if names.is_empty() {
        vm.shift_remove("roles");
        return;
    }
    // Entries that are there stay as they are: they can have a depends_on
    let old = vm
        .get("roles")
        .and_then(Value::as_sequence)
        .cloned()
        .unwrap_or_default();
    let role = |name: &String| {
        let is_it = |role: &&Value| role.as_str() == Some(name) || text(role, "name") == *name;
        old.iter()
            .rfind(is_it)
            .cloned()
            .unwrap_or_else(|| name.as_str().into())
    };
    vm.insert(
        "roles".into(),
        names.iter().map(role).collect::<Vec<_>>().into(),
    );
}

/// Takes KEY=VALUE pairs. A value is YAML, so 8 is a number and [a, b] a list. An empty one removes the variable.
/// Returns the values that are not plain text, as they were written.
fn set_role_vars(vm: &mut Mapping, pairs: &[String]) -> Result<Vec<(String, String)>> {
    let mut literals = vec![];
    for pair in pairs {
        let (key, written) = match pair.split_once('=') {
            Some((key, value)) if !key.trim().is_empty() => (key.trim(), value),
            _ => bail!("--role-var needs KEY=VALUE, not {}", quote(pair)),
        };
        if written.is_empty() {
            if let Some(vars) = vm.get_mut("role_vars").and_then(Value::as_mapping_mut) {
                vars.shift_remove(key);
            }
            continue;
        }
        let is_comment = written.trim_start().starts_with('#') || written.trim().is_empty();
        let value = match yaml_edit::parse(written) {
            // {{ x }} is an expression for Ansible, though it can be read as YAML
            Ok(value) if !written.starts_with("{{") && !is_comment => {
                literals.push((key.to_owned(), written.to_owned()));
                value
            }
            _ => written.into(),
        };
        sub_map(vm, "role_vars").insert(key.into(), value);
    }
    if vm
        .get("role_vars")
        .and_then(Value::as_mapping)
        .is_some_and(Mapping::is_empty)
    {
        vm.shift_remove("role_vars");
    }
    Ok(literals)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = r#"# my range
lanista:
  - vm_name: "{{ range_id }}-dc" # the boss
    hostname: "{{ range_id }}-DC01"
    template: win2022-server-x64-standard-template
    vlan: 10
    ip_last_octet: 11
    ram_gb: 8
    ram_min_gb: 2
    cpus: 4
    windows:
      gpos: [disable_defender]
    domain:
      fqdn: corp.lab
      role: primary-dc
    roles:
      - name: org.sql
        depends_on:
          - vm_name: "{{ range_id }}-web"
            role: org.web
  - vm_name: "{{ range_id }}-web"
    hostname: "{{ range_id }}-web"
    template: debian-13-x64-server-template
    vlan: 20
    ip_last_octet: 11
    ram_gb: 2
    cpus: 2
    linux: true
network:
  rules: # keep
    - {name: a, vlan_src: 10, vlan_dst: 20, protocol: tcp, ports: 80, action: ACCEPT}
"#;

    fn template(name: &str, os: &str) -> Option<(String, String)> {
        Some((format!("{name}-template"), os.to_owned()))
    }

    fn names(names: &[&str]) -> Option<Vec<String>> {
        Some(names.iter().map(|&name| name.to_owned()).collect())
    }

    /// The new text after a change of a VM in the config above.
    fn changed(name: &str, wanted: Wanted) -> String {
        let mut config = Config::open(OWN).unwrap();
        let at = config.find(name, "JD").unwrap();
        config.change(at, &wanted).unwrap();
        config.text().unwrap()
    }

    /// A text that starts with ! must not be there.
    fn check(text: &str, wanted: &[&str]) {
        for want in wanted {
            let (part, is_wanted) = want
                .strip_prefix('!')
                .map_or((*want, true), |part| (part, false));
            assert_eq!(text.contains(part), is_wanted, "{want}\n{text}");
        }
    }

    #[test]
    fn adds() {
        for empty in ["", "lanista: []\n", "lanista:\n", "# note\n"] {
            let mut config = Config::open(empty).unwrap();
            for (name, os, vlan, want) in [
                ("win2022-server-x64-standard", "windows", 10, "srv-1"),
                ("win11-25h2-x64-pro", "windows", 10, "win11-1"),
                ("win11-25h2-x64-pro", "windows", 10, "win11-2"),
                ("kali-x64-desktop", "linux", 20, "kali"),
                ("debian-13-x64-server", "linux", 20, "debian-1"),
            ] {
                let wanted = Wanted {
                    template: template(name, os),
                    vlan: Some(vlan),
                    ..Wanted::default()
                };
                assert_eq!(config.add(wanted).unwrap(), want);
            }
            let text = config.text().unwrap();
            check(
                &text,
                &[
                    "lanista:\n  - vm_name: '{{ range_id }}-srv-1'\n",
                    "    windows:\n      sysprep: false\n",
                    "ip_last_octet: 13\n",
                    "\n    vlan: 20\n    ip_last_octet: 12\n    ram_gb: 2\n    cpus: 2\n    linux: true\n",
                ],
            );
            assert_eq!(text.contains("# note"), empty.contains('#'));
        }
        let mut config = Config::open(OWN).unwrap();
        let same = Wanted {
            name: Some("WEB".into()),
            template: template("debian-13-x64-server", "linux"),
            ..Wanted::default()
        };
        assert!(config.add(same.clone()).is_err());
        config
            .add(Wanted {
                name: Some("new".into()),
                ..same
            })
            .unwrap();
        let text = config.text().unwrap();
        let (before, after) = OWN.split_once("network:").unwrap();
        assert!(
            text.starts_with(before)
                && text.ends_with(&format!("    linux: true\nnetwork:{after}")),
            "{text}"
        );
    }

    #[test]
    fn changes() {
        let none = Wanted::default;
        assert_eq!(changed("JD-dc", none()), OWN);
        assert_eq!(
            changed(
                "JD-dc",
                Wanted {
                    cpus: Some(6),
                    ..none()
                }
            ),
            OWN.replace("cpus: 4", "cpus: 6")
        );
        check(
            &changed(
                "web",
                Wanted {
                    vlan: Some(10),
                    ..none()
                },
            ),
            &["vlan: 10\n    ip_last_octet: 12"],
        );
        check(
            &changed(
                "web",
                Wanted {
                    vlan: Some(30),
                    ..none()
                },
            ),
            &["vlan: 30\n    ip_last_octet: 11"],
        );
        check(
            &changed(
                "web",
                Wanted {
                    name: Some("www".into()),
                    ..none()
                },
            ),
            &[
                "!-web",
                "vm_name: '{{ range_id }}-www'",
                "hostname: '{{ range_id }}-www'",
                "# keep",
            ],
        );
        check(
            &changed(
                "dc",
                Wanted {
                    name: Some("dc2".into()),
                    ..none()
                },
            ),
            &[
                "hostname: \"{{ range_id }}-DC01\"",
                "vm_name: '{{ range_id }}-dc2' # the boss",
            ],
        );
        check(
            &changed(
                "dc",
                Wanted {
                    domain_role: Some("member".into()),
                    ..none()
                },
            ),
            &["role: member", "fqdn: corp.lab", "!gpos"],
        );
        check(
            &changed(
                "dc",
                Wanted {
                    domain: Some(String::new()),
                    ..none()
                },
            ),
            &["!domain:"],
        );
        let text = changed(
            "dc",
            Wanted {
                office: Some(2021),
                packages: names(&["firefox"]),
                roles: names(&["org.sql", "org.new"]),
                ..none()
            },
        );
        check(
            &text,
            &[
                "office_version: 2021",
                "office_arch: 64bit",
                "- firefox",
                "depends_on",
                "- org.new",
                "!visual",
            ],
        );
        check(
            &changed(
                "dc",
                Wanted {
                    roles: names(&[]),
                    ..none()
                },
            ),
            &["!roles:"],
        );
        check(
            &changed(
                "web",
                Wanted {
                    packages: names(&["nginx"]),
                    ..none()
                },
            ),
            &["linux:\n      packages:\n        - nginx"],
        );
        check(
            &changed(
                "dc",
                Wanted {
                    template: template("debian-13-x64-server", "linux"),
                    ..none()
                },
            ),
            &["!windows:", "!domain:", "linux: true"],
        );
    }

    #[test]
    fn removes_settings() {
        let text = "lanista:\n  - vm_name: a\n    template: win11-x\n    windows: {office_version: 2021, office_arch: 64bit, visual_studio_version: 2022}\n  \
                    - vm_name: b\n    linux: {packages: [x]}\n";
        let mut config = Config::open(text).unwrap();
        let wanted = Wanted {
            office: Some(0),
            packages: names(&[]),
            ..Wanted::default()
        };
        config.change(0, &wanted).unwrap();
        config
            .change(
                1,
                &Wanted {
                    office: None,
                    ..wanted
                },
            )
            .unwrap();
        config.vm(1).unwrap().insert("x".into(), 1.into());
        let text = config.text().unwrap();
        check(
            &text,
            &[
                "windows: {visual_studio_version: 2022}\n",
                "    linux: true\n    x: 1\n",
            ],
        );
        config.vms_mut().unwrap().remove(0);
        assert_eq!(
            config.text().unwrap(),
            "lanista:\n  - vm_name: b\n    linux: true\n    x: 1\n"
        );
        config.vms_mut().unwrap().clear();
        assert_eq!(config.text().unwrap(), "lanista: []\n");
    }

    #[test]
    fn refuses() {
        let none = Wanted::default;
        let server = template("win2022-server-x64-standard", "windows");
        let domain = Some("a.b".to_owned());
        let role = |role: &str| Some(role.to_owned());
        for (what, wanted) in [
            (
                "domain on Linux",
                Wanted {
                    domain: domain.clone(),
                    ..none()
                },
            ),
            (
                "office on Linux",
                Wanted {
                    office: Some(2021),
                    ..none()
                },
            ),
            (
                "name that is taken",
                Wanted {
                    name: role("DC"),
                    ..none()
                },
            ),
            (
                "DC on a Windows 11",
                Wanted {
                    template: template("win11-x", "windows"),
                    domain: domain.clone(),
                    domain_role: role("primary-dc"),
                    ..none()
                },
            ),
            (
                "unknown domain role",
                Wanted {
                    template: server.clone(),
                    domain,
                    domain_role: role("boss"),
                    ..none()
                },
            ),
            (
                "role without a domain",
                Wanted {
                    template: server,
                    domain_role: role("primary-dc"),
                    ..none()
                },
            ),
            (
                "a pair without =",
                Wanted {
                    role_vars: vec!["novalue".into()],
                    ..none()
                },
            ),
        ] {
            assert!(
                Config::open(OWN).unwrap().change(1, &wanted).is_err(),
                "{what}"
            );
        }
        let error = Config::open(OWN)
            .unwrap()
            .find("nope", "JD")
            .unwrap_err()
            .to_string();
        assert!(error.contains("dc, web"), "{error}");
        for bad in ["lanista: [", "lanista: 5", "- a", "lanista: [a]"] {
            assert!(Config::open(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn windows_and_testing_settings() {
        let edit = |text: &str, at: usize, wanted: Wanted| {
            let mut config = Config::open(text)?;
            config.change(at, &wanted)?;
            config.text()
        };
        let none = Wanted::default;
        let login = |user: &str, password: Option<&str>| Wanted {
            autologon_user: Some(user.into()),
            autologon_password: password.map(str::to_owned),
            ..none()
        };
        let mut all = login("bob", Some("0123"));
        all.additional_tools = Some(true);
        all.sysprep = Some(true);
        all.dns = names(&["www.corp.lab", "*.corp.lab"]);
        all.testing_snapshot = Some(false);
        all.keep = Some(true);
        let text = edit(OWN, 0, all.clone()).unwrap();
        check(
            &text,
            &[
                "install_additional_tools: true",
                "autologon_user: bob",
                "autologon_password: '0123'",
                "sysprep: true",
                "dns_rewrites:\n      - www.corp.lab\n      - '*.corp.lab'",
                "testing:\n      snapshot: false\n      block_internet: true",
                "keep: true",
            ],
        );
        // The password stays when only the user changes, and the other half of the testing settings too
        let text = edit(&text, 0, login("eve", None)).unwrap();
        check(
            &text,
            &["autologon_user: eve", "autologon_password: '0123'"],
        );
        let half = Wanted {
            testing_block_internet: Some(false),
            ..none()
        };
        check(
            &edit(&text, 0, half).unwrap(),
            &["snapshot: false\n      block_internet: false"],
        );
        let undo = Wanted {
            additional_tools: Some(false),
            dns: names(&[]),
            testing_snapshot: Some(true),
            keep: Some(false),
            ..login("", None)
        };
        let text = edit(&text, 0, undo).unwrap();
        check(
            &text,
            &[
                "!tools",
                "!autologon",
                "!dns_rewrites",
                "!testing",
                "!keep:",
                "gpos",
            ],
        );
        assert!(edit(OWN, 0, login("bob", None)).is_err(), "no password");
        all.testing_snapshot = None;
        assert!(edit(OWN, 1, all).is_err(), "Linux");

        let only = "lanista:\n  - vm_name: a\n    windows:\n      install_additional_tools: true\n";
        let less = Wanted {
            additional_tools: Some(false),
            ..none()
        };
        check(
            &edit(only, 0, less).unwrap(),
            &["windows:\n      sysprep: false\n"],
        );
    }

    #[test]
    fn traffic_and_router() {
        let edited = |text: &str, change: fn(&mut Config) -> Result<()>| {
            let mut config = Config::open(text).unwrap();
            change(&mut config).unwrap();
            config.text().unwrap()
        };
        let text = edited(OWN, |c| c.set_traffic("inter_vlan_default", "block"));
        assert_eq!(text, format!("{OWN}  inter_vlan_default: REJECT\n"));
        let text = edited("", |c| c.set_traffic("external_default", "Allow"));
        assert_eq!(text, "lanista: []\nnetwork:\n  external_default: ACCEPT\n");
        assert_eq!(
            edited(OWN, |c| c.set_router(4, 0, None)),
            format!("{OWN}router:\n  cpus: 4\n")
        );
        let mut config = Config::open("").unwrap();
        config.set_router(0, 0, Some("pve2")).unwrap();
        assert_eq!(config.section("router").unwrap()["target_node"], "pve2");
        config.set_router(0, 0, Some("")).unwrap();
        assert!(
            !config
                .section("router")
                .unwrap()
                .contains_key("target_node")
        );
        assert!(config.set_router(0, 0, None).is_err() && config.set_router(-1, 2, None).is_err());
        assert!(config.set_traffic("external_default", "maybe").is_err());
    }

    #[test]
    fn role_vars() {
        let mut config = Config::open(OWN).unwrap();
        let mut set = |pairs: &[&str]| {
            let role_vars = pairs.iter().map(|&pair| pair.to_owned()).collect();
            config
                .change(
                    1,
                    &Wanted {
                        role_vars,
                        ..Wanted::default()
                    },
                )
                .unwrap();
            config.text().unwrap()
        };
        let text = set(&[
            "port=8080",
            "users=[a, b]",
            "key=some-key-1=2",
            "dc={{ lanista_dc_ip }}",
            "mask=0x1F",
            "color=#fff",
            "on=yes",
        ]);
        let want = "    role_vars:\n      port: 8080\n      users: [a, b]\n      key: some-key-1=2\n      dc: '{{ lanista_dc_ip }}'\n      \
                    mask: 0x1F\n      color: '#fff'\n      'on': yes\n";
        check(&text, &[want, "# the boss"]);
        assert_eq!(
            set(&["port=", "users=", "key=", "dc=", "mask=", "color=", "on="]),
            OWN
        );
    }
}
