//! Who may use a blueprint, and sharing.

use super::find;
use crate::app::App;
use crate::dto::{
    BulkBlueprintOperationErrorItem, BulkBlueprintOperationResponse,
    BulkShareBlueprintWithGroupsRequest, BulkShareBlueprintWithUsersRequest,
    ListBlueprintAccessGroupsResponseItem, ListBlueprintAccessUsersResponseItem,
};
use crate::http::{Answer, Ctx, fail, json};
use crate::models::{Blueprint, Group, Table, User};
use http::StatusCode;
use lanista_core::DbResult;
use std::collections::{BTreeMap, BTreeSet};

/// Why somebody may use a blueprint; `None` when they may not.
pub fn access_type(
    app: &App,
    user: &User,
    blueprint: &Blueprint,
) -> DbResult<Option<&'static str>> {
    if user.is_admin() {
        return Ok(Some("admin"));
    }
    if blueprint.owner() == user.id() {
        return Ok(Some("owner"));
    }
    let has = |list: Vec<String>| list.iter().any(|id| id == user.id());
    if has(blueprint.shared_users()) {
        return Ok(Some("direct"));
    }
    let groups = Group::related(&app.db, blueprint, "sharedGroups")?;
    let in_one = groups.iter().any(|g| has(g.members()) || has(g.managers()));
    Ok(in_one.then_some("group"))
}

/// The user IDs of users; the ID of the record where there is none.
pub fn user_ids(app: &App, records: &[String]) -> DbResult<Vec<String>> {
    let id = |record: &String| {
        let user = User::by_id(&app.db, record)?;
        let id = user.as_ref().map_or("", |u| u.user_id());
        Ok(if id.is_empty() { record } else { id }.to_owned())
    };
    records.iter().map(id).collect()
}

pub fn group_names(app: &App, records: &[String]) -> DbResult<Vec<String>> {
    let name = |record: &String| {
        let group = Group::by_id(&app.db, record)?;
        let name = group.as_ref().map_or("", |g| g.name());
        Ok(if name.is_empty() { record } else { name }.to_owned())
    };
    records.iter().map(name).collect()
}

pub fn list_blueprint_access_users(ctx: &Ctx) -> Answer {
    let (app, blueprint) = (&ctx.app, find(ctx)?);
    // By the ID of the record: how they have access, and through which groups
    let mut access: BTreeMap<String, (BTreeSet<&str>, BTreeSet<String>)> = BTreeMap::new();
    let mut add = |id: String, how: &'static str, group: &str| {
        let entry = access.entry(id).or_default();
        entry.0.insert(how);
        if !group.is_empty() {
            entry.1.insert(group.to_owned());
        }
    };
    add(blueprint.owner().into(), "owner", "");
    for user in blueprint.shared_users() {
        add(user, "direct", "");
    }
    for group in Group::related(&app.db, &blueprint, "sharedGroups")? {
        for user in group.managers() {
            add(user, "group-manager", group.name());
        }
        for user in group.members() {
            add(user, "group-member", group.name());
        }
    }
    let mut answer = Vec::new();
    for (record, (how, groups)) in access {
        let user = User::by_id(&app.db, &record)?;
        answer.push(ListBlueprintAccessUsersResponseItem {
            name: user.as_ref().map_or("", |u| u.name()).into(),
            user_id: user.map_or(record, |u| u.user_id().into()),
            access: how.into_iter().map(str::to_owned).collect(),
            groups: groups.into_iter().collect(),
        });
    }
    answer.sort_by(|a, b| a.user_id.cmp(&b.user_id));
    json(StatusCode::OK, &answer)
}

pub fn list_blueprint_access_groups(ctx: &Ctx) -> Answer {
    let (app, blueprint) = (&ctx.app, find(ctx)?);
    let sorted = |records: Vec<String>| {
        user_ids(app, &records).map(|mut ids| {
            ids.sort();
            ids
        })
    };
    let mut answer = Vec::new();
    for group in Group::related(&app.db, &blueprint, "sharedGroups")? {
        answer.push(ListBlueprintAccessGroupsResponseItem {
            group_name: group.name().into(),
            managers: sorted(group.managers())?,
            members: sorted(group.members())?,
        });
    }
    answer.sort_by(|a, b| a.group_name.cmp(&b.group_name));
    json(StatusCode::OK, &answer)
}

