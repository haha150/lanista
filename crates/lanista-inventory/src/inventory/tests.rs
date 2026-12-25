use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::sync::Arc;

use super::*;
use crate::options::Options;
use crate::range::ConfigVm;

/// A pretend Proxmox: path with query, status code, body. Any other request fails the test, because it would be a wasted one.
type Answers = Vec<(&'static str, u16, &'static str)>;

struct Server {
    proxmox: Proxmox,
    asked: Arc<Mutex<Vec<String>>>,
}

fn serve(answers: Answers) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let options = Options {
        url: format!("http://{}", listener.local_addr().unwrap()),
        ..Options::default()
    };
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&asked);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = BufReader::new(stream.unwrap());
            let mut request = String::new();
            stream.read_line(&mut request).unwrap();
            let mut token_sent = false;
            loop {
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                token_sent |= line == "Authorization: PVEAPIToken=user@pam!test=secret\r\n";
                if line.trim().is_empty() {
                    break;
                }
            }
            let path = request
                .split(' ')
                .nth(1)
                .unwrap_or_default()
                .trim_start_matches("/api2/json")
                .to_owned();
            let (_, code, body) = answers
                .iter()
                .find(|(known, ..)| *known == path)
                .unwrap_or(&("", 404, ""));
            let code = if token_sent { *code } else { 401 };
            log.lock().unwrap().push(path);
            let length = body.len();
            write!(
                stream.get_mut(),
                "HTTP/1.1 {code} x\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            )
            .unwrap();
        }
    });
    let mut proxmox = Proxmox::new(&options).unwrap();
    proxmox.use_token("user@pam!test=secret");
    Server { proxmox, asked }
}

fn range(id: &str, vms: Vec<ConfigVm>) -> Range {
    Range {
        id: id.into(),
        number: "7".into(),
        vms,
        ..Range::default()
    }
}

fn hosts<'a>(inventory: &'a Object, group: &str) -> Vec<&'a str> {
    let Some(Value::Object(group)) = inventory.get(group) else {
        panic!("no group {group}");
    };
    let Value::Array(hosts) = &group["hosts"] else {
        panic!("no hosts");
    };
    hosts
        .iter()
        .map(|host| {
            if let Value::String(host) = host {
                host.as_str()
            } else {
                panic!("wrong host")
            }
        })
        .collect()
}

fn variables<'a>(inventory: &'a Object, host: &str) -> &'a Object {
    let Value::Object(meta) = &inventory["_meta"] else {
        panic!("no _meta")
    };
    let Value::Object(all) = &meta["hostvars"] else {
        panic!("no hostvars")
    };
    let Value::Object(variables) = &all[host] else {
        panic!("no {host}")
    };
    variables
}

/// One pool with a VM and a container, both running, and a template outside of it.
fn stock() -> Answers {
    vec![
        (
            "/pools",
            200,
            r#"{"data":[{"poolid":"TEST7","comment":""}]}"#,
        ),
        (
            "/pools/?poolid=TEST7",
            200,
            r#"{"data":[{"poolid":"TEST7","members":[
                {"type":"qemu","vmid":100,"name":"TEST7-web","node":"node1","template":0},
                {"type":"lxc","vmid":200,"name":"TEST7-ct","node":"node1","template":0},
                {"type":"storage","id":"storage/node1/local"}]}]}"#,
        ),
        (
            "/cluster/resources?type=vm",
            200,
            r#"{"data":[
                {"type":"qemu","vmid":100,"name":"TEST7-web","node":"node1","status":"running","template":0,"maxcpu":2,"mem":1073741824},
                {"type":"lxc","vmid":200,"name":"TEST7-ct","node":"node1","status":"running","template":0,"maxcpu":1,"mem":536870912},
                {"type":"qemu","vmid":999,"name":"ubuntu-tmpl","node":"node1","status":"stopped","template":1,"maxcpu":1,"mem":0}]}"#,
        ),
        (
            "/nodes/node1/qemu/100/config",
            200,
            r#"{"data":{"description":"{\"groups\":[\"webservers\"],\"role\":\"frontend\"}","name":"TEST7-web"}}"#,
        ),
        (
            "/nodes/node1/lxc/200/config",
            200,
            r#"{"data":{"net0":"name=eth0,bridge=vmbr0,ip=10.7.10.42/24,gw=10.7.10.1"}}"#,
        ),
        ("/nodes/node1/qemu/999/config", 200, r#"{"data":{}}"#),
        (
            "/nodes/node1/qemu/100/agent/network-get-interfaces",
            200,
            r#"{"data":{"result":[
                {"name":"lo","ip-addresses":[{"ip-address-type":"ipv4","ip-address":"127.0.0.1"}]},
                {"name":"eth0","ip-addresses":[
                    {"ip-address-type":"ipv4","ip-address":"10.7.10.5"},
                    {"ip-address-type":"ipv4","ip-address":"172.20.0.1"}]}]}}"#,
        ),
        (
            "/nodes/node1/qemu/100/agent/get-osinfo",
            200,
            r#"{"data":{"result":{"id":"ubuntu","name":"Ubuntu","machine":"x86_64","kernel-release":"6.5.0","version-id":"22.04"}}}"#,
        ),
    ]
}

