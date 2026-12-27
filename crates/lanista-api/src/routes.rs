//! Every address of the API and the function that answers it.

use crate::http::{Answer, Ctx, Handler, fail};
use crate::{
    activity, alerts, antisandbox, auto_shutdown, backup, blueprints, cluster, connect, console,
    diagnostics, exercises, expiry, git, golden, groups, guacamole, guest, inbound_wireguard, info,
    isos, links, log_history, machine_credentials, plan, power, quotas, ranges, records, remote,
    roles, schedule, signup, snapshots, sources, tailnets, templates, testing_mode, users, vms,
    webui,
};
use http::{Method, StatusCode};
use std::collections::HashMap;

pub const API: &str = "/api/v2";

const GET: Method = Method::GET;
const POST: Method = Method::POST;
const PUT: Method = Method::PUT;
const PATCH: Method = Method::PATCH;
const DELETE: Method = Method::DELETE;

/// The addresses below `/api/v2`. `{name}` is any text without a slash, see `Ctx::param`. When several fit, the one
/// with the text itself wins over the one with a name, from left to right.
pub static ROUTES: &[(Method, &str, Handler)] = &[
    (GET, "/", info::version),
    (GET, "/license", info::get_license),
    (POST, "/range/abort", ranges::abort_ansible),
    (POST, "/templates/abort", templates::abort_packer),
    (POST, "/templates", templates::build_templates),
    (GET, "/range/antisandbox", antisandbox::get_antisandbox),
    (POST, "/range/antisandbox", antisandbox::enable_antisandbox),
    (
        POST,
        "/range/antisandbox/disable",
        antisandbox::disable_antisandbox,
    ),
    (GET, "/golden", golden::list_golden),
    (POST, "/golden", golden::create_golden),
    (POST, "/golden/{name}/apply", golden::apply_golden),
    (DELETE, "/golden/{name}", golden::delete_golden),
    (GET, "/exercises", exercises::list_exercises),
    (GET, "/exercises/{name}", exercises::get_exercise),
    (PUT, "/exercises/{name}", exercises::put_exercise),
    (DELETE, "/exercises/{name}", exercises::delete_exercise),
    (
        POST,
        "/exercises/{name}/ranges",
        exercises::set_exercise_ranges,
    ),
    (POST, "/exercises/{name}/submit", exercises::submit_exercise),
    (
        POST,
        "/exercises/{name}/hint",
        exercises::reveal_exercise_hint,
    ),
    (
        GET,
        "/exercises/{name}/scoreboard",
        exercises::exercise_scoreboard,
    ),
    (
        GET,
        "/exercises/{name}/ctfd",
        exercises::export_exercise_ctfd,
    ),
    (GET, "/tailnets", tailnets::list_tailnets),
    (POST, "/tailnets", tailnets::create_tailnet),
    (PUT, "/tailnets/{name}", tailnets::update_tailnet),
    (DELETE, "/tailnets/{name}", tailnets::delete_tailnet),
    (POST, "/tailnets/{name}/join", tailnets::join_tailnet),
    (
        GET,
        "/tailnets/{name}/devices",
        tailnets::list_tailnet_devices,
    ),
    (
        DELETE,
        "/tailnets/{name}/devices/{id}",
        tailnets::remove_tailnet_device,
    ),
    (PUT, "/range/shutdown", power::shut_down_range),
    (PUT, "/range/restart", power::restart_range),
    (GET, "/range/connect", connect::get_connect_info),
    (GET, "/invites", signup::list_invites),
    (POST, "/invites", signup::create_invite),
    (DELETE, "/invites/{id}", signup::delete_invite),
    (GET, "/signups", signup::list_signups),
    (POST, "/signups/{userID}/approve", signup::approve_signup),
    (POST, "/signups/{userID}/reject", signup::reject_signup),
    (POST, "/signup", signup::sign_up),
    (POST, "/signup/check", signup::check_invite),
    (POST, "/signup/status", signup::signup_status),
    (GET, "/git", git::get_git),
    (POST, "/git/deploy", git::deploy_git),
    (DELETE, "/git/deploy", git::remove_git),
    (GET, "/git/logs", git::get_git_logs),
    (POST, "/git/sync", git::sync_git),
    (POST, "/git/open", git::open_git),
    (GET, "/guacamole", guacamole::get_guacamole),
    (POST, "/guacamole/deploy", guacamole::deploy_guacamole),
    (DELETE, "/guacamole/deploy", guacamole::remove_guacamole),
    (GET, "/guacamole/logs", guacamole::get_guacamole_logs),
    (
        PUT,
        "/guacamole/settings",
        guacamole::put_guacamole_settings,
    ),
    (POST, "/guacamole/sync", guacamole::sync_guacamole),
    (POST, "/guacamole/open", guacamole::open_guacamole),
    (POST, "/range/connect", remote::post_connect_session),
    (GET, "/range/tailscale", guest::get_range_tailscale),
    (POST, "/links/{id}/test", links::probe_range_link),
    (
        GET,
        "/range/wireguard",
        inbound_wireguard::get_inbound_wireguard,
    ),
    (
        POST,
        "/range/wireguard",
        inbound_wireguard::get_inbound_wireguard_config,
    ),
    (POST, "/range/plan", plan::post_range_plan),
    (GET, "/links", links::get_range_links),
    (POST, "/links", links::create_range_link),
    (POST, "/links/apply", links::apply_range_links),
    (POST, "/links/{id}/approve", links::approve_range_link),
    (DELETE, "/links/{id}", links::delete_range_link),
    (GET, "/user/quotas", quotas::get_user_quotas),
    (GET, "/user/quotas/all", quotas::get_all_user_quotas),
    (GET, "/user/quotas/defaults", quotas::get_default_quotas),
    (PUT, "/user/quotas", quotas::set_user_quotas),
    (GET, "/groups/quotas", quotas::get_group_quotas),
    (PUT, "/groups/quotas", quotas::set_group_quotas),
    (
        GET,
        "/range/auto-shutdown",
        auto_shutdown::get_auto_shutdown,
    ),
    (
        PUT,
        "/range/auto-shutdown",
        auto_shutdown::put_auto_shutdown,
    ),
    (GET, "/range/schedule", schedule::get_schedule),
    (PUT, "/range/schedule", schedule::put_schedule),
    (DELETE, "/range/schedule", schedule::delete_schedule),
    (GET, "/range/expiry", expiry::get_expiry),
    (PUT, "/range/expiry", expiry::put_expiry),
    (DELETE, "/range/expiry", expiry::delete_expiry),
    (GET, "/templates/isos", isos::list_isos),
    (PUT, "/templates/isos/{name}", isos::put_iso_chunk),
    (
        POST,
        "/templates/isos/{name}/complete",
        isos::complete_iso_upload,
    ),
    (POST, "/templates/isos/download", isos::download_iso),
    (DELETE, "/templates/isos/{name}", isos::delete_iso),
    (PUT, "/range/poweroff", power::power_off_range),
    (PUT, "/range/poweron", power::power_on_range),
    (POST, "/range/deploy", ranges::deploy_range),
    (POST, "/testing/deny", testing_mode::deny),
    (DELETE, "/range/{rangeID}/vms", ranges::delete_range_vms),
    (
        DELETE,
        "/template/{templateName}",
        templates::delete_template,
    ),
    (GET, "/range/config", ranges::get_config),
    (GET, "/range/config/example", ranges::get_config_example),
    (GET, "/range/etchosts", ranges::get_etc_hosts),
    (GET, "/range/logs", ranges::get_logs),
    (GET, "/templates/logs", templates::get_packer_logs),
    (
        GET,
        "/range/logs/history",
        log_history::get_range_log_history,
    ),
    (
        GET,
        "/range/logs/history/{logID}",
        log_history::get_range_log_history_by_id,
    ),
    (
        GET,
        "/templates/logs/history",
        log_history::get_template_log_history,
    ),
    (
        GET,
        "/templates/logs/history/{logID}",
        log_history::get_template_log_history_by_id,
    ),
    (GET, "/range/rdpconfigs", ranges::get_rdp),
    (
        GET,
        "/range/machine-credentials",
        machine_credentials::get_machine_credentials,
    ),
    (GET, "/range/sshconfig", ranges::get_ssh_config),
    (PUT, "/ansible/role/fromtar", roles::install_role_from_tar),
    (POST, "/ansible/role", roles::action_role_from_internet),
    (
        POST,
        "/ansible/collection",
        roles::action_collection_from_internet,
    ),
    (GET, "/range", ranges::list_range),
    (PUT, "/range/config", ranges::put_config),
    (POST, "/testing/allow", testing_mode::allow),
    (PUT, "/testing/start", testing_mode::start_testing),
    (PUT, "/testing/stop", testing_mode::stop_testing),
    (
        GET,
        "/range/ansibleinventory",
        ranges::get_ansible_inventory_for_range,
    ),
    (GET, "/ansible", roles::get_roles_and_collections),
    (POST, "/ansible/role/vars", roles::get_role_vars),
    (GET, "/range/tags", ranges::get_ansible_tags_for_deployment),
    (GET, "/user/apikey", users::get_api_key),
    (GET, "/user/credentials", users::get_credentials),
    (GET, "/templates", templates::get_templates),
    (GET, "/templates/status", templates::get_template_status),
    (GET, "/user/wireguard", users::get_wireguard_config),
    (GET, "/user/default-range", users::get_default_range_id),
    (POST, "/user/default-range", users::set_default_range_id),
    (GET, "/user/all", users::list_all_users),
    (GET, "/range/all", ranges::list_all_ranges),
    (GET, "/user", users::list_user),
    (POST, "/user/credentials", users::post_credentials),
    (PUT, "/templates", templates::put_template_tar),
    (GET, "/snapshots/list", snapshots::get_snapshots),
    (POST, "/snapshots/rollback", snapshots::rollback_snapshot),
    (POST, "/snapshots/create", snapshots::create_snapshot),
    (POST, "/snapshots/remove", snapshots::remove_snapshot),
    (POST, "/testing/update", testing_mode::update_vms),
    (POST, "/groups", groups::create_group),
    (DELETE, "/groups/{groupName}", groups::delete_group),
    (GET, "/groups", groups::list_groups),
    (GET, "/user/memberships", groups::get_user_memberships),
    (
        POST,
        "/groups/{groupName}/users",
        groups::add_users_to_group,
    ),
    (
        DELETE,
        "/groups/{groupName}/users",
        groups::remove_users_from_group,
    ),
    (
        POST,
        "/groups/{groupName}/ranges",
        groups::add_ranges_to_group,
    ),
    (
        DELETE,
        "/groups/{groupName}/ranges",
        groups::remove_ranges_from_group,
    ),
    (GET, "/groups/{groupName}/users", groups::list_group_members),
    (GET, "/groups/{groupName}/ranges", groups::list_group_ranges),
    (
        POST,
        "/ranges/assign/{userID}/{rangeID}",
        ranges::assign_range_to_user,
    ),
    (
        DELETE,
        "/ranges/revoke/{userID}/{rangeID}",
        ranges::revoke_range_from_user,
    ),
    (GET, "/ranges/{rangeID}/users", ranges::list_range_users),
    (
        GET,
        "/ranges/accessible",
        ranges::list_user_accessible_ranges,
    ),
    (GET, "/blueprints", blueprints::list_blueprints),
    (
        GET,
        "/blueprints/{blueprintID}",
        blueprints::get_blueprint_detail,
    ),
    (POST, "/blueprints", blueprints::create_blueprint),
    (
        POST,
        "/blueprints/from-range",
        blueprints::create_blueprint_from_range,
    ),
    (
        POST,
        "/blueprints/{blueprintID}/apply",
        blueprints::apply_blueprint_to_range,
    ),
    (
        POST,
        "/blueprints/{blueprintID}/copy",
        blueprints::copy_blueprint,
    ),
    (
        GET,
        "/blueprints/{blueprintID}/export",
        blueprints::export_blueprint,
    ),
    (POST, "/blueprints/import", blueprints::import_blueprint),
    (
        DELETE,
        "/blueprints/{blueprintID}",
        blueprints::delete_blueprint,
    ),
    (
        GET,
        "/blueprints/{blueprintID}/config",
        blueprints::get_blueprint_config,
    ),
    (
        PUT,
        "/blueprints/{blueprintID}/config",
        blueprints::update_blueprint_config,
    ),
    (
        GET,
        "/blueprints/{blueprintID}/access/users",
        blueprints::list_blueprint_access_users,
    ),
    (
        GET,
        "/blueprints/{blueprintID}/access/groups",
        blueprints::list_blueprint_access_groups,
    ),
    (
        POST,
        "/blueprints/{blueprintID}/share/groups",
        blueprints::share_blueprint_with_groups,
    ),
    (
        DELETE,
        "/blueprints/{blueprintID}/share/groups",
        blueprints::unshare_blueprint_with_groups,
    ),
    (
        POST,
        "/blueprints/{blueprintID}/share/users",
        blueprints::share_blueprint_with_users,
    ),
    (
        DELETE,
        "/blueprints/{blueprintID}/share/users",
        blueprints::unshare_blueprint_with_users,
    ),
    (
        POST,
        "/blueprints/{blueprintID}/install",
        blueprints::install_blueprint_deps,
    ),
    (POST, "/sources", sources::create_source),
    (GET, "/sources", sources::list_sources),
    (GET, "/sources/{sourceID}", sources::get_source),
    (PATCH, "/sources/{sourceID}", sources::update_source),
    (DELETE, "/sources/{sourceID}", sources::delete_source),
    (POST, "/sources/{sourceID}/sync", sources::sync_source),
    (
        GET,
        "/sources/{sourceID}/catalog",
        sources::get_source_catalog,
    ),
    (POST, "/sources/{sourceID}/install", sources::install_source),
    (
        GET,
        "/sources/{sourceID}/blueprints",
        sources::list_source_blueprints,
    ),
    (
        GET,
        "/sources/{sourceID}/templates",
        sources::list_source_templates,
    ),
    (GET, "/sources/{sourceID}/roles", sources::list_source_roles),
    (
        GET,
        "/sources/{sourceID}/collections",
        sources::list_source_collections,
    ),
    (GET, "/alerts", alerts::get_alerts),
    (POST, "/alerts/addresses", alerts::add_address),
    (DELETE, "/alerts/addresses/{id}", alerts::remove_address),
    (POST, "/alerts/test", alerts::send_test),
    (GET, "/activity", activity::get_activity),
    (GET, "/backups", backup::get_backups),
    (POST, "/backups", backup::create_backup),
    (GET, "/cluster", cluster::get_cluster),
    (GET, "/cluster/check", cluster::check_cluster),
    (POST, "/cluster/setup", cluster::set_up_cluster),
    (GET, "/diagnostics", diagnostics::get_diagnostics),
    (
        GET,
        "/vm/console/ticket",
        console::get_console_websocket_ticket,
    ),
    (
        GET,
        "/vm/console/view",
        console::vm_console_websocket_handler,
    ),
    (DELETE, "/vm/{vmID}", vms::destroy_vm),
    (
        GET,
        "/ansible/subscription-roles",
        roles::get_subscription_roles,
    ),
    (
        POST,
        "/ansible/subscription-roles",
        roles::install_subscription_roles,
    ),
    (PATCH, "/ansible/role/scope", roles::move_role_scope),
    // These take `provisioning::lock()`
    (POST, "/user", users::add_user),
    (DELETE, "/user/{userID}", users::delete_user),
    (PUT, "/user/{userID}/admin", users::set_admin),
    (POST, "/user/provision-oauth2", users::provision_oauth2_user),
    (POST, "/ranges/create", ranges::create_range),
    (DELETE, "/range", ranges::delete_range),
    (GET, "/whoami", info::whoami),
    (GET, "/openapi", info::openapi),
];

