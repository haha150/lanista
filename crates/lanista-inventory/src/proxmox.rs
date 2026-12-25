//! The part of the Proxmox API that an inventory needs.

use std::collections::BTreeMap;

use crate::http::{self, Request, Response};
use crate::json::{self, Object, Value};
use crate::options::Options;
use crate::tls;

const MAX_ERROR_DETAIL: usize = 512;

pub struct Proxmox {
    client: http::Client,
    /// Ends in `api2/json`.
    base: String,
    /// The headers that say who asks.
    credentials: Vec<(&'static str, String)>,
}

/// A VM or container, as the cluster lists it.
#[derive(Debug, Default)]
pub struct Resource {
    pub kind: String,
    pub vmid: u64,
    pub name: String,
    pub node: String,
    pub status: String,
    pub is_template: bool,
    /// Everything that is known and not empty or 0, by Proxmox's names.
    pub fields: Object,
}

pub struct Pool {
    pub id: String,
    pub members: Vec<Resource>,
}

#[derive(Debug, PartialEq)]
pub struct OsInfo {
    pub id: String,
    pub name: String,
    pub machine: String,
    pub kernel_release: String,
    pub version_id: String,
}

impl Proxmox {
    pub fn new(options: &Options) -> Result<Self, String> {
        let tls = tls::client_config(options.trust_invalid_certs)
            .map_err(|error| tls::error_text(&error))?;
        let slash = if options.url.ends_with('/') { "" } else { "/" };
        Ok(Self {
            client: http::Client::new(tls, !options.trust_invalid_certs),
            base: format!("{}{slash}api2/json", options.url),
            credentials: Vec::new(),
        })
    }

    pub fn use_token(&mut self, token: &str) {
        self.credentials = vec![("Authorization", format!("PVEAPIToken={token}"))];
    }

    /// Signs in with name and password. The ticket is valid for 2 hours, longer than any inventory takes.
    pub fn sign_in(&mut self, username: &str, password: &str) -> Result<(), String> {
        let quoted = |text| Value::string(text).to_document(false);
        let login = format!(
            r#"{{"username":{},"password":{}}}"#,
            quoted(username).trim_end(),
            quoted(password).trim_end()
        );
        let answer = self.request("POST", "/access/ticket", Some(&login))?;
        let session = match &answer {
            Value::Null => return Ok(()),
            answer => fields(answer, "", "proxmox.Session")?,
        };
        let ticket = text(session, "", "ticket")?;
        let csrf_token = text(session, "", "CSRFPreventionToken")?;
        self.credentials = vec![
            ("Cookie", format!("PVEAuthCookie={ticket}")),
            ("CSRFPreventionToken", csrf_token),
        ];
        Ok(())
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        self.request("GET", path, None)
    }

    /// Gives what is in the `data` of the answer.
    fn request(&self, method: &str, path: &str, json: Option<&str>) -> Result<Value, String> {
        let url = format!("{}{path}", self.base);
        let headers: Vec<_> = self
            .credentials
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        let response = self.client.send(&Request {
            method,
            url: &url,
            secret_headers: &headers,
            json,
        })?;
        if !(200..300).contains(&response.code) {
            return Err(refusal(&response));
        }
        match json::parse(&response.body?)? {
            Value::Object(mut answer) => Ok(answer.remove("data").unwrap_or(Value::Object(answer))),
            Value::Null => Ok(Value::Null),
            other => Err(format!(
                "json: cannot unmarshal {} into Go value of type map[string]jsontext.Value",
                other.kind()
            )),
        }
    }

    /// The names of all pools.
    pub fn pools(&self) -> Result<Vec<String>, String> {
        Ok(self
            .read_pools("/pools")?
            .into_iter()
            .map(|pool| pool.id)
            .collect())
    }

    /// One pool with its members. `/pools/{id}` does not know nested pools, so the ID is a parameter.
    pub fn pool(&self, id: &str) -> Option<Pool> {
        let mut pools = self
            .read_pools(&format!("/pools/?poolid={}", http::escape_query(id)))
            .ok()?;
        pools.pop().filter(|_| pools.is_empty())
    }

    fn read_pools(&self, path: &str) -> Result<Vec<Pool>, String> {
        let answer = self.get(path)?;
        let pools = list(&answer, "", "proxmox.Pools")?;
        pools
            .iter()
            .enumerate()
            .filter(|(_, pool)| **pool != Value::Null)
            .map(|(index, pool)| read_pool(pool, index))
            .collect()
    }

    /// All VMs and containers of the cluster, with one request.
    pub fn resources(&self) -> Result<Vec<Resource>, String> {
        let answer = self.get("/cluster/resources?type=vm")?;
        read_resources(list(&answer, "", "proxmox.ClusterResources")?, "")
    }

