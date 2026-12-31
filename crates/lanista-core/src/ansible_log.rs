//! Which errors in the log of Ansible a playbook has dealt with.

use std::collections::HashMap;

/// The text of an error of Ansible itself: `ERROR! …`, since ansible-core 2.19 `[ERROR]: …`.
pub fn own_error(line: &str) -> Option<&str> {
    let text = line
        .strip_prefix("ERROR!")
        .or_else(|| line.strip_prefix("[ERROR]:"))?;
    Some(text.trim_start())
}

/// Is this line about a failure? Whether the playbook dealt with it is another question.
pub fn is_failure(line: &str) -> bool {
    // Since 2.19 a failed task has two lines. The one that starts with "fatal" or "failed" names the host.
    line.starts_with("fatal:")
        || line.starts_with("failed:")
        || own_error(line).is_some_and(|text| !text.starts_with("Task failed"))
}

/// The hosts that ended well, from the summary (`PLAY RECAP`) of each run in a log. What failed on them before was
/// ignored or rescued: a VM that drops the connection while Windows resets itself, for example.
pub struct Handled<'a>(Vec<(usize, HashMap<&'a str, bool>)>);

impl<'a> Handled<'a> {
    pub fn new(log: &'a str) -> Self {
        let mut runs: Vec<(usize, HashMap<&str, bool>)> = Vec::new();
        let mut in_summary = false;
        for (at, line) in log.lines().enumerate() {
            if line.starts_with("PLAY RECAP") {
                runs.push((at, HashMap::new()));
                in_summary = true;
            } else if in_summary && let Some((_, hosts)) = runs.last_mut() {
                match line
                    .split_once(" : ")
                    .filter(|(_, counts)| counts.contains("ok="))
                {
                    Some((host, counts)) => {
                        let is_zero = |name: &str| counts.split_whitespace().any(|c| c == name);
                        hosts.insert(host.trim(), is_zero("failed=0") && is_zero("unreachable=0"));
                    }
                    None => in_summary = line.trim().is_empty(),
                }
            }
        }
        Self(runs)
    }

    /// Is the error in this line (counted from 0) no problem? `fatal: [web -> localhost]: FAILED! => …`
    pub fn has(&self, at: usize, line: &str) -> bool {
        let host = line
            .split_once('[')
            .and_then(|(_, rest)| rest.split_once(']'));
        let Some((host, _)) = host.filter(|_| own_error(line).is_none()) else {
            return false;
        };
        let host = host.split(" -> ").next().unwrap_or(host);
        let run = self.0.iter().find(|(end, _)| *end > at);
        run.is_some_and(|(_, hosts)| hosts.get(host) == Some(&true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_of_old_and_new_versions() {
        for line in [
            "ERROR! the role 'a' was not found",
            "[ERROR]: The role 'a' was not found",
            "fatal: [x]: FAILED!",
            "failed: [x] (item=1)",
        ] {
            assert!(is_failure(line), "{line}");
        }
        for line in [
            "[ERROR]: Task failed: Module failed: non-zero return code",
            "[WARNING]: x",
            "ok: [x]",
            "",
        ] {
            assert!(!is_failure(line), "{line}");
        }
        assert_eq!(own_error("[ERROR]: no"), own_error("ERROR! no"));
    }

    #[test]
    fn summary_of_a_run() {
        let log = "fatal: [dc]: FAILED! => gone\nfatal: [ws -> localhost]: UNREACHABLE! => x\nfailed: [web] (item=1) => no\nERROR! [dc] x\n\n\
            PLAY RECAP *****\ndc    : ok=112  changed=55  unreachable=0  failed=0  skipped=37  rescued=1  ignored=0   \n\
            ws    : ok=1  changed=0  unreachable=1  failed=0  skipped=0  rescued=0  ignored=0\n\
            web   : ok=1  changed=0  unreachable=0  failed=1  skipped=0  rescued=0  ignored=0\n\nfatal: [dc]: FAILED! => again";
        let handled = Handled::new(log);
        let left: Vec<_> = log
            .lines()
            .enumerate()
            .filter(|(i, l)| (l.starts_with("fa") || l.starts_with("ERROR")) && !handled.has(*i, l))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(
            left,
            [1, 2, 3, 10],
            "the last one is of a run that has not ended"
        );
    }
}
