//! Shares ranges between users.

use crate::ansible::{AnsibleError, run_with_tag};
use crate::app::App;
use crate::dto;
use crate::http::{Caller, Ctx};
use crate::models::{Group, Range, Table, User};
use crate::{proxmox, range_config, vms};
use anyhow::Context;

/// The router of the range is off, so that nothing can be changed there.
#[derive(Debug, thiserror::Error)]
#[error(
    "The range router you are sharing access to must be accessible. Make sure the router is powered on and accessible."
)]
pub struct RouterPoweredOff;

pub fn accessible_ranges(
    app: &App,
    user: &User,
) -> anyhow::Result<Vec<dto::ListUserAccessibleRangesResponseItem>> {
    let mut all = Vec::new();
    let mut add = |ranges: Vec<Range>, access_type: &str| {
        let items = ranges
            .iter()
            .map(|r| dto::ListUserAccessibleRangesResponseItem {
                range_number: r.range_number(),
                range_id: r.range_id().into(),
                access_type: access_type.into(),
            });
        all.extend(items);
    };
    add(Range::related(&app.db, user, "ranges")?, "Direct");
    for group in crate::access::groups_of(app, user).context("error finding groups")? {
        add(Range::related(&app.db, &group, "ranges")?, "Group");
    }
    all.sort_by_key(|r| r.range_number);
    Ok(all)
}

pub fn range_users(
    app: &App,
    range_number: i64,
) -> anyhow::Result<Vec<dto::ListRangeUsersResponseItem>> {
    let range = Range::find(&app.db, "rangeNumber", range_number)?;
    let range = range.context("error finding range: not in database")?;
    let mut all = Vec::new();
    let mut add = |users: Vec<User>, access_type: &str| {
        all.extend(users.iter().map(|u| dto::ListRangeUsersResponseItem {
            user_id: u.user_id().into(),
            user_number: u.user_number(),
            name: u.name().into(),
            access_type: access_type.into(),
        }));
    };
    let has_range =
        "EXISTS (SELECT 1 FROM json_each(ranges) WHERE value = ?) ORDER BY created DESC";
    add(User::select(&app.db, has_range, &[&range.id()])?, "Direct");
    for group in Group::select(&app.db, has_range, &[&range.id()])? {
        add(User::related(&app.db, &group, "members")?, "Group Member");
        add(User::related(&app.db, &group, "managers")?, "Group Manager");
    }
    all.sort_by(|a, b| a.user_id.cmp(&b.user_id));
    Ok(all)
}

/// Sets up the access of all users on the router of `range`. The error may be `RouterPoweredOff`.
pub fn run_access_control_playbook(caller: &Caller, range: &Range) -> anyhow::Result<()> {
    let result = run_with_tag(&caller.with_range(range), "range-access.yml", "", false);
    let Err(e) = result else { return Ok(()) };
    if says_not_deployed(&e.output) {
        return Ok(()); // the rules are made when it is deployed
    }
    let router = range_config::router_vm_name(&caller.app, range).unwrap_or_default();
    let node = caller
        .proxmox()
        .and_then(|p| proxmox::node_of_vm_named(&p, &router));
    judge(e, &router, node)
}

/// What a failed playbook means, given on which node the router is.
fn judge(
    e: AnsibleError,
    router: &str,
    node: anyhow::Result<Option<String>>,
) -> anyhow::Result<()> {
    match node {
        Ok(None) => Ok(()), // the rules are made when it is deployed
        Err(why) => Err(anyhow::anyhow!(
            "{e} (could not verify router VM in cluster: {why:#})"
        )),
        Ok(Some(_)) if says_unreachable(&e.output, router) => Err(RouterPoweredOff.into()),
        Ok(Some(_)) => Err(e.into()),
    }
}

fn says_unreachable(output: &str, router: &str) -> bool {
    !router.is_empty()
        && output.contains(&format!("fatal: [{router}]:"))
        && output.contains("UNREACHABLE")
}

/// range-access.yml says this when the router is not in the inventory.
fn says_not_deployed(output: &str) -> bool {
    output.contains("Target router is not up.")
        && output.contains("range has not been deployed yet")
}

/// Does a range have VMs? Then a change of its access that did not reach the router counts as failed; otherwise it is
/// made at the next deployment.
pub fn is_deployed(ctx: &Ctx, range: &Range) -> anyhow::Result<bool> {
    let user = ctx.user()?;
    proxmox::client_for_user(ctx)
        .with_context(|| format!("error getting proxmox client for user {}", user.user_id()))?;
    let mut range = range.clone();
    if let Err(e) = vms::update_range_vm_data(ctx, &mut range) {
        tracing::warn!("cannot update the VMs of {}: {e:#}", range.range_id());
    }
    Ok(range.number_of_vms() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    #[test]
    fn who_has_access() {
        let t = testing::app("");
        let (jd, _) = t.user("JD", 5, false);
        let (ad, _) = t.user("AD", 3, true);
        let shared = t.range("S", 2);
        let mut group = Group::create();
        group.set("name", "red").add_to("members", jd.id());
        group
            .add_to("managers", ad.id())
            .add_to("ranges", shared.id());
        t.db.save(&mut group).unwrap();
        let ranges = accessible_ranges(&t, &jd).unwrap();
        let ranges: Vec<_> = ranges
            .iter()
            .map(|r| (r.range_id.as_str(), r.access_type.as_str()))
            .collect();
        assert_eq!(ranges, [("S", "Group"), ("JD", "Direct")]);
        let users = range_users(&t, 2).unwrap();
        let users: Vec<_> = users
            .iter()
            .map(|u| (u.user_id.as_str(), u.access_type.as_str()))
            .collect();
        assert_eq!(users, [("AD", "Group Manager"), ("JD", "Group Member")]);
        assert_eq!(range_users(&t, 5).unwrap()[0].access_type, "Direct");
        assert!(range_users(&t, 99).is_err());
    }

    #[test]
    fn what_a_failed_playbook_means() {
        let failed = |output: &str| AnsibleError {
            message: "exit status 2".into(),
            output: output.into(),
        };
        let off = "fatal: [JD-router]: UNREACHABLE! =>";
        let there = || Ok(Some("pve".into()));
        assert!(judge(failed(off), "JD-router", Ok(None)).is_ok());
        let e = judge(failed(off), "JD-router", there()).unwrap_err();
        assert!(e.is::<RouterPoweredOff>());
        let e = judge(failed(off), "XX-router", there()).unwrap_err();
        assert!(e.is::<AnsibleError>());
        let e = judge(failed(off), "JD-router", Err(anyhow::anyhow!("no"))).unwrap_err();
        assert_eq!(
            e.to_string(),
            "exit status 2 (could not verify router VM in cluster: no)"
        );
        assert!(says_not_deployed(
            "Target router is not up. The range has not been deployed yet"
        ));
    }
}