    /// The configuration; empty if it cannot be read.
    pub fn config(&self, vm: &Resource) -> Object {
        match self.get(&format!(
            "/nodes/{}/{}/{}/config",
            vm.node, vm.kind, vm.vmid
        )) {
            Ok(Value::Object(config)) => config,
            _ => Object::new(),
        }
    }

    /// The addresses that the guest agent reports, without those of the interface `lo`.
    pub fn agent_addresses(&self, vm: &Resource) -> Result<Vec<String>, String> {
        let answer = self.get(&format!(
            "/nodes/{}/qemu/{}/agent/network-get-interfaces",
            vm.node, vm.vmid
        ))?;
        read_addresses(&answer)
    }

    pub fn agent_os(&self, vm: &Resource) -> Option<OsInfo> {
        read_os(
            &self
                .get(&format!(
                    "/nodes/{}/qemu/{}/agent/get-osinfo",
                    vm.node, vm.vmid
                ))
                .ok()?,
        )
    }
}

/// The message for an answer that is not a success. Proxmox puts its reason in the status line, and sometimes more of it in the body.
fn refusal(response: &Response) -> String {
    let status = &response.status;
    let body = response.body.as_deref().unwrap_or_default();
    let details = json::raw_members(body).unwrap_or_default();
    if response.code == 400 {
        let detail = match details.get("errors") {
            Some(errors) => String::from_utf8_lossy(errors).into_owned(),
            None => shorten(body),
        };
        if !detail.is_empty() {
            return format!("bad request: {status} - {detail}");
        }
    }
    let message = match details.get("message").map(|raw| json::parse(raw)) {
        Some(Ok(Value::String(message))) => message,
        _ => String::new(),
    };
    let reason = status
        .split_once(' ')
        .map_or("", |(_, reason)| reason.trim());
    let message = message.trim();
    let more = message.strip_prefix(reason).unwrap_or(message).trim();
    let text = if more.is_empty() {
        status.clone()
    } else {
        format!("{status}: {more}")
    };
    match response.code {
        400 => format!("bad request: {text}"),
        401 | 403 => format!("not authorized to access endpoint: {text}"),
        _ => text,
    }
}

fn shorten(body: &[u8]) -> String {
    match body.get(..MAX_ERROR_DETAIL) {
        Some(start) if body.len() > MAX_ERROR_DETAIL => {
            format!("{} [truncated]", String::from_utf8_lossy(start))
        }
        _ => String::from_utf8_lossy(body).into_owned(),
    }
}

// The functions below read answers as strictly as Go does with its types. `path` is where in the answer something is, for messages.

fn mismatch(value: &Value, path: &str, field: &str, wanted: &str) -> String {
    let found = match value {
        Value::Number(raw) if matches!(wanted, "uint64" | "int" | "float64") => {
            format!("number {raw}")
        }
        value => value.kind().to_owned(),
    };
    let place = match (path, field) {
        ("", "") => "Go value".into(),
        (path, "") => path.to_owned(),
        (path, field) => format!("Go struct field {path}.{field}"),
    };
    format!("json: cannot unmarshal {found} into {place} of type {wanted}")
}

fn fields<'a>(value: &'a Value, path: &str, name: &str) -> Result<&'a Object, String> {
    match value {
        Value::Object(fields) => Ok(fields),
        other => Err(mismatch(other, path, "", name)),
    }
}

fn list<'a>(value: &'a Value, path: &str, name: &str) -> Result<&'a [Value], String> {
    match value {
        Value::Null => Ok(&[]),
        Value::Array(items) => Ok(items),
        other => Err(mismatch(other, path, "", name)),
    }
}

fn text(fields: &Object, path: &str, field: &str) -> Result<String, String> {
    match fields.get(field) {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(text)) => Ok(text.clone()),
        Some(other) => Err(mismatch(other, path, field, "string")),
    }
}

fn whole_number(fields: &Object, path: &str, field: &str) -> Result<u64, String> {
    match fields.get(field) {
        None | Some(Value::Null) => Ok(0),
        Some(value @ Value::Number(raw)) => raw
            .parse()
            .map_err(|_| mismatch(value, path, field, "uint64")),
        Some(other) => Err(mismatch(other, path, field, "uint64")),
    }
}

fn integer(fields: &Object, path: &str, field: &str) -> Result<i64, String> {
    match fields.get(field) {
        None | Some(Value::Null) => Ok(0),
        Some(value @ Value::Number(raw)) => {
            raw.parse().map_err(|_| mismatch(value, path, field, "int"))
        }
        Some(other) => Err(mismatch(other, path, field, "int")),
    }
}

