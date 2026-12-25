# L2 test image: a Debian 13 "router" like the one Lanista deploys, with Ansible to run tasks locally.
FROM debian:13-slim
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      python3 python3-pip python3-venv iptables iproute2 wireguard-tools curl ca-certificates gnupg \
      procps kmod jq netcat-openbsd sudo systemd-sysv iputils-ping conntrack \
      ifupdown dnsmasq-base \
    && rm -rf /var/lib/apt/lists/* \
    && python3 -m venv /opt/ansible && /opt/ansible/bin/pip install -q ansible-core==2.18.20 \
    && ln -s /opt/ansible/bin/ansible* /usr/local/bin/ \
    && ansible-galaxy collection install -p /usr/share/ansible/collections community.general:==13.5.2 ansible.windows:==3.9.2 \
    && update-alternatives --set iptables /usr/sbin/iptables-legacy || true
WORKDIR /work
