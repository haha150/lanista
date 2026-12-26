//! `http_proxy` in config.yml: the way to the internet in networks that only allow it through a web proxy.

use crate::Config;
use anyhow::{Context, ensure};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::OnceLock;
use std::time::Duration;

/// Never through the proxy: this server, the ranges, the routers and the VPN.
const DIRECT: [&str; 6] = [
    "localhost",
    "127.0.0.1",
    "::1",
    "10.0.0.0/8",
    "192.0.2.0/24",
    "198.51.100.0/24",
];
/// The same for `ureq`, which does not know networks.
const DIRECT_FOR_UREQ: [&str; 3] = ["10.*", "192.0.2.*", "198.51.100.*"];

#[derive(Clone, Debug, PartialEq)]
pub struct WebProxy {
    /// `http://user:password@proxy.example.com:3128`
    pub url: String,
    pub host: String,
    pub port: u16,
    /// The value of the header `Proxy-Authorization`; empty when it wants no login.
    pub login: String,
    direct: Vec<String>,
}

static ACTIVE: OnceLock<WebProxy> = OnceLock::new();

/// Checks an address. Programs understand different things, so only the form that all of them know is allowed.
pub fn check(url: &str) -> anyhow::Result<()> {
    parse(url, Vec::new()).map(drop)
}

fn parse(url: &str, direct: Vec<String>) -> anyhow::Result<WebProxy> {
    let what = "http_proxy must look like http://proxy.example.com:3128 or http://user:password@proxy.example.com:3128";
    let rest = url.strip_prefix("http://").context(what)?;
    ensure!(
        !rest.trim_end_matches('/').contains(['/', '?', '#'])
            && !url.contains(|c: char| c.is_whitespace() || c.is_control() || "'\"\\".contains(c)),
        "{what}. Write special characters in the password as %40 for @, %2F for / and so on"
    );
    let proxy = ureq::Proxy::new(url).ok().context(what)?;
    let host = proxy.host().trim_matches(['[', ']']).to_owned();
    ensure!(!host.is_empty(), what);
    let login = proxy.username().map(|user| {
        let text = format!("{user}:{}", proxy.password().unwrap_or_default());
        format!("Basic {}", BASE64_STANDARD.encode(text))
    });
    // Without a port, programs disagree: some take 80, some 1080, some 3128
    let has_port = rest
        .trim_end_matches('/')
        .rsplit('@')
        .next()
        .and_then(|address| address.rsplit_once(':'))
        .is_some_and(|(_, port)| port.parse::<u16>().is_ok_and(|p| p > 0));
    ensure!(has_port, "{what}. The port is missing");
    Ok(WebProxy {
        url: url.trim_end_matches('/').to_owned(),
        host,
        port: proxy.port(),
        login: login.unwrap_or_default(),
        direct,
    })
}

impl WebProxy {
    /// None when config.yml has no proxy.
    pub fn from(config: &Config) -> anyhow::Result<Option<Self>> {
        if config.http_proxy.is_empty() {
            return Ok(None);
        }
        let mut direct: Vec<String> = DIRECT.map(str::to_owned).into();
        let proxmox = url::Url::parse(&config.proxmox_url).ok();
        let own = [
            config.proxmox_node.clone(),
            config.proxmox_local_ip.clone(),
            config.proxmox_public_ip.clone(),
            proxmox
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_default(),
        ];
        for name in own.into_iter().chain(config.no_proxy.iter().cloned()) {
            let name = name.trim().to_owned();
            if !name.is_empty() && !direct.contains(&name) {
                direct.push(name);
            }
        }
        parse(&config.http_proxy, direct).map(Some)
    }

    /// What programs read. Some only know the small names, some only the large ones.
    pub fn environment(&self) -> Vec<(&'static str, String)> {
        let direct = self.direct.join(",");
        ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY"]
            .map(|name| (name, self.url.clone()))
            .into_iter()
            .chain(["no_proxy", "NO_PROXY"].map(|name| (name, direct.clone())))
            .collect()
    }

    /// A connection through the proxy.
    fn tunnel(&self, host: &str, port: u16, max: Duration) -> anyhow::Result<TcpStream> {
        let addresses = (self.host.as_str(), self.port).to_socket_addrs()?;
        let mut stream = addresses
            .into_iter()
            .find_map(|a| TcpStream::connect_timeout(&a, max).ok())
            .context("no connection to the proxy")?;
        stream.set_read_timeout(Some(max))?;
        stream.set_write_timeout(Some(max))?;
        stream.write_all(self.connect_request(&format!("{host}:{port}")).as_bytes())?;
        // One by one: what follows the empty line belongs to the caller
        let (mut head, mut byte) = (Vec::new(), [0]);
        while !head.ends_with(b"\r\n\r\n") {
            ensure!(head.len() < 16 << 10, "the answer of the proxy is too long");
            stream.read_exact(&mut byte)?;
            head.push(byte[0]);
        }
        check_answer(&head)?;
        Ok(stream)
    }

    /// Asks for a connection to `target`, a name and a port.
    pub fn connect_request(&self, target: &str) -> String {
        let login = match self.login.as_str() {
            "" => String::new(),
            login => format!("Proxy-Authorization: {login}\r\n"),
        };
        format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n{login}\r\n")
    }

    fn for_ureq(&self) -> Option<ureq::Proxy> {
        let mut builder = ureq::Proxy::builder(ureq::ProxyProtocol::Http)
            .host(&self.host)
            .port(self.port);
        let plain = ureq::Proxy::new(&self.url).ok()?;
        if let Some(user) = plain.username() {
            builder = builder
                .username(user)
                .password(plain.password().unwrap_or_default());
        }
        let own = self.direct.iter().map(String::as_str);
        for name in own.chain(DIRECT_FOR_UREQ) {
            builder = builder.no_proxy(name);
        }
        builder.build().ok()
    }
}

