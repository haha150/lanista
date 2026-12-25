#!/usr/bin/python
"""Stands in for community.proxmox.proxmox_nic: adds the interface to the fake Proxmox (see ../fake-curl)."""
import json
import subprocess

from ansible.module_utils.basic import AnsibleModule

STATE = "/tmp/fake/state.json"


def main():
    module = AnsibleModule(argument_spec={
        "api_token_secret": {"no_log": True}, "tag": {"type": "int"},
        **{name: {} for name in ("api_user", "api_token_id", "api_host", "validate_certs", "vmid", "interface", "bridge")}})
    with open(STATE, encoding="utf-8") as f:
        config = json.load(f)
    tag, net = module.params["tag"], module.params["interface"]
    assert net not in config
    mac = f"BC:24:11:00:00:{tag:02X}"
    config[net] = f"virtio={mac},bridge={module.params['bridge']},tag={tag}"
    with open(STATE, "w", encoding="utf-8") as f:
        json.dump(config, f)
    subprocess.run(["ip", "link", "add", f"vlan{tag}", "address", mac, "type", "dummy"], check=True)
    module.exit_json(changed=True)


if __name__ == "__main__":
    main()
