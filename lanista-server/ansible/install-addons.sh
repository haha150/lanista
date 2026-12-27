#!/bin/sh
# Installs the collections and roles in ansible/addons into ANSIBLE_HOME, without a connection. Those that are there in the
# right version stay as they are.
set -e
cd "$(dirname "$0")/addons"
# ansible-galaxy keeps an old version of a role, unless it is told not to
ansible-galaxy role install --force -r requirements.yml
ansible-galaxy collection install --offline -r requirements.yml
