//! Groups: their members may use their ranges, their managers may change them.

use crate::app::App;
use crate::dto;
use crate::http::{Answer, ApiError, Caller, Ctx, fail, failed, json, ok, result};
use crate::models::{Group, Range, Table, User};
use crate::range_access::{RouterPoweredOff, is_deployed, run_access_control_playbook};
use crate::{access, proxmox, records};
use http::StatusCode;
use std::cell::RefCell;
use std::sync::Arc;

/// Brings the access on the router of a range up to date. The error is for the user, who does not get to know of
/// ranges that are not deployed: they get the access with their deployment.
type Reach<'a> = &'a dyn Fn(&Range) -> Result<(), String>;

fn admins_only(ctx: &Ctx, what: &str) -> Result<(), ApiError> {
    if ctx.caller_is_admin() {
        return Ok(());
    }
    let message = format!("You are not an admin and cannot {what}");
    Err(fail(StatusCode::FORBIDDEN, message))
}

/// The group in the address.
fn group(ctx: &Ctx) -> Result<Group, ApiError> {
    let name = ctx.param("groupName");
    if name.is_empty() {
        let message = "Group name is required and not found in the request path";
        return Err(fail(StatusCode::BAD_REQUEST, message));
    }
    Group::find(&ctx.app.db, "name", name)
        .map_err(failed("Error finding group"))?
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, format!("Group {name} not found")))
}

/// The group in the address, for its managers and admins.
fn managed_group(ctx: &Ctx, refusal: impl Fn(&str) -> String) -> Result<Group, ApiError> {
    let (group, user) = (group(ctx)?, ctx.user()?);
    if !user.is_admin() && !group.managers().iter().any(|id| id == user.id()) {
        return Err(fail(StatusCode::FORBIDDEN, refusal(group.name())));
    }
    Ok(group)
}

/// Lanista's own groups in Proxmox: they give all users and all admins their rights.
fn is_reserved(name: &str) -> bool {
    ["lanista_users", "lanista_admins"]
        .iter()
        .any(|own| own.eq_ignore_ascii_case(name))
}

pub fn create_group(ctx: &Ctx) -> Answer {
    admins_only(ctx, "create groups")?;
    let body: dto::CreateGroupRequest = ctx.json().map_err(|e| {
        let message = format!("Invalid request body: {}", e.message);
        fail(StatusCode::BAD_REQUEST, message)
    })?;
    if body.name.is_empty() {
        return Err(fail(StatusCode::BAD_REQUEST, "Group name is required"));
    }
    if is_reserved(&body.name) {
        let message = format!("{} is a reserved group name", body.name);
        return Err(fail(StatusCode::BAD_REQUEST, message));
    }
    let db = &ctx.app.db;
    let existing =
        Group::find(db, "name", body.name.as_str()).map_err(failed("Error finding group"))?;
    if existing.is_some() {
        let message = "Group with this name already exists";
        return Err(fail(StatusCode::CONFLICT, message));
    }
    let mut group = Group::create();
    group
        .set("name", body.name)
        .set("description", body.description);
    db.save(&mut group)
        .map_err(failed("Error creating group"))?;
    if let Err(e) = proxmox::create_group(&ctx.app, group.name()) {
        db.delete(&group).map_err(failed("Error deleting group"))?;
        return Err(failed("Error creating group in proxmox")(format!("{e:#}")));
    }
    result(StatusCode::CREATED, "Group created successfully")
}

pub fn delete_group(ctx: &Ctx) -> Answer {
    admins_only(ctx, "delete groups")?;
    let group = group(ctx)?;
    if !is_reserved(group.name()) {
        proxmox::remove_group(&ctx.app, group.name())
            .map_err(|e| failed("Error deleting group from proxmox")(format!("{e:#}")))?;
    }
    let deleted = ctx.app.db.delete(&group);
    deleted.map_err(failed("Error deleting group"))?;
    ok("Group deleted successfully")
}