fn read_pool(pool: &Value, index: usize) -> Result<Pool, String> {
    let path = format!(".{index}");
    let pool = fields(pool, &path, "proxmox.Pool")?;
    let members = match pool.get("members") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(members)) => read_resources(members, &format!("{path}.members"))?,
        Some(other) => {
            return Err(mismatch(
                other,
                &path,
                "members",
                "[]proxmox.ClusterResource",
            ));
        }
    };
    text(pool, &path, "comment")?;
    Ok(Pool {
        id: text(pool, &path, "poolid")?,
        members,
    })
}

fn read_resources(resources: &[Value], path: &str) -> Result<Vec<Resource>, String> {
    let resources = resources
        .iter()
        .enumerate()
        .filter(|(_, resource)| **resource != Value::Null);
    resources
        .map(|(index, resource)| read_resource(resource, &format!("{path}.{index}")))
        .collect()
}

fn read_resource(resource: &Value, path: &str) -> Result<Resource, String> {
    const TEXTS: [&str; 11] = [
        "id",
        "type",
        "content",
        "hastate",
        "level",
        "name",
        "node",
        "plugintype",
        "pool",
        "status",
        "storage",
    ];
    const NUMBERS: [&str; 14] = [
        "cgroup-mode",
        "disk",
        "diskread",
        "diskwrite",
        "maxcpu",
        "maxdisk",
        "maxmem",
        "mem",
        "netin",
        "netout",
        "shared",
        "template",
        "uptime",
        "vmid",
    ];
    let source = fields(resource, path, "proxmox.ClusterResource")?;
    let mut known = Object::new();
    for field in TEXTS.into_iter().chain(["tags"]) {
        let text = text(source, path, field)?;
        if !text.is_empty() || matches!(field, "id" | "type") {
            known.insert(field.into(), Value::String(text));
        }
    }
    for field in NUMBERS {
        let number = whole_number(source, path, field)?;
        if number != 0 {
            known.insert(field.into(), Value::Number(number.to_string()));
        }
    }
    match source.get("cpu") {
        None | Some(Value::Null) => {}
        Some(value @ Value::Number(raw)) if value.numbers_fit() => {
            if !json::is_zero(raw) {
                known.insert("cpu".into(), value.clone());
            }
        }
        Some(other) => return Err(mismatch(other, path, "cpu", "float64")),
    }
    Ok(Resource {
        kind: text(source, path, "type")?,
        vmid: whole_number(source, path, "vmid")?,
        name: text(source, path, "name")?,
        node: text(source, path, "node")?,
        status: text(source, path, "status")?,
        is_template: whole_number(source, path, "template")? == 1,
        fields: known,
    })
}

/// What a guest agent answers is in a `result` inside of `data`.
fn agent_result(answer: &Value) -> Result<&Value, String> {
    if *answer == Value::Null {
        return Ok(answer);
    }
    Ok(fields(answer, "", "struct")?
        .get("result")
        .unwrap_or(&Value::Null))
}

fn read_addresses(answer: &Value) -> Result<Vec<String>, String> {
    let mut addresses = Vec::new();
    for interface in list(
        agent_result(answer)?,
        ".result",
        "[]*proxmox.AgentNetworkIface",
    )? {
        if *interface == Value::Null {
            continue;
        }
        let interface = fields(interface, ".result", "proxmox.AgentNetworkIface")?;
        let name = text(interface, ".result", "name")?;
        text(interface, ".result", "hardware-address")?;
        let own = interface.get("ip-addresses").unwrap_or(&Value::Null);
        for address in list(
            own,
            ".result.ip-addresses",
            "[]*proxmox.AgentNetworkIPAddress",
        )? {
            if *address == Value::Null {
                continue;
            }
            let address = fields(
                address,
                ".result.ip-addresses",
                "proxmox.AgentNetworkIPAddress",
            )?;
            for field in ["ip-address-type", "mac-address"] {
                text(address, ".result.ip-addresses", field)?;
            }
            integer(address, ".result.ip-addresses", "prefix")?;
            let address = text(address, ".result.ip-addresses", "ip-address")?;
            if name != "lo" {
                addresses.push(address);
            }
        }
    }
    Ok(addresses)
}

