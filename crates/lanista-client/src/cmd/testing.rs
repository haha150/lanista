use std::sync::LazyLock;

use anyhow::{Result, bail};
use regex::Regex;
use serde::Deserialize;
use serde_json::json;

use crate::cli::{Args, Command, Flag, Matches};
use crate::models::Range;
use crate::root::Ctx;
use crate::table::{Align, BLACK, BOLD, BRIGHT_RED, Colors, ON_BLACK, ON_GREEN, Table};
use crate::utils::{confirm, decode, print_result, read_file};
use crate::{error, info};

pub fn register(root: &mut Command) {
    let file_long = "If providing a file, domains and IPs will be extracted with \n\
                     regex that require them to start at the beginning of a line.";
    root.add(
        Command::new("testing", "Control the testing state of the range")
            .sub(
                Command::new(
                    "status",
                    "Get the current testing status as well as any allowed domains and IPs (alias: list)",
                )
                .aliases(&["list"])
                .args(Args::None)
                .run(status),
            )
            .sub(
                Command::new(
                    "start",
                    "Snapshot all testing VMs and block all outbound connections and DNS from testing VMs",
                )
                .args(Args::None)
                .run(start),
            )
            .sub(
                Command::new("stop", "Revert all testing VMs and enable all outbound connections and DNS from testing VMs")
                    .args(Args::None)
                    .flag(Flag::bool("force", "force lanista to exit testing mode even if one or more snapshot reverts fails"))
                    .run(stop),
            )
            .sub(
                Command::new("allow", "allow a domain, IP, or file containing domains and IPs during testing")
                    .long(file_long)
                    .args(Args::None)
                    .flags([
                        Flag::str("domain", "A domain or comma separated list of domains (and HTTPS certificate CRL domains) to allow. Resolved on Lanista.").short('d'),
                        Flag::str("ip", "An IP or comma separated list of IPs to allow").short('i'),
                        Flag::str("file", "A file containing domains and/or IPs to allow").short('f'),
                    ])
                    .run(|ctx, m| allow_or_deny(ctx, m, "/testing/allow")),
            )
            .sub(
                Command::new("deny", "deny a previously allowed domain, IP, or file containing domains and IPs during testing")
                    .long(file_long)
                    .args(Args::None)
                    .flags([
                        Flag::str("domain", "A domain or comma separated list of domains to deny.").short('d'),
                        Flag::str("ip", "An IP or comma separated list of IPs to deny").short('i'),
                        Flag::str("file", "A file containing domains and/or IPs to deny").short('f'),
                    ])
                    .run(|ctx, m| allow_or_deny(ctx, m, "/testing/deny")),
            )
            .sub(
                Command::new("update", "Perform a Windows update on a VM or group of VMs")
                    .args(Args::None)
                    .flag(
                        Flag::str("name", "A VM name (JD-win10-21h2-enterprise-x64-1) or group name (JD_windows_endpoints) to update with Windows Update")
                            .short('n')
                            .required(),
                    )
                    .run(|ctx, m| print_result(&ctx.post("/testing/update", &json!({"name": m.str("name")}))?)),
            ),
    );
}

// Good enough for lines that start with a domain or an address, with comments after domains
static DOMAIN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z0-9][a-z0-9-]{0,61}[a-z]")
        .expect("fixed pattern")
});
static IP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^((25[0-5]|(2[0-4]|1[0-9]|[1-9]|)[0-9])\.?\b){4}$").expect("fixed pattern")
});

fn status(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    ctx.user = ctx.acting_user().to_owned();
    let range: Range = decode(&ctx.get("/range")?)?;
    let column = |items: Vec<String>, none: &str| {
        let items: Vec<String> = items.into_iter().filter(|item| !item.is_empty()).collect();
        if items.is_empty() {
            vec![none.to_owned()]
        } else {
            items
        }
    };
    let ips = column(range.allowed_ips, "No IPs are allowed");
    let domains = column(range.allowed_domains, "No domains are allowed");
    let color: Colors = if range.testing_enabled {
        &[BLACK, BOLD, ON_GREEN]
    } else {
        &[BRIGHT_RED, BOLD, ON_BLACK]
    };
    let mut table = Table::new(["Testing Enabled", "Allowed IPs", "Allowed Domains"])
        .align(Align::Center)
        .no_wrap();
    for line in 0..ips.len().max(domains.len()) {
        let cell = |items: &[String]| items.get(line).cloned().unwrap_or_default();
        if line == 0 {
            let enabled = range.testing_enabled.to_string().to_uppercase();
            table.colored_row([enabled, cell(&ips), cell(&domains)], &[color, &[], &[]]);
        } else {
            table.row([String::new(), cell(&ips), cell(&domains)]);
        }
    }
    table.print();
    Ok(())
}

