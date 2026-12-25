use crate::app::App;
use anyhow::{Context, ensure};
use std::io::Write;
use std::process::Stdio;

const CHAIN: &str = "LANISTA_INBOUND_WG";
const BASE: u16 = 51000;
// .254 is the host, never a router.
const LAST: u16 = 153;

fn rules() -> String {
    let mut text = format!("*nat\n:{CHAIN} - [0:0]\n");
    for n in 1..=LAST {
        text.push_str(&format!(
            "-A {CHAIN} -p udp -m udp --dport {} -j DNAT --to-destination 192.0.2.{}:51820\n",
            BASE + n,
            100 + n
        ));
    }
    text.push_str("COMMIT\n");
    text
}

fn run(app: &App, program: &str, args: &[&str], input: Option<String>) -> anyhow::Result<()> {
    let mut command = app.command(program);
    command.args(args);
    let output = if let Some(input) = input {
        let mut child = command
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .with_context(|| program.to_owned())?;
        let mut stdin = child
            .stdin
            .take()
            .context("missing iptables-restore stdin")?;
        // Drain diagnostics while sending rules, and reap even on a broken pipe.
        std::thread::scope(|scope| -> anyhow::Result<_> {
            let writer = scope.spawn(move || stdin.write_all(input.as_bytes()));
            let output = child.wait_with_output()?;
            let sent = writer
                .join()
                .map_err(|_| anyhow::anyhow!("writing firewall rules failed"))?;
            if output.status.success() {
                sent?;
            }
            Ok(output)
        })?
    } else {
        command.output().with_context(|| program.to_owned())?
    };
    ensure!(
        output.status.success(),
        "{program} {}: {}: {}{}",
        args.join(" "),
        output.status,
        String::from_utf8_lossy(&output.stdout).trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

fn sync(app: &App) -> anyhow::Result<()> {
    let ports = format!("{}:{}", BASE + 1, BASE + LAST);
    let jump = |op| {
        run(
            app,
            "iptables",
            &[
                "-w",
                "-t",
                "nat",
                op,
                "PREROUTING",
                "-p",
                "udp",
                "-m",
                "addrtype",
                "--dst-type",
                "LOCAL",
                "-m",
                "udp",
                "--dport",
                &ports,
                "-j",
                CHAIN,
            ],
            None,
        )
    };
    let chain = |op| run(app, "iptables", &["-w", "-t", "nat", op, CHAIN], None);
    let attached = jump("-C").is_ok();
    if app.config().inbound_wireguard_portforward {
        run(app, "iptables-restore", &["-w", "--noflush"], Some(rules()))?;
        if !attached {
            jump("-A")?;
        }
    } else {
        if attached {
            jump("-D")?;
        }
        if chain("-S").is_ok() {
            chain("-F")?;
            chain("-X")?;
        }
    }
    Ok(())
}

/// Only the root service owns the host firewall.
pub fn apply_port_forwards(app: &App) {
    if app.is_root
        && let Err(e) = sync(app)
    {
        tracing::error!("inbound WireGuard port forwards: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use std::fs;

    #[test]
    fn forwards_only_to_routers() {
        let text = rules();
        assert!(text.starts_with("*nat\n:LANISTA_INBOUND_WG - [0:0]\n"));
        assert_eq!(text.matches("-A ").count(), 153);
        assert!(text.contains("-A LANISTA_INBOUND_WG -p udp -m udp --dport 51002 -j DNAT --to-destination 192.0.2.102:51820\n"));
        assert!(
            text.ends_with("--dport 51153 -j DNAT --to-destination 192.0.2.253:51820\nCOMMIT\n")
        );
        assert!(!text.contains("192.0.2.254"));
    }

    #[test]
    fn startup_sync() {
        let jump = "PREROUTING -p udp -m addrtype --dst-type LOCAL -m udp --dport 51001:51153 -j LANISTA_INBOUND_WG";
        for (enabled, present, expected) in [
            (false, false, format!("-C {jump}\n-S {CHAIN}\n")),
            (
                true,
                false,
                format!("-C {jump}\nrestore -w --noflush\n-A {jump}\n"),
            ),
            (true, true, format!("-C {jump}\nrestore -w --noflush\n")),
            (
                false,
                true,
                format!("-C {jump}\n-D {jump}\n-S {CHAIN}\n-F {CHAIN}\n-X {CHAIN}\n"),
            ),
        ] {
            let t = testing::root_app(&format!("inbound_wireguard_portforward: {enabled}"));
            t.program(
                "iptables",
                &format!(
                    r#"
                cd "${{0%/*}}" || exit 2
                [ "$1 $2 $3" = "-w -t nat" ] || exit 2
                shift 3
                echo "$*" >> calls
                case "$1" in -C|-S) {present} ;; esac"#
                ),
            );
            t.program(
                "iptables-restore",
                r#"
                cd "${0%/*}" || exit 2
                echo "restore $*" >> calls
                cat > rules"#,
            );
            apply_port_forwards(&t);
            assert_eq!(
                fs::read_to_string(t.path("programs/calls")).unwrap(),
                expected
            );
            if enabled {
                assert_eq!(
                    fs::read_to_string(t.path("programs/rules")).unwrap(),
                    rules()
                );
            }
        }
    }

    #[test]
    fn non_root_skips_and_failed_restore_does_not_attach() {
        let t = testing::app("inbound_wireguard_portforward: true");
        t.program("iptables", r#"echo called > "${0%/*}/calls""#);
        apply_port_forwards(&t);
        assert!(!t.path("programs/calls").exists());
        t.program("iptables", r#"echo "$4" >> "${0%/*}/calls"; exit 1"#);
        t.program("iptables-restore", "exit 1");
        assert!(sync(&t).is_err());
        assert_eq!(
            fs::read_to_string(t.path("programs/calls")).unwrap(),
            "-C\n"
        );
    }
}
