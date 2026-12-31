//! Examples for the help pages and the documentation, for every command that has none of its own.
//!
//! The tests check that each command has one, and that the client accepts it.

/// The examples of a command, by its name without "lanista", as lines for its help page.
pub fn of(path: &str) -> Option<&'static str> {
    TEXT.split("\n= ")
        .skip(1)
        .find_map(|entry| entry.strip_prefix(path)?.strip_prefix('\n'))
        .map(str::trim_end)
}

/// "= command", then the lines.
const TEXT: &str = r#"
= alerts rm
  # `lanista alerts status` shows the IDs
  lanista alerts rm h3k9xq

= alerts status
  lanista alerts status

= alerts test
  lanista alerts test

= ansible collection add
  lanista ansible collection add community.docker --version 4.1.0
  # From a file on the web, when Ansible Galaxy does not answer
  lanista ansible collection add https://example.com/community-docker-4.1.0.tar.gz

= ansible collection list
  lanista ansible collection list

= ansible collection rm
  lanista ansible collection rm community.docker

= ansible role add
  # From Ansible Galaxy
  lanista ansible role add geerlingguy.docker
  # From Git: address, version, name
  lanista ansible role add "git+https://github.com/geerlingguy/ansible-role-ntp.git,4.0.0,geerlingguy.ntp"
  # A folder on this computer; --force replaces the role if it is there already
  lanista ansible role add -d ./my_role --force

= ansible role list
  lanista ansible role list

= ansible role rm
  lanista ansible role rm geerlingguy.docker

= ansible role scope
  # Give all users two of your roles, and keep your own copies
  lanista ansible role scope global geerlingguy.docker,my_role --copy

= antisandbox disable
  lanista antisandbox disable -n JD-win11

= antisandbox profiles
  lanista antisandbox profiles

= antisandbox status
  lanista antisandbox status --follow

= apikey
  # Asks for the key, and saves it for the server of your config
  lanista apikey

= backup run
  lanista backup run

= backup status
  lanista backup status

= blueprint access
  lanista blueprint access my-lab

= blueprint access groups
  lanista blueprint access groups my-lab

= blueprint access users
  lanista blueprint access users my-lab

= blueprint apply
  # Replaces the config of range JD. Deploy it afterwards
  lanista blueprint apply bsl/goad -t JD
  lanista range deploy -r JD

= blueprint config edit
  lanista blueprint config edit my-lab
  lanista blueprint config edit my-lab -e nano

= blueprint config get
  lanista blueprint config get my-lab > my-lab.yml

= blueprint config set
  lanista blueprint config set my-lab -f my-lab.yml

= blueprint create
  # From the config of a range
  lanista blueprint create --id my-lab -n "My lab" -s JD
  # A copy of another blueprint
  lanista blueprint create --id my-goad -b bsl/goad
  # From a file that another server exported
  lanista blueprint create --import my-lab.tar.gz

= blueprint export
  lanista blueprint export my-lab
  lanista blueprint export my-lab -o ~/labs/my-lab.tar.gz

= blueprint info
  lanista blueprint info bsl/goad

= blueprint install
  lanista blueprint install bsl/goad

= blueprint list
  lanista blueprint list
  lanista blueprint list --tag ad

= blueprint rm
  lanista blueprint rm my-lab

= blueprint share group
  lanista blueprint share group my-lab red-team blue-team

= blueprint share user
  lanista blueprint share user my-lab JD EH

= blueprint unshare group
  lanista blueprint unshare group my-lab blue-team

= blueprint unshare user
  lanista blueprint unshare user my-lab EH

= blueprint update
  lanista blueprint update my-lab --name "Corp lab" --version 1.1.0 --tag ad,windows
  # Remove the description
  lanista blueprint update my-lab --description ""

= cluster check
  lanista cluster check

= cluster setup
  lanista cluster setup

= cluster status
  lanista cluster status

= completion bash
  # For this terminal only
  source <(lanista completion bash)

= completion fish
  lanista completion fish > ~/.config/fish/completions/lanista.fish

= completion powershell
  lanista completion powershell | Out-String | Invoke-Expression

= completion zsh
  # For this terminal only
  source <(lanista completion zsh)

= config
  lanista config

= config unset
  lanista config unset proxy

= diagnostics
  lanista diagnostics

= exercise assign
  lanista exercise assign corp-breach TEAM1 TEAM2

