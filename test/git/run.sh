#!/usr/bin/env bash
# Tests accounts, groups and sign-in with a real GitLab (make test-git), with the image and settings of the playbook.
# GitLab needs 5 GB of memory and some minutes to start.
set -euo pipefail
cd "$(dirname "$0")/../.."
tasks=lanista-server/ansible/range-management/tasks/lanista/git
name=lanista-git-test-$$
tmp=$(mktemp -d)
d() { docker compose -p "$name" -f "$tmp/compose.yml" -f "$tmp/test.yml" "$@"; }
cleanup() {
  d down -v --timeout 5 >/dev/null 2>&1 || true
  rm -rf "$tmp"
}
trap cleanup EXIT
image=$(sed -n 's/^git_image: //p' $tasks/images.yml)
sed "s,{{ git_image }},$image,; s/{{ lookup.*}}/test/" $tasks/templates/compose.yml.j2 >"$tmp/compose.yml"
cp $tasks/files/gitlab.rb "$tmp/"
secret=$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')
printf '%s\n' LANISTA_GIT_URL=https://lab.invalid:8082/ "LANISTA_JWT_SECRET=$secret" >"$tmp/gitlab.env"
# A port and volumes of its own; the requests come from Docker's network here
cat >"$tmp/test.yml" <<'EOF'
services:
  gitlab:
    restart: !override "no"
    network_mode: !reset null
    ports: ["127.0.0.1::80"]
    environment: {LANISTA_ADDRESS: 172.16.0.0/12}
    volumes: !override ["./gitlab.rb:/etc/gitlab/gitlab.rb:ro"]
EOF
d up -d --quiet-pull
fail() { d logs --no-color --tail 40; echo "GitLab does not work"; exit 1; }
for i in $(seq 180); do
  d exec -T gitlab curl -fsS -m 5 http://127.0.0.1/-/readiness >/dev/null 2>&1 && break
  [[ $i -lt 180 ]] || fail
  sleep 4
done
GIT_TEST_TOKEN=$({ echo "current_token = ''"; cat $tasks/files/settings.rb; } |
  d exec -T gitlab gitlab-rails runner - | tail -1 | sed -n 's/.*"token":"\([^"]*\)".*/\1/p')
[[ -n $GIT_TEST_TOKEN ]] || fail
GIT_TEST_ADDRESS=$(d port gitlab 80)
GIT_TEST_CONTAINER=$(d ps -q gitlab)
export GIT_TEST_TOKEN GIT_TEST_ADDRESS GIT_TEST_CONTAINER GIT_TEST_JWT_SECRET=$secret
cargo test --locked -p lanista-api with_a_real_gitlab -- --nocapture 2>&1 | scripts/one-test.sh
