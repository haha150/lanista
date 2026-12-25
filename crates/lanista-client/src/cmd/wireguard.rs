//! `lanista range wireguard`: the WireGuard server that a range can have (router.inbound_wireguard in its config).

use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::json;

use crate::cli::{Args, Command, Flag, Matches};
use crate::root::Ctx;
use crate::table::Table;
use crate::utils::{decode, write_private_file};
use crate::{out, outln};

pub fn register(root: &mut Command) {
    root.at(&["range"]).add(
        Command::new(
            "wireguard",
            "Get the inbound WireGuard client configs of a range (router.inbound_wireguard)",
        )
        .sub(
            Command::new("list", "List the inbound WireGuard clients of the range")
                .args(Args::None)
                .run(list),
        )
        .sub(
            Command::new(
                "config",
                "Print (or save with -o) the config of one inbound WireGuard client",
            )
            .args(Args::None)
            .flags([
                Flag::int(
                    "client",
                    "client number (1..router.inbound_wireguard.clients)",
                )
                .short('c')
                .default("1"),
                Flag::str(
                    "output",
                    "write the config to this file (mode 0600) instead of stdout",
                )
                .short('o'),
            ])
            .run(config),
        ),
    );
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Peer {
    client: i64,
    address: String,
    endpoint: String,
    #[serde(rename = "allowedIPs")]
    allowed_ips: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Content {
    clients: Vec<Peer>,
    #[serde(rename = "wireGuardConfig")]
    config: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Answer {
    result: Content,
}

fn client_table(body: &[u8]) -> Result<Table> {
    let mut table = Table::new(["Client", "Address", "Endpoint", "Allowed IPs"]);
    for peer in decode::<Answer>(body)?.result.clients {
        table.row([
            peer.client.to_string(),
            peer.address,
            peer.endpoint,
            peer.allowed_ips,
        ]);
    }
    Ok(table)
}

fn client_config(body: &[u8]) -> Result<String> {
    let config = decode::<Answer>(body)?.result.config;
    ensure!(
        !config.is_empty(),
        "the server returned no WireGuard config"
    );
    Ok(config)
}

fn list(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    client_table(&ctx.get("/range/wireguard")?)?.print();
    Ok(())
}

fn config(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let (client, file) = (m.int("client"), m.str("output"));
    let config = client_config(&ctx.post("/range/wireguard", &json!({"client": client}))?)?;
    if file.is_empty() {
        out!("{config}");
        return Ok(());
    }
    write_private_file(file, config.as_bytes())?;
    outln!("Saved client {client} config to {file}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_configs() {
        let body = br#"{"result":{"rangeID":"JD","client":2,"wireGuardConfig":"[Interface]\nAddress = 10.254.254.3/32\n"}}"#;
        assert_eq!(
            client_config(body).unwrap(),
            "[Interface]\nAddress = 10.254.254.3/32\n"
        );
        assert!(client_config(br#"{"result":{}}"#).is_err());
        assert!(client_config(b"not json").is_err());
    }

    #[test]
    fn first_client_by_default() {
        let root = crate::root::command();
        let args = ["range", "wireguard", "config"].map(str::to_owned);
        let (found, rest) = crate::cli::find(&root, &args).unwrap();
        assert_eq!(found.parse(&rest).unwrap().int("client"), 1);
    }

    #[test]
    fn lists_clients() {
        let body = br#"{"result":{"rangeID":"JD","clients":[{"client":1,"address":"10.254.254.2/32","endpoint":"203.0.113.10:51002","allowedIPs":"10.254.254.1/32, 10.2.0.0/16"}]}}"#;
        let table = client_table(body).unwrap().render();
        for want in [
            "CLIENT",
            "10.254.254.2/32",
            "203.0.113.10:51002",
            "10.2.0.0/16",
        ] {
            assert!(table.contains(want), "{want} in {table}");
        }
    }
}
