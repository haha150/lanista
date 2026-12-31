# L2 test image: a Debian 13 "router" like the one Lanista deploys, with Ansible to run tasks locally.
FROM debian:13-slim
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      python3 python3-pip python3-venv iptables iproute2 wireguard-tools curl ca-certificates gnupg \
      procps kmod jq netcat-openbsd sudo systemd-sysv iputils-ping conntrack \
      ifupdown dnsmasq-base git \
    && rm -rf /var/lib/apt/lists/* \
    && python3 -m venv /opt/ansible && /opt/ansible/bin/pip install -q ansible-core==2.18.20 \
    && ln -s /opt/ansible/bin/ansible* /usr/local/bin/ \
    && python3 -m venv /usr/local/lib/lanista/ansible \
    && /usr/local/lib/lanista/ansible/bin/pip install -q ansible-core==2.22.1 \
    && { update-alternatives --set iptables /usr/sbin/iptables-legacy || true; }
# From Galaxy, or from GitHub when Galaxy does not answer
RUN cd /usr/share && mkdir -p ansible/collections \
    && { ansible-galaxy collection install -p ansible/collections community.general:==13.5.2 ansible.windows:==3.9.2 \
      || ansible-galaxy collection install --no-deps -p ansible/collections \
           git+https://github.com/ansible-collections/community.general,13.5.2 \
           git+https://github.com/ansible-collections/ansible.windows,3.9.2; }
WORKDIR /work
