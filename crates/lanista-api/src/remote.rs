//! Remote desktop and SSH in the browser.

//!
//! `POST /range/connect` gives a ticket that opens `/vm/console/view`, like the ticket of a VM console. For RDP the
//! browser runs the RDP client (IronRDP) and this server passes the bytes on. For SSH this server is the client and
//! the browser the terminal.

use crate::app::App;
use crate::console::{Holder, Machine, Target, Tickets, relay};
use crate::http::{Answer, Ctx, fail, json};
use crate::{connect, machine_credentials, range_auth};
use anyhow::{Context, bail, ensure};
use axum::extract::ws::{Message, WebSocket};
use futures_util::{StreamExt, stream};
use http::StatusCode;
use http::header::CACHE_CONTROL;
use lanista_core::{crypto, tls};
use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse};
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, ChannelWriteHalf, Disconnect};
use serde::Deserialize;
use serde_json::json;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, WriteHalf};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_util::io::ReaderStream;

const DIAL_TIMEOUT: Duration = Duration::from_secs(15);

/// Is this address in the network of a range (`10.2.0.0/16`)?
pub fn range_owns_address(network: &str, address: &str) -> bool {
    let parse = || {
        let (network, bits) = network.split_once('/')?;
        let mask = u32::MAX.checked_shl(32 - bits.parse::<u32>().ok().filter(|b| *b <= 32)?);
        let IpAddr::V4(address) = address.parse::<IpAddr>().ok()?.to_canonical() else {
            return None;
        };
        let network = network.parse::<Ipv4Addr>().ok()?;
        Some((address.to_bits() ^ network.to_bits()) & mask.unwrap_or(0) == 0)
    };
    parse().unwrap_or(false)
}

