#!/usr/bin/env bash
# Tests accounts, groups and sign-in with a real Forgejo (make test-git), with the image and settings of the playbook.
set -euo pipefail
cd "$(dirname "$0")/../.."
tasks=lanista-server/ansible/range-management/tasks/lanista/git
name=lanista-git-test-$$
tmp=$(mktemp -d)
cleanup() {
  docker rm -fv "$name" >/dev/null 2>&1 || true
  rm -rf "$tmp"
}
trap cleanup EXIT
image=$(sed -n 's/^git_image: //p' $tasks/images.yml)
# The settings; the requests come from Docker's network here
sed -n 's/^      \(FORGEJO__[A-Za-z_]*\): "\{0,1\}\([^"#]*[^"# ]\)"\{0,1\}.*/\1=\2/p' $tasks/templates/compose.yml.j2 |
  sed 's,192.0.2.254/32,172.16.0.0/12,' >"$tmp/env"
grep -q TRUSTED_PROXIES=172 "$tmp/env"
printf '%s\n' FORGEJO__security__REVERSE_PROXY_AUTHENTICATION_USER=X-Lanista-Test FORGEJO__server__ROOT_URL=https://lab.invalid:8082/ >>"$tmp/env"
docker run -d --name "$name" --env-file "$tmp/env" -p 127.0.0.1::3000 "$image" >/dev/null
address=$(docker port "$name" 3000/tcp)
for _ in $(seq 60); do curl -fsS "http://$address/api/healthz" >/dev/null 2>&1 && break; sleep 1; done
f() { docker exec "$name" forgejo admin "$@"; }
f user create --admin --username lanista-sync --email lanista-sync@lanista.invalid --random-password --must-change-password=false >/dev/null ||
  { docker logs --tail 30 "$name"; exit 1; }
f auth add-smtp --name Lanista --host 127.0.0.1 --port 1 --active=false
GIT_TEST_TOKEN=$(f user generate-access-token --username lanista-sync --token-name first \
  --scopes write:admin,write:organization,write:user,write:repository --raw | tail -1)
export GIT_TEST_TOKEN GIT_TEST_ADDRESS=$address GIT_TEST_HEADER=X-Lanista-Test GIT_TEST_CONTAINER=$name
cargo test --locked -p lanista-api with_a_real_forgejo -- --nocapture 2>&1 | scripts/one-test.sh
