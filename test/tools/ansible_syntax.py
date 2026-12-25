#!/usr/bin/env python3
"""L0: `ansible-playbook --syntax-check` for the range-management playbooks and Lanista test playbooks."""
import glob
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
VENV_BIN = os.path.join(ROOT, ".venv/bin")
PLAYBOOKS = [
    "lanista-server/ansible/range-management/lanista.yml",
    "lanista-server/ansible/range-management/testing.yml",
    "lanista-server/ansible/range-management/power.yml",
    "lanista-server/ansible/range-management/range-access.yml",
    "lanista-server/ansible/range-management/guacamole.yml",
    "test/tools/source_syntax.yml",  # lanista: roles of source/
    "test/tools/bootstrap_syntax.yml",  # lanista F7: the include_tasks-only bootstrap files
] + sorted(glob.glob(os.path.join(ROOT, "test/ansible/*/converge.yml")))


# Variables the API passes to the range playbooks (crates/lanista-api/src/ansible.rs), stubbed for a syntax check
EXTRA = [
    "-e", "@lanista-server/ansible/config.yml.example",
    "-e", "@lanista-server/ansible/server-config.yml",
    "-e", "@lanista-server/ansible/user-files/range-config.example.yml",
    "-e", "range_id=TEST range_second_octet=2 lanista_install_path=/opt/lanista lanista_cluster_mode=false username=test",
]
COLLECTIONS = os.path.join(ROOT, ".tools/collections")
ROLES = os.path.join(ROOT, ".tools/roles")


def ensure_collections(env) -> None:
    marker = os.path.join(COLLECTIONS, ".ok")
    if os.path.exists(marker):
        return
    r = subprocess.run([os.path.join(VENV_BIN, "ansible-galaxy"), "collection", "install", "-r",
                        os.path.join(ROOT, "lanista-server/ansible/requirements.yml"), "-p", COLLECTIONS],
                       capture_output=True, text=True, env=env)
    if r.returncode != 0:
        sys.exit("failed to install collections:\n" + r.stdout + r.stderr)
    r = subprocess.run([os.path.join(VENV_BIN, "ansible-galaxy"), "role", "install", "-r",
                        os.path.join(ROOT, "lanista-server/ansible/requirements.yml"), "-p", ROLES],
                       capture_output=True, text=True, env=env)
    if r.returncode != 0:
        sys.exit("failed to install roles:\n" + r.stdout + r.stderr)
    open(marker, "w").close()


def main() -> int:
    env = dict(os.environ, ANSIBLE_HOME=os.path.join(ROOT, ".tools/ansible-home"),
               ANSIBLE_COLLECTIONS_PATH=COLLECTIONS, ANSIBLE_ROLES_PATH=ROLES,
               ANSIBLE_LOCALHOST_WARNING="False", ANSIBLE_INVENTORY_UNPARSED_WARNING="False")
    ensure_collections(env)
    # lanista.yml imports a per-range playbook the API generates; provide the "no roles" variant
    fake_install = os.path.join(ROOT, ".tools/fake-install")
    os.makedirs(os.path.join(fake_install, "ranges/TEST"), exist_ok=True)
    with open(os.path.join(fake_install, "ranges/TEST/user-defined-roles.yml"), "w") as f:
        f.write("- name: No user-defined roles\n  hosts: localhost\n  gather_facts: false\n  tasks: []\n")
    extra = EXTRA + ["-e", f"lanista_install_path={fake_install}"]
    failures = 0
    for pb in PLAYBOOKS:
        path = pb if os.path.isabs(pb) else os.path.join(ROOT, pb)
        r = subprocess.run([os.path.join(VENV_BIN, "ansible-playbook"), "--syntax-check", "-i", "localhost,", *extra, path],
                           capture_output=True, text=True, env=env, cwd=ROOT)
        rel = os.path.relpath(path, ROOT)
        if r.returncode != 0:
            failures += 1
            print(f"FAIL {rel}\n    " + (r.stdout + r.stderr).strip().replace("\n", "\n    "))
        else:
            print(f"ok   {rel}")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