pub fn post_connect_session(ctx: &Ctx) -> Answer {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Body {
        #[serde(rename = "proxmoxID")]
        proxmox_id: i64,
        kind: String,
        user: String,
        password: String,
    }
    let bad_request = |message: String| fail(StatusCode::BAD_REQUEST, message);
    let body: Body = ctx
        .json()
        .map_err(|e| bad_request(format!("invalid body: {e}")))?;
    let info = connect::load(ctx)?;
    // The address comes from the range, never from the request: this must not become a way into other networks
    let machine = info
        .machines
        .iter()
        .find(|m| m.proxmox_id == body.proxmox_id);
    let machine = machine.ok_or_else(|| {
        let message = format!("Range {} has no machine {}", info.range_id, body.proxmox_id);
        fail(StatusCode::NOT_FOUND, message)
    })?;
    // The guest agent of a VM can say any address
    let ip = machine.ip.parse::<IpAddr>().ok();
    let ip = ip.filter(|_| machine.powered_on && range_owns_address(&info.network, &machine.ip));
    let ip = ip.ok_or_else(|| {
        let message = format!("{} is powered off or has no address yet", machine.name);
        fail(StatusCode::CONFLICT, message)
    })?;
    let target = match body.kind.as_str() {
        "rdp" => Target::Rdp(RdpTarget((ip, 3389).into())),
        "ssh" if body.user.is_empty() => return Err(bad_request("user is required".into())),
        "ssh" => {
            let login = if body.password.is_empty() {
                let key = range_key(&ctx.app, &info.range_id).map_err(|e| {
                    tracing::debug!("no SSH key for range {}: {e:#}", info.range_id);
                    bad_request("Enter a password: this range has no SSH key".into())
                })?;
                Login::Key(Arc::new(key))
            } else {
                Login::Password(body.password)
            };
            Target::Ssh(SshTarget {
                address: (ip, 22).into(),
                user: body.user,
                login,
            })
        }
        _ => return Err(bad_request(r#"kind must be "rdp" or "ssh""#.into())),
    };
    let ticket = crypto::random_string(32);
    ctx.app.state::<Tickets>().add(
        ticket.clone(),
        target,
        Holder::new(ctx.user()?, Some(ctx.range()?.range_number())),
    );
    let answer = json(StatusCode::OK, &json!({"ticket": ticket}))?;
    Ok(answer.header(CACHE_CONTROL, "no-store"))
}

/// The key of a range that uses SSH keys (`use_cert_auth`).
pub fn range_ssh_key(app: &App, range_id: &str) -> anyhow::Result<Vec<u8>> {
    let paths = range_auth::paths(app, range_id)?;
    let _lock = range_auth::lock();
    range_auth::validate(&paths)?;
    machine_credentials::read_file(&paths.ssh_key)
}

fn range_key(app: &App, range_id: &str) -> anyhow::Result<PrivateKey> {
    let key = String::from_utf8(range_ssh_key(app, range_id)?)?;
    Ok(russh::keys::decode_secret_key(&key, None)?)
}

async fn dial(address: SocketAddr) -> anyhow::Result<TcpStream> {
    let connection = timeout(DIAL_TIMEOUT, TcpStream::connect(address)).await;
    let connection = connection
        .context("no answer")
        .and_then(|c| Ok(c?))
        .with_context(|| format!("cannot connect to {address}"))?;
    connection.set_nodelay(true)?;
    Ok(connection)
}

pub struct SshTarget {
    address: SocketAddr,
    user: String,
    login: Login,
}

enum Login {
    Password(String),
    Key(Arc<PrivateKey>),
}

/// Accepts any host key: machines are rebuilt all the time, and are behind a bridge of this server.
struct AnyHost;

impl client::Handler for AnyHost {
    type Error = russh::Error;

    async fn check_server_key(&mut self, _: &PublicKeyOrCertificate) -> Result<bool, russh::Error> {
        Ok(true)
    }
}

impl SshTarget {
    async fn sign_in(&self, connection: TcpStream) -> anyhow::Result<client::Handle<AnyHost>> {
        let mut config = client::Config::default();
        config.keepalive_interval = Some(Duration::from_secs(30));
        let mut ssh = client::connect_stream(Arc::new(config), connection, AnyHost).await?;
        let done = |result: AuthResult| matches!(result, AuthResult::Success);
        match &self.login {
            Login::Key(key) => {
                let key = PrivateKeyWithHashAlg::new(key.clone(), None);
                if done(ssh.authenticate_publickey(&self.user, key).await?) {
                    return Ok(ssh);
                }
            }
            Login::Password(password) => {
                if done(ssh.authenticate_password(&self.user, password).await?) {
                    return Ok(ssh);
                }
                // Some systems only ask questions, of which the password is the answer
                let mut step = ssh
                    .authenticate_keyboard_interactive_start(&self.user, None)
                    .await?;
                for _ in 0..5 {
                    let KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } = step else {
                        break;
                    };
                    let answers = vec![password.clone(); prompts.len()];
                    step = ssh
                        .authenticate_keyboard_interactive_respond(answers)
                        .await?;
                }
                if matches!(step, KeyboardInteractiveAuthResponse::Success) {
                    return Ok(ssh);
                }
            }
        }
        bail!("ssh: unable to authenticate")
    }

    pub async fn serve(&self, browser: &mut WebSocket) -> anyhow::Result<()> {
        let connection = dial(self.address).await?;
        let ssh = timeout(Duration::from_secs(60), self.sign_in(connection))
            .await
            .context("ssh: the machine does not answer")??;
        let channel = ssh.channel_open_session().await?;
        channel
            .request_pty(true, "xterm-256color", 80, 24, 0, 0, &[])
            .await?;
        channel.request_shell(true).await?;

        let (from_machine, to_machine) = channel.split();
        // Ends with the shell, whatever its exit code
        let output = stream::unfold(from_machine, |mut channel| async move {
            let message = loop {
                match channel.wait().await? {
                    ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                        break Ok(Message::Binary(data.to_vec().into()));
                    }
                    ChannelMsg::Failure => break Err(anyhow::anyhow!("ssh: no terminal")),
                    ChannelMsg::Close => return None,
                    _ => {}
                }
            };
            Some((message, channel))
        });
        let result = relay(browser, output, to_machine).await;
        let goodbye = ssh.disconnect(Disconnect::ByApplication, "", "");
        let _ = timeout(Duration::from_secs(1), goodbye).await;
        result
    }
}

