//! The tables as types. Each is a `Record` with functions that read its fields; write them with `set`:
//! `user.set("isAdmin", true); app.db.save(&mut user)?`.

use lanista_core::{Db, DbResult, Record};
use rusqlite::ToSql;
use std::ops::{Deref, DerefMut};

/// What all tables can do.
pub trait Table: Deref<Target = Record> + DerefMut + From<Record> {
    const NAME: &'static str;

    /// A new record, not saved yet.
    fn create() -> Self {
        Self::from(Record::new(Self::NAME))
    }

    fn by_id(db: &Db, id: &str) -> DbResult<Option<Self>> {
        Ok(db.find_by_id(Self::NAME, id)?.map(Self::from))
    }

    /// The first one whose `field` is `value`.
    fn find(db: &Db, field: &str, value: impl ToSql) -> DbResult<Option<Self>> {
        Ok(db.find_first(Self::NAME, field, value)?.map(Self::from))
    }

    /// See `Db::find_where`.
    fn select(db: &Db, condition: &str, values: &[&dyn ToSql]) -> DbResult<Vec<Self>> {
        Ok(db
            .find_where(Self::NAME, condition, values)?
            .into_iter()
            .map(Self::from)
            .collect())
    }

    fn all(db: &Db) -> DbResult<Vec<Self>> {
        Ok(db
            .find_all(Self::NAME)?
            .into_iter()
            .map(Self::from)
            .collect())
    }

    /// The records a relation field of another record points to, for example `Range::related(db, &user, "ranges")`.
    fn related(db: &Db, record: &Record, field: &str) -> DbResult<Vec<Self>> {
        Ok(db
            .related(record, field)?
            .into_iter()
            .map(Self::from)
            .collect())
    }
}

macro_rules! getter {
    ($name:ident, $field:literal, str) => {
        pub fn $name(&self) -> &str {
            self.0.get_str($field)
        }
    };
    ($name:ident, $field:literal, int) => {
        pub fn $name(&self) -> i64 {
            self.0.get_int($field)
        }
    };
    ($name:ident, $field:literal, bool) => {
        pub fn $name(&self) -> bool {
            self.0.get_bool($field)
        }
    };
    ($name:ident, $field:literal, time) => {
        pub fn $name(&self) -> Option<chrono::DateTime<chrono::Utc>> {
            self.0.get_time($field)
        }
    };
    ($name:ident, $field:literal, list) => {
        /// The IDs of the records.
        pub fn $name(&self) -> Vec<String> {
            self.0.get_list($field)
        }
    };
    ($name:ident, $field:literal, json) => {
        pub fn $name(&self) -> &serde_json::Value {
            self.0.get($field)
        }
    };
}

macro_rules! record {
    ($type:ident = $table:literal { $($name:ident: $kind:ident = $field:literal),* }) => {
        #[derive(Clone, Debug, PartialEq, serde::Serialize)]
        #[serde(transparent)]
        pub struct $type(Record);

        impl $type {
            $(getter!($name, $field, $kind);)*
        }

        impl Table for $type {
            const NAME: &'static str = $table;
        }

        impl From<Record> for $type {
            fn from(record: Record) -> Self {
                debug_assert_eq!(record.collection_name(), $table);
                Self(record)
            }
        }

        impl Deref for $type {
            type Target = Record;
            fn deref(&self) -> &Record {
                &self.0
            }
        }

        impl DerefMut for $type {
            fn deref_mut(&mut self) -> &mut Record {
                &mut self.0
            }
        }
    };
}

