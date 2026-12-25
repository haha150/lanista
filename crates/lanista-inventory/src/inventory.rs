//! Builds the answers for `--list` and `--host`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use crate::community;
use crate::json::{self, Object, Value};
use crate::proxmox::{Proxmox, Resource};
use crate::range::{Range, ipv4};

/// How many VMs are asked at the same time.
const WORKERS: usize = 20;
const AGENT_RETRY_DELAY: Duration = Duration::from_millis(500);
/// The pool with what all ranges share. Only administrators see it.
const ADMIN_POOL: &str = "ADMIN";

/// What the pools say about the VMs.
#[derive(Default)]
struct Pools {
    /// Names of VMs by group. Later also has the groups that do not come from pools.
    groups: BTreeMap<String, Vec<String>>,
    /// Groups that are shown even without a VM, so that playbooks can always name them.
    always_shown: BTreeSet<String>,
    /// The VMs of the wanted range, when only one is wanted.
    wanted_vms: BTreeSet<u64>,
}

impl Pools {
    fn load(proxmox: &Proxmox, range: &Range) -> Self {
        let mut pools = Self::default();
        if !range.id.is_empty() {
            pools.show(&range.id);
        }
        if range.is_filtered() {
            // The names of other pools stay unknown to the user.
            pools.add(proxmox, range, &range.id);
            if range.user_is_admin {
                pools.add(proxmox, range, ADMIN_POOL);
            }
            return pools;
        }
        match proxmox.pools() {
            Ok(ids) => {
                for id in ids.iter().filter(|id| !id.is_empty()) {
                    pools.show(id);
                    pools.add(proxmox, range, id);
                }
            }
            Err(error) => eprintln!("Warning: Failed to fetch pools: {error}"),
        }
        pools
    }

    fn show(&mut self, id: &str) {
        self.groups.entry(id.into()).or_default();
        self.always_shown.insert(id.into());
    }

    fn add(&mut self, proxmox: &Proxmox, range: &Range, id: &str) {
        if let Some(pool) = proxmox.pool(id) {
            self.show(id);
            self.add_members(range, id, &pool.members);
        }
    }

    fn add_members(&mut self, range: &Range, id: &str, members: &[Resource]) {
        let is_wanted =
            range.is_filtered() && (id == range.id || (range.user_is_admin && id == ADMIN_POOL));
        for member in members
            .iter()
            .filter(|member| matches!(member.kind.as_str(), "qemu" | "lxc"))
        {
            if !member.is_template {
                self.groups
                    .entry(id.into())
                    .or_default()
                    .push(member.name.clone());
            }
            if is_wanted {
                self.wanted_vms.insert(member.vmid);
            }
        }
    }

    /// A VM that was just cloned may not be in its pool yet, so the names of the range config count too.
    fn shows(&self, range: &Range, vm: &Resource) -> bool {
        !range.is_filtered()
            || self.wanted_vms.contains(&vm.vmid)
            || range.find_vm(&vm.name).is_some()
    }
}

/// A VM with a name of this computer is left out: Ansible would do there what it has to do here.
fn is_vm(resource: &Resource) -> bool {
    matches!(resource.kind.as_str(), "qemu" | "lxc" | "openvz")
        && !["localhost", "127.0.0.1", "::1"].contains(&resource.name.as_str())
}

fn in_pool_of(range: &Range, vm: &Resource) -> bool {
    !range.id.is_empty()
        && vm
            .fields
            .get("pool")
            .is_some_and(|pool| *pool == Value::string(&range.id))
}

fn group(hosts: impl IntoIterator<Item = String>) -> Value {
    let hosts = hosts.into_iter().map(Value::String).collect();
    Value::Object([("hosts".into(), Value::Array(hosts))].into())
}

fn meta(hosts: Object) -> Value {
    Value::Object([("hostvars".into(), Value::Object(hosts))].into())
}

/// An inventory without hosts. Ansible cannot work with an empty output.
pub fn empty(range: &Range) -> Object {
    let mut inventory = Object::from([
        ("all".into(), group([])),
        ("_meta".into(), meta(Object::new())),
    ]);
    if !range.id.is_empty() {
        inventory.insert(range.id.clone(), group([]));
    }
    inventory
}

pub fn list(proxmox: &Proxmox, range: &Range) -> Object {
    let pools = Pools::load(proxmox, range);
    let resources = match proxmox.resources() {
        Ok(resources) => resources,
        Err(error) => {
            eprintln!("Failed to get cluster resources: {error}");
            return empty(range);
        }
    };
    let vms: Vec<_> = resources
        .iter()
        .filter(|resource| is_vm(resource) && pools.shows(range, resource))
        .collect();
    let variables = all_host_variables(proxmox, range, &vms);

    // Templates have variables, but are in no group.
    let hosts = vms
        .iter()
        .filter(|vm| !vm.is_template)
        .map(|vm| vm.name.clone());
    let mut inventory = Object::from([("all".into(), group(hosts))]);
    let mut named: Vec<_> = vms.iter().zip(variables).collect();
    named.sort_by_key(|(vm, _)| in_pool_of(range, vm)); // of VMs with the same name, the last one counts
    let by_name: BTreeMap<String, Object> = named
        .into_iter()
        .map(|(vm, variables)| (vm.name.clone(), variables))
        .collect();
    let groups = grouped(pools, &by_name);
    let by_name = by_name
        .into_iter()
        .map(|(name, variables)| (name, Value::Object(variables)))
        .collect();
    inventory.insert("_meta".into(), meta(by_name));
    inventory.extend(groups);
    inventory
}

