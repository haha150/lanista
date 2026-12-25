//! Helpers of the wireguard suite.

use regex::Regex;

/// Replaces __NAME__ placeholders in a fixture and fails if any is left unfilled.
pub fn render_placeholders(content: &str, values: &[(&str, &str)]) -> Result<String, String> {
    let mut content = content.to_string();
    for (name, value) in values {
        content = content.replace(&format!("__{name}__"), value);
    }
    let placeholder = Regex::new("__[A-Z0-9_]+__").map_err(|e| e.to_string())?;
    let mut left: Vec<&str> = placeholder
        .find_iter(&content)
        .map(|m| m.as_str())
        .collect();
    if left.is_empty() {
        return Ok(content);
    }
    left.sort_unstable();
    Err(format!("unfilled placeholders: {}", left.join(", ")))
}

/// The first value of key (in any case) in a WireGuard config, or "".
pub fn config_value<'a>(config: &'a str, key: &str) -> &'a str {
    let mut pairs = config.lines().filter_map(|line| line.split_once('='));
    pairs
        .find(|(k, _)| k.trim().eq_ignore_ascii_case(key))
        .map_or("", |(_, v)| v.trim())
}

/// The packet counter of the first rule with this comment in the output of `iptables -L -v -x -n`.
pub fn iptables_counter(listing: &str, comment: &str) -> Result<i64, String> {
    let mark = format!("/* {comment} */");
    let line = listing
        .lines()
        .find(|line| line.contains(&mark))
        .ok_or(format!("no rule with comment {comment:?}"))?;
    let count = line.split_whitespace().next().unwrap_or_default();
    count
        .parse()
        .map_err(|e| format!("counter of {comment:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders() {
        assert_eq!(
            render_placeholders("a=__A__ b=__B_2__", &[("A", "1"), ("B_2", "x")]).unwrap(),
            "a=1 b=x"
        );
        let error = render_placeholders("__A__ __MISSING__", &[("A", "1")]).unwrap_err();
        assert!(error.contains("__MISSING__"), "{error}");
    }

    #[test]
    fn config_values() {
        let config = "[Interface]\nPrivateKey = abc=\nAddress = 10.254.254.2/32\n\n[Peer]\npublickey=srv=\nEndpoint = 203.0.113.1:51002\n";
        for (key, want) in [
            ("Address", "10.254.254.2/32"),
            ("PublicKey", "srv="),
            ("endpoint", "203.0.113.1:51002"),
            ("DNS", ""),
        ] {
            assert_eq!(config_value(config, key), want, "{key}");
        }
    }

    #[test]
    fn counters() {
        let listing = "Chain INPUT (policy ACCEPT 0 packets, 0 bytes)
    pkts      bytes target     prot opt in     out     source               destination
      12      720            tcp  --  wgx    *       10.99.0.2            0.0.0.0/0            tcp dpt:9 /* lanista-e2e-tunnel */
       0        0            tcp  --  *      *       192.0.2.102          10.99.0.1            tcp dpt:9 /* lanista-e2e-wan */
";
        assert_eq!(iptables_counter(listing, "lanista-e2e-tunnel"), Ok(12));
        assert_eq!(iptables_counter(listing, "lanista-e2e-wan"), Ok(0));
        assert!(iptables_counter(listing, "nope").is_err());
    }
}