record! { User = "users" { password: str = "password", token_key: str = "tokenKey", email: str = "email", email_visibility: bool = "emailVisibility", verified: bool = "verified", name: str = "name", avatar: str = "avatar", created: time = "created", updated: time = "updated", user_id: str = "userID", user_number: int = "userNumber", last_active: time = "lastActive", is_admin: bool = "isAdmin", hashed_api_key: str = "hashedAPIKey", proxmox_username: str = "proxmoxUsername", proxmox_password: str = "proxmoxPassword", proxmox_realm: str = "proxmoxRealm", proxmox_token_id: str = "proxmoxTokenID", proxmox_token_secret: str = "proxmoxTokenSecret", quota_ram: int = "quotaRAM", quota_cpu: int = "quotaCPU", quota_storage: int = "quotaStorage", quota_vms: int = "quotaVMs", quota_ranges: int = "quotaRanges", default_range_id: str = "defaultRangeID", has_completed_onboarding: bool = "hasCompletedOnboarding", ranges: list = "ranges", groups: list = "groups" } }
record! { Range = "ranges" { range_number: int = "rangeNumber", range_id: str = "rangeID", name: str = "name", description: str = "description", purpose: str = "purpose", last_deployment: time = "lastDeployment", number_of_vms: int = "numberOfVMs", testing_enabled: bool = "testingEnabled", allowed_domains: json = "allowedDomains", allowed_ips: json = "allowedIPs", range_state: str = "rangeState", created: time = "created", updated: time = "updated", thumbnail: str = "thumbnail", inactivity_shutdown_timeout: str = "inactivityShutdownTimeout", last_active: time = "lastActive", schedule: json = "schedule", schedule_done: time = "scheduleDone", expires_at: time = "expiresAt", expiry_error: str = "expiryError" } }
record! { Group = "groups" { name: str = "name", description: str = "description", managers: list = "managers", members: list = "members", ranges: list = "ranges", created: time = "created", updated: time = "updated", default_quota_ram: int = "defaultQuotaRAM", default_quota_cpu: int = "defaultQuotaCPU", default_quota_vms: int = "defaultQuotaVMs", default_quota_ranges: int = "defaultQuotaRanges" } }
record! { Template = "templates" { name: str = "name", os: str = "os", description: str = "description", owner: str = "owner", shared: bool = "shared", created: time = "created", updated: time = "updated", icon: str = "icon" } }
record! { LogEntry = "logs" { user: str = "user", range: str = "range", template: str = "template", status: str = "status", start: time = "start", end: time = "end", log: str = "log", created: time = "created", updated: time = "updated" } }
record! { RangeVm = "vms" { proxmox_id: int = "proxmoxID", range: str = "range", name: str = "name", powered_on: bool = "poweredOn", ip: str = "ip", is_router: bool = "isRouter", created: time = "created", updated: time = "updated", cpu: int = "cpu", ram: int = "ram", node: str = "node", offline: bool = "offline" } }
record! { Blueprint = "blueprints" { blueprint_id: str = "blueprintID", name: str = "name", description: str = "description", owner: str = "owner", thumbnail: str = "thumbnail", shared_users: list = "sharedUsers", shared_groups: list = "sharedGroups", created: time = "created", updated: time = "updated", version: str = "version", tags: json = "tags", min_lanista_version: str = "min_lanista_version", last_install_status: str = "lastInstallStatus", last_install_error: str = "lastInstallError", last_installed_at: str = "lastInstalledAt", blueprint_dir_path: str = "blueprintDirPath", source: str = "source", source_blueprint_id: str = "sourceBlueprintID", blueprint_path: str = "blueprint_path", config_path: str = "config_path", requirements_yaml: str = "requirements_yaml" } }
record! { Source = "sources" { name: str = "name", source_id: str = "sourceID", description: str = "description", authors: json = "authors", homepage: str = "homepage", license: str = "license", r#type: str = "type", url: str = "url", r#ref: str = "ref", owner: str = "owner", last_synced_at: time = "lastSyncedAt", last_sync_status: str = "lastSyncStatus", last_sync_error: str = "lastSyncError", created: time = "created", updated: time = "updated" } }
record! { SourceArtifact = "source_artifacts" { source: str = "source", kind: str = "kind", name: str = "name", version: str = "version", created: time = "created" } }
record! { RangeLink = "range_links" { range_a: str = "range_a", range_b: str = "range_b", rules: json = "rules", allow_in_testing: bool = "allow_in_testing", approved_a: bool = "approved_a", approved_b: bool = "approved_b", description: str = "description", created_by: str = "created_by", created: time = "created", updated: time = "updated" } }
record! { GoldenRange = "golden_ranges" { name: str = "name", description: str = "description", source_range: str = "source_range", status: str = "status", error: str = "error", config: str = "config", vms: json = "vms", warnings: json = "warnings", created_by: str = "created_by", created: time = "created", updated: time = "updated" } }
record! { Exercise = "exercises" { name: str = "name", definition: json = "definition", ranges: list = "ranges", created: time = "created", updated: time = "updated" } }
record! { ExerciseSubmission = "exercise_submissions" { exercise: str = "exercise", range: str = "range", user: str = "user", objective: str = "objective", kind: str = "kind", created: time = "created", updated: time = "updated" } }
record! { TailnetRecord = "tailnets" { name: str = "name", port: int = "port", url: str = "url", api_key: str = "api_key", shared: bool = "shared", ranges: list = "ranges", services: json = "services", created: time = "created", updated: time = "updated" } }
record! { HiddenVm = "antisandbox" { range: str = "range", vmid: int = "vmid", vm: str = "vm", state: str = "state", step: str = "step", error: str = "error", profile: str = "profile", seed: int = "seed", hardware: str = "hardware", remaining: json = "remaining", notes: json = "notes", created: time = "created", updated: time = "updated" } }
