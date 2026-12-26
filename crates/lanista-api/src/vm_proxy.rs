//! With `http_proxy` in config.yml, VMs reach websites through that proxy too, and need no settings for it.
//!
//! A rule of the host firewall hands connections from the NAT network to ports 80 and 443 of the internet to this
//! service. It reads which website is wanted (the `Host` of HTTP, the SNI of TLS) and asks the proxy for it. Nothing is
//! decrypted. The routers of the ranges come first, so what a range blocks does not get here.

use crate::app::App;
use crate::models::{Range, Table};
use crate::programs::run;
use crate::range_config;
use anyhow::{Context, ensure};
use lanista_core::web_proxy::{self, WebProxy};
use nix::sys::socket::{getsockopt, sockopt};
use serde_json::{Value, json};
use std::io::Cursor;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, lookup_host};
use tokio::time::timeout;
use tokio_rustls::rustls::server::Acceptor;

const IPTABLES: &str = "/usr/sbin/iptables";
const CHAIN: &str = "LANISTA_WEB_PROXY";
/// Of the host in the NAT network.
const ADDRESS: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 254);
const PORT: u16 = 8079;
/// Connected directly: they are not on the internet.
const PRIVATE: [&str; 8] = [
    "0.0.0.0/8",
    "10.0.0.0/8",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.0.2.0/24",
    "192.168.0.0/16",
    "198.51.100.0/24",
];
/// For the first bytes of a connection and for the answer of the proxy.
const PATIENCE: Duration = Duration::from_secs(20);
const MAX_START: usize = 64 << 10;
/// At once, so that one range cannot use up the files of the service.
const MAX_CONNECTIONS: usize = 4000;

/// Only the root service changes the host firewall.
pub fn start(app: &Arc<App>) {
    if !app.is_root {
        return;
    }
    let proxy = match WebProxy::from(&app.config()) {
        Ok(proxy) => proxy,
        Err(e) => return tracing::error!("{e:#}"),
    };
    if let Err(e) = remove_rules(app) {
        tracing::error!("Web proxy for VMs: {e:#}");
    }
    let Some(proxy) = proxy else { return };
    if let Err(e) = tell_proxmox(app, &proxy) {
        tracing::error!("Web proxy of Proxmox: {e:#}");
    }
    tokio::spawn(serve(app.clone(), Arc::new(proxy)));
}

/// Proxmox downloads the ISO files itself. An administrator may have given it another proxy.
fn tell_proxmox(app: &App, proxy: &WebProxy) -> anyhow::Result<()> {
    let client = app.root_proxmox()?;
    let options: Value = client.get("/cluster/options")?;
    if options["http_proxy"].as_str().is_none_or(str::is_empty) {
        client.put::<Value>("/cluster/options", json!({"http_proxy": proxy.url}))?;
    }
    Ok(())
}

fn iptables(app: &App, arguments: &[&str]) -> anyhow::Result<()> {
    let mut command = app.command(IPTABLES);
    command.args(["-w", "10", "-t", "nat"]).args(arguments);
    run(&mut command).with_context(|| format!("iptables {}", arguments.join(" ")))?;
    Ok(())
}

const JUMP: [&str; 11] = [
    "PREROUTING",
    "-s",
    "192.0.2.0/24",
    "-p",
    "tcp",
    "-m",
    "multiport",
    "--dports",
    "80,443",
    "-j",
    CHAIN,
];

/// They may be left from before the proxy was taken out of config.yml.
fn remove_rules(app: &App) -> anyhow::Result<()> {
    if iptables(app, &["-n", "-L", CHAIN]).is_err() {
        return Ok(());
    }
    for _ in 0..10 {
        if iptables(app, &[&["-D"], &JUMP[..]].concat()).is_err() {
            break; // that was the last one
        }
    }
    iptables(app, &["-F", CHAIN])?;
    iptables(app, &["-X", CHAIN])
}

