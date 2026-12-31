//! The bodies of requests and answers. The names are those of the Go version, and of the web UI and the tools.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::collections::BTreeMap;

/// Is a value left out of the JSON when a field may be missing? As the Go version, which writes its answers with
/// json/v2: `0` and `false` stay, only what is empty in JSON (`""`, `[]`, `{}`, `null`) is left out.
trait Empty {
    fn is_empty_value(&self) -> bool;
}

fn empty<T: Empty>(value: &T) -> bool {
    value.is_empty_value()
}

macro_rules! empty_when {
    ($($type:ty: $test:expr;)*) => { $(impl Empty for $type { fn is_empty_value(&self) -> bool { let test: fn(&Self) -> bool = $test; test(self) } })* };
}

empty_when! {
    String: |s| s.is_empty();
    bool: |_| false;
    i64: |_| false;
    f64: |_| false;
    Value: |v| v.is_null();
}

impl<T> Empty for Vec<T> {
    fn is_empty_value(&self) -> bool {
        self.is_empty()
    }
}

impl<T> Empty for Option<T> {
    fn is_empty_value(&self) -> bool {
        self.is_none()
    }
}

impl<K, V> Empty for BTreeMap<K, V> {
    fn is_empty_value(&self) -> bool {
        self.is_empty()
    }
}

/// A time that may be missing. It is `0001-01-01T00:00:00Z` in JSON then, as Go writes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Time(pub Option<DateTime<Utc>>);

impl From<Option<DateTime<Utc>>> for Time {
    fn from(time: Option<DateTime<Utc>>) -> Self {
        Self(time)
    }
}

impl From<DateTime<Utc>> for Time {
    fn from(time: DateTime<Utc>) -> Self {
        Self(Some(time))
    }
}

impl Serialize for Time {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let Some(time) = self.0 else {
            return s.serialize_str("0001-01-01T00:00:00Z");
        };
        let text = time.format("%Y-%m-%dT%H:%M:%S%.9f").to_string();
        s.serialize_str(&format!(
            "{}Z",
            text.trim_end_matches('0').trim_end_matches('.')
        ))
    }
}