= exercise export
  lanista exercise export corp-breach > challenges.csv

= exercise hint
  # The first hint of the objective "foothold"
  lanista exercise hint corp-breach foothold 1

= exercise list
  lanista exercise list

= exercise rm
  lanista exercise rm corp-breach

= exercise scoreboard
  lanista exercise scoreboard corp-breach

= exercise set
  lanista exercise set corp-breach corp-breach.yml

= exercise show
  lanista exercise show corp-breach

= exercise submit
  lanista exercise submit corp-breach foothold 'FLAG{example}'

= git login
  lanista git login
  # Remove it again
  lanista git login --undo

= git logs
  lanista git logs

= git remove
  lanista git remove

= git status
  lanista git status

= git sync
  lanista git sync

= git update
  lanista git update

= golden apply
  # Replaces the config of range JD. Deploy it afterwards
  lanista golden apply corp-lab -r JD

= golden list
  lanista golden list

= golden rm
  lanista golden rm corp-lab

= groups add range
  # Everybody in red-team may use the ranges LAB1 and LAB2
  lanista groups add range LAB1,LAB2 red-team

= groups add user
  lanista groups add user JD,EH red-team
  # A manager of the group
  lanista groups add user JD red-team --manager

= groups create
  lanista groups create red-team --description "Red team"

= groups delete
  lanista groups delete red-team

= groups list
  lanista groups list

= groups members
  lanista groups members red-team

= groups ranges
  lanista groups ranges red-team

= groups remove range
  lanista groups remove range LAB2 red-team

= groups remove user
  lanista groups remove user EH red-team

= guacamole deploy
  lanista guacamole deploy

= guacamole logs
  lanista guacamole logs

= guacamole remove
  lanista guacamole remove

= guacamole status
  lanista guacamole status

= guacamole sync
  lanista guacamole sync

= invite list
  lanista invite list

= invite rm
  # `lanista invite list` shows the IDs
  lanista invite rm h3k9xq7m

= power off
  lanista power off -n web01

= power on
  lanista power on -n all
  lanista power on -n web01,dc01

= power restart
  lanista power restart -n web01
  # When the VM hangs
  lanista power restart -n web01 --force

= power shutdown
  lanista power shutdown -n all

= quotas group reset
  # Only the RAM limit
  lanista quotas group reset -g students --ram
  # All limits
  lanista quotas group reset -g students

= quotas group set
  lanista quotas group set -g students --ram 32 --cpu 16 --vms 6 --ranges 1

= quotas user reset
  lanista quotas user reset -i JD

= quotas user set
  lanista quotas user set -i JD --ram 64 --vms 12
  lanista quotas user set -i JD,EH --ranges 2

= quotas view
  lanista quotas view
  lanista quotas view users

= range abort
  lanista range abort

= range accessible
  lanista range accessible

= range assign
  # User EH may now use range JD
  lanista range assign EH JD

= range auto-shutdown get
  lanista range auto-shutdown get

= range auto-shutdown reset
  lanista range auto-shutdown reset

= range auto-shutdown set
  # Shut down after 4 hours without use
  lanista range auto-shutdown set -t 4h
  # Never
  lanista range auto-shutdown set -t 0

= range config edit
  lanista range config edit
  lanista range config edit -e nano

= range config get
  lanista range config get > config.yml
  # A long example with explanations
  lanista range config get example

= range config rm-vm
  lanista range config rm-vm web01
  lanista range config rm-vm --all

= range config rule list
  lanista range config rule list

= range config rule rm
  lanista range config rule rm no-internet

= range config set
  lanista range config set -f config.yml

= range create
  lanista range create -r LAB1 -n "Lab 1"
  # For two users, with the config of a blueprint
  lanista range create -r GOAD -n "GOAD" --from-blueprint bsl/goad --users JD,EH

= range default get
  lanista range default get

= range default set
  lanista range default set LAB1

= range deploy
  lanista range deploy
  # Only run the Ansible roles, and only on one VM
  lanista range deploy -t user-defined-roles -l web01
  # Everything except two VMs, which stay as they are
  lanista range deploy --exclude web01,db01
  # Another range than your default one
  lanista range deploy -r LAB1

= range errors
  lanista range errors

= range etc-hosts
  lanista range etc-hosts
  # Add the names of your VMs to this computer
  lanista range etc-hosts | sudo tee -a /etc/hosts