/// Binary messages are keys, text messages are the size of the terminal.
impl Machine for ChannelWriteHalf<client::Msg> {
    async fn send(&mut self, message: Message) -> anyhow::Result<()> {
        #[derive(Deserialize)]
        struct Size {
            cols: u32,
            rows: u32,
        }
        match message {
            Message::Binary(keys) => self.data(&keys[..]).await?,
            Message::Text(text) => {
                let allowed = 1..2000;
                if let Ok(size) = serde_json::from_str::<Size>(&text)
                    && allowed.contains(&size.cols)
                    && allowed.contains(&size.rows)
                {
                    self.window_change(size.cols, size.rows, 0, 0).await?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

type Tls = tokio_rustls::client::TlsStream<TcpStream>;

impl Machine for WriteHalf<Tls> {
    async fn send(&mut self, message: Message) -> anyhow::Result<()> {
        self.write_all(&message.into_data()).await?;
        Ok(self.flush().await?)
    }
}

pub struct RdpTarget(SocketAddr);

impl RdpTarget {
    pub async fn serve(&self, browser: &mut WebSocket) -> anyhow::Result<()> {
        let (machine, answer) = match self.start(browser).await {
            Ok(started) => started,
            Err(e) => {
                let _ = browser
                    .send(Message::Binary(rdclean::failure().into()))
                    .await;
                return Err(e);
            }
        };
        browser.send(Message::Binary(answer.into())).await?;
        let (from_machine, to_machine) = tokio::io::split(machine);
        let output = ReaderStream::with_capacity(from_machine, 32 << 10)
            .take_while(|data| {
                // Windows ends without the goodbye of TLS
                let end = matches!(data, Err(e) if e.kind() == ErrorKind::UnexpectedEof);
                std::future::ready(!end)
            })
            .map(|data| Ok(Message::Binary(data?)));
        relay(browser, output, to_machine).await
    }

    /// Reads the request of the browser, sends the first packet to the machine and sets up TLS.
    async fn start(&self, browser: &mut WebSocket) -> anyhow::Result<(Tls, Vec<u8>)> {
        let request = timeout(DIAL_TIMEOUT, read_request(browser))
            .await
            .context("the browser sends no request")??;
        let mut machine = dial(self.0).await?;
        let handshake = async {
            machine.write_all(&request).await?;
            let packet = read_tpkt(&mut machine).await?;
            let connector =
                tokio_rustls::TlsConnector::from(Arc::new(tls::remote_desktop_config()));
            let machine = connector
                .connect(self.0.ip().into(), machine)
                .await
                .with_context(|| format!("TLS with {}", self.0))?;
            anyhow::Ok((machine, packet))
        };
        let (machine, packet) = timeout(DIAL_TIMEOUT, handshake)
            .await
            .context("the machine does not answer")??;
        let certificates = machine.get_ref().1.peer_certificates().unwrap_or_default();
        let answer = rdclean::answer(&packet, certificates, &self.0.to_string());
        Ok((machine, answer))
    }
}

/// Reads the RDCleanPath request, which can come in several pieces. Returns the first packet for the machine.
async fn read_request(browser: &mut WebSocket) -> anyhow::Result<Vec<u8>> {
    let mut data = Vec::new();
    while data.len() < 64 << 10 {
        match browser.recv().await {
            Some(Ok(message @ (Message::Binary(_) | Message::Text(_)))) => {
                data.extend_from_slice(&message.into_data());
            }
            Some(Ok(Message::Close(_))) | None => bail!("the browser has left"),
            Some(message) => drop(message?),
        }
        if let Some((_, request, _)) = rdclean::read(&data) {
            return rdclean::first_packet(request).context("not an RDCleanPath request");
        }
    }
    bail!("the RDCleanPath request is too long")
}

/// Reads one packet: version 3, a reserved byte, and the length with this header.
async fn read_tpkt(machine: &mut (impl AsyncRead + Unpin)) -> anyhow::Result<Vec<u8>> {
    let mut packet = vec![0; 4];
    machine.read_exact(&mut packet).await?;
    let length = usize::from(u16::from_be_bytes([packet[2], packet[3]]));
    let fine = packet[0] == 3 && (4..=4096).contains(&length);
    ensure!(fine, "the machine does not speak RDP");
    packet.resize(length, 0);
    machine.read_exact(&mut packet[4..]).await?;
    Ok(packet)
}

/// What IronRDP asks and gets from a relay, in ASN.1 (DER): the first RDP packet goes in, the relay sets up TLS with
/// the machine, and the machine's answer and certificate come back. After that the relay passes plain bytes.
/// <https://github.com/Devolutions/IronRDP/tree/master/crates/ironrdp-rdcleanpath>
mod rdclean {
    use rustls::pki_types::CertificateDer;

    const INTEGER: u8 = 0x02;
    const BYTES: u8 = 0x04;
    const TEXT: u8 = 0x0c;
    const SEQUENCE: u8 = 0x30;
    /// Plus the number of the field.
    const FIELD: u8 = 0xa0;
    const PACKET: u8 = FIELD + 6;
    /// 3390, the only version there is.
    const VERSION: [u8; 2] = [0x0d, 0x3e];

    fn write(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        let length = content.len();
        if length < 0x80 {
            out.push(length as u8);
        } else {
            let bytes = length.to_be_bytes();
            let zeros = bytes.iter().take_while(|b| **b == 0).count();
            out.push(0x80 + (bytes.len() - zeros) as u8);
            out.extend_from_slice(&bytes[zeros..]);
        }
        out.extend_from_slice(content);
        out
    }

    /// Splits off the first value: its tag, its content, and what follows. `None` when it is not complete.
    pub fn read(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
        let (&[tag, short], mut rest) = data.split_first_chunk()?;
        let mut length = usize::from(short);
        if short >= 0x80 {
            let (bytes, after) = rest.split_at_checked(usize::from(short - 0x80))?;
            if bytes.is_empty() || bytes.len() > 4 {
                return None;
            }
            length = bytes.iter().fold(0, |n, b| n << 8 | usize::from(*b));
            rest = after;
        }
        let (content, rest) = rest.split_at_checked(length)?;
        Some((tag, content, rest))
    }

    /// The first packet for the machine. The address in the request does not matter: the ticket has it.
    pub fn first_packet(mut request: &[u8]) -> Option<Vec<u8>> {
        let (mut version, mut packet) = (None, None);
        while let Some((tag, field, rest)) = read(request) {
            request = rest;
            match (tag, read(field)?) {
                (FIELD, (INTEGER, value, _)) => version = Some(value),
                (PACKET, (BYTES, value, _)) => packet = Some(value),
                _ => {}
            }
        }
        packet
            .filter(|p| version == Some(&VERSION) && !p.is_empty())
            .map(Into::into)
    }

    pub fn answer(packet: &[u8], certificates: &[CertificateDer], address: &str) -> Vec<u8> {
        let certificates: Vec<u8> = certificates.iter().flat_map(|c| write(BYTES, c)).collect();
        let fields = [
            write(FIELD, &write(INTEGER, &VERSION)),
            write(PACKET, &write(BYTES, packet)),
            write(FIELD + 7, &write(SEQUENCE, &certificates)),
            write(FIELD + 9, &write(TEXT, address.as_bytes())),
        ];
        write(SEQUENCE, &fields.concat())
    }

    /// A general error (1), as HTTP status 502.
    pub fn failure() -> Vec<u8> {
        let error = [
            write(FIELD, &write(INTEGER, &[1])),
            write(FIELD + 1, &write(INTEGER, &502_u16.to_be_bytes())),
        ];
        let fields = [
            write(FIELD, &write(INTEGER, &VERSION)),
            write(FIELD + 1, &write(SEQUENCE, &error.concat())),
        ];
        write(SEQUENCE, &fields.concat())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use crate::console::tests::{certificate_and_der, connect_to, next};
    use crate::proxmox::pretend;
    use futures_util::SinkExt;
    use parking_lot::Mutex;
    use russh::keys::PublicKey;
    use russh::server::{self, Auth, Session};
    use russh::{Channel, ChannelId};
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::Message as Sent;

    #[test]
    fn only_the_range_is_reached() {
        for (address, want) in [
            ("10.2.10.11", true),
            ("::ffff:10.2.10.11", true),
            ("10.3.10.11", false),
            ("127.0.0.1", false),
            ("", false),
        ] {
            assert_eq!(
                range_owns_address("10.2.0.0/16", address),
                want,
                "{address}"
            );
        }
    }

    #[test]
    fn sessions() {
        let pve = pretend::start(|what, _| {
            let vms = json!([
                {"type": "qemu", "vmid": 101, "name": "R-web", "node": "pve", "status": "running"},
                {"type": "qemu", "vmid": 102, "name": "R-off", "node": "pve", "status": "stopped"},
                {"type": "qemu", "vmid": 103, "name": "R-bad", "node": "pve", "status": "running"}]);
            let agent = |ip: &str| {
                json!({"result": [{"name": "eth0", "ip-addresses":
                    [{"ip-address-type": "ipv4", "ip-address": ip, "prefix": 24}]}]})
            };
            Ok(match what {
                "GET /cluster/resources?type=vm" => vms,
                w if w.starts_with("GET /pools") => json!([{ "members": vms }]),
                w if w.contains("/101/agent/network") => agent("10.2.10.5"),
                w if w.contains("/103/agent/network") => agent("192.168.1.1"),
                w if w.contains("/102/status") => json!({"status": "stopped"}),
                w if w.contains("/status/current") => json!({"status": "running"}),
                _ => json!({}),
            })
        });
        let t = pve.app("");
        let (_, key) = t.user("R", 2, false);
        let open = |id: i64, kind: &str, user: &str, password: &str| {
            let body = json!({"proxmoxID": id, "kind": kind, "user": user, "password": password});
            let (status, answer) = t.call("POST", "/range/connect", &key, body);
            (status.as_u16(), answer)
        };
        assert_eq!(open(101, "rdp", "", "").0, 200);
        assert_eq!(open(101, "vnc", "", "").0, 400);
        assert_eq!(open(101, "ssh", "", "").0, 400);
        let (status, answer) = open(101, "ssh", "ali", "");
        assert_eq!(status, 400);
        assert_eq!(
            answer["error"],
            "Enter a password: this range has no SSH key"
        );
        assert_eq!(open(102, "rdp", "", "").0, 409);
        assert_eq!(open(103, "rdp", "", "").0, 409);
        assert_eq!(open(104, "rdp", "", "").0, 404);
        let (status, answer) = open(101, "ssh", "ali", "pw");
        assert_eq!(status, 200);
        assert_eq!(answer["ticket"].as_str().unwrap().len(), 32);
    }

    #[test]
    fn asn1() {
        // From Go: rdCleanPath{Version: 3390, Destination: "a:1", X224: [3, 0]}
        let request =
            b"\x30\x14\xa0\x04\x02\x02\x0d\x3e\xa2\x05\x0c\x03a:1\xa6\x05\x04\x03\x03\x00\x01";
        let (_, content, rest) = rdclean::read(request).unwrap();
        assert_eq!(rdclean::first_packet(content), Some(vec![3, 0, 1]));
        assert!(rest.is_empty());
        for n in 0..request.len() {
            assert!(rdclean::read(&request[..n]).is_none());
        }
        assert!(rdclean::first_packet(b"\xa0\x03\x02\x01\x01\xa6\x03\x04\x01\x03").is_none());
        assert!(rdclean::read(b"\x30\x88\xff\xff\xff\xff\xff\xff\xff\xff").is_none());
        assert_eq!(
            rdclean::failure(),
            b"\x30\x15\xa0\x04\x02\x02\x0d\x3e\xa1\x0d\x30\x0b\xa0\x03\x02\x01\x01\xa1\x04\x02\x02\x01\xf6"
        );
        let long = rdclean::answer(&[7; 300], &[], "");
        let (_, content, rest) = rdclean::read(&long).unwrap();
        assert_eq!(rdclean::first_packet(content), Some(vec![7; 300]));
        assert!(rest.is_empty());
    }

    #[test]
    fn remote_desktop() {
        const HELLO: &[u8] = &[3, 0, 0, 11, 6, 0xe0, 0, 0, 0, 0, 0];
        const CONFIRM: &[u8] = &[3, 0, 0, 19, 14, 0xd0, 0, 0, 0, 0, 0, 2, 0, 8, 0, 2, 0, 0, 0];
        let t = testing::app("");
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let (config, der) = certificate_and_der();
            let machine = tokio::spawn(async move {
                let (mut tcp, _) = listener.accept().await.unwrap();
                let mut got = vec![0; HELLO.len()];
                tcp.read_exact(&mut got).await.unwrap();
                assert_eq!(got, HELLO);
                tcp.write_all(CONFIRM).await.unwrap();
                let acceptor = tokio_rustls::TlsAcceptor::from(config);
                let mut tls = acceptor.accept(tcp).await.unwrap();
                let version = tls.get_ref().1.protocol_version();
                assert_eq!(version, Some(rustls::ProtocolVersion::TLSv1_2));
                let mut data = [0; 6];
                tls.read_exact(&mut data).await.unwrap();
                tls.write_all(&data).await.unwrap();
                tls.flush().await.unwrap();
            }); // ends without the goodbye of TLS
            let mut request = b"\x30\x1d\xa0\x04\x02\x02\x0d\x3e\xa2\x06\x0c\x04a:10".to_vec();
            request.extend([0xa6, 13, 4, 11]);
            request.extend(HELLO);

            // In two pieces, and for another address than that of the ticket, which must not matter
            let mut browser = connect_to(&t.app, Target::Rdp(RdpTarget(address))).await;
            for part in [&request[..7], &request[7..]] {
                browser.send(Sent::binary(part.to_vec())).await.unwrap();
            }
            let answer = next(&mut browser).await;
            let (_, content, _) = rdclean::read(&answer).unwrap();
            assert_eq!(rdclean::first_packet(content).as_deref(), Some(CONFIRM));
            assert!(answer.ends_with(address.to_string().as_bytes()));
            assert!(answer.windows(der.len()).any(|bytes| *bytes == *der));
            browser
                .send(Sent::binary(b"screen".to_vec()))
                .await
                .unwrap();
            assert_eq!(next(&mut browser).await, b"screen");
            assert!(next(&mut browser).await.starts_with(b"1000"));
            machine.await.unwrap();

            // Nothing listens: the browser gets an error it understands
            let nowhere = ([127, 0, 0, 1], 1).into();
            let mut browser = connect_to(&t.app, Target::Rdp(RdpTarget(nowhere))).await;
            browser.send(Sent::binary(request)).await.unwrap();
            assert_eq!(next(&mut browser).await, rdclean::failure());
            assert!(
                next(&mut browser)
                    .await
                    .starts_with(b"1011 cannot connect to 127.0.0.1:1")
            );
        });
    }

    /// An SSH server that says what it gets, and ends with exit code 3.
    #[derive(Clone)]
    struct TestMachine {
        key: PublicKey,
        size: Arc<Mutex<(u32, u32)>>,
    }

    impl server::Handler for TestMachine {
        type Error = russh::Error;

        async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
            Ok(match (user, password) {
                ("debian", "secret") => Auth::Accept,
                _ => Auth::reject(),
            })
        }

        async fn auth_keyboard_interactive<'a>(
            &'a mut self,
            user: &str,
            _: &str,
            response: Option<server::Response<'a>>,
        ) -> Result<Auth, Self::Error> {
            Ok(match response.map(|mut r| r.next()) {
                None => Auth::Partial {
                    name: "".into(),
                    instructions: "".into(),
                    prompts: vec![("Password: ".into(), false)].into(),
                },
                Some(Some(p)) if user == "questions" && p[..] == b"secret"[..] => Auth::Accept,
                Some(_) => Auth::reject(),
            })
        }

        async fn auth_publickey(
            &mut self,
            _: &str,
            key: server::VerifiedPublicKey<'_>,
        ) -> Result<Auth, Self::Error> {
            let same = key.public_key.key_data() == self.key.key_data();
            Ok(if same { Auth::Accept } else { Auth::reject() })
        }

        async fn channel_open_session(
            &mut self,
            _: Channel<server::Msg>,
            open: server::ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            open.accept().await;
            Ok(())
        }

        async fn window_change_request(
            &mut self,
            _: ChannelId,
            columns: u32,
            rows: u32,
            _: u32,
            _: u32,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            *self.size.lock() = (columns, rows);
            Ok(())
        }

        async fn data(
            &mut self,
            channel: ChannelId,
            data: &[u8],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            session.data(channel, [b"ran ", data].concat())?;
            session.exit_status_request(channel, 3)?;
            session.close(channel)
        }
    }

    #[test]
    fn ssh() {
        let t = testing::app("");
        // Made for each run: a key in the source looks like a leaked one
        let pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519).unwrap();
        let key = russh::keys::decode_secret_key(&pair.serialize_pem(), None).unwrap();
        let size = Arc::new(Mutex::default());
        let machine = TestMachine {
            key: key.public_key().clone(),
            size: size.clone(),
        };
        let mut config = server::Config::default();
        config.keys = vec![key.clone()];
        config.auth_rejection_time = Duration::ZERO;
        let config = Arc::new(config);
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            tokio::spawn(async move {
                while let Ok((tcp, _)) = listener.accept().await {
                    let session = server::run_stream(config.clone(), tcp, machine.clone());
                    tokio::spawn(async { session.await.unwrap().await });
                }
            });
            let connect = |user: &str, login| {
                let user = user.to_owned();
                let target = SshTarget {
                    address,
                    user,
                    login,
                };
                connect_to(&t.app, Target::Ssh(target))
            };
            let password = |p: &str| Login::Password(p.into());
            for (user, login) in [
                ("debian", password("secret")),
                ("questions", password("secret")),
                ("debian", Login::Key(Arc::new(key))),
            ] {
                let mut browser = connect(user, login).await;
                for text in [
                    r#"{"cols":120,"rows":40}"#,
                    r#"{"cols":0,"rows":4000}"#,
                    "x",
                ] {
                    browser.send(Sent::text(text)).await.unwrap();
                }
                browser.send(Sent::binary(b"ls".to_vec())).await.unwrap();
                assert_eq!(next(&mut browser).await, b"ran ls");
                assert_eq!(std::mem::take(&mut *size.lock()), (120, 40));
                // Leaving a shell is no error, even with an exit code
                assert_eq!(next(&mut browser).await, b"1000 ");
            }
            let mut browser = connect("debian", password("wrong")).await;
            assert_eq!(
                next(&mut browser).await,
                b"1011 ssh: unable to authenticate"
            );
        });
    }
}
