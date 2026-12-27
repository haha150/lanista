//! Invite links: people make their own accounts, and an admin lets them in.

use anyhow::Result;
use serde::Deserialize;
use serde_json::json;
use url::Url;

use crate::cli::{Args, Command, Flag, Matches};
use crate::root::Ctx;
use crate::table::Table;
use crate::utils::{Time, confirm, decode, escape, print_result};
use crate::{out, outln};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("invite", "Links with which people make their own accounts (admin only)")
            .aliases(&["invites"])
            .sub(
                Command::new("create", "Make a link to share")
                    .long(
                        "Make a link to share. Whoever has it can ask for an account of their own, in the browser or with\n\
                         `lanista signup`. The account is made when an admin approves it: lanista users approve <userID>\n\n\
                         Without --uses and --expires the link works until somebody deletes it.",
                    )
                    .example(
                        "  lanista invite create --name team\n  \
                         lanista invite create --name class --group class-a --uses 20 --expires 7d --no-approval --vms 5",
                    )
                    .args(Args::None)
                    .flags([
                        Flag::str("name", "what the link is for, to recognize it").short('n'),
                        Flag::str("group", "new users become members of this group").short('g'),
                        Flag::int("uses", "how many people can use the link (0: any number)"),
                        Flag::str("expires", "how long the link works, like 7d or 12h (default: until it is deleted)"),
                        Flag::bool("no-approval", "make the accounts at once, without asking an admin"),
                        Flag::int("ram", "how much RAM in GB each new user may use (0: the usual limit)"),
                        Flag::int("cpu", "how many CPU cores each new user may use (0: the usual limit)"),
                        Flag::int("vms", "how many VMs each new user may have (0: the usual limit)"),
                        Flag::int("ranges", "how many ranges each new user may have (0: the usual limit)"),
                    ])
                    .run(create),
            )
            .sub(
                Command::new("list", "Show the links")
                    .aliases(&["status"])
                    .args(Args::None)
                    .run(list),
            )
            .sub(
                Command::new("rm <id>", "Delete a link. Accounts and requests that were made with it stay")
                    .aliases(&["remove", "delete"])
                    .args(Args::Exact(1))
                    .flags([Flag::bool("no-prompt", "skip the confirmation prompt")])
                    .run(remove),
            ),
    );
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Invite {
    id: String,
    name: String,
    group: String,
    max_uses: i64,
    used: i64,
    expires_at: String,
    valid: bool,
    approve: bool,
    #[serde(rename = "quotaRAM")]
    ram: i64,
    #[serde(rename = "quotaCPU")]
    cpu: i64,
    #[serde(rename = "quotaVMs")]
    vms: i64,
    quota_ranges: i64,
    token: String,
    link: String,
}

/// The server knows its own address, but people may use another name for it: the one in our settings works for sure.
/// Only not the one in the VPN, which new people do not have yet.
fn link(server: &str, invite: &Invite) -> String {
    let in_vpn = Url::parse(server).is_ok_and(|u| u.host_str() == Some("198.51.100.1"));
    if in_vpn && !invite.link.is_empty() {
        return invite.link.clone();
    }
    format!(
        "{}/ui/#/signup/{}",
        server.trim_end_matches('/'),
        invite.token
    )
}

fn create(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let body = json!({
        "name": m.str("name"), "group": m.str("group"),
        "maxUses": m.int("uses"), "expiresIn": m.str("expires"), "approve": !m.bool("no-approval"),
        "quotaRAM": m.int("ram"), "quotaCPU": m.int("cpu"), "quotaVMs": m.int("vms"), "quotaRanges": m.int("ranges"),
    });
    let invite: Invite = decode(&ctx.post("/invites", &body)?)?;
    outln!("{}\n", link(&ctx.url, &invite));
    outln!("Share this link. People open it in the browser, or use: lanista signup '<link>'");
    if invite.approve {
        outln!(
            "Nobody gets in before you approve them. Who waits: lanista users waiting. Let them in: lanista users approve <userID>"
        );
    } else {
        outln!(
            "Everybody who has the link gets an account at once. Be careful where you share it."
        );
    }
    outln!("They must be able to reach the server: from its network, or with a VPN.");
    Ok(())
}

fn list(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    let invites: Vec<Invite> = decode(&ctx.get("/invites")?)?;
    if invites.is_empty() {
        outln!("There are no links. Make one with: lanista invite create");
        return Ok(());
    }
    let mut table = Table::new([
        "ID", "Name", "Group", "Used", "Until", "Approval", "Limits", "Works",
    ]);
    for i in &invites {
        let yes = |b: bool| if b { "yes" } else { "no" }.to_owned();
        table.row([
            i.id.clone(),
            i.name.clone(),
            i.group.clone(),
            match i.max_uses {
                0 => i.used.to_string(),
                max => format!("{} of {max}", i.used),
            },
            until(&i.expires_at),
            yes(i.approve),
            limits(i),
            yes(i.valid),
        ]);
    }
    table.print();
    for i in invites.iter().filter(|i| i.valid) {
        out!("{}: {}\n", i.id, link(&ctx.url, i));
    }
    Ok(())
}

fn until(time: &str) -> String {
    let time = serde_json::from_value::<Time>(time.into());
    time.map_or(String::new(), |t| t.local("%Y-%m-%d %H:%M"))
}

fn limits(i: &Invite) -> String {
    let all = [
        (i.ram, "GB RAM"),
        (i.cpu, "CPUs"),
        (i.vms, "VMs"),
        (i.quota_ranges, "ranges"),
    ];
    let set = all.iter().filter(|(n, _)| *n > 0);
    set.map(|(n, what)| format!("{n} {what}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn remove(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let id = &m.args[0];
    if !m.bool("no-prompt") {
        confirm(&format!(
            "\n!!! The link {id} stops working for everybody who has it. Accounts that were made with it stay !!!\n\n\
             Do you want to continue? (y/N): "
        ))?;
    }
    print_result(&ctx.delete(&format!("/invites/{}", escape(id)))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        let invite: Invite = decode(
            br#"{"token": "ab.cd", "link": "https://203.0.113.5:8080/ui/#/signup/ab.cd", "quotaRAM": 8, "quotaRanges": 1,
                 "expiresAt": ""}"#,
        )
        .unwrap();
        for (server, start) in [
            ("https://lab.example:8080/", "https://lab.example:8080"),
            ("https://198.51.100.1:8080", "https://203.0.113.5:8080"),
        ] {
            assert_eq!(link(server, &invite), format!("{start}/ui/#/signup/ab.cd"));
        }
        assert_eq!(limits(&invite), "8 GB RAM, 1 ranges");
        assert_eq!(until(""), "");
        assert!(until("2027-01-08T18:00:00Z").starts_with("2027-01-0"));
    }
}