/// Asks for all VMs at once; the results have the order of the VMs.
fn all_host_variables(proxmox: &Proxmox, range: &Range, vms: &[&Resource]) -> Vec<Object> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(vec![Object::new(); vms.len()]);
    thread::scope(|scope| {
        for _ in 0..vms.len().min(WORKERS) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(vm) = vms.get(index) else {
                        return;
                    };
                    let variables = host_variables(proxmox, range, vm);
                    results.lock().unwrap_or_else(PoisonError::into_inner)[index] = variables;
                }
            });
        }
    });
    results.into_inner().unwrap_or_else(PoisonError::into_inner)
}

/// Adds the groups that come from the VMs themselves, and removes hosts that are not shown.
fn grouped(pools: Pools, hosts: &BTreeMap<String, Object>) -> Object {
    let Pools {
        mut groups,
        always_shown,
        ..
    } = pools;
    for (name, variables) in hosts {
        let mut add = |group: String| {
            // A group with a name that Ansible uses, or that a host has, would change what playbooks run on
            let reserved = ["all", "ungrouped", "localhost", "_meta"].contains(&group.as_str());
            if !reserved && !hosts.contains_key(&group) {
                groups.entry(group).or_default().push(name.clone());
            }
        };
        if let Some(Value::Array(from_notes)) = variables.get("groups") {
            from_notes.iter().for_each(|group| add(group.display()));
        }
        if variables
            .get("proxmox_status")
            .is_some_and(|status| status.display() == "running")
        {
            add("running".into());
        }
        if let Some(os) = variables
            .get("proxmox_os_id")
            .filter(|os| **os != Value::string(""))
        {
            add(os.display());
        }
    }

    let is_template = |variables: &Object| {
        variables
            .get("proxmox_template")
            .is_some_and(|value| value.display() == "1")
    };
    let mut shown = Object::new();
    for (name, members) in groups {
        let mut seen = BTreeSet::new();
        let members: Vec<_> = members
            .into_iter()
            .filter(|host| {
                hosts
                    .get(host)
                    .is_some_and(|variables| !is_template(variables))
                    && seen.insert(host.clone())
            })
            .collect();
        if !members.is_empty() || always_shown.contains(&name) {
            shown.insert(name, group(members));
        }
    }
    shown
}

/// The variables of one host; empty if it does not exist or the user may not see it.
pub fn host(proxmox: &Proxmox, range: &Range, name: &str) -> Object {
    let pools = if range.is_filtered() {
        Pools::load(proxmox, range)
    } else {
        Pools::default()
    };
    let resources = match proxmox.resources() {
        Ok(resources) => resources,
        Err(error) => {
            eprintln!("Failed to get cluster resources: {error}");
            return Object::new();
        }
    };
    resources
        .iter()
        .filter(|vm| vm.name == name && is_vm(vm) && pools.shows(range, vm))
        .max_by_key(|vm| in_pool_of(range, vm))
        .map(|vm| host_variables(proxmox, range, vm))
        .unwrap_or_default()
}

fn host_variables(proxmox: &Proxmox, range: &Range, vm: &Resource) -> Object {
    let mut variables: Object = vm
        .fields
        .iter()
        .map(|(field, value)| (format!("proxmox_{field}"), value.clone()))
        .collect();
    // Older playbooks use these names.
    for (name, old_name) in [
        ("proxmox_maxcpu", "proxmox_cpus"),
        ("proxmox_mem", "proxmox_memhost"),
    ] {
        if let Some(value) = variables.get(name).cloned() {
            variables.insert(old_name.into(), value);
        }
    }

    let config = proxmox.config(vm);
    if vm.is_template {
        // Never runs, so there is nothing to ask.
    } else if vm.kind == "qemu" {
        if vm.status == "running" {
            add_agent_variables(proxmox, range, vm, &mut variables);
        }
    } else if let Some(address) = config
        .get("net0")
        .and_then(|net0| container_address(&net0.display()))
        .filter(|address| may_have(range, vm, address))
    {
        variables.insert("ansible_host".into(), Value::String(address));
    }

    let notes = config
        .get("description")
        .map(Value::display)
        .unwrap_or_default();
    variables.extend(variables_from_notes(&notes));
    variables
}

