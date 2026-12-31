//! Which VMs a deploy is for: `limit` picks them, and `exclude` leaves some out.

/// The answer for a deploy.
#[derive(Debug, Default, PartialEq)]
pub struct Targets {
    /// For Ansible, with full names. Empty: everything, also the router.
    pub limit: String,
    /// The full names of the VMs to leave alone.
    pub excluded: Vec<String>,
    /// Names in `limit` that are no VMs of the config. They must be groups or other hosts of the inventory.
    pub unknown: Vec<String>,
}

/// Do `*` and `?` in the pattern make it the name? Upper and lower case are the same.
fn matches(pattern: &[u8], name: &[u8]) -> bool {
    match (pattern, name) {
        ([], []) => true,
        ([b'*', rest @ ..], _) => (0..=name.len()).any(|i| matches(rest, &name[i..])),
        ([b'?', rest @ ..], [_, name @ ..]) => matches(rest, name),
        ([p, rest @ ..], [n, name @ ..]) => p.eq_ignore_ascii_case(n) && matches(rest, name),
        _ => false,
    }
}

/// The parts of a pattern of Ansible, which has commas or colons between them. Not in `web[1:3]` and `~a|b:c`.
fn parts(limit: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    for part in limit.split(',') {
        let mut brackets = 0;
        let regex = part.trim_start_matches(['!', '&', ' ']).starts_with('~');
        parts.extend(part.split(|c| {
            match c {
                '[' => brackets += 1,
                ']' => brackets -= 1,
                _ => {}
            }
            c == ':' && brackets == 0 && !regex
        }));
    }
    let parts = parts.into_iter().map(str::trim);
    parts.filter(|p| !p.is_empty()).collect()
}

/// `vms`: the full names of the VMs in the config. The names in `limit` and `exclude` can lack the ID of the range.
pub fn resolve(
    limit: &str,
    exclude: &[String],
    vms: &[String],
    router: &str,
    range_id: &str,
) -> Result<Targets, String> {
    let is = |pattern: &str, name: &str| {
        let long = format!("{range_id}-{pattern}");
        [pattern, &long]
            .iter()
            .any(|p| matches(p.as_bytes(), name.as_bytes()))
    };
    let find = |pattern: &str| -> Vec<String> {
        let found = vms.iter().filter(|vm| is(pattern, vm));
        found.cloned().collect()
    };

    let mut targets = Targets::default();
    let mut missing = Vec::new();
    let names = exclude.iter().flat_map(|names| names.split(','));
    for name in names.map(str::trim).filter(|n| !n.is_empty()) {
        match find(name) {
            found if !found.is_empty() => targets.excluded.extend(found),
            _ if is(name, router) => {
                return Err("The router cannot be left out: the other VMs need it".into());
            }
            _ => missing.push(name),
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "exclude: no such VM in the range config: {}",
            missing.join(", ")
        ));
    }

    let (mut wanted, mut rest) = (Vec::new(), Vec::new());
    for part in parts(limit) {
        let name = part.trim_start_matches(['!', '&']);
        let mut found = find(name);
        if part.starts_with('!') && !found.is_empty() {
            targets.excluded.append(&mut found);
            continue;
        }
        if is(name, router) {
            found.push(router.to_owned());
        }
        let is_plain = !name.contains(['*', '?', '[', '~']);
        if found.is_empty() && is_plain && !["all", "localhost", "ungrouped"].contains(&name) {
            targets.unknown.push(name.to_owned());
        }
        match (part.as_bytes()[0], found.as_slice()) {
            (sign @ (b'!' | b'&'), [one]) => rest.push(format!("{}{one}", char::from(sign))),
            (b'!' | b'&', _) => rest.push(part.to_owned()),
            (_, []) => wanted.push(part.to_owned()),
            _ => wanted.append(&mut found),
        }
    }
    targets.excluded.sort_unstable();
    targets.excluded.dedup();
    // Ansible always gets localhost too
    if wanted.iter().any(|w| w != "localhost") {
        wanted.retain(|w| w != "localhost");
    }
    let whole = wanted.is_empty() || wanted.iter().any(|w| w == "all");
    targets.limit = match (whole, rest.is_empty()) {
        (true, true) => String::new(),
        (true, false) => format!("all,{}", rest.join(",")),
        (false, _) => {
            wanted.append(&mut rest);
            wanted.join(",")
        }
    };
    Ok(targets)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(limit: &str, exclude: &[&str]) -> Result<Targets, String> {
        let vms = ["JD-web1", "JD-web2", "JD-dc", "kali"].map(String::from);
        let exclude: Vec<_> = exclude.iter().map(|e| (*e).to_owned()).collect();
        resolve(limit, &exclude, &vms, "JD-router", "JD")
    }

    #[test]
    fn limits() {
        for (limit, want, excluded) in [
            ("", "", &[][..]),
            ("web1", "JD-web1", &[]),
            ("jd-WEB1, dc", "JD-web1,JD-dc", &[]),
            ("web*", "JD-web1,JD-web2", &[]),
            ("localhost:JD-web1", "JD-web1", &[]),
            ("localhost", "localhost", &[]),
            ("router", "JD-router", &[]),
            ("all", "", &[]),
            ("!web1", "", &["JD-web1"]),
            ("all:!web?", "", &["JD-web1", "JD-web2"]),
            ("all,!JD-web1,!JD-web1", "", &["JD-web1"]),
            ("web*:!web2", "JD-web1,JD-web2", &["JD-web2"]),
            ("!router", "all,!JD-router", &[]),
            ("web[1:2]", "web[1:2]", &[]),
            ("~web:x|y", "~web:x|y", &[]),
            ("nothing*", "nothing*", &[]),
        ] {
            let targets = check(limit, &[]).unwrap();
            assert_eq!(targets.limit, want, "{limit}");
            assert_eq!(targets.excluded, excluded, "{limit}");
            assert!(targets.unknown.is_empty(), "{limit}");
        }
        let targets = check("windows:&running,wbe1,!linux", &[]).unwrap();
        assert_eq!(targets.limit, "windows,wbe1,&running,!linux");
        assert_eq!(targets.unknown, ["windows", "running", "wbe1", "linux"]);
    }

    #[test]
    fn excluded() {
        let targets = check("", &["web1, KALI", "JD-dc"]).unwrap();
        assert_eq!(targets.excluded, ["JD-dc", "JD-web1", "kali"]);
        assert_eq!(targets.limit, "");
        let targets = check("web*", &["web2"]).unwrap();
        assert_eq!(targets.limit, "JD-web1,JD-web2");
        assert_eq!(targets.excluded, ["JD-web2"]);
        assert!(
            check("", &["wbe1", "web1", "x"])
                .unwrap_err()
                .ends_with(": wbe1, x")
        );
        assert!(check("", &["router"]).unwrap_err().contains("router"));
    }
}