fn read_os(answer: &Value) -> Option<OsInfo> {
    const TEXTS: [&str; 8] = [
        "version",
        "version-id",
        "id",
        "machine",
        "pretty-name",
        "name",
        "kernel-release",
        "kernel-version",
    ];
    let Value::Object(info) = agent_result(answer).ok()? else {
        return None;
    };
    // One field of a wrong type makes the whole answer doubtful, as in the Go program.
    let mut texts: BTreeMap<_, _> = TEXTS
        .into_iter()
        .map(|field| Some((field, text(info, ".result", field).ok()?)))
        .collect::<Option<_>>()?;
    let mut take = |field| texts.remove(field).unwrap_or_default();
    Some(OsInfo {
        id: take("id"),
        name: take("name"),
        machine: take("machine"),
        kernel_release: take("kernel-release"),
        version_id: take("version-id"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Value {
        json::parse(text.as_bytes()).unwrap()
    }

    fn refused(code: u16, status: &str, body: &str) -> String {
        refusal(&Response {
            code,
            status: status.into(),
            location: None,
            body: Ok(body.into()),
        })
    }

    #[test]
    fn refusals() {
        assert_eq!(
            refused(500, "500 no such pool", r#"{"data":null}"#),
            "500 no such pool"
        );
        assert_eq!(refused(500, "500 a", r#"{"message":"a\nb\n"}"#), "500 a: b");
        assert_eq!(
            refused(401, "401 No ticket", ""),
            "not authorized to access endpoint: 401 No ticket"
        );
        assert_eq!(
            refused(400, "400 Wrong", r#"{"errors":{"a": "b"}}"#),
            r#"bad request: 400 Wrong - {"a": "b"}"#
        );
        assert_eq!(refused(400, "400 Wrong", ""), "bad request: 400 Wrong");
        assert!(refused(400, "400 Wrong", &"x".repeat(600)).ends_with("x [truncated]"));
    }

    fn resources(text: &str) -> Result<Vec<Resource>, String> {
        read_resources(list(&parse(text), "", "proxmox.ClusterResources")?, "")
    }

    #[test]
    fn resources_keep_only_what_is_set() {
        let text = r#"[{"id":"qemu/100","type":"qemu","vmid":100,"name":"a","cpu":0,"mem":5,"template":0,"new":1,"tags":"x;y"}]"#;
        let resources = resources(text).unwrap();
        let fields = Value::Object(resources[0].fields.clone()).to_document(false);
        assert_eq!(
            fields,
            "{\"id\":\"qemu/100\",\"mem\":5,\"name\":\"a\",\"tags\":\"x;y\",\"type\":\"qemu\",\"vmid\":100}\n"
        );
        assert_eq!((resources[0].vmid, resources[0].is_template), (100, false));
    }

    #[test]
    fn wrong_types() {
        for (text, want) in [
            (
                "{}",
                "object into Go value of type proxmox.ClusterResources",
            ),
            ("[5]", "number into .0 of type proxmox.ClusterResource"),
            (
                r#"[{},{"template":"1"}]"#,
                "string into Go struct field .1.template of type uint64",
            ),
            (
                r#"[{"template":1.0}]"#,
                "number 1.0 into Go struct field .0.template of type uint64",
            ),
            (
                r#"[{"cpu":1e999}]"#,
                "number 1e999 into Go struct field .0.cpu of type float64",
            ),
            (
                r#"[{"name":1}]"#,
                "number into Go struct field .0.name of type string",
            ),
        ] {
            assert_eq!(
                resources(text).unwrap_err(),
                format!("json: cannot unmarshal {want}")
            );
        }
        assert!(resources("null").unwrap().is_empty());
        assert!(resources("[null]").unwrap().is_empty());
    }

    #[test]
    fn addresses() {
        let answer = r#"{"result":[
            {"name":"lo","ip-addresses":[{"ip-address":"127.0.0.1"}]},
            {"name":"eth0","ip-addresses":[{"ip-address":"10.5.10.20"},{"ip-address":"fe80::1"}]},
            {"name":"eth1"}]}"#;
        assert_eq!(
            read_addresses(&parse(answer)).unwrap(),
            ["10.5.10.20", "fe80::1"]
        );
        assert!(read_addresses(&parse("{}")).unwrap().is_empty());
        assert!(read_addresses(&parse("null")).unwrap().is_empty());
        assert!(read_addresses(&parse(r#"{"result":"x"}"#)).is_err());
        let with = |field: &str| {
            let address = format!(r#"{{"ip-address":"1.2.3.4",{field}}}"#);
            read_addresses(&parse(&format!(
                r#"{{"result":[{{"ip-addresses":[{address}]}}]}}"#
            )))
        };
        assert_eq!(with(r#""prefix":-1"#).unwrap(), ["1.2.3.4"]);
        assert!(with(r#""prefix":"24""#).is_err());
        assert!(with(r#""ip-address-type":4"#).is_err());
    }

    #[test]
    fn os_info() {
        assert_eq!(
            read_os(&parse(r#"{"result":{"id":"debian","version-id":"13"}}"#))
                .unwrap()
                .version_id,
            "13"
        );
        assert_eq!(read_os(&parse("{}")), None);
        assert_eq!(read_os(&parse(r#"{"result":{"id":5}}"#)), None);
    }
}