/// The handler for a request. Fills the parameters of the request.
pub fn find(ctx: &mut Ctx) -> Handler {
    let path = ctx.path.clone();
    let Some(below) = path
        .strip_prefix(API)
        .filter(|p| p.is_empty() || p.starts_with('/'))
    else {
        // Not ours alone: the records and files of the web UI, the web UI itself, Guacamole
        return match path.split('/').nth(1).unwrap_or("") {
            "api" => records::handle,
            "guacamole" => guacamole::serve,
            _ => webui::serve,
        };
    };
    match choose(&ctx.method, below) {
        Some((handler, route, params)) => {
            ctx.route = route;
            ctx.params = params;
            handler
        }
        None => not_found,
    }
}

fn not_found(ctx: &Ctx) -> Answer {
    Err(match ctx.method {
        Method::GET | Method::HEAD => fail(StatusCode::NOT_FOUND, "not found"),
        _ => records::not_found(),
    })
}

type Found = (Handler, &'static str, HashMap<String, String>);

fn choose(method: &Method, path: &str) -> Option<Found> {
    let parts: Vec<&str> = path.split('/').collect();
    let is_name = |p: &str| p.starts_with('{');
    let fits = |pattern: &str| {
        pattern.split('/').count() == parts.len()
            && pattern.split('/').zip(&parts).all(|(p, part)| {
                if is_name(p) {
                    !part.is_empty()
                } else {
                    p == *part
                }
            })
    };
    // HEAD is answered like GET; the server leaves the body out
    let method = if method == Method::HEAD { &GET } else { method };
    let best = ROUTES
        .iter()
        .filter(|(m, pattern, _)| {
            m == method && (fits(pattern) || (path.is_empty() && *pattern == "/"))
        })
        .min_by_key(|(_, pattern, _)| pattern.split('/').map(is_name).collect::<Vec<_>>())?;
    let decode = |p: &str| {
        percent_encoding::percent_decode_str(p)
            .decode_utf8_lossy()
            .into_owned()
    };
    let names = best.1.split('/').zip(&parts).filter(|(p, _)| is_name(p));
    let params = names
        .map(|(p, part)| (p.trim_matches(['{', '}']).to_owned(), decode(part)))
        .collect();
    Some((best.2, best.1, params))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_text_wins() {
        let same = |a: Handler, b: Handler| std::ptr::fn_addr_eq(a, b);
        let (handler, _, params) = choose(&POST, "/links/apply").unwrap();
        assert!(same(handler, links::apply_range_links) && params.is_empty());
        let (handler, route, params) = choose(&GET, "/blueprints/a%2Fb/config").unwrap();
        assert!(same(handler, blueprints::get_blueprint_config));
        assert_eq!(params["blueprintID"], "a/b");
        assert_eq!(route, "/blueprints/{blueprintID}/config");
        assert!(choose(&GET, "/blueprints//config").is_none());
        assert!(choose(&GET, "").is_some());
        assert!(choose(&GET, "/none").is_none());
    }

    #[test]
    fn no_address_twice() {
        for (i, a) in ROUTES.iter().enumerate() {
            assert!(
                !ROUTES[..i].iter().any(|b| a.0 == b.0 && a.1 == b.1),
                "{} {}",
                a.0,
                a.1
            );
        }
    }

    /// The website and AI assistants (`lanista mcp`) know the API from its description.
    #[test]
    fn every_call_is_described() {
        let text = include_str!("../../../docs/static/api/lanista.openapi.yaml");
        let all: serde_json::Value = serde_yaml::from_str(text).unwrap();
        let mut described = std::collections::BTreeMap::new();
        for (path, calls) in all["paths"].as_object().unwrap() {
            for (method, call) in calls.as_object().unwrap() {
                let id = call["operationId"].as_str().unwrap_or_default().to_owned();
                assert!(!id.is_empty(), "{method} {path} has no operationId");
                let other = described.insert(id, format!("{} {path}", method.to_uppercase()));
                assert_eq!(other, None, "two calls with the same operationId");
            }
        }
        let mut described: Vec<String> = described.into_values().collect();
        let mut routes: Vec<String> = ROUTES
            .iter()
            .map(|r| format!("{} {}", r.0, if r.1.is_empty() { "/" } else { r.1 }))
            .collect();
        described.sort();
        routes.sort();
        assert_eq!(routes, described);
    }
}