fn add_rules(app: &App) -> anyhow::Result<()> {
    remove_rules(app)?;
    iptables(app, &["-N", CHAIN])?;
    for network in PRIVATE {
        iptables(app, &["-A", CHAIN, "-d", network, "-j", "RETURN"])?;
    }
    let port = PORT.to_string();
    let local = ["-A", CHAIN, "-m", "addrtype", "--dst-type", "LOCAL"];
    iptables(app, &[&local[..], &["-j", "RETURN"]].concat())?;
    let to = ["-A", CHAIN, "-p", "tcp", "-j", "REDIRECT", "--to-ports"];
    iptables(app, &[&to[..], &[&port]].concat())?;
    iptables(app, &[&["-I"], &JUMP[..]].concat())
}

async fn serve(app: Arc<App>, proxy: Arc<WebProxy>) {
    // The network of the VMs may come up after this service
    let mut told = false;
    let listener = loop {
        match TcpListener::bind((ADDRESS, PORT)).await {
            Ok(listener) => break listener,
            Err(e) if !told => {
                tracing::warn!("Web proxy for VMs: {ADDRESS}:{PORT}: {e}. Trying again");
                told = true;
            }
            Err(_) => {}
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    };
    let for_rules = app.clone();
    match tokio::task::spawn_blocking(move || add_rules(&for_rules)).await {
        Ok(Ok(())) => tracing::info!("VMs reach websites through {}:{}", proxy.host, proxy.port),
        Ok(Err(e)) => tracing::error!("Web proxy for VMs: {e:#}"),
        Err(e) => tracing::error!("Web proxy for VMs: {e}"),
    }
    let places = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
    loop {
        let Ok(place) = places.clone().acquire_owned().await else {
            return;
        };
        let (stream, from) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(e) => {
                tracing::warn!("Web proxy for VMs: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        let (app, proxy) = (app.clone(), proxy.clone());
        tokio::spawn(async move {
            let _place = place;
            if let Err(e) = connection(&app, &proxy, stream, from).await {
                tracing::debug!("Web proxy for VMs: {from}: {e:#}");
            }
        });
    }
}

/// Where the VM wanted to connect to, before the firewall sent it here.
fn wanted_address(stream: &TcpStream) -> anyhow::Result<SocketAddr> {
    let address =
        getsockopt(stream, sockopt::OriginalDst).context("not sent here by the firewall")?;
    let ip = Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr));
    Ok((ip, u16::from_be(address.sin_port)).into())
}

async fn connection(
    app: &Arc<App>,
    proxy: &WebProxy,
    mut client: TcpStream,
    from: SocketAddr,
) -> anyhow::Result<()> {
    let to = wanted_address(&client)?;
    ensure!(to.port() == 80 || to.port() == 443, "port {}", to.port());
    let _ = client.set_nodelay(true);
    if to.port() == 443 {
        let (start, name) = timeout(PATIENCE, read_tls(&mut client)).await??;
        let host = choose_host(app, from.ip(), to.ip(), name).await;
        let mut server = connect(proxy, &format!("{host}:443")).await?;
        server.write_all(&start).await?;
        tokio::io::copy_bidirectional(&mut client, &mut server).await?;
        return Ok(());
    }
    let start = timeout(PATIENCE, read_http(&mut client)).await??;
    let host = choose_host(app, from.ip(), to.ip(), start.host()).await;
    let mut server = open(proxy).await?;
    server
        .write_all(start.for_proxy(&host, &proxy.login).as_bytes())
        .await?;
    // Only the body: a next request must be changed too, so it has to come with a new connection
    let (mut from_client, mut to_client) = client.split();
    let (mut from_server, mut to_server) = server.split();
    let up = async {
        match start.body {
            HttpBody::Length(length) => {
                let early = start
                    .rest
                    .len()
                    .min(usize::try_from(length).unwrap_or(usize::MAX));
                to_server.write_all(&start.rest[..early]).await?;
                let mut body = (&mut from_client).take(length - early as u64);
                tokio::io::copy(&mut body, &mut to_server).await?;
            }
            HttpBody::Open => {
                to_server.write_all(&start.rest).await?;
                tokio::io::copy(&mut from_client, &mut to_server).await?;
            }
        }
        std::future::pending::<std::io::Result<()>>().await // the answer ends it
    };
    let down = async {
        tokio::io::copy(&mut from_server, &mut to_client).await?;
        to_client.shutdown().await
    };
    tokio::select! { result = up => result?, result = down => result? }
    Ok(())
}

async fn open(proxy: &WebProxy) -> anyhow::Result<TcpStream> {
    let stream = timeout(
        PATIENCE,
        TcpStream::connect((proxy.host.as_str(), proxy.port)),
    )
    .await
    .context("the proxy does not answer")?
    .context("cannot reach the proxy")?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// Asks the proxy for a connection to `target`.
async fn connect(proxy: &WebProxy, target: &str) -> anyhow::Result<TcpStream> {
    let mut stream = open(proxy).await?;
    let request = proxy.connect_request(target);
    stream.write_all(request.as_bytes()).await?;
    let answer = async {
        // One by one: what follows the empty line belongs to the VM
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            ensure!(head.len() < 16 << 10, "the answer of the proxy is too long");
            head.push(stream.read_u8().await?);
        }
        Ok(head)
    };
    let head = timeout(PATIENCE, answer)
        .await
        .context("the proxy does not answer")??;
    web_proxy::check_answer(&head).with_context(|| target.to_owned())?;
    Ok(stream)
}

/// The start of a TLS connection, and the website that it names.
async fn read_tls(client: &mut TcpStream) -> anyhow::Result<(Vec<u8>, Option<String>)> {
    let (mut start, mut acceptor) = (Vec::new(), Acceptor::default());
    loop {
        let mut buffer = [0; 4096];
        let n = client.read(&mut buffer).await?;
        ensure!(n > 0, "closed before it said anything");
        start.extend_from_slice(&buffer[..n]);
        let mut new = Cursor::new(&buffer[..n]);
        while (new.position() as usize) < n {
            if acceptor.read_tls(&mut new)? == 0 {
                break;
            }
        }
        match acceptor.accept() {
            Ok(Some(accepted)) => {
                let name = accepted.client_hello().server_name().map(str::to_owned);
                return Ok((start, name));
            }
            Ok(None) => ensure!(start.len() < MAX_START, "the TLS hello is too long"),
            // Something else than TLS, or too old for rustls: the proxy gets it with the address
            Err(_) => return Ok((start, None)),
        }
    }
}

#[derive(Debug, PartialEq)]
enum HttpBody {
    Length(u64),
    /// Until the end of the connection.
    Open,
}

/// The first request of an HTTP connection.
struct HttpStart {
    head: String,
    body: HttpBody,
    /// What came after the head.
    rest: Vec<u8>,
}

async fn read_http(client: &mut TcpStream) -> anyhow::Result<HttpStart> {
    let mut data = Vec::new();
    loop {
        let mut buffer = [0; 4096];
        let n = client.read(&mut buffer).await?;
        ensure!(n > 0, "closed before the end of the request");
        data.extend_from_slice(&buffer[..n]);
        if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            return HttpStart::new(&data[..end], data[end + 4..].to_vec());
        }
        ensure!(
            data.len() < MAX_START,
            "the head of the request is too long"
        );
    }
}