= range expire
  lanista range expire

= range expire off
  lanista range expire off

= range gettags
  lanista range gettags

= range inventory
  lanista range inventory > inventory.yml

= range link apply
  lanista range link apply

= range link approve
  # `lanista range link list` shows the IDs
  lanista range link approve x7p2m9k4q1w8e5r

= range link list
  lanista range link list

= range link rm
  lanista range link rm x7p2m9k4q1w8e5r

= range link test
  lanista range link test x7p2m9k4q1w8e5r

= range list
  lanista range list
  # All ranges you have access to
  lanista range list all
  lanista range list -r LAB1 --details

= range logs
  # Watch a deploy
  lanista range logs -f
  lanista range logs -t 50
  # Older deploys
  lanista range logs --history

= range machine-credentials
  lanista range machine-credentials -o jd-keys.zip

= range plan
  lanista range plan
  # Check a file before you upload it
  lanista range plan -f config.yml

= range rdp
  lanista range rdp -o jd-rdp.zip

= range revoke
  lanista range revoke EH JD

= range rm
  # Deletes the VMs; the range and its config stay
  lanista range rm -r LAB1
  # Also those with `keep: true` in the config
  lanista range rm -r LAB1 --all

= range rm-range
  # Deletes the range itself, and with --force also its VMs
  lanista range rm-range -r LAB1 --force

= range schedule
  lanista range schedule

= range schedule off
  lanista range schedule off

= range tailscale
  lanista range tailscale

= range taskoutput
  lanista range taskoutput "Install all updates and reboot as many times as needed"

= range update
  lanista range update LAB1 --name "Lab 1" --purpose training

= range users
  lanista range users LAB1

= range wireguard config
  lanista range wireguard config -c 2 -o client2.conf

= range wireguard list
  lanista range wireguard list

= snapshots create
  # All VMs of the range
  lanista snapshots create clean
  lanista snapshots create before-attack -n web01,dc01 -d "Before the attack"

= snapshots list
  lanista snapshots list
  lanista snapshots list -n web01

= snapshots revert
  # What happened in the VMs since then is lost
  lanista snapshots revert clean
  lanista snapshots revert before-attack -n web01

= snapshots rm
  lanista snapshots rm before-attack

= source add
  # Choose from a list what to install
  lanista source add community
  lanista source add https://github.com/example/labs --ref main
  # Without questions
  lanista source add community --blueprints goad

= source list
  lanista source list
  lanista source list community --catalog

= source rm
  lanista source rm labs

= source set-url
  lanista source set-url labs https://github.com/example/new-labs --ref main

= source sync
  lanista source sync community

= source update
  lanista source update labs ./labs.tar.gz
  lanista source update labs -d ./labs

= tailnet devices
  lanista tailnet devices team

= tailnet join
  lanista tailnet join team

= tailnet list
  lanista tailnet list

= tailnet remove-device
  # `lanista tailnet devices team` shows the IDs
  lanista tailnet remove-device team 3

= tailnet rm
  lanista tailnet rm team

= tailnet service rm
  lanista tailnet service rm team files

= tailnet set
  lanista tailnet set team --shared
  lanista tailnet set team --not-shared --ranges LAB1,LAB2

= templates abort
  lanista templates abort

= templates add
  lanista templates add -d ./my-template
  # Replace it after you changed something
  lanista templates add -d ./my-template --force

= templates build
  lanista templates build -n debian-13-x64-server-template
  # All that are not built yet, two at a time
  lanista templates build -n all -p 2
  # With an ISO that you uploaded
  lanista templates build -n win11-25h2-x64-pro-template --var iso_file=local:iso/Win11.iso

= templates iso download
  lanista templates iso download https://example.com/linux.iso --name linux.iso

= templates iso list
  lanista templates iso list

= templates iso rm
  lanista templates iso rm linux.iso

= templates iso upload
  lanista templates iso upload ~/Downloads/Win11.iso
  # Go on after the connection broke
  lanista templates iso upload ~/Downloads/Win11.iso --resume

= templates list
  lanista templates list

= templates logs
  # Watch a build
  lanista templates logs -f
  lanista templates logs --history

= templates rm
  lanista templates rm -n my-template

= templates status
  lanista templates status

= testing allow
  lanista testing allow -d example.com,github.com
  lanista testing allow -i 203.0.113.10
  lanista testing allow -f allowed.txt