#[test]
fn list_builds_the_inventory() {
    let inventory = list(&serve(stock()).proxmox, &Range::default());
    let both = ["TEST7-web", "TEST7-ct"];
    assert_eq!(hosts(&inventory, "all"), both);
    assert_eq!(hosts(&inventory, "TEST7"), both);
    assert_eq!(hosts(&inventory, "running"), ["TEST7-ct", "TEST7-web"]);
    assert_eq!(hosts(&inventory, "webservers"), ["TEST7-web"]);
    assert_eq!(hosts(&inventory, "ubuntu"), ["TEST7-web"]);
    assert_eq!(inventory.len(), 6, "all, _meta and four groups");

    let web = variables(&inventory, "TEST7-web");
    assert_eq!(web["ansible_host"], Value::string("10.7.10.5"));
    assert_eq!(web["proxmox_os_id"], Value::string("ubuntu"));
    assert_eq!(web["role"], Value::string("frontend"));
    assert_eq!(web["proxmox_cpus"], web["proxmox_maxcpu"]);
    assert_eq!(web["proxmox_memhost"], web["proxmox_mem"]);
    assert_eq!(
        variables(&inventory, "TEST7-ct")["ansible_host"],
        Value::string("10.7.10.42")
    );
    assert_eq!(
        variables(&inventory, "ubuntu-tmpl")["proxmox_template"],
        Value::Number("1".into())
    );
}