fn start(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    ctx.user = ctx.acting_user().to_owned();
    print_result(&ctx.send_empty("PUT", "/testing/start")?)
}

fn stop(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    ctx.user = ctx.acting_user().to_owned();
    let force = m.bool("force");
    if force {
        confirm(
            "\n!!! This may leak telemetry/signatures if your VMs are dirty !!!\n\nDo you want to continue? (y/N): ",
        )?;
    }
    print_result(&ctx.put("/testing/stop", &json!({"force": force}))?)
}

/// The domains and addresses that the flags name.
fn read_targets(domain: &str, ip: &str, file: &str) -> Result<(Vec<String>, Vec<String>)> {
    let split = |list: &str, pattern: &Regex, what: &str| -> Result<Vec<String>> {
        let items: Vec<String> = list
            .split(',')
            .filter(|_| !list.is_empty())
            .map(str::to_owned)
            .collect();
        match items.iter().find(|item| !pattern.is_match(item)) {
            Some(wrong) => bail!("{wrong} is not a valid {what}"),
            None => Ok(items),
        }
    };
    if domain.is_empty() && ip.is_empty() && file.is_empty() {
        bail!("You must specify at least one flag for this command");
    }
    let (mut domains, mut ips) = (split(domain, &DOMAIN, "domain")?, split(ip, &IP, "IP")?);
    if !file.is_empty() {
        // Files from Windows end their lines with \r\n, which would hide the addresses
        let text = String::from_utf8_lossy(&read_file(file)?).replace('\r', "");
        ips.extend(IP.find_iter(&text).map(|found| found.as_str().to_owned()));
        domains.extend(
            DOMAIN
                .find_iter(&text)
                .map(|found| found.as_str().to_owned()),
        );
    }
    Ok((domains, ips))
}

fn allow_or_deny(ctx: &mut Ctx, m: &Matches, path: &str) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Failure {
        item: String,
        reason: String,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Done {
        allowed: Vec<String>,
        denied: Vec<String>,
        errors: Vec<Failure>,
    }
    let (domains, ips) = read_targets(m.str("domain"), m.str("ip"), m.str("file"))?;
    let done: Done = decode(&ctx.post(path, &json!({"domains": domains, "ips": ips}))?)?;
    for failure in done.errors {
        error!("{}: {}", failure.item, failure.reason);
    }
    for allowed in done.allowed {
        info!("Allowed: {allowed}");
    }
    for denied in done.denied {
        info!("Denied: {denied}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(
            &file,
            "example.com # a comment\n # no.example\r\n1.2.3.4\r\n10.0.0.300\n5.6.7.8\nx\n",
        )
        .unwrap();
        let read = |domain: &str, ip: &str, file: &str| {
            read_targets(domain, ip, file).map_err(|e| e.to_string())
        };
        let (domains, ips) = read(
            "a.example,b.example",
            "9.9.9.9",
            &file.path().to_string_lossy(),
        )
        .unwrap();
        assert_eq!(domains, ["a.example", "b.example", "example.com"]);
        assert_eq!(ips, ["9.9.9.9", "1.2.3.4", "5.6.7.8"]);
        for (domain, ip, want) in [
            (
                "",
                "",
                "You must specify at least one flag for this command",
            ),
            ("a.example,b", "", "b is not a valid domain"),
            ("", "1.2.3.4,1.2.3", "1.2.3 is not a valid IP"),
            ("", "1.2.3.456", "1.2.3.456 is not a valid IP"),
        ] {
            assert_eq!(read(domain, ip, "").unwrap_err(), want);
        }
    }
}