= testing deny
  lanista testing deny -d github.com

= testing start
  lanista testing start

= testing status
  lanista testing status

= testing stop
  lanista testing stop

= testing update
  # One VM
  lanista testing update -n JD-pc01
  # All Windows VMs of range JD
  lanista testing update -n JD_windows_endpoints

= update client
  lanista update client
  lanista update client --version v1.10.0

= users add
  lanista users add -n "John Smith" -i JS -e john.smith@example.com
  # An admin
  lanista users add -n "Jane Doe" -i JD -e jane.doe@example.com --admin

= users apikey
  # Your own key: the old one stops working
  lanista users apikey
  # An admin, for user JS
  lanista users apikey -u JS

= users approve
  lanista users approve JS
  lanista users approve JS EH --no-wait

= users creds get
  lanista users creds get
  # An admin, for user JS
  lanista users creds get -u JS

= users creds set
  # Asks for the new password
  lanista users creds set
  lanista users creds set -i JS

= users demote
  lanista users demote -i JS

= users list
  lanista users list
  lanista users list all

= users promote
  lanista users promote -i JS

= users reject
  lanista users reject JS

= users rm
  lanista users rm -i JS
  # Also the range that was made with the user, and its VMs
  lanista users rm -i JS --delete-range

= users waiting
  lanista users waiting

= users wireguard
  lanista users wireguard > lanista.conf
  # An admin, for user JS
  lanista users wireguard -u JS > js.conf

= version
  lanista version

= vm console
  lanista vm console web01

= vm destroy
  lanista vm destroy web01
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{Command, Found, find};
    use std::collections::BTreeSet;

    /// The words of a line of a shell, until its comment, pipe or redirection.
    fn words(line: &str) -> Vec<String> {
        let (mut words, mut word, mut quote) = (vec![], None::<String>, None);
        for c in line.chars().chain([' ']) {
            match (quote, c) {
                (Some(q), _) if c == q => quote = None,
                (None, '"' | '\'') => {
                    quote = Some(c);
                    word.get_or_insert_default();
                }
                (None, ' ') => match word.take() {
                    Some(w) if ["#", "|", ">", "&&"].contains(&w.as_str()) => break,
                    Some(w) => words.push(w),
                    None => {}
                },
                _ => word.get_or_insert_default().push(c),
            }
        }
        assert!(quote.is_none(), "an open quote in: {line}");
        words
    }

    fn all<'a>(path: Vec<&'a Command>, found: &mut Vec<Found<'a>>) {
        for sub in path[path.len() - 1].available_subs() {
            all([path.clone(), vec![sub]].concat(), found);
        }
        found.push(Found { path });
    }

    #[test]
    fn every_command_has_examples_that_work() {
        let root = crate::root::command();
        let mut found = vec![];
        all(vec![&root], &mut found);
        let mut names = BTreeSet::new();
        for command in found.iter().filter(|c| c.action().is_some()) {
            let name = command.full_name();
            let text = command.command().example_text();
            assert!(!text.is_empty(), "{name} has no example: see examples.rs");
            assert!(
                text.lines()
                    .any(|l| !l.trim_start().starts_with('#') && l.contains(&name)),
                "no example of {name} uses it"
            );
            names.insert(name.trim_start_matches("lanista ").to_owned());
            for line in text
                .lines()
                .filter(|l| !l.is_empty() && !l.trim_start().starts_with('#'))
            {
                assert!(line.starts_with("  "), "{name}: {line}");
                for part in line.trim().split(" && ") {
                    let args = words(part);
                    if args[0] != "lanista" {
                        continue;
                    }
                    let (target, rest) = find(&root, &args[1..]).unwrap_or_else(|e| {
                        panic!("{line}: {e}");
                    });
                    assert!(target.action().is_some(), "{line}: not a command");
                    let matches = target
                        .parse(&rest)
                        .unwrap_or_else(|e| panic!("{line}: {e}"));
                    if let Err(e) = target.check_args(&matches) {
                        panic!("{line}: {e}");
                    }
                }
            }
        }
        let mut seen = BTreeSet::new();
        for entry in TEXT.split("\n= ").skip(1) {
            let name = entry.lines().next().unwrap();
            assert!(names.contains(name), "there is no command {name}");
            assert!(seen.insert(name), "{name} is there twice");
        }
    }
}
