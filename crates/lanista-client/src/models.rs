//! Answers of the API that several commands read.

use serde::Deserialize;

use crate::utils::Time;

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct ResultMessage {
    pub result: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Vm {
    #[serde(rename = "proxmoxID")]
    pub proxmox_id: i64,
    pub name: String,
    #[serde(rename = "poweredOn")]
    pub powered_on: bool,
    /// In a cluster
    pub node: String,
    /// The node is off
    pub offline: bool,
    pub ip: String,
    #[serde(rename = "osVersion")]
    pub os_version: String,
    #[serde(rename = "licenseStatus")]
    pub license_status: String,
    #[serde(rename = "lastUpdate")]
    pub last_update: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Range {
    #[serde(rename = "rangeID")]
    pub range_id: String,
    #[serde(rename = "rangeNumber")]
    pub range_number: i64,
    pub name: String,
    pub description: String,
    pub purpose: String,
    #[serde(rename = "lastDeployment")]
    pub last_deployment: Time,
    #[serde(rename = "numberOfVMs")]
    pub number_of_vms: i64,
    #[serde(rename = "testingEnabled")]
    pub testing_enabled: bool,
    #[serde(rename = "allowedIPs")]
    pub allowed_ips: Vec<String>,
    #[serde(rename = "allowedDomains")]
    pub allowed_domains: Vec<String>,
    #[serde(rename = "VMs")]
    pub vms: Vec<Vm>,
    #[serde(rename = "rangeState")]
    pub range_state: String,
    pub schedule: Option<Schedule>,
    pub expiry: Option<Expiry>,
}

/// When Lanista turns the VMs of a range on and off by itself.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Schedule {
    pub start: String,
    pub stop: String,
    pub days: Vec<String>,
    pub next_start: String,
    pub next_stop: String,
    pub time_zone: String,
    pub message: String,
}

/// When Lanista deletes the VMs of a range by itself.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Expiry {
    pub expires_at: String,
    pub soon: bool,
    pub error: String,
    pub message: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct LogEntry {
    pub id: String,
    pub template: String,
    pub status: String,
    pub start: Time,
    pub end: Time,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct LogDetail {
    pub id: String,
    pub status: String,
    pub start: Time,
    pub end: Time,
    pub result: String,
}
