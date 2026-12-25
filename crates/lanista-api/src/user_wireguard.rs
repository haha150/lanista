//! The WireGuard configuration of users.

use crate::app::App;
use crate::models::User;
use anyhow::Context;

pub fn config_for_user(app: &App, user: &User) -> anyhow::Result<String> {
    let key = |name: String| -> anyhow::Result<String> {
        let path = format!("/etc/wireguard/{name}");
        let text = std::fs::read_to_string(app.host_path(&path));
        Ok(text
            .with_context(|| format!("open {path}"))?
            .trim()
            .to_owned())
    };
    let server_key = key("server-public-key".into())?;
    let client_key = key(format!("{}-client-private-key", user.user_id()))?;
    // The server itself, and the ranges
    let mut allowed = "198.51.100.1/32".to_owned();
    for range in crate::range_access::accessible_ranges(app, user)? {
        allowed += &format!(",10.{}.0.0/16", range.range_number);
    }
    let (config, number) = (app.config(), user.user_number());
    let (ip, port) = (&config.proxmox_public_ip, config.wireguard_port);
    Ok(format!(
        "[Interface]
PrivateKey = {client_key}
Address = 198.51.100.{number}/32

[Peer]
PublicKey = {server_key}
Endpoint = {ip}:{port}
AllowedIPs = {allowed}
PersistentKeepalive = 25
"
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn config() {
        let t = crate::app::testing::app("proxmox_public_ip: 203.0.113.5\n");
        let (user, _) = t.user("JD", 7, false);
        assert!(super::config_for_user(&t, &user).is_err());
        std::fs::create_dir_all(t.host_path("/etc/wireguard")).unwrap();
        for (name, key) in [
            ("server-public-key", "PUB=\n"),
            ("JD-client-private-key", "KEY=\n"),
        ] {
            std::fs::write(t.host_path("/etc/wireguard").join(name), key).unwrap();
        }
        assert_eq!(
            super::config_for_user(&t, &user).unwrap(),
            "[Interface]\nPrivateKey = KEY=\nAddress = 198.51.100.7/32\n\n[Peer]\nPublicKey = PUB=\n\
             Endpoint = 203.0.113.5:51820\nAllowedIPs = 198.51.100.1/32,10.7.0.0/16\nPersistentKeepalive = 25\n"
        );
    }
}
