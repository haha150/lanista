# The programs that the Lanista server and its dynamic inventory use, without Proxmox. See README.md.
FROM debian:13-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
      ansible-core ca-certificates git iproute2 iptables openssh-client openssl passwd procps python3 python3-cryptography python3-yaml sqlite3 util-linux \
      xz-utils \
    && rm -rf /var/lib/apt/lists/*
