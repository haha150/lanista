# Written by Lanista: GitLab's configuration. What belongs into its database is in settings.rb.
# The values that differ between servers come from the container's environment, so no secret is in here.
address = ENV.fetch('LANISTA_ADDRESS')
url = ENV.fetch('LANISTA_GIT_URL').chomp('/')

# People reach GitLab through Lanista, which has the certificate. Only Lanista may say who the client is.
external_url url
letsencrypt['enable'] = false
gitlab_rails['nginx']['listen_port'] = 80
gitlab_rails['nginx']['listen_https'] = false
gitlab_rails['nginx']['client_max_body_size'] = '0' # big pushes
gitlab_rails['nginx']['hsts_max_age'] = 0 # browsers would apply it to all ports of the server, also those without TLS
gitlab_rails['nginx']['real_ip_trusted_addresses'] = [address]
gitlab_rails['nginx']['real_ip_header'] = 'X-Forwarded-For'
gitlab_rails['nginx']['real_ip_recursive'] = 'on'
gitlab_rails['trusted_proxies'] = [address]
# Without the part after "?": Lanista's sign-in tokens are there
nginx['log_format'] = '$remote_addr - $remote_user [$time_local] "$request_method $uri $server_protocol" $status $body_bytes_sent "$http_user_agent"'

# Lanista signs people in with a signed token. Only Lanista creates the accounts, and nothing links them by email.
gitlab_rails['omniauth_enabled'] = true
gitlab_rails['omniauth_allow_single_sign_on'] = false
gitlab_rails['omniauth_block_auto_created_users'] = true
gitlab_rails['omniauth_auto_link_user'] = false
gitlab_rails['omniauth_auto_link_ldap_user'] = false
gitlab_rails['omniauth_auto_link_saml_user'] = false
gitlab_rails['omniauth_providers'] = [{
  'name' => 'jwt',
  'label' => 'Lanista',
  'args' => {
    'name' => 'jwt',
    'secret' => ENV.fetch('LANISTA_JWT_SECRET'),
    'algorithm' => 'HS256',
    'uid_claim' => 'sub',
    'required_claims' => %w[sub name email],
    'info_map' => { 'name' => 'name', 'email' => 'email' },
    'auth_url' => "#{url}/-lanista",
    'valid_within' => 60
  }
}]
gitlab_rails['gitlab_username_changing_enabled'] = false # the names are those in Lanista

# Nobody needs root's password, and nobody gets to know it
gitlab_rails['store_initial_root_password'] = false
gitlab_rails['display_initial_root_password'] = false

# No mail, and nothing goes to GitLab or other companies
gitlab_rails['gitlab_email_enabled'] = false
gitlab_rails['smtp_enable'] = false
gitlab_rails['usage_ping_enabled'] = false
gitlab_rails['initial_gitlab_product_usage_data'] = false

# Not needed here
registry['enable'] = false
gitlab_pages['enable'] = false
gitlab_kas['enable'] = false
gitlab_rails['gitlab_kas_enabled'] = false
prometheus_monitoring['enable'] = false
puma['exporter_enabled'] = false
sidekiq['metrics_enabled'] = false

# Less memory: https://docs.gitlab.com/omnibus/settings/memory_constrained_envs/
puma['worker_processes'] = 2
sidekiq['concurrency'] = 10
gitlab_rails['env'] = { 'MALLOC_CONF' => 'dirty_decay_ms:1000,muzzy_decay_ms:1000' }
gitaly['env'] = {
  'MALLOC_CONF' => 'dirty_decay_ms:1000,muzzy_decay_ms:1000',
  'GITALY_COMMAND_SPAWN_MAX_PARALLEL' => '2'
}
gitaly['configuration'] = {
  concurrency: [
    { rpc: '/gitaly.SmartHTTPService/PostReceivePack', max_per_repo: 3 }
  ]
}
