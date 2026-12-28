//! The commands, one module per group. Each module adds its own to the tree.

use crate::cli::Command;

mod activity;
mod alerts;
mod ansible;
mod antisandbox;
mod apikey;
mod backup;
mod blueprint;
mod client_config;
mod cluster;
mod config_rules;
mod config_vm;
mod connect;
mod diagnostics;
mod edit;
mod exercise;
mod git;
mod golden;
mod group;
mod guacamole;
mod invite;
mod iso;
mod link;
mod mcp;
mod plan;
mod power;
mod quota;
mod range;
mod range_auto_shutdown;
mod range_expire;
mod range_schedule;
mod signup;
mod snapshots;
mod source;
mod tailnet;
mod template_vars;
mod templates;
mod testing;
mod update;
mod user;
mod version;

pub use version::other_version;
mod vm;
mod wireguard;

/// "Did you mean this?" lists commands in this order. The second half adds to commands of the first.
pub fn register(root: &mut Command) {
    ansible::register(root);
    antisandbox::register(root);
    apikey::register(root);
    blueprint::register(root);
    client_config::register(root);
    diagnostics::register(root);
    group::register(root);
    invite::register(root);
    connect::register(root);
    git::register(root);
    guacamole::register(root);
    golden::register(root);
    exercise::register(root);
    tailnet::register(root);
    mcp::register(root);
    alerts::register(root);
    activity::register(root);
    backup::register(root);
    cluster::register(root);
    power::register(root);
    quota::register(root);
    range::register(root);
    snapshots::register(root);
    source::register(root);
    templates::register(root);
    testing::register(root);
    update::register(root);
    user::register(root);
    signup::register(root);
    version::register(root);
    vm::register(root);

    config_vm::register(root);
    edit::register(root);
    iso::register(root);
    link::register(root);
    plan::register(root);
    range_auto_shutdown::register(root);
    range_schedule::register(root);
    range_expire::register(root);
    tailnet::register_in_range(root);
    wireguard::register(root);
}