impl<'de> Deserialize<'de> for Time {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        if text.is_empty() || text.starts_with("0001-01-01") {
            return Ok(Self(None));
        }
        DateTime::parse_from_rfc3339(&text)
            .map(|t| Self(Some(t.to_utc())))
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddTemplateFromTarRequest {
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
    #[serde(skip_serializing_if = "empty")]
    pub file: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddUserRequest {
    #[serde(rename = "userID")]
    pub user_id: String,
    #[serde(rename = "isAdmin")]
    pub is_admin: bool,
    pub password: String,
    pub email: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AllowRequest {
    #[serde(skip_serializing_if = "empty")]
    pub ips: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub domains: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AntiSandboxEnableRequest {
    #[serde(rename = "vmIDs", skip_serializing_if = "empty")]
    pub vm_ids: String,
    #[serde(rename = "registeredOrganization", skip_serializing_if = "empty")]
    pub registered_organization: String,
    #[serde(skip_serializing_if = "empty")]
    pub vendor: String,
    #[serde(rename = "dropFiles", skip_serializing_if = "empty")]
    pub drop_files: bool,
    #[serde(rename = "processorName", skip_serializing_if = "empty")]
    pub processor_name: String,
    #[serde(rename = "processorVendor", skip_serializing_if = "empty")]
    pub processor_vendor: String,
    #[serde(rename = "processorIdentifier", skip_serializing_if = "empty")]
    pub processor_identifier: String,
    #[serde(rename = "systemBiosVersion", skip_serializing_if = "empty")]
    pub system_bios_version: String,
    #[serde(rename = "registeredOwner", skip_serializing_if = "empty")]
    pub registered_owner: String,
    #[serde(rename = "processorSpeed", skip_serializing_if = "empty")]
    pub processor_speed: String,
    #[serde(skip_serializing_if = "empty")]
    pub persist: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildTemplatesRequest {
    #[serde(skip_serializing_if = "empty")]
    pub templates: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub parallel: i64,
    /// per-build packer variables, passed to every built template that declares them
    #[serde(skip_serializing_if = "empty")]
    pub vars: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreateGroupRequest {
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreateRangeRequest {
    #[serde(rename = "rangeID", skip_serializing_if = "empty")]
    pub range_id: String,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(skip_serializing_if = "empty")]
    pub purpose: String,
    #[serde(rename = "userID", skip_serializing_if = "empty")]
    pub user_id: Vec<String>,
    #[serde(rename = "rangeNumber", skip_serializing_if = "empty")]
    pub range_number: i64,
    pub name: String,
    #[serde(rename = "blueprintID", skip_serializing_if = "empty")]
    pub blueprint_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DenyRequest {
    #[serde(skip_serializing_if = "empty")]
    pub domains: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub ips: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeployRangeRequest {
    #[serde(skip_serializing_if = "empty")]
    pub tags: String,
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
    #[serde(skip_serializing_if = "empty")]
    pub only_roles: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub limit: String,
    /// The VMs to leave alone.
    #[serde(skip_serializing_if = "empty")]
    pub exclude: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallCollectionRequest {
    /// Collection is a galaxy FQCN (namespace.name) or a git source URL —
    /// the server infers git from the string's shape (no separate flag).
    #[serde(skip_serializing_if = "empty")]
    pub collection: String,
    /// Version is a galaxy version pin or, for a git source, any commit-ish
    /// (branch / tag / commit).
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
    /// Action is "install" (default when empty) or "remove". ansible-galaxy has
    /// no `collection remove`, so a remove deletes the on-disk collection dir.
    #[serde(skip_serializing_if = "empty")]
    pub action: String,
    /// Global selects the shared global-collections path; otherwise the caller's
    /// per-user collections path. On remove it points the directory deletion at
    /// the right scope; on install it passes --collections-path so the bytes
    /// land in the global base instead of the per-user ANSIBLE_HOME default.
    #[serde(skip_serializing_if = "empty")]
    pub global: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallRoleRequest {
    #[serde(skip_serializing_if = "empty")]
    pub role: String,
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
    #[serde(skip_serializing_if = "empty")]
    pub action: String,
    #[serde(skip_serializing_if = "empty")]
    pub global: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallRoleTarRequest {
    #[serde(skip_serializing_if = "empty")]
    pub file: String,
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KmsLicenseRequest {
    #[serde(rename = "productKey", skip_serializing_if = "empty")]
    pub product_key: String,
    #[serde(skip_serializing_if = "empty")]
    pub vmids: Vec<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PasswordResetRequest {
    #[serde(rename = "userID", skip_serializing_if = "empty")]
    pub user_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProvisionOAuth2UserRequest {
    pub name: String,
    pub email: String,
    #[serde(rename = "userID")]
    pub user_id: String,
    pub password: String,
    #[serde(rename = "proxmoxUsername")]
    pub proxmox_username: String,
    #[serde(rename = "isAdmin")]
    pub is_admin: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostCredentialsRequest {
    #[serde(rename = "proxmoxPassword", skip_serializing_if = "empty")]
    pub proxmox_password: String,
    #[serde(rename = "userID", skip_serializing_if = "empty")]
    pub user_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostDefaultRangeIDRequest {
    #[serde(rename = "defaultRangeID")]
    pub default_range_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerOffRangeRequest {
    #[serde(skip_serializing_if = "empty")]
    pub machines: Vec<String>,
    /// only for restart. Like the reset button: does not wait for the VM to shut down.
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerOnRangeRequest {
    #[serde(skip_serializing_if = "empty")]
    pub machines: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PutConfigRequest {
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
    #[serde(skip_serializing_if = "empty")]
    pub file: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotsRemoveRequest {
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub vmids: Vec<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotsRollbackRequest {
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub vmids: Vec<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotsTakeRequest {
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(skip_serializing_if = "empty")]
    pub vmids: Vec<i64>,
    #[serde(rename = "includeRAM", skip_serializing_if = "empty")]
    pub include_ram: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StopTestingRequest {
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateRequest {
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallSubscriptionRolesRequest {
    pub roles: Vec<String>,
    pub global: bool,
    pub force: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetRoleVarsRequest {
    pub roles: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MoveRoleScopeRequest {
    pub roles: Vec<String>,
    pub global: bool,
    /// If true, keep source; if false, remove source (move)
    #[serde(skip_serializing_if = "empty")]
    pub copy: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkAddUsersToGroupRequest {
    #[serde(rename = "userIDs")]
    pub user_ids: Vec<String>,
    /// Optional: userIDs that should be managers
    #[serde(skip_serializing_if = "empty")]
    pub managers: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkRemoveUsersFromGroupRequest {
    #[serde(rename = "userIDs")]
    pub user_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkAddRangesToGroupRequest {
    #[serde(rename = "rangeIDs")]
    pub range_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkRemoveRangesFromGroupRequest {
    #[serde(rename = "rangeIDs")]
    pub range_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreateBlueprintFromRangeRequest {
    #[serde(rename = "blueprintID", skip_serializing_if = "empty")]
    pub blueprint_id: String,
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(rename = "rangeID", skip_serializing_if = "empty")]
    pub range_id: String,
}

/// CreateBlueprintRequest is the body for POST /blueprints — creating a
/// blueprint from scratch (empty or seeded range-config). For other create
/// modes use POST /blueprints/from-range, /blueprints/{id}/copy, or
/// /blueprints/import.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreateBlueprintRequest {
    #[serde(rename = "blueprintID")]
    pub blueprint_id: String,
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
    #[serde(skip_serializing_if = "empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub min_lanista_version: String,
    /// Config is optional YAML for range-config.yml. Empty means `lanista: []`.
    #[serde(skip_serializing_if = "empty")]
    pub config: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopyBlueprintRequest {
    #[serde(rename = "blueprintID", skip_serializing_if = "empty")]
    pub blueprint_id: String,
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApplyBlueprintRequest {
    #[serde(rename = "rangeID", skip_serializing_if = "empty")]
    pub range_id: String,
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateBlueprintConfigRequest {
    pub config: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkShareBlueprintWithGroupsRequest {
    #[serde(rename = "groupNames")]
    pub group_names: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkUnshareBlueprintWithGroupsRequest {
    #[serde(rename = "groupNames")]
    pub group_names: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkShareBlueprintWithUsersRequest {
    #[serde(rename = "userIDs")]
    pub user_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkUnshareBlueprintWithUsersRequest {
    #[serde(rename = "userIDs")]
    pub user_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetUserQuotaRequest {
    #[serde(rename = "userIDs")]
    pub user_ids: Vec<String>,
    #[serde(rename = "quotaRAM")]
    pub quota_ram: Option<i64>,
    #[serde(rename = "quotaCPU")]
    pub quota_cpu: Option<i64>,
    #[serde(rename = "quotaVMs")]
    pub quota_vms: Option<i64>,
    #[serde(rename = "quotaRanges")]
    pub quota_ranges: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetGroupQuotaRequest {
    #[serde(rename = "groupNames")]
    pub group_names: Vec<String>,
    #[serde(rename = "defaultQuotaRAM")]
    pub default_quota_ram: Option<i64>,
    #[serde(rename = "defaultQuotaCPU")]
    pub default_quota_cpu: Option<i64>,
    #[serde(rename = "defaultQuotaVMs")]
    pub default_quota_vms: Option<i64>,
    #[serde(rename = "defaultQuotaRanges")]
    pub default_quota_ranges: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoShutdownRequest {
    #[serde(rename = "autoShutdownTimeout")]
    pub auto_shutdown_timeout: String,
}

/// Also how the database keeps it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduleRequest {
    /// `08:00`; empty: only the stop.
    pub start: String,
    pub stop: String,
    /// `mon` or `mon-fri`; none: every day.
    pub days: Vec<String>,
}

/// One of the two.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExpiryRequest {
    /// `2027-01-08 18:00` in the time zone of the server, or RFC 3339.
    pub at: String,
    /// `5d` or `12h`, from now.
    pub r#in: String,
}

/// CreateSourceRequest is the body for POST /sources. Register-only: the
/// source row is created, the repo is fetched and walked, and a catalog is
/// returned. Callers drive the install via POST /sources/{id}/install.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreateSourceRequest {
    #[serde(skip_serializing_if = "empty")]
    pub id: String,
    pub r#type: String,
    #[serde(skip_serializing_if = "empty")]
    pub url: String,
    #[serde(skip_serializing_if = "empty")]
    pub r#ref: String,
    #[serde(skip_serializing_if = "empty")]
    pub global: bool,
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
}

/// InstallRequest is the body for POST /sources/{sourceID}/install.
///
/// Install is additive and stateless: the selection is applied as-is and
/// nothing is persisted or uninstalled. Absent (or JSON null) selection means
/// "install everything the source ships"; a present selection installs
/// exactly the named items (validated against the walk).
///
/// The pointer here is what lets us tell "absent" apart from "present and
/// empty" — Go's json package gives us nil for the former and a non-nil
/// pointer to a zero-value struct for the latter.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallRequest {
    #[serde(skip_serializing_if = "empty")]
    pub selection: Option<InstallSelectionDTO>,
    #[serde(skip_serializing_if = "empty")]
    pub global: bool,
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
    /// NoDeps skips installing the selected blueprints' galaxy role/collection
    /// dependencies — no reaching out to ansible-galaxy; only what's already on
    /// disk is used. Default false: deps install, since a blueprint needs them
    /// to deploy.
    #[serde(rename = "noDeps", skip_serializing_if = "empty")]
    pub no_deps: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallSelectionDTO {
    #[serde(skip_serializing_if = "empty")]
    pub blueprints: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub templates: Vec<String>,
    #[serde(rename = "localRoles", skip_serializing_if = "empty")]
    pub local_roles: Vec<String>,
    #[serde(rename = "localCollections", skip_serializing_if = "empty")]
    pub local_collections: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSourceRequest {
    pub r#ref: String,
    #[serde(skip_serializing_if = "empty")]
    pub url: String,
    #[serde(skip_serializing_if = "empty")]
    pub global: bool,
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncSourceRequest {
    #[serde(skip_serializing_if = "empty")]
    pub global: bool,
    #[serde(skip_serializing_if = "empty")]
    pub force: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallBlueprintDepsRequest {
    #[serde(skip_serializing_if = "empty")]
    pub global: bool,
    #[serde(rename = "forceRoles", skip_serializing_if = "empty")]
    pub force_roles: bool,
}

/// ISO management
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompleteISOUploadRequest {
    #[serde(skip_serializing_if = "empty")]
    pub sha256: String,
    /// instead of sha256: browsers cannot hash files of several GB
    #[serde(skip_serializing_if = "empty")]
    pub size: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadISORequest {
    pub url: String,
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub checksum: String,
    #[serde(skip_serializing_if = "empty")]
    pub checksum_algorithm: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AbortTemplatesResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddTemplateFromTarResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddUserResponse {
    #[serde(rename = "dateCreated")]
    pub date_created: Time,
    #[serde(rename = "dateLastActive")]
    pub date_last_active: Time,
    #[serde(rename = "isAdmin")]
    pub is_admin: bool,
    #[serde(rename = "proxmoxUsername", skip_serializing_if = "empty")]
    pub proxmox_username: String,
    pub name: String,
    #[serde(rename = "userID")]
    pub user_id: String,
    #[serde(rename = "apiKey", skip_serializing_if = "empty")]
    pub api_key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AllowResponse {
    #[serde(skip_serializing_if = "empty")]
    pub allowed: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub errors: Vec<AllowResponseErrorsItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AllowResponseErrorsItem {
    #[serde(skip_serializing_if = "empty")]
    pub item: String,
    #[serde(skip_serializing_if = "empty")]
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AntiSandboxEnableResponse {
    #[serde(skip_serializing_if = "empty")]
    pub success: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub errors: Vec<AntiSandboxEnableResponseErrorsItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AntiSandboxEnableResponseErrorsItem {
    #[serde(skip_serializing_if = "empty")]
    pub item: String,
    #[serde(skip_serializing_if = "empty")]
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AntiSandboxInstallCustomResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AntiSandboxInstallStandardResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildTemplatesResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreateGroupResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreateRangeResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: Option<CreateRangeResponseResult>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreateRangeResponseResult {
    #[serde(rename = "rangeNumber")]
    pub range_number: i64,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(skip_serializing_if = "empty")]
    pub purpose: String,
    #[serde(rename = "lastDeployment")]
    pub last_deployment: Time,
    #[serde(rename = "testingEnabled")]
    pub testing_enabled: bool,
    #[serde(rename = "VMs")]
    pub vms: Vec<CreateRangeResponseResultVMsItem>,
    #[serde(rename = "userID", skip_serializing_if = "empty")]
    pub user_id: String,
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(rename = "numberOfVMs")]
    pub number_of_vms: i64,
    #[serde(rename = "allowedIPs", skip_serializing_if = "empty")]
    pub allowed_ips: Vec<String>,
    #[serde(rename = "allowedDomains", skip_serializing_if = "empty")]
    pub allowed_domains: Vec<String>,
    #[serde(rename = "rangeState", skip_serializing_if = "empty")]
    pub range_state: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreateRangeResponseResultVMsItem {
    #[serde(rename = "ID")]
    pub id: i64,
    #[serde(rename = "proxmoxID")]
    pub proxmox_id: i64,
    #[serde(rename = "rangeNumber")]
    pub range_number: i64,
    pub name: String,
    #[serde(rename = "poweredOn")]
    pub powered_on: bool,
    #[serde(skip_serializing_if = "empty")]
    pub ip: String,
    #[serde(rename = "isRouter", skip_serializing_if = "empty")]
    pub is_router: bool,
    pub cpu: i64,
    pub ram: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeleteRangeResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeleteRangeVMsResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeleteTemplateResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DenyResponse {
    #[serde(skip_serializing_if = "empty")]
    pub denied: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub errors: Vec<DenyResponseErrorsItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DenyResponseErrorsItem {
    #[serde(skip_serializing_if = "empty")]
    pub item: String,
    #[serde(skip_serializing_if = "empty")]
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetAPIKeyResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: Option<GetAPIKeyResponseResult>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetAPIKeyResponseResult {
    #[serde(rename = "apiKey", skip_serializing_if = "empty")]
    pub api_key: String,
    #[serde(rename = "userID", skip_serializing_if = "empty")]
    pub user_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetAnsibleInventoryResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetConfigExampleResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetConfigResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetCredentialsResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: Option<GetCredentialsResponseResult>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetCredentialsResponseResult {
    #[serde(rename = "proxmoxUsername", skip_serializing_if = "empty")]
    pub proxmox_username: String,
    #[serde(rename = "proxmoxRealm", skip_serializing_if = "empty")]
    pub proxmox_realm: String,
    #[serde(rename = "proxmoxPassword", skip_serializing_if = "empty")]
    pub proxmox_password: String,
    #[serde(rename = "lanistaEmail", skip_serializing_if = "empty")]
    pub lanista_email: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetOrPostDefaultRangeIDResponse {
    #[serde(rename = "defaultRangeID")]
    pub default_range_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetEtcHostsResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetLicenseResponse {
    #[serde(skip_serializing_if = "empty")]
    pub licensed_to: String,
    pub expires_at: Time,
    #[serde(skip_serializing_if = "empty")]
    pub active: bool,
    #[serde(skip_serializing_if = "empty")]
    pub message: String,
    #[serde(skip_serializing_if = "empty")]
    pub entitlements: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetLogsResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
    #[serde(skip_serializing_if = "empty")]
    pub cursor: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetPackerLogsResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
    #[serde(skip_serializing_if = "empty")]
    pub cursor: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetRolesAndCollectionsResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: Vec<GetRolesAndCollectionsResponseItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetRolesAndCollectionsResponseItem {
    #[serde(skip_serializing_if = "empty")]
    pub global: bool,
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
    #[serde(skip_serializing_if = "empty")]
    pub r#type: String,
    /// Lanista needs it, so it cannot be removed
    #[serde(skip_serializing_if = "empty")]
    pub core: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetSSHConfigResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetSnapshotsResponse {
    #[serde(skip_serializing_if = "empty")]
    pub snapshots: Vec<GetSnapshotsResponseSnapshotsItem>,
    #[serde(skip_serializing_if = "empty")]
    pub errors: Vec<GetSnapshotsResponseErrorsItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetSnapshotsResponseErrorsItem {
    #[serde(skip_serializing_if = "empty")]
    pub vmid: i64,
    #[serde(skip_serializing_if = "empty")]
    pub vmname: String,
    #[serde(skip_serializing_if = "empty")]
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetSnapshotsResponseSnapshotsItem {
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(rename = "includesRAM", skip_serializing_if = "empty")]
    pub includes_ram: bool,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(skip_serializing_if = "empty")]
    pub snaptime: i64,
    #[serde(skip_serializing_if = "empty")]
    pub parent: String,
    #[serde(skip_serializing_if = "empty")]
    pub vmid: i64,
    #[serde(skip_serializing_if = "empty")]
    pub vmname: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetTemplatesResponse {
    #[serde(rename = "-")]
    pub value: Vec<GetTemplatesResponseItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetTemplatesResponseItem {
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub built: bool,
    #[serde(skip_serializing_if = "empty")]
    pub status: String,
    #[serde(skip_serializing_if = "empty")]
    pub os: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetTemplatesStatusResponse {
    #[serde(rename = "-")]
    pub value: Vec<GetTemplatesStatusResponseItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetTemplatesStatusResponseItem {
    #[serde(skip_serializing_if = "empty")]
    pub user: String,
    #[serde(skip_serializing_if = "empty")]
    pub template: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetWireguardConfigResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: Option<GetWireguardConfigResponseResult>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetWireguardConfigResponseResult {
    #[serde(rename = "wireGuardConfig", skip_serializing_if = "empty")]
    pub wireguard_config: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IndexResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallCollectionResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallRoleResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallRoleTarResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KmsInstallResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KmsLicenseResponse {
    #[serde(skip_serializing_if = "empty")]
    pub success: Vec<i64>,
    #[serde(skip_serializing_if = "empty")]
    pub errors: Vec<KmsLicenseResponseErrorsItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KmsLicenseResponseErrorsItem {
    #[serde(skip_serializing_if = "empty")]
    pub item: String,
    #[serde(skip_serializing_if = "empty")]
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListAllRangeResponseItem {
    #[serde(rename = "VMs")]
    pub vms: Vec<ListAllRangeResponseItemVMsItem>,
    #[serde(rename = "rangeID", skip_serializing_if = "empty")]
    pub range_id: String,
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(rename = "numberOfVMs")]
    pub number_of_vms: i64,
    #[serde(rename = "allowedIPs", skip_serializing_if = "empty")]
    pub allowed_ips: Vec<String>,
    #[serde(rename = "allowedDomains", skip_serializing_if = "empty")]
    pub allowed_domains: Vec<String>,
    #[serde(rename = "rangeState", skip_serializing_if = "empty")]
    pub range_state: String,
    #[serde(rename = "rangeNumber")]
    pub range_number: i64,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(skip_serializing_if = "empty")]
    pub purpose: String,
    #[serde(rename = "thumbnailUrl", skip_serializing_if = "empty")]
    pub thumbnail_url: String,
    #[serde(rename = "lastDeployment")]
    pub last_deployment: Time,
    #[serde(rename = "testingEnabled")]
    pub testing_enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListAllRangeResponseItemVMsItem {
    #[serde(skip_serializing_if = "empty")]
    pub ip: String,
    #[serde(rename = "isRouter", skip_serializing_if = "empty")]
    pub is_router: bool,
    #[serde(rename = "ID")]
    pub id: i64,
    #[serde(rename = "proxmoxID")]
    pub proxmox_id: i64,
    #[serde(rename = "rangeNumber")]
    pub range_number: i64,
    pub name: String,
    #[serde(rename = "poweredOn")]
    pub powered_on: bool,
    pub cpu: i64,
    pub ram: i64,
    #[serde(rename = "osVersion", skip_serializing_if = "empty")]
    pub os_version: String,
    #[serde(rename = "licenseStatus", skip_serializing_if = "empty")]
    pub license_status: String,
    #[serde(rename = "lastUpdate", skip_serializing_if = "empty")]
    pub last_update: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListAllUsersResponseItem {
    pub name: String,
    #[serde(rename = "userID")]
    pub user_id: String,
    #[serde(rename = "userNumber", skip_serializing_if = "empty")]
    pub user_number: i64,
    #[serde(rename = "dateCreated")]
    pub date_created: Time,
    #[serde(rename = "dateLastActive")]
    pub date_last_active: Time,
    #[serde(rename = "isAdmin")]
    pub is_admin: bool,
    #[serde(rename = "proxmoxUsername", skip_serializing_if = "empty")]
    pub proxmox_username: String,
    #[serde(rename = "quotaRAM", skip_serializing_if = "empty")]
    pub quota_ram: i64,
    #[serde(rename = "quotaCPU", skip_serializing_if = "empty")]
    pub quota_cpu: i64,
    #[serde(rename = "quotaVMs", skip_serializing_if = "empty")]
    pub quota_vms: i64,
    #[serde(rename = "quotaRanges", skip_serializing_if = "empty")]
    pub quota_ranges: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListGroupMembersResponseItem {
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(rename = "userID", skip_serializing_if = "empty")]
    pub user_id: String,
    #[serde(skip_serializing_if = "empty")]
    pub role: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListGroupRangesResponseItem {
    #[serde(rename = "numberOfVMs")]
    pub number_of_vms: i64,
    #[serde(rename = "allowedIPs", skip_serializing_if = "empty")]
    pub allowed_ips: Vec<String>,
    #[serde(rename = "allowedDomains", skip_serializing_if = "empty")]
    pub allowed_domains: Vec<String>,
    #[serde(rename = "rangeState", skip_serializing_if = "empty")]
    pub range_state: String,
    #[serde(rename = "rangeNumber")]
    pub range_number: i64,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(skip_serializing_if = "empty")]
    pub purpose: String,
    #[serde(rename = "thumbnailUrl", skip_serializing_if = "empty")]
    pub thumbnail_url: String,
    #[serde(rename = "lastDeployment")]
    pub last_deployment: Time,
    #[serde(rename = "testingEnabled")]
    pub testing_enabled: bool,
    #[serde(rename = "VMs")]
    pub vms: Vec<ListGroupRangesResponseItemVMsItem>,
    #[serde(rename = "rangeID", skip_serializing_if = "empty")]
    pub range_id: String,
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListGroupRangesResponseItemVMsItem {
    #[serde(rename = "rangeNumber")]
    pub range_number: i64,
    pub name: String,
    #[serde(rename = "poweredOn")]
    pub powered_on: bool,
    #[serde(skip_serializing_if = "empty")]
    pub ip: String,
    #[serde(rename = "isRouter", skip_serializing_if = "empty")]
    pub is_router: bool,
    #[serde(rename = "ID")]
    pub id: i64,
    #[serde(rename = "proxmoxID")]
    pub proxmox_id: i64,
    pub cpu: i64,
    pub ram: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListGroupsResponseItem {
    pub name: String,
    pub description: String,
    #[serde(rename = "numMembers")]
    pub num_members: i64,
    #[serde(rename = "numManagers")]
    pub num_managers: i64,
    #[serde(rename = "numRanges")]
    pub num_ranges: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetUserMembershipsResponseItem {
    #[serde(rename = "groupName")]
    pub group_name: String,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    /// "member" or "manager"
    pub role: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListRangeResponse {
    #[serde(rename = "rangeState", skip_serializing_if = "empty")]
    pub range_state: String,
    #[serde(rename = "rangeNumber")]
    pub range_number: i64,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(skip_serializing_if = "empty")]
    pub purpose: String,
    #[serde(rename = "thumbnailUrl", skip_serializing_if = "empty")]
    pub thumbnail_url: String,
    #[serde(rename = "lastDeployment")]
    pub last_deployment: Time,
    #[serde(rename = "testingEnabled")]
    pub testing_enabled: bool,
    #[serde(rename = "VMs")]
    pub vms: Vec<ListRangeResponseVMsItem>,
    #[serde(rename = "rangeID", skip_serializing_if = "empty")]
    pub range_id: String,
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(rename = "numberOfVMs")]
    pub number_of_vms: i64,
    #[serde(rename = "allowedIPs", skip_serializing_if = "empty")]
    pub allowed_ips: Vec<String>,
    #[serde(rename = "allowedDomains", skip_serializing_if = "empty")]
    pub allowed_domains: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule: Option<ScheduleResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiry: Option<ExpiryResponse>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListRangeResponseVMsItem {
    #[serde(rename = "proxmoxID")]
    pub proxmox_id: i64,
    #[serde(rename = "rangeNumber")]
    pub range_number: i64,
    pub name: String,
    #[serde(rename = "poweredOn")]
    pub powered_on: bool,
    /// In a cluster
    #[serde(skip_serializing_if = "empty")]
    pub node: String,
    /// The node is off or cannot be reached
    #[serde(skip_serializing_if = "empty")]
    pub offline: bool,
    #[serde(skip_serializing_if = "empty")]
    pub ip: String,
    #[serde(rename = "isRouter", skip_serializing_if = "empty")]
    pub is_router: bool,
    pub cpu: i64,
    pub ram: i64,
    #[serde(rename = "ID")]
    pub id: i64,
    #[serde(rename = "osVersion", skip_serializing_if = "empty")]
    pub os_version: String,
    #[serde(rename = "licenseStatus", skip_serializing_if = "empty")]
    pub license_status: String,
    #[serde(rename = "lastUpdate", skip_serializing_if = "empty")]
    pub last_update: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListRangeTagsResponse {
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListRangeUsersResponseItem {
    #[serde(rename = "userID", skip_serializing_if = "empty")]
    pub user_id: String,
    #[serde(rename = "userNumber", skip_serializing_if = "empty")]
    pub user_number: i64,
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(rename = "accessType", skip_serializing_if = "empty")]
    pub access_type: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListUserAccessibleRangesResponse {
    pub result: Vec<ListUserAccessibleRangesResponseItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListUserAccessibleRangesResponseItem {
    #[serde(rename = "rangeNumber", skip_serializing_if = "empty")]
    pub range_number: i64,
    #[serde(rename = "rangeID", skip_serializing_if = "empty")]
    pub range_id: String,
    #[serde(rename = "accessType", skip_serializing_if = "empty")]
    pub access_type: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListBlueprintsResponseItem {
    #[serde(rename = "blueprintID")]
    pub blueprint_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(rename = "thumbnailUrl", skip_serializing_if = "empty")]
    pub thumbnail_url: String,
    #[serde(rename = "ownerUserID")]
    pub owner_user_id: String,
    #[serde(rename = "sharedUsers", skip_serializing_if = "empty")]
    pub shared_users: Vec<String>,
    #[serde(rename = "sharedGroups", skip_serializing_if = "empty")]
    pub shared_groups: Vec<String>,
    #[serde(rename = "accessType", skip_serializing_if = "empty")]
    pub access_type: String,
    #[serde(rename = "sourceID", skip_serializing_if = "empty")]
    pub source_id: String,
    #[serde(skip_serializing_if = "empty")]
    pub tags: Vec<String>,
    pub created: Time,
    pub updated: Time,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListBlueprintAccessUsersResponseItem {
    #[serde(rename = "userID")]
    pub user_id: String,
    #[serde(skip_serializing_if = "empty")]
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub access: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub groups: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListBlueprintAccessGroupsResponseItem {
    #[serde(rename = "groupName")]
    pub group_name: String,
    #[serde(skip_serializing_if = "empty")]
    pub managers: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub members: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListSourceTemplatesResponseItem {
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListSourceRolesResponseItem {
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
    pub scope: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListSourceCollectionsResponseItem {
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListUserResponse {
    #[serde(rename = "-")]
    pub value: Vec<ListUserResponseItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListUserResponseItem {
    pub name: String,
    #[serde(rename = "userID")]
    pub user_id: String,
    #[serde(rename = "userNumber", skip_serializing_if = "empty")]
    pub user_number: i64,
    #[serde(rename = "dateCreated")]
    pub date_created: Time,
    #[serde(rename = "dateLastActive")]
    pub date_last_active: Time,
    #[serde(rename = "isAdmin")]
    pub is_admin: bool,
    #[serde(rename = "proxmoxUsername", skip_serializing_if = "empty")]
    pub proxmox_username: String,
    #[serde(rename = "quotaRAM", skip_serializing_if = "empty")]
    pub quota_ram: i64,
    #[serde(rename = "quotaCPU", skip_serializing_if = "empty")]
    pub quota_cpu: i64,
    #[serde(rename = "quotaVMs", skip_serializing_if = "empty")]
    pub quota_vms: i64,
    #[serde(rename = "quotaRanges", skip_serializing_if = "empty")]
    pub quota_ranges: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProvisionOAuth2UserResponse {
    #[serde(rename = "recordID")]
    pub record_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostCredentialsResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerOffRangeResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerOnRangeResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotsRemoveResponse {
    #[serde(skip_serializing_if = "empty")]
    pub success: Vec<i64>,
    #[serde(skip_serializing_if = "empty")]
    pub errors: Vec<SnapshotsRemoveResponseErrorsItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotsRemoveResponseErrorsItem {
    #[serde(skip_serializing_if = "empty")]
    pub vmid: i64,
    #[serde(skip_serializing_if = "empty")]
    pub vmname: String,
    #[serde(skip_serializing_if = "empty")]
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotsRollbackResponse {
    #[serde(skip_serializing_if = "empty")]
    pub success: Vec<i64>,
    #[serde(skip_serializing_if = "empty")]
    pub errors: Vec<SnapshotsRollbackResponseErrorsItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotsRollbackResponseErrorsItem {
    #[serde(skip_serializing_if = "empty")]
    pub vmname: String,
    #[serde(skip_serializing_if = "empty")]
    pub error: String,
    #[serde(skip_serializing_if = "empty")]
    pub vmid: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotsTakeResponse {
    #[serde(skip_serializing_if = "empty")]
    pub success: Vec<i64>,
    #[serde(skip_serializing_if = "empty")]
    pub errors: Vec<SnapshotsTakeResponseErrorsItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotsTakeResponseErrorsItem {
    #[serde(skip_serializing_if = "empty")]
    pub error: String,
    #[serde(skip_serializing_if = "empty")]
    pub vmid: i64,
    #[serde(skip_serializing_if = "empty")]
    pub vmname: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetDiagnosticsResponse {
    pub cpu: GetDiagnosticsResponseCPU,
    pub storage_pools: Vec<GetDiagnosticsResponseStoragePool>,
    pub pveperf: GetDiagnosticsResponsePveperf,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetDiagnosticsResponseCPU {
    pub model: String,
    pub cores: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetDiagnosticsResponseStoragePool {
    pub name: String,
    pub r#type: String,
    pub size_gb: f64,
    pub used_gb: f64,
    pub free_gb: f64,
    pub free_percentage: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetDiagnosticsResponsePveperf {
    pub cpu_bogomips: f64,
    pub regex_per_second: i64,
    pub hd_size: String,
    pub buffered_reads: String,
    pub average_seek_time: String,
    pub fsyncs_per_second: f64,
    pub dns_ext: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetConsoleWebsocketTicketResponse {
    pub ticket: String,
    pub password: String,
    pub port: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreateRangeResponseError {
    pub errors: Vec<CreateRangeResponseErrorItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreateRangeResponseErrorItem {
    #[serde(rename = "userID")]
    pub user_id: String,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetSubscriptionRolesResponseItem {
    #[serde(skip_serializing_if = "empty")]
    pub role: String,
    #[serde(skip_serializing_if = "empty")]
    pub file_count: i64,
    #[serde(skip_serializing_if = "empty")]
    pub last_modified: String,
    #[serde(skip_serializing_if = "empty")]
    pub last_modified_unix: String,
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(skip_serializing_if = "empty")]
    pub package_uuid: String,
    #[serde(skip_serializing_if = "empty")]
    pub entitlements: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallSubscriptionRolesResponse {
    pub success: Vec<String>,
    pub errors: Vec<InstallSubscriptionRolesResponseErrorsItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallSubscriptionRolesResponseErrorsItem {
    pub role: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetRoleVarsResponse {
    pub roles: Vec<GetRoleVarsResponseRole>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetRoleVarsResponseRole {
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub global: bool,
    pub vars: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MoveRoleScopeResponse {
    pub success: Vec<String>,
    pub errors: Vec<MoveRoleScopeResponseErrorsItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MoveRoleScopeResponseErrorsItem {
    pub role: String,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkGroupOperationResponse {
    #[serde(skip_serializing_if = "empty")]
    pub success: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub errors: Vec<BulkGroupOperationErrorItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkGroupOperationErrorItem {
    pub item: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkBlueprintOperationResponse {
    #[serde(skip_serializing_if = "empty")]
    pub success: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub errors: Vec<BulkBlueprintOperationErrorItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkBlueprintOperationErrorItem {
    pub item: String,
    pub reason: String,
}

/// The nodes of the Proxmox cluster, and the VMs that the caller may see.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClusterResponse {
    /// false on a single server
    pub cluster: bool,
    pub nodes: Vec<ClusterNode>,
    pub vms: Vec<ClusterVm>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClusterNode {
    pub name: String,
    pub online: bool,
    /// Lanista runs on this node
    pub lanista: bool,
    pub cpus: i64,
    #[serde(rename = "cpuPercent")]
    pub cpu_percent: i64,
    /// In GB
    pub ram: i64,
    #[serde(rename = "ramUsed")]
    pub ram_used: i64,
    pub vms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClusterVm {
    #[serde(rename = "proxmoxID")]
    pub proxmox_id: i64,
    pub name: String,
    pub pool: String,
    pub node: String,
    #[serde(rename = "poweredOn")]
    pub powered_on: bool,
    /// Its node is off or cannot be reached
    pub offline: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ActivityEntry {
    pub id: i64,
    pub time: String,
    pub user: String,
    /// Whom an admin acted for, if not for themselves
    pub for_user: String,
    pub action: String,
    pub range: String,
    pub details: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AlertsResponse {
    pub alerts: Vec<Alert>,
    pub disks: Vec<DiskUse>,
    /// 0: there are no alerts about disks
    pub disk_warning_percent: i64,
    pub addresses: Vec<AlertAddress>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Alert {
    pub id: String,
    pub text: String,
    /// Something is wrong; otherwise it is only news
    pub problem: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DiskUse {
    pub name: String,
    /// Empty for the disks of the server and for shared storages
    pub node: String,
    /// In bytes
    pub used: i64,
    pub total: i64,
    pub percent: i64,
}

/// Where alerts go, without the passwords.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AlertAddress {
    pub id: String,
    pub service: String,
    pub to: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupsResponse {
    /// There is one every day
    pub daily: bool,
    pub directory: String,
    pub keep: i64,
    pub last_time: String,
    pub last_file: String,
    pub last_size: i64,
    pub same_disk: bool,
    /// The last one is older than two days
    pub late: bool,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetClusterCheckResponse {
    pub ok: bool,
    pub items: Vec<ClusterCheckItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClusterCheckItem {
    pub name: String,
    pub ok: bool,
    pub message: String,
    /// What to do when it is not ok
    pub fix: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VersionResponse {
    pub version: String,
    pub result: String,
    /// only for admins, and only when it is newer than Version
    #[serde(rename = "latestVersion", skip_serializing_if = "empty")]
    pub latest_version: String,
    #[serde(rename = "latestURL", skip_serializing_if = "empty")]
    pub latest_url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetQuotaStatusResponse {
    #[serde(rename = "limitRAM")]
    pub limit_ram: i64,
    #[serde(rename = "limitCPU")]
    pub limit_cpu: i64,
    #[serde(rename = "limitVMs")]
    pub limit_vms: i64,
    #[serde(rename = "limitRanges")]
    pub limit_ranges: i64,
    #[serde(rename = "usedRAM")]
    pub used_ram: i64,
    #[serde(rename = "usedCPU")]
    pub used_cpu: i64,
    #[serde(rename = "usedVMs")]
    pub used_vms: i64,
    #[serde(rename = "usedRanges")]
    pub used_ranges: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetAllQuotaStatusResponseItem {
    #[serde(rename = "userID")]
    pub user_id: String,
    pub name: String,
    #[serde(rename = "limitRAM")]
    pub limit_ram: i64,
    #[serde(rename = "limitCPU")]
    pub limit_cpu: i64,
    #[serde(rename = "limitVMs")]
    pub limit_vms: i64,
    #[serde(rename = "limitRanges")]
    pub limit_ranges: i64,
    #[serde(rename = "usedRAM")]
    pub used_ram: i64,
    #[serde(rename = "usedCPU")]
    pub used_cpu: i64,
    #[serde(rename = "usedVMs")]
    pub used_vms: i64,
    #[serde(rename = "usedRanges")]
    pub used_ranges: i64,
    #[serde(rename = "sourceRAM")]
    pub source_ram: String,
    #[serde(rename = "sourceCPU")]
    pub source_cpu: String,
    #[serde(rename = "sourceVMs")]
    pub source_vms: String,
    #[serde(rename = "sourceRanges")]
    pub source_ranges: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GetGroupQuotaResponseItem {
    pub name: String,
    #[serde(rename = "defaultQuotaRAM")]
    pub default_quota_ram: i64,
    #[serde(rename = "defaultQuotaCPU")]
    pub default_quota_cpu: i64,
    #[serde(rename = "defaultQuotaVMs")]
    pub default_quota_vms: i64,
    #[serde(rename = "defaultQuotaRanges")]
    pub default_quota_ranges: i64,
    #[serde(rename = "memberCount")]
    pub member_count: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogHistoryEntry {
    pub id: String,
    #[serde(skip_serializing_if = "empty")]
    pub template: String,
    pub status: String,
    pub start: Time,
    pub end: Time,
    pub created: Time,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogHistoryDetailResponse {
    pub id: String,
    pub status: String,
    pub start: Time,
    pub end: Time,
    pub created: Time,
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoShutdownDetail {
    #[serde(rename = "serverDefault")]
    pub server_default: String,
    #[serde(rename = "rangeOverride")]
    pub range_override: String,
    pub effective: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoShutdownResponse {
    #[serde(rename = "autoShutdownTimeout")]
    pub auto_shutdown_timeout: AutoShutdownDetail,
}

/// The times have the difference to UTC that the server has then, so their text is the local time there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScheduleResponse {
    #[serde(rename = "rangeID")]
    pub range_id: String,
    pub start: String,
    pub stop: String,
    pub days: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub next_start: String,
    #[serde(skip_serializing_if = "empty")]
    pub next_stop: String,
    pub time_zone: String,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExpiryResponse {
    #[serde(rename = "rangeID")]
    pub range_id: String,
    /// Empty: there is no end date.
    pub expires_at: String,
    pub time_zone: String,
    /// Within 24 hours, or reached already.
    pub soon: bool,
    /// Why the VMs could not be deleted.
    #[serde(skip_serializing_if = "empty")]
    pub error: String,
    /// What would be deleted now. Only when a date is set or tried.
    #[serde(skip_serializing_if = "empty")]
    pub vms: Vec<String>,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeleteSourceResponse {
    pub status: String,
}

/// BlueprintCreatedResponse is the shape returned by CreateBlueprint,
/// CreateBlueprintFromRange, CopyBlueprint, and ImportBlueprint.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlueprintCreatedResponse {
    #[serde(skip_serializing_if = "empty")]
    pub result: String,
    #[serde(rename = "blueprintID")]
    pub blueprint_id: String,
    /// record ID; emitted by ImportBlueprint
    #[serde(skip_serializing_if = "empty")]
    pub id: String,
    #[serde(rename = "ansibleResults", skip_serializing_if = "empty")]
    pub ansible_results: Vec<BlueprintCreatedResponseAnsibleResult>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlueprintCreatedResponseAnsibleResult {
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "empty")]
    pub error: String,
    #[serde(skip_serializing_if = "empty")]
    pub r#type: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceResponse {
    pub id: String,
    #[serde(rename = "sourceID")]
    pub source_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(skip_serializing_if = "empty")]
    pub authors: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub homepage: String,
    #[serde(skip_serializing_if = "empty")]
    pub license: String,
    pub r#type: String,
    #[serde(skip_serializing_if = "empty")]
    pub url: String,
    #[serde(skip_serializing_if = "empty")]
    pub r#ref: String,
    #[serde(rename = "ownerUserID")]
    pub owner_user_id: String,
    #[serde(rename = "lastSyncedAt", skip_serializing_if = "empty")]
    pub last_synced_at: String,
    #[serde(rename = "lastSyncStatus", skip_serializing_if = "empty")]
    pub last_sync_status: String,
    #[serde(rename = "lastSyncError", skip_serializing_if = "empty")]
    pub last_sync_error: String,
}

/// RegisterSourceResponse is what POST /sources returns. Always a catalog —
/// installs are driven via POST /sources/{id}/install (an absent selection
/// installs everything the source ships).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RegisterSourceResponse {
    #[serde(rename = "sourceID")]
    pub source_id: String,
    pub catalog: SourceCatalogDTO,
}

/// SourceCatalogDTO mirrors the internal SourceCatalog for the wire.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceCatalogDTO {
    #[serde(rename = "sourceID")]
    pub source_id: String,
    #[serde(rename = "sourceName")]
    pub source_name: String,
    /// Description / SourceType / LastSyncedAt are display metadata for picker
    /// headers, read off the source record at catalog time.
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    /// "git" | "upload"
    #[serde(rename = "sourceType", skip_serializing_if = "empty")]
    pub source_type: String,
    #[serde(rename = "lastSyncedAt", skip_serializing_if = "empty")]
    pub last_synced_at: String,
    pub blueprints: CatalogBlueprintsDTO,
    pub templates: Vec<CatalogItemDTO>,
    #[serde(rename = "localRoles")]
    pub local_roles: Vec<CatalogItemDTO>,
    #[serde(rename = "localCollections")]
    pub local_collections: Vec<CatalogItemDTO>,
}

/// CatalogBlueprintsDTO groups the source's blueprints with the dependency
/// closure they pull in: galaxy roles/collections and subscription roles
/// unioned across every blueprint's requirements.yml, plus any config.yml role
/// references that aren't declared there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogBlueprintsDTO {
    pub items: Vec<CatalogBlueprintDTO>,
    #[serde(rename = "requiredRoles")]
    pub required_roles: Vec<CatalogItemDTO>,
    #[serde(rename = "requiredCollections")]
    pub required_collections: Vec<CatalogItemDTO>,
    #[serde(rename = "subscriptionRoles")]
    pub subscription_roles: Vec<CatalogItemDTO>,
    #[serde(rename = "undeclaredDependencies", skip_serializing_if = "empty")]
    pub undeclared_dependencies: Vec<UndeclaredDependencyDTO>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogBlueprintDTO {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    pub version: String,
    pub state: String,
    #[serde(rename = "installedVersion", skip_serializing_if = "empty")]
    pub installed_version: String,
    #[serde(rename = "requiredTemplates", skip_serializing_if = "empty")]
    pub required_templates: Vec<String>,
    #[serde(rename = "requiredLocalRoles", skip_serializing_if = "empty")]
    pub required_local_roles: Vec<String>,
    #[serde(rename = "requiredRoles", skip_serializing_if = "empty")]
    pub required_roles: Vec<String>,
    #[serde(rename = "requiredCollections", skip_serializing_if = "empty")]
    pub required_collections: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogItemDTO {
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
    pub state: String,
    #[serde(rename = "installedVersion", skip_serializing_if = "empty")]
    pub installed_version: String,
    #[serde(skip_serializing_if = "empty")]
    pub global: bool,
    #[serde(skip_serializing_if = "empty")]
    pub scopes: Vec<ScopeInstallDTO>,
    #[serde(skip_serializing_if = "empty")]
    pub r#type: String,
    #[serde(skip_serializing_if = "empty")]
    pub fqcn: String,
    #[serde(rename = "requiredBy", skip_serializing_if = "empty")]
    pub required_by: Vec<String>,
    #[serde(rename = "versionByBlueprint", skip_serializing_if = "empty")]
    pub version_by_blueprint: BTreeMap<String, String>,
}

/// ScopeInstallDTO is one installed copy of a role or vendored collection:
/// the scope it lives in ("global"/"user"), the on-disk version there, and its
/// state against the required pin ("installed" / "upgrade_available"). An
/// artifact can have entries for both scopes, at different versions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScopeInstallDTO {
    pub scope: String,
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
    #[serde(skip_serializing_if = "empty")]
    pub state: String,
}

/// UndeclaredDependencyDTO mirrors the internal UndeclaredDependency.
/// Kind classifies the gap so renderers can dedupe + group items and emit
/// one guidance message per kind, instead of one prose hint per item.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UndeclaredDependencyDTO {
    #[serde(rename = "blueprintID")]
    pub blueprint_id: String,
    pub role: String,
    /// "missing_role" | "missing_collection"
    pub kind: String,
    /// populated when kind=missing_collection
    #[serde(rename = "parentCollection", skip_serializing_if = "empty")]
    pub parent_collection: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceBlueprintListItem {
    pub id: String,
    #[serde(rename = "sourceID")]
    pub source_id: String,
    #[serde(rename = "sourceBlueprintID")]
    pub source_blueprint_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "empty")]
    pub description: String,
    #[serde(skip_serializing_if = "empty")]
    pub version: String,
    #[serde(skip_serializing_if = "empty")]
    pub authors: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub homepage: String,
    #[serde(skip_serializing_if = "empty")]
    pub license: String,
    #[serde(skip_serializing_if = "empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "empty")]
    pub min_lanista_version: String,
}

/// ISO management
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ISOItem {
    pub volid: String,
    pub name: String,
    pub size: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ISOChunkResponse {
    pub size: i64,
    #[serde(skip_serializing_if = "empty")]
    pub error: String,
}