/// Makes this program and what it starts use the proxy of the configuration.
pub fn activate(config: &Config) -> anyhow::Result<()> {
    if let Some(proxy) = WebProxy::from(config)? {
        let _ = ACTIVE.set(proxy);
    }
    Ok(())
}

/// The environment for programs. Empty without a proxy in the configuration: then they get that of this program.
pub fn environment() -> Vec<(&'static str, String)> {
    ACTIVE.get().map(WebProxy::environment).unwrap_or_default()
}

/// Whether the proxy has made the connection.
pub fn check_answer(head: &[u8]) -> anyhow::Result<()> {
    let head = String::from_utf8_lossy(head);
    let first = head.lines().next().unwrap_or_default();
    let status = first.split(' ').nth(1).unwrap_or_default();
    ensure!(status.starts_with('2'), "the proxy refuses it: {first}");
    Ok(())
}

/// Connects to a server on the internet, through the proxy of the configuration when there is one.
pub fn connect(host: &str, port: u16, max: Duration) -> anyhow::Result<TcpStream> {
    if let Some(proxy) = ACTIVE.get() {
        return proxy.tunnel(host, port, max);
    }
    let stream = (host, port)
        .to_socket_addrs()?
        .find_map(|a| TcpStream::connect_timeout(&a, max).ok())
        .context("no connection")?;
    stream.set_read_timeout(Some(max))?;
    stream.set_write_timeout(Some(max))?;
    Ok(stream)
}

/// For requests to the internet: the proxy of the configuration, else the one of the environment.
pub fn for_ureq() -> Option<ureq::Proxy> {
    match ACTIVE.get() {
        Some(proxy) => proxy.for_ureq(),
        None => ureq::Proxy::try_from_env(),
    }
}

/// The proxy that the person at the terminal uses, when Lanista can use it too.
pub fn from_environment(env: impl Fn(&str) -> Option<String>) -> Option<String> {
    ["https_proxy", "HTTPS_PROXY", "http_proxy", "HTTP_PROXY"]
        .into_iter()
        .filter_map(env)
        .find(|url| check(url).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for good in [
            "http://proxy:3128",
            "http://proxy.example.com:8080/",
            "http://a:b%40c@192.0.2.9:3128",
            "http://proxy:80",
        ] {
            check(good).unwrap_or_else(|e| panic!("{good}: {e}"));
        }
        for bad in [
            "proxy:3128",
            "https://proxy:3128",
            "socks5://proxy:1080",
            "http://proxy",
            "http://:3128",
            "http://proxy:3128/path",
            "http://pro xy:3128",
            "http://a:b'c@proxy:3128",
            "http://proxy:x",
        ] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn what_programs_get() {
        let text = "proxmox_node: pve\nproxmox_local_ip: 203.0.113.5\nhttp_proxy: http://me:p%40ss@proxy:3128\nno_proxy: [git.example.com]\n";
        let config = Config::parse(text, |_| None).unwrap();
        let proxy = WebProxy::from(&config).unwrap().unwrap();
        assert_eq!((proxy.host.as_str(), proxy.port), ("proxy", 3128));
        assert_eq!(proxy.login, "Basic bWU6cEBzcw==");
        let environment = proxy.environment();
        let get = |name| &environment.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(get("https_proxy"), "http://me:p%40ss@proxy:3128");
        assert!(get("NO_PROXY").ends_with("198.51.100.0/24,pve,203.0.113.5,git.example.com"));
        let ureq = proxy.for_ureq().unwrap();
        assert_eq!(ureq.password(), Some("p@ss"));
        for (host, direct) in [
            ("https://127.0.0.1:8006", true),
            ("https://10.2.0.5/", true),
            ("https://git.example.com/", true),
            ("https://github.com/", false),
        ] {
            assert_eq!(ureq.is_no_proxy(&host.parse().unwrap()), direct, "{host}");
        }
        assert!(Config::parse("http_proxy: proxy:3128", |_| None).is_err());
        assert_eq!(WebProxy::from(&Config::default()).unwrap(), None);
    }

    #[test]
    fn a_tunnel() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            ["200 OK\r\n\r\nhi", "403 Forbidden\r\n\r\n"].map(|answer| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0; 1024];
                let n = stream.read(&mut request).unwrap();
                stream
                    .write_all(format!("HTTP/1.1 {answer}").as_bytes())
                    .unwrap();
                String::from_utf8_lossy(&request[..n]).into_owned()
            })
        });
        let proxy = parse(&format!("http://me:pw@127.0.0.1:{port}"), Vec::new()).unwrap();
        let open = || proxy.tunnel("github.com", 443, Duration::from_secs(5));
        let mut text = String::new();
        open().unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "hi");
        assert!(open().unwrap_err().to_string().contains("403"));
        assert_eq!(
            server.join().unwrap()[0],
            "CONNECT github.com:443 HTTP/1.1\r\nHost: github.com:443\r\nProxy-Authorization: Basic bWU6cHc=\r\n\r\n"
        );
    }

    #[test]
    fn of_the_terminal() {
        let env = |name: &str| match name {
            "https_proxy" => Some("socks5://x:1".to_owned()),
            "HTTP_PROXY" => Some("http://x:1".to_owned()),
            _ => None,
        };
        assert_eq!(from_environment(env).as_deref(), Some("http://x:1"));
        assert_eq!(from_environment(|_| None), None);
    }
}