pub fn list_groups(ctx: &Ctx) -> Answer {
    let groups = if ctx.caller_is_admin() {
        Group::all(&ctx.app.db)
    } else {
        Group::related(&ctx.app.db, ctx.user()?, "groups")
    };
    let item = |g: &Group| dto::ListGroupsResponseItem {
        name: g.name().into(),
        description: g.description().into(),
        num_members: g.members().len() as i64,
        num_managers: g.managers().len() as i64,
        num_ranges: g.ranges().len() as i64,
    };
    let groups = groups.map_err(failed("Error listing groups"))?;
    json(StatusCode::OK, &groups.iter().map(item).collect::<Vec<_>>())
}

pub fn get_user_memberships(ctx: &Ctx) -> Answer {
    let user = ctx.user()?;
    let groups =
        access::groups_of(&ctx.app, user).map_err(failed("Error listing groups for user"))?;
    let item = |g: &Group| dto::GetUserMembershipsResponseItem {
        group_name: g.name().into(),
        description: g.description().into(),
        role: if g.managers().iter().any(|id| id == user.id()) {
            "manager"
        } else {
            "member"
        }
        .into(),
    };
    json(StatusCode::OK, &groups.iter().map(item).collect::<Vec<_>>())
}

/// Does something with each item. One that fails does not stop the others.
fn each(
    items: &[String],
    work: impl Fn(&str) -> Result<(), String>,
) -> dto::BulkGroupOperationResponse {
    let mut response = dto::BulkGroupOperationResponse::default();
    for item in items {
        match work(item) {
            Ok(()) => response.success.push(item.clone()),
            Err(reason) => response.errors.push(dto::BulkGroupOperationErrorItem {
                item: item.clone(),
                reason,
            }),
        }
    }
    response
}

/// The list in the body, which may not be empty.
fn items(field: &str, items: Option<Vec<String>>) -> Result<Vec<String>, ApiError> {
    items.filter(|i| !i.is_empty()).ok_or_else(|| {
        let message = format!("Request body with {field} is required");
        fail(StatusCode::BAD_REQUEST, message)
    })
}

/// Runs the playbook for the access to a range. `refusal` is the error for a range that is deployed.
fn reach(ctx: &Ctx, range: &Range, refusal: &str) -> Result<(), String> {
    let caller = ctx.caller().map_err(|e| e.message)?;
    let Err(e) = run_access_control_playbook(&caller, range) else {
        return Ok(());
    };
    let id = range.range_id();
    if e.is::<RouterPoweredOff>() {
        return Err(e.to_string());
    }
    tracing::error!("cannot change the access to range {id}: {e:#}");
    match is_deployed(ctx, range) {
        Err(e) => Err(format!("Error checking if range {id} is deployed: {e:#}")),
        Ok(true) => Err(format!(
            "Range {id} is deployed and access cannot be {refusal}"
        )),
        Ok(false) => Ok(()),
    }
}

/// Changes the newest state of a record: another request may have changed it while a playbook ran.
fn update<T: Table>(app: &App, id: &str, change: impl FnOnce(&mut T)) -> Result<T, String> {
    let changed = app.db.transaction(|db| {
        let mut record =
            T::by_id(db, id)?.ok_or_else(|| lanista_core::DbError::Other("it is gone".into()))?;
        change(&mut record);
        db.save(&mut record)?;
        Ok::<_, lanista_core::DbError>(record)
    });
    changed.map_err(|e| format!("Error saving: {e}"))
}

/// Makes a user a `members` or `managers` of a group in the database, or neither.
fn set_role(app: &App, group: &Group, user: &User, role: Option<&str>) -> Result<Group, String> {
    let changed = app.db.transaction(|_| {
        update::<User>(app, user.id(), |u| {
            match role {
                Some(_) => u.add_to("groups", group.id()),
                None => u.remove_from("groups", group.id()),
            };
        })?;
        update::<Group>(app, group.id(), |g| {
            for list in ["members", "managers"] {
                if role == Some(list) {
                    g.add_to(list, user.id());
                } else {
                    g.remove_from(list, user.id());
                }
            }
        })
        .map_err(Failure)
    });
    changed.map_err(|e: Failure| e.0)
}

/// The text of an error, for transactions.
struct Failure(String);

