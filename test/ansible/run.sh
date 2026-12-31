#!/usr/bin/env bash
# L2: run Lanista Ansible task suites in a privileged Debian container.
#
# Each suite is a directory test/ansible/<suite>/ containing:
#   converge.yml  applies the tasks under test (run twice: the 2nd run must report changed=0)
#   verify.yml    asserts the resulting state (iptables rules, files, interfaces, ...)
#   cleanup.yml   optional: the feature's "off" path; verify_cleanup.yml then asserts nothing is left
#
# Usage: bash test/ansible/run.sh [suite]
#   ANSIBLE=2.18 uses the older version, which ranges can choose and Debian 12 has
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
IMAGE="lanista-ansible-test:latest"
ONLY="${1:-}"

docker build -q -t "${IMAGE}" "${ROOT}/test/ansible" >/dev/null

suites=()
for d in "${ROOT}"/test/ansible/*/; do
  [[ -f "${d}converge.yml" ]] || continue
  name="$(basename "${d}")"
  [[ -z "${ONLY}" || "${ONLY}" == "${name}" ]] && suites+=("${name}")
done
[[ ${#suites[@]} -gt 0 ]] || { echo "no suites found"; exit 0; }

pass=0; fail=0
for s in "${suites[@]}"; do
  echo "=== suite ${s}"
  script='set -e
cd /work/test/ansible/'"${s}"'
export ANSIBLE_ROLES_PATH=/work/lanista-server/ansible/range-management/roles ANSIBLE_HOME=/tmp/ah ANSIBLE_STDOUT_CALLBACK=default ANSIBLE_LOCALHOST_WARNING=False
if [ "${ANSIBLE:-}" != 2.18 ]; then export PATH=/usr/local/lib/lanista/ansible/bin:$PATH ANSIBLE_ALLOW_BROKEN_CONDITIONALS=true; fi
ansible --version | head -1
run() { ansible-playbook -c local -i localhost, -e lanista_repo=/work "$@"; }
run converge.yml
out=$(run converge.yml); echo "$out" | tail -n 4
recap=$(echo "$out" | grep -E "ok=[0-9]+ +changed=")
if [ -z "$recap" ] || echo "$recap" | grep -Evq "changed=0 .*failed=0"; then echo "IDEMPOTENCE FAILURE: second converge changed something"; exit 1; fi
run verify.yml
if [ -f cleanup.yml ]; then run cleanup.yml; run verify_cleanup.yml; fi'
  # The volume is for suites with Docker inside: overlay2 does not work on the container's own overlay
  if docker run --rm -e ANSIBLE="${ANSIBLE:-}" --privileged --cgroupns=host -v /var/lib/docker -v "${ROOT}:/work:ro" "${IMAGE}" bash -c "${script}"; then
    echo "ok   ${s}"; pass=$((pass+1))
  else
    echo "FAIL ${s}"; fail=$((fail+1))
  fi
done
echo "${pass} passed, ${fail} failed"
[[ ${fail} -eq 0 ]]
