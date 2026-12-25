-- The tables of a new server. Installed servers keep their file, so do not change a line here after the first release:
-- add changes as new steps in db.rs.
CREATE TABLE `_externalAuths` (`collectionRef` TEXT DEFAULT '' NOT NULL, `created` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `provider` TEXT DEFAULT '' NOT NULL, `providerId` TEXT DEFAULT '' NOT NULL, `recordRef` TEXT DEFAULT '' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL);
CREATE TABLE `users` (`avatar` TEXT DEFAULT '' NOT NULL, `created` TEXT DEFAULT '' NOT NULL, `email` TEXT DEFAULT '' NOT NULL, `emailVisibility` BOOLEAN DEFAULT FALSE NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `name` TEXT DEFAULT '' NOT NULL, `password` TEXT DEFAULT '' NOT NULL, `tokenKey` TEXT DEFAULT '' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL, `verified` BOOLEAN DEFAULT FALSE NOT NULL, "userID" TEXT DEFAULT '' NOT NULL, "userNumber" NUMERIC DEFAULT 0 NOT NULL, "lastActive" TEXT DEFAULT '' NOT NULL, "isAdmin" BOOLEAN DEFAULT FALSE NOT NULL, "hashedAPIKey" TEXT DEFAULT '' NOT NULL, "proxmoxUsername" TEXT DEFAULT '' NOT NULL, "proxmoxPassword" TEXT DEFAULT '' NOT NULL, "proxmoxRealm" TEXT DEFAULT '' NOT NULL, "proxmoxTokenID" TEXT DEFAULT '' NOT NULL, "proxmoxTokenSecret" TEXT DEFAULT '' NOT NULL, "quotaRAM" NUMERIC DEFAULT 0 NOT NULL, "quotaCPU" NUMERIC DEFAULT 0 NOT NULL, "quotaStorage" NUMERIC DEFAULT 0 NOT NULL, "quotaVMs" NUMERIC DEFAULT 0 NOT NULL, "quotaRanges" NUMERIC DEFAULT 0 NOT NULL, "defaultRangeID" TEXT DEFAULT '' NOT NULL, "hasCompletedOnboarding" BOOLEAN DEFAULT FALSE NOT NULL, `ranges` JSON DEFAULT '[]' NOT NULL, `groups` JSON DEFAULT '[]' NOT NULL);
CREATE TABLE `ranges` (`allowedDomains` JSON DEFAULT NULL, `allowedIPs` JSON DEFAULT NULL, `created` TEXT DEFAULT '' NOT NULL, `description` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `lastDeployment` TEXT DEFAULT '' NOT NULL, `name` TEXT DEFAULT '' NOT NULL, `numberOfVMs` NUMERIC DEFAULT 0 NOT NULL, `purpose` TEXT DEFAULT '' NOT NULL, `rangeID` TEXT DEFAULT '' NOT NULL, `rangeNumber` NUMERIC DEFAULT 0 NOT NULL, `rangeState` TEXT DEFAULT '' NOT NULL, `testingEnabled` BOOLEAN DEFAULT FALSE NOT NULL, `thumbnail` TEXT DEFAULT '' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL, "inactivityShutdownTimeout" TEXT DEFAULT '' NOT NULL, "lastActive" TEXT DEFAULT '' NOT NULL);
CREATE TABLE `groups` (`created` TEXT DEFAULT '' NOT NULL, `description` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `managers` JSON DEFAULT '[]' NOT NULL, `members` JSON DEFAULT '[]' NOT NULL, `name` TEXT DEFAULT '' NOT NULL, `ranges` JSON DEFAULT '[]' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL, "defaultQuotaRAM" NUMERIC DEFAULT 0 NOT NULL, "defaultQuotaCPU" NUMERIC DEFAULT 0 NOT NULL, "defaultQuotaVMs" NUMERIC DEFAULT 0 NOT NULL, "defaultQuotaRanges" NUMERIC DEFAULT 0 NOT NULL);
CREATE TABLE `templates` (`created` TEXT DEFAULT '' NOT NULL, `description` TEXT DEFAULT '' NOT NULL, `icon` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `name` TEXT DEFAULT '' NOT NULL, `os` TEXT DEFAULT '' NOT NULL, `owner` TEXT DEFAULT '' NOT NULL, `shared` BOOLEAN DEFAULT FALSE NOT NULL, `updated` TEXT DEFAULT '' NOT NULL);
CREATE TABLE `logs` (`created` TEXT DEFAULT '' NOT NULL, `end` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `log` TEXT DEFAULT '' NOT NULL, `range` TEXT DEFAULT '' NOT NULL, `start` TEXT DEFAULT '' NOT NULL, `status` TEXT DEFAULT '' NOT NULL, `template` TEXT DEFAULT '' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL, `user` TEXT DEFAULT '' NOT NULL);
CREATE TABLE `vms` (`cpu` NUMERIC DEFAULT 0 NOT NULL, `created` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `ip` TEXT DEFAULT '' NOT NULL, `isRouter` BOOLEAN DEFAULT FALSE NOT NULL, `name` TEXT DEFAULT '' NOT NULL, `poweredOn` BOOLEAN DEFAULT FALSE NOT NULL, `proxmoxID` NUMERIC DEFAULT 0 NOT NULL, `ram` NUMERIC DEFAULT 0 NOT NULL, `range` TEXT DEFAULT '' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL);
CREATE TABLE `blueprints` (`blueprintID` TEXT DEFAULT '' NOT NULL, `created` TEXT DEFAULT '' NOT NULL, `description` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `name` TEXT DEFAULT '' NOT NULL, `owner` TEXT DEFAULT '' NOT NULL, `sharedGroups` JSON DEFAULT '[]' NOT NULL, `sharedUsers` JSON DEFAULT '[]' NOT NULL, `thumbnail` TEXT DEFAULT '' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL, "version" TEXT DEFAULT '' NOT NULL, "tags" JSON DEFAULT NULL, "min_lanista_version" TEXT DEFAULT '' NOT NULL, "lastInstallStatus" TEXT DEFAULT '' NOT NULL, "lastInstallError" TEXT DEFAULT '' NOT NULL, "lastInstalledAt" TEXT DEFAULT '' NOT NULL, "blueprintDirPath" TEXT DEFAULT '' NOT NULL, "source" TEXT DEFAULT '' NOT NULL, "sourceBlueprintID" TEXT DEFAULT '' NOT NULL, "blueprint_path" TEXT DEFAULT '' NOT NULL, "config_path" TEXT DEFAULT '' NOT NULL, "requirements_yaml" TEXT DEFAULT '' NOT NULL);
CREATE TABLE `sources` (`authors` JSON DEFAULT NULL, `created` TEXT DEFAULT '' NOT NULL, `description` TEXT DEFAULT '' NOT NULL, `homepage` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `lastSyncError` TEXT DEFAULT '' NOT NULL, `lastSyncStatus` TEXT DEFAULT '' NOT NULL, `lastSyncedAt` TEXT DEFAULT '' NOT NULL, `license` TEXT DEFAULT '' NOT NULL, `name` TEXT DEFAULT '' NOT NULL, `owner` TEXT DEFAULT '' NOT NULL, `ref` TEXT DEFAULT '' NOT NULL, `sourceID` TEXT DEFAULT '' NOT NULL, `type` TEXT DEFAULT '' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL, `url` TEXT DEFAULT '' NOT NULL);
CREATE TABLE `source_artifacts` (`created` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `kind` TEXT DEFAULT '' NOT NULL, `name` TEXT DEFAULT '' NOT NULL, `source` TEXT DEFAULT '' NOT NULL, `version` TEXT DEFAULT '' NOT NULL);
CREATE TABLE `range_links` (`allow_in_testing` BOOLEAN DEFAULT FALSE NOT NULL, `approved_a` BOOLEAN DEFAULT FALSE NOT NULL, `approved_b` BOOLEAN DEFAULT FALSE NOT NULL, `created` TEXT DEFAULT '' NOT NULL, `created_by` TEXT DEFAULT '' NOT NULL, `description` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `range_a` TEXT DEFAULT '' NOT NULL, `range_b` TEXT DEFAULT '' NOT NULL, `rules` JSON DEFAULT NULL, `updated` TEXT DEFAULT '' NOT NULL);
CREATE TABLE `golden_ranges` (`config` TEXT DEFAULT '' NOT NULL, `created` TEXT DEFAULT '' NOT NULL, `created_by` TEXT DEFAULT '' NOT NULL, `description` TEXT DEFAULT '' NOT NULL, `error` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `name` TEXT DEFAULT '' NOT NULL, `source_range` TEXT DEFAULT '' NOT NULL, `status` TEXT DEFAULT '' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL, `vms` JSON DEFAULT NULL, `warnings` JSON DEFAULT NULL);
CREATE TABLE `exercises` (`created` TEXT DEFAULT '' NOT NULL, `definition` JSON DEFAULT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `name` TEXT DEFAULT '' NOT NULL, `ranges` JSON DEFAULT '[]' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL);
CREATE TABLE `exercise_submissions` (`created` TEXT DEFAULT '' NOT NULL, `exercise` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `kind` TEXT DEFAULT '' NOT NULL, `objective` TEXT DEFAULT '' NOT NULL, `range` TEXT DEFAULT '' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL, `user` TEXT DEFAULT '' NOT NULL);
CREATE TABLE `tailnets` (`api_key` TEXT DEFAULT '' NOT NULL, `created` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `name` TEXT DEFAULT '' NOT NULL, `port` NUMERIC DEFAULT 0 NOT NULL, `ranges` JSON DEFAULT '[]' NOT NULL, `services` JSON DEFAULT NULL, `shared` BOOLEAN DEFAULT FALSE NOT NULL, `updated` TEXT DEFAULT '' NOT NULL, `url` TEXT DEFAULT '' NOT NULL);
CREATE TABLE `antisandbox` (`created` TEXT DEFAULT '' NOT NULL, `error` TEXT DEFAULT '' NOT NULL, `hardware` TEXT DEFAULT '' NOT NULL, `id` TEXT PRIMARY KEY DEFAULT ('r'||lower(hex(randomblob(7)))) NOT NULL, `notes` JSON DEFAULT NULL, `profile` TEXT DEFAULT '' NOT NULL, `range` TEXT DEFAULT '' NOT NULL, `remaining` JSON DEFAULT NULL, `seed` NUMERIC DEFAULT 0 NOT NULL, `state` TEXT DEFAULT '' NOT NULL, `step` TEXT DEFAULT '' NOT NULL, `updated` TEXT DEFAULT '' NOT NULL, `vm` TEXT DEFAULT '' NOT NULL, `vmid` NUMERIC DEFAULT 0 NOT NULL);
CREATE UNIQUE INDEX `idx_externalAuths_record_provider` ON `_externalAuths` (
  `collectionRef`,
  `recordRef`,
  `provider`
);
CREATE UNIQUE INDEX `idx_externalAuths_collection_provider` ON `_externalAuths` (
  `collectionRef`,
  `provider`,
  `providerId`
);
CREATE UNIQUE INDEX `idx_tokenKey__pb_users_auth_` ON `users` (`tokenKey`);
CREATE UNIQUE INDEX `idx_email__pb_users_auth_` ON `users` (`email`) WHERE `email` != '';
CREATE UNIQUE INDEX `idx_ranges_rangeID_unique` ON `ranges` (`rangeID`);
CREATE UNIQUE INDEX `idx_ranges_rangeNumber_unique` ON `ranges` (`rangeNumber`);
CREATE UNIQUE INDEX `idx_source_artifacts_unique` ON `source_artifacts` (
  `source`,
  `kind`,
  `name`
);
CREATE UNIQUE INDEX `idx_blueprints_blueprintID_unique` ON `blueprints` (`blueprintID`);
CREATE UNIQUE INDEX `idx_blueprints_source_sub_unique` ON `blueprints` (
  `source`,
  `sourceBlueprintID`
) WHERE source != '';
CREATE UNIQUE INDEX `idx_sources_sourceID_unique` ON `sources` (`sourceID`);
CREATE UNIQUE INDEX `idx_golden_ranges_name` ON `golden_ranges` (`name`);
CREATE UNIQUE INDEX `idx_exercises_name` ON `exercises` (`name`);
CREATE UNIQUE INDEX `idx_exercise_once` ON `exercise_submissions` (
  `exercise`,
  `range`,
  `objective`,
  `kind`
) WHERE kind != 'wrong';
CREATE UNIQUE INDEX `idx_tailnets_name` ON `tailnets` (`name`);
CREATE UNIQUE INDEX `idx_tailnets_port` ON `tailnets` (`port`);
CREATE UNIQUE INDEX `idx_antisandbox_vmid` ON `antisandbox` (`vmid`);