/// Whether Ansible may use this address for the VM. In a list of all ranges, the others keep what they report.
fn may_have(range: &Range, vm: &Resource, address: &str) -> bool {
    let asked = range.is_filtered() || in_pool_of(range, vm);
    ipv4(address).is_some_and(|address| !asked || range.has_address(address))
}

/// Text of a guest. Ansible runs what is between `{{` and `}}`, so a VM must not be able to send that.
fn plain_text(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric() || " ._-+()/:,".contains(*c))
        .collect()
}

/// The ID of an OS becomes the name of a group.
fn is_os_id(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// May the notes of a VM set this variable? Everybody who can edit the VM can write them, so they must not choose how
/// and where Ansible connects, replace what Proxmox says or what our playbooks work out themselves (some of it ends up
/// in commands on the server), or contain a template, which Ansible would run.
fn is_harmless(name: &str, value: &Value) -> bool {
    const OURS: [&str; 7] = [
        "ansible_",
        "proxmox_",
        "lanista_",
        community::PREFIX,
        "range_",
        "router_",
        "office_",
    ];
    let text = value.display(); // with everything that is inside of it, also keys
    !OURS.iter().any(|start| name.starts_with(start))
        && !["{{", "{%", "{#"]
            .iter()
            .any(|mark| name.contains(mark) || text.contains(mark))
}

/// Anti-sandbox has removed the guest agent of this VM, and marked it with a tag.
fn is_hidden(vm: &Resource) -> bool {
    let tags = vm
        .fields
        .get("tags")
        .map(Value::display)
        .unwrap_or_default();
    tags.split([';', ',', ' ']).any(|tag| tag == "antisandbox")
}

fn add_agent_variables(proxmox: &Proxmox, range: &Range, vm: &Resource, variables: &mut Object) {
    let is_hidden = is_hidden(vm);
    let addresses = proxmox.agent_addresses(vm).or_else(|error| {
        if is_hidden {
            return Err(error);
        }
        thread::sleep(AGENT_RETRY_DELAY);
        proxmox.agent_addresses(vm)
    });
    let mut os_id = String::new();
    if let Some(os) = addresses.as_ref().ok().and_then(|_| proxmox.agent_os(vm)) {
        os_id = match os.id.as_str() {
            "mswindows" => "windows".into(),
            id if is_os_id(id) => os.id,
            _ => String::new(),
        };
        for (name, value) in [
            ("proxmox_os_id", os_id.clone()),
            ("proxmox_os_name", os.name),
            ("proxmox_os_machine", os.machine),
            ("proxmox_os_kernel", os.kernel_release),
            ("proxmox_os_version_id", os.version_id),
        ] {
            variables.insert(name.into(), Value::String(plain_text(&value)));
        }
    }

    let mut addresses = addresses.unwrap_or_default();
    addresses.retain(|address| may_have(range, vm, address));
    if let Some(address) = range.choose_address(&vm.name, &addresses, is_hidden) {
        variables.insert("ansible_host".into(), Value::String(address));
    }

    // The guest knows its OS best, then the range config; the name of the VM is only a hint for macOS.
    if os_id.is_empty() {
        let hint = || vm.name.to_lowercase().contains("macos").then_some("macos");
        if let Some(os) = range.configured_os(&vm.name).or_else(hint) {
            variables.insert("proxmox_os_id".into(), Value::string(os));
        }
    }
}

/// The IPv4 address in the `net0` of a container, like `name=eth0,bridge=vmbr0,ip=10.5.99.10/24`.
fn container_address(net0: &str) -> Option<String> {
    net0.match_indices("ip=").find_map(|(start, prefix)| {
        let text = &net0[start + prefix.len()..];
        let mut length = 0;
        for part in 0..4 {
            if part > 0 {
                length += text[length..].strip_prefix('.').map(|_| 1)?;
            }
            let digits = text[length..]
                .bytes()
                .take(3)
                .take_while(u8::is_ascii_digit)
                .count();
            length += Some(digits).filter(|digits| *digits > 0)?;
        }
        Some(text[..length].to_owned())
    })
}

/// Reads variables from the notes of a VM: JSON, also with single quotes as in Python. Any other text becomes the variable
/// `notes`. Leaves out what is not harmless.
fn variables_from_notes(notes: &str) -> Object {
    let read = |text: &str| match json::parse(text.as_bytes()) {
        Ok(Value::Null) => Some(Object::new()),
        Ok(value @ Value::Object(_)) if !value.numbers_fit() => None,
        Ok(Value::Object(variables)) => Some(variables),
        _ => None,
    };
    if notes.is_empty() {
        return Object::new();
    }
    let mut variables = read(notes)
        .or_else(|| read(&notes.replace('\'', "\"")))
        .unwrap_or_else(|| Object::from([("notes".into(), Value::string(notes))]));
    variables.retain(|name, value| is_harmless(name, value));
    variables
}

#[cfg(test)]
mod tests;