impl From<String> for Failure {
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl From<lanista_core::DbError> for Failure {
    fn from(e: lanista_core::DbError) -> Self {
        Self(e.to_string())
    }
}

/// Gives a user another role in a group, everywhere: Proxmox, database, routers. After an error, all is as before.
fn change_role(
    app: &App,
    group: &Group,
    user: &User,
    role: Option<&str>,
    reach: Reach,
) -> Result<(), String> {
    let in_proxmox = |member: bool| {
        let (name, realm) = (user.proxmox_username(), user.proxmox_realm());
        if member {
            proxmox::add_to_group(app, name, realm, group.name())
                .map_err(|e| format!("Error adding user to proxmox: {e:#}"))
        } else {
            proxmox::remove_from_group(app, name, realm, group.name())
                .map_err(|e| format!("Error removing user from proxmox: {e:#}"))
        }
    };
    let has = |ids: Vec<String>| ids.iter().any(|id| id == user.id());
    let old_role = if has(group.managers()) {
        Some("managers")
    } else {
        has(group.members()).then_some("members")
    };
    in_proxmox(role.is_some())?;
    let undo = |reached: &[Range]| {
        let steps = [
            in_proxmox(old_role.is_some()),
            set_role(app, group, user, old_role).map(|_| ()),
        ];
        let routers = reached.iter().map(reach);
        for e in steps.into_iter().chain(routers).filter_map(Result::err) {
            tracing::error!("cannot undo a change of group {}: {e}", group.name());
        }
    };
    let changed = set_role(app, group, user, role).inspect_err(|_| undo(&[]))?;
    let ranges = Range::related(&app.db, &changed, "ranges").map_err(|e| e.to_string())?;
    for (i, range) in ranges.iter().enumerate() {
        reach(range).inspect_err(|_| undo(&ranges[..i]))?;
    }
    Ok(())
}

fn find_user(app: &App, id: &str) -> Result<User, String> {
    User::find(&app.db, "userID", id)
        .map_err(|e| format!("Error finding user: {e}"))?
        .ok_or_else(|| format!("User {id} not found"))
}

fn find_range(app: &App, id: &str) -> Result<Range, String> {
    Range::find(&app.db, "rangeID", id)
        .map_err(|e| format!("Error finding range: {e}"))?
        .ok_or_else(|| format!("Range {id} not found"))
}

/// The newest state of a group, after the items before.
fn newest(app: &App, group: &Group) -> Result<Group, String> {
    Group::by_id(&app.db, group.id())
        .map_err(|e| format!("Error finding group: {e}"))?
        .ok_or_else(|| format!("Group {} not found", group.name()))
}

pub fn add_users_to_group(ctx: &Ctx) -> Answer {
    let group = managed_group(ctx, |_| {
        "You are not a manager of this group and cannot add users to it".into()
    })?;
    let body: Option<dto::BulkAddUsersToGroupRequest> = ctx.json().ok();
    let managers = body.as_ref().map(|b| b.managers.clone());
    let managers = managers.unwrap_or_default();
    let ids = items("userIDs", body.map(|b| b.user_ids))?;
    let refusal = format!("added to group {}", group.name());
    let response = each(&ids, |id| {
        let user = find_user(&ctx.app, id)?;
        if user.groups().iter().any(|g| g == group.id()) {
            let name = group.name();
            return Err(format!("User {id} is already a member of group {name}"));
        }
        let is_manager = managers.iter().any(|m| m == id);
        let role = if is_manager { "managers" } else { "members" };
        let group = newest(&ctx.app, &group)?;
        change_role(&ctx.app, &group, &user, Some(role), &|r| {
            reach(ctx, r, &refusal)
        })
    });
    json(StatusCode::OK, &response)
}

/// For an account that was just made. Returns the ranges that do not let the user in yet: that must not keep them out of
/// the group.
pub fn add_new_member(app: &Arc<App>, name: &str, user: &User) -> Result<Vec<String>, String> {
    let group = Group::find(&app.db, "name", name)
        .map_err(|e| format!("Error finding group: {e}"))?
        .ok_or("it does not exist any more")?;
    // Somebody who may change every range
    let admins = User::select(&app.db, "isAdmin = 1 AND userID != 'ROOT'", &[]);
    let admins = admins.map_err(|e| format!("Error finding an admin: {e}"))?;
    let caller = Caller {
        app: app.clone(),
        user: admins.into_iter().next().ok_or("there is no admin")?,
        is_admin: true,
        range: None,
    };
    let closed = RefCell::new(Vec::new());
    change_role(app, &group, user, Some("members"), &|range| {
        if let Err(e) = run_access_control_playbook(&caller, range) {
            let id = range.range_id();
            tracing::error!("range {id} does not let {} in yet: {e:#}", user.user_id());
            closed.borrow_mut().push(id.to_owned());
        }
        Ok(())
    })?;
    Ok(closed.into_inner())
}

pub fn remove_users_from_group(ctx: &Ctx) -> Answer {
    let group = managed_group(ctx, |_| {
        "You are not a manager of this group and cannot remove users from it".into()
    })?;
    let body: Option<dto::BulkRemoveUsersFromGroupRequest> = ctx.json().ok();
    let ids = items("userIDs", body.map(|b| b.user_ids))?;
    let refusal = format!("removed from group {}", group.name());
    let response = each(&ids, |id| {
        let user = find_user(&ctx.app, id)?;
        let group = newest(&ctx.app, &group)?;
        change_role(&ctx.app, &group, &user, None, &|r| reach(ctx, r, &refusal))
    });
    json(StatusCode::OK, &response)
}

/// Gives a group access to a range, or takes it away. After an error, all is as before.
fn change_range(
    app: &App,
    group: &Group,
    range: &Range,
    present: bool,
    reach: Reach,
) -> Result<(), String> {
    let in_proxmox = |present: bool| {
        if present {
            proxmox::grant_group_access(app, group.name(), range)
                .map_err(|e| format!("Error granting group access to proxmox: {e:#}"))
        } else {
            proxmox::revoke_group_access(app, group.name(), range)
                .map_err(|e| format!("Error revoking group access from proxmox: {e:#}"))
        }
    };
    let in_database = |present: bool| {
        let changed = update::<Group>(app, group.id(), |g| {
            if present {
                g.add_to("ranges", range.id());
            } else {
                g.remove_from("ranges", range.id());
            }
        });
        changed.map(|_| ())
    };
    let before = group.ranges().iter().any(|id| id == range.id());
    in_proxmox(present)?;
    in_database(present)
        .and_then(|()| reach(range))
        .inspect_err(|_| {
            for e in [in_proxmox(before), in_database(before)]
                .into_iter()
                .filter_map(Result::err)
            {
                tracing::error!("cannot undo a change of group {}: {e}", group.name());
            }
        })
}

pub fn add_ranges_to_group(ctx: &Ctx) -> Answer {
    let group = managed_group(ctx, |name| {
        format!("You are not a manager of group {name} or an admin and cannot add ranges to it")
    })?;
    let body: Option<dto::BulkAddRangesToGroupRequest> = ctx.json().ok();
    let ids = items("rangeIDs", body.map(|b| b.range_ids))?;
    let (name, is_admin) = (group.name(), ctx.user()?.is_admin());
    let refusal =
        format!("granted to group {name}. Make sure the router is powered on and accessible.");
    let response = each(&ids, |id| {
        let range = find_range(&ctx.app, id)?;
        let group = newest(&ctx.app, &group)?;
        if group.ranges().iter().any(|r| r == range.id()) {
            return Err(format!("Group {name} already has access to range {id}"));
        }
        if !is_admin && !ctx.has_range_access(range.range_number()) {
            return Err(format!(
                "You do not have access to range {id} and cannot add it to group {name}"
            ));
        }
        change_range(&ctx.app, &group, &range, true, &|r| reach(ctx, r, &refusal))
    });
    json(StatusCode::OK, &response)
}

pub fn remove_ranges_from_group(ctx: &Ctx) -> Answer {
    let group = managed_group(ctx, |name| {
        format!(
            "You are not a manager of group {name} or an admin and cannot remove ranges from it"
        )
    })?;
    let body: Option<dto::BulkRemoveRangesFromGroupRequest> = ctx.json().ok();
    let ids = items("rangeIDs", body.map(|b| b.range_ids))?;
    let refusal = format!("revoked from group {}", group.name());
    let response = each(&ids, |id| {
        let range = find_range(&ctx.app, id)?;
        let group = newest(&ctx.app, &group)?;
        change_range(&ctx.app, &group, &range, false, &|r| {
            reach(ctx, r, &refusal)
        })
    });
    // Unlike the others, this answer is inside of "result"
    json(StatusCode::OK, &serde_json::json!({ "result": response }))
}

pub fn list_group_members(ctx: &Ctx) -> Answer {
    admins_only(ctx, "list group members")?;
    let group = group(ctx)?;
    let mut all = Vec::new();
    for (list, role) in [("members", "member"), ("managers", "manager")] {
        for user in User::related(&ctx.app.db, &group, list)? {
            all.push(dto::ListGroupMembersResponseItem {
                user_id: user.user_id().into(),
                name: user.name().into(),
                role: role.into(),
            });
        }
    }
    json(StatusCode::OK, &all)
}

pub fn list_group_ranges(ctx: &Ctx) -> Answer {
    admins_only(ctx, "list group ranges")?;
    let group = group(ctx)?;
    let mut all = Vec::new();
    for range in Range::related(&ctx.app.db, &group, "ranges")? {
        let vms = access::vms_for_range(&ctx.app, &range)
            .map_err(failed("Error getting VMs for range"))?;
        let vm = |vm: &crate::models::RangeVm| dto::ListGroupRangesResponseItemVMsItem {
            range_number: range.range_number(),
            name: vm.name().into(),
            powered_on: vm.powered_on(),
            ip: vm.ip().into(),
            is_router: vm.is_router(),
            id: vm.proxmox_id(),
            proxmox_id: vm.proxmox_id(),
            cpu: vm.cpu(),
            ram: vm.ram(),
        };
        all.push(dto::ListGroupRangesResponseItem {
            number_of_vms: range.number_of_vms(),
            allowed_ips: range.get_list("allowedIPs"),
            allowed_domains: range.get_list("allowedDomains"),
            range_state: range.range_state().into(),
            range_number: range.range_number(),
            description: range.description().into(),
            purpose: range.purpose().into(),
            thumbnail_url: records::range_thumbnail_url(&range),
            last_deployment: range.last_deployment().into(),
            testing_enabled: range.testing_enabled(),
            vms: vms.iter().map(vm).collect(),
            range_id: range.range_id().into(),
            name: range.name().into(),
        });
    }
    json(StatusCode::OK, &all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxmox::pretend::{self, Pretend};
    use serde_json::{Value, json};

    fn proxmox() -> Pretend {
        pretend::start(|what, _| match what {
            "GET /access/users/jd@pam" => Ok(json!({"groups": ["lanista_users"]})),
            _ => Ok(json!(null)),
        })
    }

    #[test]
    fn a_group_from_beginning_to_end() {
        let pve = proxmox();
        let t = pve.app("");
        let ((_, jd_key), (_, admin)) = (t.user("JD", 2, false), t.user("AD", 3, true));
        let call = |method: &str, path: &str, key: &str, body: Value| {
            let (status, answer) = t.call(method, path, key, body);
            (status.as_u16(), answer)
        };
        let red = json!({"name": "red", "description": "R"});
        assert_eq!(call("POST", "/groups", &jd_key, red.clone()).0, 403);
        assert_eq!(
            call("POST", "/groups", &admin, red.clone()),
            (201, json!({"result": "Group created successfully"}))
        );
        assert_eq!(call("POST", "/groups", &admin, red).0, 409);
        assert_eq!(call("POST", "/groups", &admin, json!({})).0, 400);
        for own in ["lanista_admins", "Lanista_Users"] {
            assert_eq!(call("POST", "/groups", &admin, json!({"name": own})).0, 400);
        }
        assert_eq!(
            call("POST", "/groups", &admin, json!({"name": "a b"})).0,
            500
        );
        assert!(Group::find(&t.db, "name", "a b").unwrap().is_none());

        let users = json!({"userIDs": ["JD", "XX"], "managers": ["JD"]});
        assert_eq!(
            call("POST", "/groups/red/users", &jd_key, users.clone()).0,
            403
        );
        assert_eq!(
            call("POST", "/groups/no/users", &admin, users.clone()).0,
            404
        );
        assert_eq!(call("POST", "/groups/red/users", &admin, json!({})).0, 400);
        let (_, answer) = call("POST", "/groups/red/users", &admin, users);
        assert_eq!(
            answer,
            json!({"success": ["JD"], "errors": [{"item": "XX", "reason": "User XX not found"}]})
        );
        let change = pve.changes().pop().unwrap();
        assert!(change.contains("lanista_users,red"), "{change}");
        let (_, answer) = call("GET", "/groups/red/users", &admin, Value::Null);
        assert_eq!(answer[0]["role"], "manager");
        let (_, answer) = call("GET", "/groups", &jd_key, Value::Null);
        assert_eq!(answer[0]["numManagers"], 1);

        // A manager can add people, but not ranges of others
        let ranges = json!({"rangeIDs": ["AD"]});
        let (_, answer) = call("POST", "/groups/red/ranges", &jd_key, ranges);
        assert_eq!(
            answer["errors"][0]["reason"],
            "You do not have access to range AD and cannot add it to group red"
        );
        let users = json!({"userIDs": ["JD"]});
        let (_, answer) = call("DELETE", "/groups/red/users", &admin, users);
        assert_eq!(answer, json!({"success": ["JD"]}));
        let (_, answer) = call("GET", "/groups/red/users", &admin, Value::Null);
        assert_eq!(answer, json!([]));
        assert_eq!(call("DELETE", "/groups/red", &admin, Value::Null).0, 200);
        assert!(Group::all(&t.db).unwrap().is_empty());
    }

    #[test]
    fn a_failed_change_is_undone() {
        let pve = proxmox();
        let t = pve.app("");
        let (jd, _) = t.user("JD", 2, false);
        let (a, b) = (t.range("A", 5), t.range("B", 6));
        let mut group = Group::create();
        group
            .set("name", "red")
            .add_to("ranges", a.id())
            .add_to("ranges", b.id());
        t.db.save(&mut group).unwrap();
        let reached = std::cell::RefCell::new(Vec::new());
        let b_fails = |r: &Range| {
            reached.borrow_mut().push(r.range_id().to_owned());
            if r.range_id() == "B" {
                return Err("off".into());
            }
            Ok(())
        };
        let now = || newest(&t, &group).unwrap();
        let error = change_role(&t, &now(), &jd, Some("members"), &b_fails);
        assert_eq!(error.unwrap_err(), "off");
        assert_eq!(*reached.borrow(), ["A", "B", "A"]);
        assert!(now().members().is_empty());
        assert!(
            User::by_id(&t.db, jd.id())
                .unwrap()
                .unwrap()
                .groups()
                .is_empty()
        );
        assert_eq!(pve.changes().len(), 2);
        // Somebody who was no member does not become one
        assert!(change_role(&t, &now(), &jd, None, &b_fails).is_err());
        assert!(now().members().is_empty());
        change_role(&t, &now(), &jd, Some("managers"), &|_| Ok(())).unwrap();
        assert!(change_role(&t, &now(), &jd, None, &b_fails).is_err());
        assert_eq!(now().managers(), [jd.id()]);

        let changes = pve.changes().len();
        assert!(change_range(&t, &now(), &b, false, &b_fails).is_err());
        assert_eq!(now().ranges().len(), 2);
        assert_eq!(pve.changes().len(), changes + 2); // there and back
        change_range(&t, &now(), &b, false, &|_| Ok(())).unwrap();
        assert_eq!(now().ranges(), [a.id()]);
        assert!(change_range(&t, &now(), &b, true, &b_fails).is_err());
        assert_eq!(now().ranges(), [a.id()]);
    }
}
