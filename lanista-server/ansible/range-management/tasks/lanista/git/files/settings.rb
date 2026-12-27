# The settings in GitLab's database and Lanista's token. For "gitlab-rails runner -", after a line that sets
# current_token (empty: Lanista has none). The last line it prints is JSON: changed, and token when there is a new one.
settings = ApplicationSetting.current_without_cache || ApplicationSetting.create_from_defaults
settings.assign_attributes(
  # Lanista creates the accounts and signs people in
  signup_enabled: false,
  password_authentication_enabled_for_web: false,
  password_authentication_enabled_for_git: false, # tokens still work
  admin_mode: false, # it asks for a password
  require_personal_access_token_expiry: false,
  user_oauth_applications: false, # other programs use tokens
  dynamic_client_registration_enabled: false,
  mcp_server_enabled: false,
  # Nobody sees anything without signing in
  restricted_visibility_levels: [Gitlab::VisibilityLevel::PUBLIC],
  default_project_visibility: Gitlab::VisibilityLevel::PRIVATE,
  default_group_visibility: Gitlab::VisibilityLevel::PRIVATE,
  default_snippet_visibility: Gitlab::VisibilityLevel::PRIVATE,
  # Lanista only sees HTTPS
  enabled_git_access_protocol: 'http',
  user_show_add_ssh_key_message: false,
  # Groups come from Lanista. Developers create projects in them, push and merge, but do not rewrite or delete the main branch.
  can_create_group: false,
  default_project_creation: Gitlab::Access::DEVELOPER_PROJECT_ACCESS,
  default_branch_protection: Gitlab::Access::PROTECTION_DEV_CAN_PUSH,
  default_branch_protection_defaults: Gitlab::Access::BranchProtection.protection_partial
    .merge(allowed_to_merge: [{ access_level: Gitlab::Access::DEVELOPER }]).deep_stringify_keys,
  # Hooks and copies of other repositories must not lead into the server's own network
  allow_local_requests_from_web_hooks_and_services: false,
  allow_local_requests_from_system_hooks: false,
  import_sources: %w[git gitlab_project],
  bulk_import_enabled: false,
  # Nothing goes to GitLab or other companies
  usage_ping_enabled: false,
  usage_ping_generation_enabled: false,
  include_optional_metrics_in_service_ping: false,
  gitlab_product_usage_data_enabled: false,
  version_check_enabled: false,
  update_runner_versions_enabled: false,
  product_analytics_enabled: false,
  snowplow_enabled: false,
  gravatar_enabled: false,
  prometheus_metrics_enabled: false,
  # No advertising
  whats_new_variant: 'disabled',
  hide_third_party_offers: true,
  help_page_hide_commercial_content: true,
  show_migrate_from_jenkins_banner: false,
  auto_devops_enabled: false # it needs runners, which Lanista does not install
)
changed = settings.changed?
settings.save!

root = User.find_by!(username: 'root')
tokens = root.personal_access_tokens
token = PersonalAccessToken.find_by_token(current_token) if current_token.present?
new_token = nil
unless token&.active? && token.user == root && token.scopes.map(&:to_s).include?('api') && token.expires_at.nil?
  token = tokens.create!(name: 'lanista', scopes: ['api'], expires_at: nil)
  new_token = token.token
end
old = tokens.active.where(name: 'lanista').where.not(id: token.id).to_a
old.each(&:revoke!)

# GitLab's web server keeps the settings in memory for a minute. Lanista's first groups must not get the old ones.
sleep 61 if changed

puts({ changed: changed || new_token.present? || old.any?, token: new_token }.to_json)