const POOL_WITH_WEB: (&str, u16, &str) = (
    "/pools/?poolid=TEST7",
    200,
    r#"{"data":[{"poolid":"TEST7","members":[{"type":"qemu","vmid":100,"name":"TEST7-web","node":"node1","template":0}]}]}"#,
);
const EMPTY_POOL: (&str, u16, &str) = (
    "/pools/?poolid=TEST7",
    200,
    r#"{"data":[{"poolid":"TEST7","members":[]}]}"#,
);
const WEB_AND_OTHER: (&str, u16, &str) = (
    "/cluster/resources?type=vm",
    200,
    r#"{"data":[
        {"type":"qemu","vmid":100,"name":"TEST7-web","node":"node1","status":"stopped","template":0},
        {"type":"qemu","vmid":500,"name":"OTHER-leaky","node":"node1","status":"stopped","template":0}]}"#,
);
const WEB_CONFIG: (&str, u16, &str) = ("/nodes/node1/qemu/100/config", 200, r#"{"data":{}}"#);

fn web_in_config() -> Vec<ConfigVm> {
    vec![ConfigVm {
        name: "{{ range_id }}-web".into(),
        vlan: 10,
        ip_last_octet: 5,
        linux: true,
        ..ConfigVm::default()
    }]
}

#[test]
fn list_of_one_range_has_only_its_vms() {
    let server = serve(vec![POOL_WITH_WEB, WEB_AND_OTHER, WEB_CONFIG]);
    let inventory = list(&server.proxmox, &range("TEST7", Vec::new()));
    assert_eq!(hosts(&inventory, "all"), ["TEST7-web"]);
    assert_eq!(hosts(&inventory, "TEST7"), ["TEST7-web"]);
    assert_eq!(
        inventory.keys().collect::<Vec<_>>(),
        ["TEST7", "_meta", "all"]
    );
    assert!(!inventory["_meta"].to_document(false).contains("OTHER"));
    assert_eq!(
        server.asked.lock().unwrap().len(),
        3,
        "nothing is asked about other VMs"
    );
}

#[test]
fn vm_of_the_config_is_shown_before_it_is_in_the_pool() {
    let answers = || vec![EMPTY_POOL, WEB_AND_OTHER, WEB_CONFIG];
    let range = range("TEST7", web_in_config());
    assert_eq!(
        hosts(&list(&serve(answers()).proxmox, &range), "all"),
        ["TEST7-web"]
    );
    let web = host(&serve(answers()).proxmox, &range, "TEST7-web");
    assert_eq!(web["proxmox_name"], Value::string("TEST7-web"));
}

#[test]
fn failed_request_gives_an_empty_inventory() {
    let server = serve(vec![
        EMPTY_POOL,
        (
            "/cluster/resources?type=vm",
            500,
            r#"{"errors":"temporary failure"}"#,
        ),
    ]);
    let inventory = Value::Object(list(&server.proxmox, &range("TEST7", Vec::new())));
    assert_eq!(
        inventory.to_document(false),
        "{\"TEST7\":{\"hosts\":[]},\"_meta\":{\"hostvars\":{}},\"all\":{\"hosts\":[]}}\n"
    );
}

#[test]
fn config_replaces_an_unreachable_agent() {
    let server = serve(vec![
        EMPTY_POOL,
        (
            "/cluster/resources?type=vm",
            200,
            r#"{"data":[{"type":"qemu","vmid":100,"name":"TEST7-dc","node":"node1","status":"running","template":0}]}"#,
        ),
        WEB_CONFIG,
        (
            "/nodes/node1/qemu/100/agent/network-get-interfaces",
            500,
            r#"{"errors":"agent not running"}"#,
        ),
    ]);
    let dc = ConfigVm {
        name: "{{ range_id }}-dc".into(),
        vlan: 10,
        ip_last_octet: 9,
        windows: true,
        force_ip: true,
        ..ConfigVm::default()
    };
    let inventory = list(&server.proxmox, &range("TEST7", vec![dc]));
    let dc = variables(&inventory, "TEST7-dc");
    assert_eq!(dc["proxmox_os_id"], Value::string("windows"));
    assert_eq!(dc["ansible_host"], Value::string("10.7.10.9"));
    let asked = server.asked.lock().unwrap();
    assert_eq!(
        asked.iter().filter(|path| path.contains("/agent/")).count(),
        2,
        "the agent is asked twice, but not for its OS"
    );
}

/// The OS of a running VM named `name`, for an answer of its agent.
fn os_of(name: &str, configured: bool, agent: Option<(u16, &'static str)>) -> Object {
    let resources = match name {
        "TEST7-runner" => {
            r#"{"data":[{"type":"qemu","vmid":400,"name":"TEST7-runner","node":"node1","status":"running"}]}"#
        }
        "my-macos-runner" => {
            r#"{"data":[{"type":"qemu","vmid":400,"name":"my-macos-runner","node":"node1","status":"running"}]}"#
        }
        _ => panic!("unknown VM"),
    };
    let mut answers = vec![
        ("/pools", 200, r#"{"data":[]}"#),
        ("/cluster/resources?type=vm", 200, resources),
        ("/nodes/node1/qemu/400/config", 200, r#"{"data":{}}"#),
    ];
    if let Some((code, os)) = agent {
        answers.push((
            "/nodes/node1/qemu/400/agent/network-get-interfaces",
            200,
            r#"{"data":{"result":[]}}"#,
        ));
        answers.push(("/nodes/node1/qemu/400/agent/get-osinfo", code, os));
    }
    let vm = ConfigVm {
        name: "{{ range_id }}-runner".into(),
        vlan: 10,
        ip_last_octet: 9,
        macos: true,
        force_ip: true,
        ..ConfigVm::default()
    };
    let range = if configured {
        range("TEST7", vec![vm])
    } else {
        Range::default()
    };
    list(&serve(answers).proxmox, &range)
}

#[test]
fn os_from_agent_config_or_name() {
    type Agent = Option<(u16, &'static str)>;
    let cases: [(&str, Agent, &str); 7] = [
        ("agent unavailable", None, "macos"),
        (
            "os info unavailable",
            Some((500, r#"{"errors":"unsupported"}"#)),
            "macos",
        ),
        ("os info absent", Some((200, r#"{"data":{}}"#)), "macos"),
        (
            "os id empty",
            Some((200, r#"{"data":{"result":{"id":"","name":"macOS"}}}"#)),
            "macos",
        ),
        (
            "agent macos",
            Some((200, r#"{"data":{"result":{"id":"macos"}}}"#)),
            "macos",
        ),
        (
            "agent osx",
            Some((200, r#"{"data":{"result":{"id":"osx"}}}"#)),
            "osx",
        ),
        (
            "agent takes precedence",
            Some((200, r#"{"data":{"result":{"id":"ubuntu"}}}"#)),
            "ubuntu",
        ),
    ];
    for (name, agent, want) in cases {
        let inventory = os_of("TEST7-runner", true, agent);
        let runner = variables(&inventory, "TEST7-runner");
        assert_eq!(runner["proxmox_os_id"], Value::string(want), "{name}");
        assert_eq!(runner["ansible_host"], Value::string("10.7.10.9"), "{name}");
        assert_eq!(hosts(&inventory, want), ["TEST7-runner"], "{name}");
        assert!(
            want == "macos" || !inventory.contains_key("macos"),
            "{name}"
        );
    }

    let inventory = os_of("my-macos-runner", false, Some((200, r#"{"data":{}}"#)));
    assert_eq!(
        variables(&inventory, "my-macos-runner")["proxmox_os_id"],
        Value::string("macos")
    );
    let inventory = os_of(
        "TEST7-runner",
        false,
        Some((200, r#"{"data":{"result":{"id":"mswindows"}}}"#)),
    );
    assert_eq!(
        variables(&inventory, "TEST7-runner")["proxmox_os_id"],
        Value::string("windows")
    );
}

#[test]
fn single_host() {
    let web = host(&serve(stock()).proxmox, &Range::default(), "TEST7-web");
    assert_eq!(web["ansible_host"], Value::string("10.7.10.5"));
    assert_eq!(web["proxmox_os_id"], Value::string("ubuntu"));
    assert!(host(&serve(stock()).proxmox, &Range::default(), "no-such-host").is_empty());

    let server = serve(vec![POOL_WITH_WEB, WEB_AND_OTHER]);
    assert!(host(&server.proxmox, &range("TEST7", Vec::new()), "OTHER-leaky").is_empty());
}

#[test]
fn many_vms_keep_their_order() {
    let names: Vec<_> = (0..200).map(|number| format!("vm{number}")).collect();
    let resource = |name: &String| {
        format!(r#"{{"type":"qemu","vmid":1,"name":"{name}","node":"n","status":"stopped"}}"#)
    };
    let resources = format!(
        r#"{{"data":[{}]}}"#,
        names.iter().map(resource).collect::<Vec<_>>().join(",")
    );
    let server = serve(vec![
        ("/pools", 200, r#"{"data":[]}"#),
        ("/cluster/resources?type=vm", 200, resources.leak()),
    ]);
    assert_eq!(
        hosts(&list(&server.proxmox, &Range::default()), "all"),
        names
    );
}

fn member(kind: &str, vmid: u64, name: &str, is_template: bool) -> Resource {
    Resource {
        kind: kind.into(),
        vmid,
        name: name.into(),
        is_template,
        ..Resource::default()
    }
}

fn pools_with(range: &Range, id: &str) -> Pools {
    let mut pools = Pools::default();
    let members = [
        member("qemu", 100, "vm-a", false),
        member("qemu", 101, "vm-tmpl", true),
        member("lxc", 200, "ct-a", false),
        member("storage", 0, "local", false),
    ];
    pools.add_members(range, id, &members);
    pools
}

#[test]
fn pool_members() {
    let pools = pools_with(&Range::default(), "POOL1");
    assert_eq!(pools.groups["POOL1"], ["vm-a", "ct-a"]);
    assert!(
        pools.wanted_vms.is_empty(),
        "without a range all VMs are shown"
    );

    let own = range("RANGE7", Vec::new());
    assert_eq!(
        pools_with(&own, "RANGE7").wanted_vms,
        [100, 101, 200].into()
    );
    assert!(pools_with(&own, "OTHER").wanted_vms.is_empty());
    assert!(pools_with(&own, ADMIN_POOL).wanted_vms.is_empty());
    let admin = Range {
        user_is_admin: true,
        ..range("RANGE7", Vec::new())
    };
    assert_eq!(
        pools_with(&admin, ADMIN_POOL).wanted_vms,
        [100, 101, 200].into()
    );
    let all = Range {
        return_all_ranges: true,
        ..range("RANGE7", Vec::new())
    };
    assert!(pools_with(&all, "RANGE7").wanted_vms.is_empty());
}

#[test]
fn notes() {
    let read = |notes| {
        Value::Object(variables_from_notes(notes))
            .to_document(false)
            .trim_end()
            .to_owned()
    };
    assert_eq!(read(""), "{}");
    assert_eq!(read("null"), "{}");
    assert_eq!(
        read(r#"{"groups": ["webservers", "prod"], "owner": "ops"}"#),
        r#"{"groups":["webservers","prod"],"owner":"ops"}"#
    );
    assert_eq!(
        read("{'role': 'db', 'tier': 'edge'}\n"),
        r#"{"role":"db","tier":"edge"}"#
    );
    assert_eq!(
        read("Just some free-form text"),
        r#"{"notes":"Just some free-form text"}"#
    );
    assert_eq!(read("[1]"), r#"{"notes":"[1]"}"#);
}

#[test]
fn notes_set_only_harmless_variables() {
    let kept = |notes: &str| -> Vec<String> { variables_from_notes(notes).into_keys().collect() };
    assert_eq!(
        kept(
            r#"{"groups": ["web"], "owner": "a $b & {c}", "tier": {"x": [1, null]},
                "ansible_connection": "local", "ansible_host": "10.0.0.1", "proxmox_os_id": "windows",
                "lanista_template_user": "x", "range_id": "x", "router_vm_id": "1; x",
                "office_x": "x", "a": "{{ x }}", "b": ["{% x %}"], "c": {"d": {"e {{ x }}": 1}}, "f": "{# x",
                "{{ g }}": 1}"#
        ),
        ["groups", "owner", "tier"]
    );
    assert!(kept(r#"{"groups": ["web", "{{ x }}"]}"#).is_empty());
    assert!(kept("{'a': '{{ x }}'}").is_empty());
    assert!(
        kept(&format!(
            r#"{{"{}install_path": "x"}}"#,
            crate::community::PREFIX
        ))
        .is_empty()
    );
    assert!(kept("Just text with {{ x }}").is_empty());
}

/// The inventory of range TEST7 with one VM in its pool, `web`, for these notes and answers of its agent.
fn inventory_of_web(range: &Range, notes: &str, addresses: &str, os: &str) -> Object {
    let config = Object::from([("description".into(), Value::string(notes))]);
    let config = Value::Object([("data".into(), Value::Object(config))].into());
    let addresses =
        format!(r#"{{"data":{{"result":[{{"name":"eth0","ip-addresses":[{addresses}]}}]}}}}"#);
    let server = serve(vec![
        ("/pools", 200, r#"{"data":[{"poolid":"TEST7"}]}"#),
        POOL_WITH_WEB,
        (
            "/cluster/resources?type=vm",
            200,
            r#"{"data":[{"type":"qemu","vmid":100,"name":"TEST7-web","node":"node1","status":"running","pool":"TEST7"},
                {"type":"qemu","vmid":100,"name":"TEST7-web","node":"node1","status":"stopped","pool":"OTHER"},
                {"type":"qemu","vmid":100,"name":"localhost","node":"node1","status":"running","pool":"TEST7"}]}"#,
        ),
        (
            "/nodes/node1/qemu/100/config",
            200,
            config.to_document(false).leak(),
        ),
        (
            "/nodes/node1/qemu/100/agent/network-get-interfaces",
            200,
            addresses.leak(),
        ),
        (
            "/nodes/node1/qemu/100/agent/get-osinfo",
            200,
            format!(r#"{{"data":{{"result":{os}}}}}"#).leak(),
        ),
    ]);
    list(&server.proxmox, range)
}

#[test]
fn a_guest_sends_only_plain_text() {
    let os = r#"{"id":"{{ x }}","name":"Debian {{ x }}{% y %}\n(13)","machine":"{# x86_64","kernel-release":"6.1.0-x+1",
        "version-id":"{{13}}"}"#;
    let inventory = inventory_of_web(&range("TEST7", web_in_config()), "", "", os);
    let web = variables(&inventory, "TEST7-web");
    assert_eq!(
        web["proxmox_os_id"],
        Value::string("linux"),
        "from the config"
    );
    assert_eq!(web["proxmox_os_name"], Value::string("Debian  x  y (13)"));
    assert_eq!(web["proxmox_os_machine"], Value::string(" x86_64"));
    assert_eq!(web["proxmox_os_kernel"], Value::string("6.1.0-x+1"));
    assert_eq!(web["proxmox_os_version_id"], Value::string("13"));
}

#[test]
fn a_vm_cannot_change_groups_and_hosts_of_ansible() {
    let notes = r#"{"groups":["all","_meta","localhost","ungrouped","TEST7-web","mine"]}"#;
    let all_ranges = Range {
        return_all_ranges: true,
        ..range("TEST7", Vec::new())
    };
    for range in [&range("TEST7", Vec::new()), &all_ranges] {
        let inventory = inventory_of_web(range, notes, "", r#"{"id":"all"}"#);
        assert_eq!(
            inventory.keys().collect::<Vec<_>>(),
            ["TEST7", "_meta", "all", "mine", "running"]
        );
        let web = variables(&inventory, "TEST7-web");
        assert_eq!(web["proxmox_pool"], Value::string("TEST7"), "not OTHER's");
        assert!(!hosts(&inventory, "all").contains(&"localhost"));
    }
}

#[test]
fn a_guest_cannot_have_an_address_of_another_range() {
    const OTHER: &str = r#"{"ip-address":"10.8.10.5"}"#;
    const BOTH: &str = r#"{"ip-address":"10.8.10.5"},{"ip-address":"10.7.10.77"}"#;
    let all_ranges = Range {
        return_all_ranges: true,
        ..range("TEST7", Vec::new())
    };
    for (range, addresses, want) in [
        (&range("TEST7", Vec::new()), OTHER, None),
        (&range("TEST7", web_in_config()), BOTH, Some("10.7.10.77")),
        (&all_ranges, OTHER, None),
    ] {
        let inventory = inventory_of_web(range, "", addresses, "{}");
        let found = variables(&inventory, "TEST7-web").get("ansible_host");
        assert_eq!(found, want.map(Value::string).as_ref());
    }
    let of_another_range = member("qemu", 1, "OTHER-web", false);
    assert!(may_have(&all_ranges, &of_another_range, "10.8.10.5"));
}

#[test]
fn addresses_of_containers() {
    for (net0, want) in [
        (
            "name=eth0,bridge=vmbr0,ip=10.5.99.10/24,gw=10.5.99.1",
            Some("10.5.99.10"),
        ),
        ("ip=dhcp,ip=1.2.3.4567", Some("1.2.3.456")),
        ("name=eth0,bridge=vmbr0,ip=dhcp", None),
        ("ip=1.2.3", None),
        ("ip=1.2.3.", None),
        ("ip=1234.2.3.4", None),
        ("", None),
    ] {
        assert_eq!(container_address(net0).as_deref(), want, "{net0}");
    }
}
