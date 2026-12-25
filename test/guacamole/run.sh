#!/usr/bin/env bash
# Tests the sync with a real Guacamole: permissions, live and shared sessions (make test-guacamole).
set -euo pipefail
cd "$(dirname "$0")/../.."
name=lanista-guacamole-test-$$
tmp=$(mktemp -d)
cleanup() {
  docker rm -fv "$name-web" "$name-guacd" "$name-db" "$name-ssh" >/dev/null 2>&1 || true
  docker network rm "$name" >/dev/null 2>&1 || true
  rm -rf "$tmp"
}
trap cleanup EXIT
docker network create "$name" >/dev/null
docker run --rm guacamole/guacamole:1.6.0 /opt/guacamole/bin/initdb.sh --postgresql | sed "s/'guacadmin'/'lanista-sync'/g" >"$tmp/init.sql"
chmod 755 "$tmp" && chmod 644 "$tmp/init.sql"
docker run -d --name "$name-db" --network "$name" -e POSTGRES_USER=guac -e POSTGRES_PASSWORD=test -e POSTGRES_DB=guac \
  -v "$tmp/init.sql:/docker-entrypoint-initdb.d/init.sql:ro" postgres:17-alpine >/dev/null
docker run -d --name "$name-guacd" --network "$name" guacamole/guacd:1.6.0 >/dev/null
docker run -d --name "$name-ssh" --network "$name" debian:trixie-slim sh -c 'apt-get update -qq && apt-get install -y -qq openssh-server >/dev/null &&
  useradd -m -s /bin/bash u && echo u:pw | chpasswd && mkdir -p /run/sshd && exec /usr/sbin/sshd -D' >/dev/null
docker run -d --name "$name-web" --network "$name" -p 127.0.0.1::8080 -e GUACD_HOSTNAME="$name-guacd" \
  -e POSTGRESQL_HOSTNAME="$name-db" -e POSTGRESQL_DATABASE=guac -e POSTGRESQL_USERNAME=guac -e POSTGRESQL_PASSWORD=test \
  -e HTTP_AUTH_ENABLED=true -e HTTP_AUTH_HEADER=X-Test-User -e BAN_ENABLED=false guacamole/guacamole:1.6.0 >/dev/null
url="http://$(docker port "$name-web" 8080/tcp)"
ready() {
  curl -fsS -X POST -H 'X-Test-User: lanista-sync' -H 'Content-Type: application/x-www-form-urlencoded' "$url/guacamole/api/tokens" >/dev/null 2>&1 &&
    docker exec "$name-ssh" bash -c 'exec 3<>/dev/tcp/127.0.0.1/22' 2>/dev/null
}
for _ in $(seq 90); do ready && break; sleep 1; done
ready || { docker logs --tail 30 "$name-web"; docker logs --tail 10 "$name-ssh"; echo "Guacamole did not start"; exit 1; }
export GUACAMOLE_TEST_URL=$url GUACAMOLE_TEST_HEADER=X-Test-User GUACAMOLE_TEST_SSH="$name-ssh"
cargo test --locked -p lanista-api with_a_real_guacamole -- --nocapture 2>&1 | scripts/one-test.sh