impl HttpStart {
    fn new(head: &[u8], rest: Vec<u8>) -> anyhow::Result<Self> {
        let head = std::str::from_utf8(head).context("not HTTP")?.to_owned();
        let mut start = Self {
            head,
            body: HttpBody::Length(0),
            rest,
        };
        if start.header("Transfer-Encoding").is_some() {
            start.body = HttpBody::Open;
        } else if let Some(length) = start.header("Content-Length") {
            start.body = HttpBody::Length(length.parse().context("Content-Length")?);
        }
        Ok(start)
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    fn host(&self) -> Option<String> {
        let host = self.header("Host")?;
        Some(host.strip_suffix(":80").unwrap_or(host).to_owned())
    }

    /// The same request in the form for proxies, which names the website in its first line.
    fn for_proxy(&self, host: &str, login: &str) -> String {
        let mut lines = self.head.lines();
        let first = lines.next().unwrap_or_default();
        let mut words = first.splitn(3, ' ');
        let mut word = || words.next().unwrap_or_default();
        let (method, path, version) = (word(), word(), word());
        // Some programs write the website already
        let path = path
            .strip_prefix("http://")
            .map_or(path, |p| p.find('/').map_or("/", |at| &p[at..]));
        let path = if path.starts_with('/') { path } else { "/" };
        let mut text = format!("{method} http://{host}{path} {version}\r\n");
        for line in lines {
            let name = line.split(':').next().unwrap_or_default().trim();
            let drop = [
                "connection",
                "proxy-connection",
                "keep-alive",
                "proxy-authorization",
            ];
            if !drop.contains(&name.to_lowercase().as_str()) {
                text += line;
                text += "\r\n";
            }
        }
        text += "Connection: close\r\n";
        if !login.is_empty() {
            text += &format!("Proxy-Authorization: {login}\r\n");
        }
        text + "\r\n"
    }
}

/// What to ask the proxy for. Many proxies only allow names, but a VM can say any name: one that leads somewhere else
/// than its connection must not open a way that the router of its range has closed.
async fn choose_host(app: &Arc<App>, from: IpAddr, to: IpAddr, name: Option<String>) -> String {
    let Some(name) = name.filter(|n| is_public_name(n)) else {
        return to.to_string();
    };
    let found = addresses(&name).await;
    let app = app.clone();
    let blocked = tokio::task::spawn_blocking(move || is_restricted(&app, from)).await;
    if fits(&found, to, blocked.unwrap_or(true)) {
        name
    } else {
        to.to_string()
    }
}

async fn addresses(name: &str) -> Vec<IpAddr> {
    match timeout(Duration::from_secs(3), lookup_host((name, 443))).await {
        Ok(Ok(addresses)) => addresses.map(|a| a.ip()).collect(),
        _ => Vec::new(),
    }
}

fn is_public_name(name: &str) -> bool {
    name.contains('.')
        && name.len() < 254
        && name.parse::<IpAddr>().is_err()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// `found` are the addresses of the name for this server; none when its DNS server does not know it.
fn fits(found: &[IpAddr], to: IpAddr, restricted: bool) -> bool {
    if restricted {
        return found.contains(&to);
    }
    // Names inside of the organization stay out of reach
    !found.iter().any(|ip| match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    })
}

/// Whether this is the router of a range that lets its VMs only reach some addresses. When it is not known, yes.
fn is_restricted(app: &App, from: IpAddr) -> bool {
    let IpAddr::V4(from) = from else { return true };
    let last = i64::from(from.octets()[3]);
    match Range::find(&app.db, "rangeNumber", last - 100) {
        Ok(Some(range)) => range.testing_enabled() || has_own_rules(app, range.range_id()),
        Ok(None) => false, // the build of a template
        Err(_) => true,
    }
}

/// Rules for single addresses on the internet are only possible with these two settings.
fn has_own_rules(app: &App, range_id: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(range_config::path(app, range_id)) else {
        return false; // not deployed yet
    };
    let Ok(config) = serde_yaml::from_str::<serde_yaml::Value>(&text) else {
        return true;
    };
    let default = &config["network"]["external_default"];
    let commands = &config["router"]["iptables_commands"];
    !(default.is_null() || default == "ACCEPT") || !commands.is_null()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    #[test]
    fn requests_for_the_proxy() {
        let start = |text: &str| HttpStart::new(text.as_bytes(), Vec::new()).unwrap();
        let get = start(
            "GET /a?b=c HTTP/1.1\r\nHost: deb.debian.org\r\nConnection: keep-alive\r\nUser-Agent: x",
        );
        assert_eq!(get.host().as_deref(), Some("deb.debian.org"));
        assert_eq!(get.body, HttpBody::Length(0));
        assert_eq!(
            get.for_proxy("deb.debian.org", "Basic abc"),
            "GET http://deb.debian.org/a?b=c HTTP/1.1\r\nHost: deb.debian.org\r\nUser-Agent: x\r\nConnection: close\r\nProxy-Authorization: Basic abc\r\n\r\n"
        );
        let post = start("POST http://a.b/c HTTP/1.1\r\nhost: a.b:80\r\ncontent-length: 5");
        assert_eq!(
            (post.host().as_deref(), &post.body),
            (Some("a.b"), &HttpBody::Length(5))
        );
        assert!(
            post.for_proxy("a.b", "")
                .starts_with("POST http://a.b/c HTTP/1.1\r\n")
        );
        assert_eq!(
            start("PUT / HTTP/1.1\r\nTransfer-Encoding: chunked").body,
            HttpBody::Open
        );
        assert!(HttpStart::new(b"GET / HTTP/1.1\r\nContent-Length: x", Vec::new()).is_err());
    }

    #[test]
    fn names() {
        for (name, good) in [
            ("github.com", true),
            ("intranet", false),
            ("192.0.2.5", false),
            ("a.b\r\nX: y", false),
            ("a.b/c", false),
        ] {
            assert_eq!(is_public_name(name), good, "{name}");
        }
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        let to = ip("203.0.113.5");
        // A range that is open: any name on the internet, also when only the proxy can look it up
        assert!(fits(&[ip("203.0.113.9")], to, false) && fits(&[], to, false));
        assert!(!fits(&[ip("172.16.4.5")], to, false));
        // In a restricted range only the name of the allowed address
        assert!(fits(&[ip("203.0.113.9"), to], to, true));
        assert!(!fits(&[ip("203.0.113.9")], to, true) && !fits(&[], to, true));
    }

    #[test]
    fn restricted_ranges() {
        let t = testing::app("");
        t.user("JD", 4, false);
        let router = "192.0.2.104".parse().unwrap();
        assert!(!is_restricted(&t, router));
        let mut range = Range::find(&t.db, "rangeID", "JD").unwrap().unwrap();
        range.set("testingEnabled", true);
        t.db.save(&mut range).unwrap();
        assert!(is_restricted(&t, router));
        range.set("testingEnabled", false);
        t.db.save(&mut range).unwrap();
        let config = range_config::path(&t, "JD");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        for (text, want) in [
            ("network: {external_default: ACCEPT}", false),
            ("network: {external_default: REJECT}", true),
            ("router: {iptables_commands: [x]}", true),
        ] {
            std::fs::write(&config, text).unwrap();
            assert_eq!(is_restricted(&t, router), want, "{text}");
        }
        assert!(!is_restricted(&t, "192.0.2.60".parse().unwrap()));
    }

    #[tokio::test]
    async fn a_tls_connection() {
        // A proxy that wants a login, and then sends everything back
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut head = vec![0; 4096];
            let n = stream.read(&mut head).await.unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\n\r\nhi")
                .await
                .unwrap();
            String::from_utf8(head[..n].to_vec()).unwrap()
        });
        let config = format!("http_proxy: http://me:pw@127.0.0.1:{port}");
        let config = lanista_core::Config::parse(&config, |_| None).unwrap();
        let proxy = WebProxy::from(&config).unwrap().unwrap();
        let mut stream = connect(&proxy, "github.com:443").await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        assert_eq!(answer, "hi");
        let request = server.await.unwrap();
        assert!(request.starts_with("CONNECT github.com:443 HTTP/1.1\r\n"));
        assert!(request.contains("Proxy-Authorization: Basic bWU6cHc=\r\n"));
    }

    #[tokio::test]
    async fn the_name_in_a_tls_hello() {
        use tokio_rustls::rustls::{ClientConnection, pki_types::ServerName};
        let config = Arc::new(lanista_core::tls::client_config(true));
        let name = ServerName::try_from("github.com").unwrap();
        let mut hello = Vec::new();
        let mut tls = ClientConnection::new(config, name).unwrap();
        tls.write_tls(&mut hello).unwrap();
        for (sent, want) in [
            (hello, Some("github.com")),
            (b"SSH-2.0-x\r\n".to_vec(), None),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let mut client = TcpStream::connect(address).await.unwrap();
            let (mut stream, _) = listener.accept().await.unwrap();
            // In two parts
            client.write_all(&sent[..9]).await.unwrap();
            let rest = sent[9..].to_vec();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let _ = client.write_all(&rest).await;
                tokio::time::sleep(Duration::from_secs(1)).await;
            });
            let (start, name) = read_tls(&mut stream).await.unwrap();
            assert_eq!(name.as_deref(), want);
            assert!(want.is_none() || start == sent);
        }
    }
}