/// The names in a request, which may also be separated by commas, each one once.
fn names(items: &[String]) -> Vec<&str> {
    let mut names = Vec::new();
    for name in items.iter().flat_map(|i| i.split(',')).map(str::trim) {
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// Adds or removes each name in a list field of the blueprint. `find` returns the ID of the record behind a name, or
/// why it is not possible.
fn change(
    ctx: &Ctx,
    field: &str,
    (kind, share): (&str, bool),
    items: &[String],
    record_of: impl Fn(&str) -> DbResult<Result<String, String>>,
) -> Answer {
    let mut blueprint = find(ctx)?;
    let names = names(items);
    if names.is_empty() {
        let field = if kind == "group" {
            "groupNames"
        } else {
            "userIDs"
        };
        let message = format!("Request body with {field} is required");
        return Err(fail(StatusCode::BAD_REQUEST, message));
    }
    let mut answer = BulkBlueprintOperationResponse::default();
    for name in names {
        let mut one = || -> DbResult<Result<(), String>> {
            let id = match record_of(name)? {
                Ok(id) => id,
                Err(reason) => return Ok(Err(reason)),
            };
            let is_shared = blueprint.get_list(field).contains(&id);
            if is_shared == share {
                let state = if share { "already" } else { "is not" };
                return Ok(Err(format!("Blueprint {state} shared with {kind} {name}")));
            }
            let mut changed = blueprint.clone();
            if share {
                changed.add_to(field, &id);
            } else {
                changed.remove_from(field, &id);
            }
            ctx.app.db.save(&mut changed)?;
            blueprint = changed;
            Ok(Ok(()))
        };
        let reason = match one() {
            Ok(Ok(())) => {
                answer.success.push(name.to_owned());
                continue;
            }
            Ok(Err(reason)) => reason,
            Err(e) if share => format!("Error sharing blueprint with {kind}: {e}"),
            Err(e) => format!("Error removing {kind} share: {e}"),
        };
        answer.errors.push(BulkBlueprintOperationErrorItem {
            item: name.to_owned(),
            reason,
        });
    }
    json(StatusCode::OK, &answer)
}

fn change_groups(ctx: &Ctx, share: bool) -> Answer {
    let me = ctx.user()?;
    find(ctx)?; // without access, nothing else is said
    let request: BulkShareBlueprintWithGroupsRequest = ctx.json().unwrap_or_default();
    let group = |name: &str| {
        Ok(match Group::find(&ctx.app.db, "name", name)? {
            None => Err(format!("Group {name} not found")),
            Some(g) if !me.is_admin() && !g.managers().iter().any(|m| m == me.id()) => {
                Err(format!("You are not a manager of group {name}"))
            }
            Some(g) => Ok(g.id().to_owned()),
        })
    };
    change(
        ctx,
        "sharedGroups",
        ("group", share),
        &request.group_names,
        group,
    )
}

fn change_users(ctx: &Ctx, share: bool) -> Answer {
    let me = ctx.user()?;
    find(ctx)?;
    let request: BulkShareBlueprintWithUsersRequest = ctx.json().unwrap_or_default();
    let condition = "EXISTS (SELECT 1 FROM json_each(managers) WHERE value = ?)";
    let managed = Group::select(&ctx.app.db, condition, &[&me.id()])?;
    let user = |name: &str| {
        let Some(user) = User::find(&ctx.app.db, "userID", name)? else {
            return Ok(Err(format!("User {name} not found")));
        };
        let is_in = |g: &Group| {
            [g.members(), g.managers()]
                .concat()
                .iter()
                .any(|m| m == user.id())
        };
        if !me.is_admin() && !managed.iter().any(is_in) {
            let reason = format!("You are not a manager of a group that contains user {name}");
            return Ok(Err(reason));
        }
        Ok(Ok(user.id().to_owned()))
    };
    change(ctx, "sharedUsers", ("user", share), &request.user_ids, user)
}

pub fn share_blueprint_with_groups(ctx: &Ctx) -> Answer {
    change_groups(ctx, true)
}

pub fn unshare_blueprint_with_groups(ctx: &Ctx) -> Answer {
    change_groups(ctx, false)
}

pub fn share_blueprint_with_users(ctx: &Ctx) -> Answer {
    change_users(ctx, true)
}

pub fn unshare_blueprint_with_users(ctx: &Ctx) -> Answer {
    change_users(ctx, false)
}
