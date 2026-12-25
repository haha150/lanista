//! `lanista tailnet`: private networks run by Lanista, without a Tailscale account. And `lanista range tailscale`.

use anyhow::{Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::cli::{Args, Command, Flag, Matches};
use crate::outln;
use crate::root::Ctx;
use crate::table::Table;
use crate::utils::{decode, escape, print_result};

pub fn register(root: &mut Command) {
    let service = Command::new("service", "Shared services that every range on a tailnet may use (admin)")
        .long(
            "A service is a machine outside the ranges, such as a file server. Range VMs may open connections to it on\n\
             its ports only. Ranges pick changes up on their next deploy (lanista range deploy -t tailscale).",
        )
        .sub(
            Command::new("add <tailnet> <service> --ports PORTS", "Add or change a service")
                .example(
                    "  lanista tailnet service add team files --ports 445\n\
                     \x20 lanista tailnet join team --service files     # then run the printed command on the file server",
                )
                .args(Args::Exact(2))
                .flags([
                    Flag::str("ports", "ports, such as 445 or 80,443 or 8000-8100").required(),
                    Flag::str("protocol", "tcp or udp").default("tcp"),
                    Flag::bool("allow-in-testing", "ranges may use it while testing mode is on"),
                ])
                .run(add_service),
        )
        .sub(
            Command::new("rm <tailnet> <service>", "Remove a service").args(Args::Exact(2)).run(remove_service),
        );
    root.add(
        Command::new("tailnet", "Private networks that connect your devices, ranges and shared services")
            .aliases(&["tailnets"])
            .long(
                "Lanista runs its own Tailscale-compatible servers (Headscale), so no Tailscale account is needed.\n\
                 People install the normal Tailscale app. On a tailnet they reach exactly the ranges they have access\n\
                 to in Lanista; ranges never reach each other. Ranges join with this in their config:\n\n\
                 \x20 router:\n\
                 \x20   tailscale:\n\
                 \x20     enabled: true\n\
                 \x20     tailnet: <name>",
            )
            .sub(Command::new("list", "List the tailnets you can use").args(Args::None).run(list))
            .sub(
                Command::new("create <name>", "Create a tailnet (admin)")
                    .example(
                        "  lanista tailnet create team --shared\n\
                         \x20 lanista tailnet create client-x --address https://vpn.example.com",
                    )
                    .args(Args::Exact(1))
                    .flags([
                        Flag::bool("shared", "every range may join"),
                        Flag::str("address", "address devices use (default: http://<server's public IP>:<port>)"),
                    ])
                    .run(create),
            )
            .sub(
                Command::new("set <name>", "Choose the ranges that may join (admin)")
                    .args(Args::Exact(1))
                    .flags([
                        Flag::bool("shared", "every range may join"),
                        Flag::bool("not-shared", "only the ranges set with --ranges may join"),
                        Flag::slice("ranges", "range IDs that may join, separated by commas (replaces the list)"),
                    ])
                    .run(set),
            )
            .sub(
                Command::new("rm <name>", "Delete a tailnet and disconnect its devices (admin)")
                    .args(Args::Exact(1))
                    .run(|ctx, m| print_result(&ctx.delete(&path(&m.args[0], ""))?)),
            )
            .sub(
                Command::new("join <name>", "Get the command that adds a device")
                    .long(
                        "Prints a command to run on the device, which needs the normal Tailscale app. Its key works once, for an\n\
                         hour. With --service (admin), the device becomes a shared service that ranges may use.",
                    )
                    .args(Args::Exact(1))
                    .flag(Flag::str("service", "add the device as this shared service (admin)"))
                    .run(join),
            )
            .sub(
                Command::new("devices <name>", "List devices (admins: all, others: their own and the services)")
                    .args(Args::Exact(1))
                    .run(devices),
            )
            .sub(
                Command::new("remove-device <name> <device ID>", "Remove a device from a tailnet")
                    .args(Args::Exact(2))
                    .run(|ctx, m| {
                        print_result(&ctx.delete(&path(&m.args[0], &format!("/devices/{}", escape(&m.args[1]))))?)
                    }),
            )
            .sub(service),
    );
}

pub fn register_in_range(root: &mut Command) {
    root.at(&["range"]).add(
        Command::new("tailscale", "Show the Tailscale status of the range router")
            .args(Args::None)
            .run(range_status),
    );
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Service {
    name: String,
    protocol: String,
    ports: String,
    allow_in_testing: bool,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Tailnet {
    name: String,
    url: String,
    shared: bool,
    #[serde(rename = "rangeIDs")]
    range_ids: Vec<String>,
    services: Vec<Service>,
}

fn path(name: &str, rest: &str) -> String {
    format!("/tailnets/{}{rest}", escape(name))
}

impl Tailnet {
    /// The ranges that may join.
    fn ranges(&self) -> String {
        match self.range_ids.as_slice() {
            _ if self.shared => "all".to_owned(),
            [] => "none yet".to_owned(),
            ids => ids.join(", "),
        }
    }

    /// Adds or replaces a service.
    fn set_service(&mut self, service: Service) {
        self.services.retain(|old| old.name != service.name);
        self.services.push(service);
    }

    fn read(ctx: &mut Ctx, name: &str) -> Result<Self> {
        let all: Vec<Tailnet> = decode(&ctx.quietly(|ctx| ctx.get("/tailnets"))?)?;
        all.into_iter()
            .find(|tailnet| tailnet.name == name)
            .ok_or_else(|| anyhow!("tailnet {name} not found"))
    }

    fn save(&self, ctx: &mut Ctx) -> Result<()> {
        let saved: Tailnet = decode(&ctx.put(&path(&self.name, ""), self)?)?;
        let (ranges, services) = (saved.ranges(), saved.services.len());
        outln!(
            "Tailnet {}: ranges that may join: {ranges}; services: {services}",
            saved.name
        );
        Ok(())
    }
}

fn list(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let all: Vec<Tailnet> = decode(&ctx.get("/tailnets")?)?;
    let mut table = Table::new(["Name", "Ranges that may join", "Services", "Server"]).no_wrap();
    for tailnet in all {
        let services: Vec<String> = tailnet
            .services
            .iter()
            .map(|s| format!("{} ({}/{})", s.name, s.protocol, s.ports))
            .collect();
        let ranges = tailnet.ranges();
        table.row([tailnet.name, ranges, services.join(", "), tailnet.url]);
    }
    table.print();
    Ok(())
}

fn create(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let body = json!({"name": m.args[0], "shared": m.bool("shared"), "url": m.str("address")});
    let Tailnet {
        name, url, shared, ..
    } = decode(&ctx.post("/tailnets", &body)?)?;
    outln!("Tailnet {name} is running at {url} (devices must be able to reach this address)");
    outln!("Add a device with: lanista tailnet join {name}");
    if !shared {
        outln!(
            "Choose the ranges that may join with: lanista tailnet set {name} --ranges RANGE1,RANGE2"
        );
    }
    Ok(())
}

fn set(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut tailnet = Tailnet::read(ctx, &m.args[0])?;
    let (shared, not_shared, ranges) = (m.bool("shared"), m.bool("not-shared"), m.list("ranges"));
    let contradicts = shared && (not_shared || !ranges.is_empty());
    let says_nothing = !shared && !not_shared && !m.changed("ranges");
    ensure!(
        !contradicts && !says_nothing,
        "give one of --shared, --not-shared or --ranges"
    );
    tailnet.shared = shared;
    if m.changed("ranges") {
        tailnet.range_ids = ranges.to_vec();
    }
    tailnet.save(ctx)
}

fn join(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Answer {
        command: String,
    }
    let answer: Answer = decode(&ctx.post(
        &path(&m.args[0], "/join"),
        &json!({"service": m.str("service")}),
    )?)?;
    outln!("{}", answer.command);
    Ok(())
}

fn devices(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Device {
        id: String,
        name: String,
        kind: String,
        owner: String,
        ips: Vec<String>,
        online: bool,
        routes: Vec<String>,
    }
    let all: Vec<Device> = decode(&ctx.get(&path(&m.args[0], "/devices"))?)?;
    let mut table = Table::new([
        "ID",
        "Name",
        "Kind",
        "Owner",
        "Addresses",
        "Online",
        "Networks",
    ])
    .no_wrap();
    for device in all {
        let online = if device.online { "yes" } else { "no" }.to_owned();
        let (ips, routes) = (device.ips.join("\n"), device.routes.join("\n"));
        table.row([
            device.id,
            device.name,
            device.kind,
            device.owner,
            ips,
            online,
            routes,
        ]);
    }
    table.print();
    Ok(())
}

fn add_service(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut tailnet = Tailnet::read(ctx, &m.args[0])?;
    tailnet.set_service(Service {
        name: m.args[1].clone(),
        protocol: m.str("protocol").to_owned(),
        ports: m.str("ports").to_owned(),
        allow_in_testing: m.bool("allow-in-testing"),
    });
    tailnet.save(ctx)
}

fn remove_service(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut tailnet = Tailnet::read(ctx, &m.args[0])?;
    let before = tailnet.services.len();
    tailnet.services.retain(|service| service.name != m.args[1]);
    if tailnet.services.len() == before {
        bail!("tailnet {} has no service {}", m.args[0], m.args[1]);
    }
    tailnet.save(ctx)
}

fn range_status(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Status {
        configured: bool,
        state: String,
        host_name: String,
        ips: Vec<String>,
        advertised_routes: Vec<String>,
        approved_routes: Vec<String>,
        exit_node: bool,
        health: Vec<String>,
    }
    let status: Status = decode(&ctx.get("/range/tailscale")?)?;
    if !status.configured {
        outln!(
            "Tailscale is not set up on this range's router (see router.tailscale in the range config)"
        );
        return Ok(());
    }
    outln!("State:             {}", status.state);
    outln!("Machine:           {}", status.host_name);
    outln!("Addresses:         {}", status.ips.join(", "));
    outln!("Advertised routes: {}", status.advertised_routes.join(", "));
    outln!("Approved routes:   {}", status.approved_routes.join(", "));
    outln!("Offers exit node:  {}", status.exit_node);
    for line in status.health {
        outln!("Health:            {line}");
    }
    let missing = missing_routes(&status.advertised_routes, &status.approved_routes);
    if status.state == "Running" && !missing.is_empty() {
        let missing = missing.join(", ");
        outln!(
            "\nNot approved yet: {missing}. Approve them in the Tailscale or Headscale admin console."
        );
    }
    Ok(())
}

fn missing_routes(advertised: &[String], approved: &[String]) -> Vec<String> {
    advertised
        .iter()
        .filter(|route| !approved.contains(route))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_are_replaced() {
        let service = |name: &str, ports: &str| Service {
            name: name.into(),
            ports: ports.into(),
            ..Service::default()
        };
        let mut tailnet = Tailnet {
            services: vec![service("files", "445"), service("web", "80")],
            ..Tailnet::default()
        };
        tailnet.set_service(service("files", "2049"));
        assert_eq!(
            tailnet.services,
            [service("web", "80"), service("files", "2049")]
        );
    }

    #[test]
    fn ranges_that_may_join() {
        let mut tailnet = Tailnet::default();
        assert_eq!(tailnet.ranges(), "none yet");
        tailnet.range_ids = vec!["A".into(), "B".into()];
        assert_eq!(tailnet.ranges(), "A, B");
        tailnet.shared = true;
        assert_eq!(tailnet.ranges(), "all");
    }

    #[test]
    fn routes() {
        let list = |routes: &[&str]| {
            routes
                .iter()
                .map(|&route| route.to_owned())
                .collect::<Vec<_>>()
        };
        let missing = missing_routes(
            &list(&["10.2.10.0/24", "10.2.20.0/24"]),
            &list(&["10.2.10.0/24"]),
        );
        assert_eq!(missing, ["10.2.20.0/24"]);
    }
}
