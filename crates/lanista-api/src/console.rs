//! Consoles of VMs in the browser, and what they have in common with `remote`: tickets and passing on messages.

use crate::app::App;
use crate::http::{Answer, Ctx, Response, fail, json};
use crate::models::{Range, RangeVm, Table, User};
use crate::{dto, proxmox, remote};
use anyhow::{Context, bail};
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade, close_code};
use axum::extract::{FromRequestParts, Request};
use axum::response::IntoResponse;
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, Stream, StreamExt};
use http::header::SEC_WEBSOCKET_PROTOCOL;
use http::{HeaderName, HeaderValue, StatusCode};
use lanista_core::tls;
use parking_lot::Mutex;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rustls::pki_types::ServerName;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::future::ready;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::time::{interval, timeout};
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Error, error::ProtocolError};
use tokio_util::either::Either;

const TICKET_LIFE: Duration = Duration::from_secs(60);
/// Browsers answer each ping, so without any message for `SILENCE` the browser is gone.
const PING: Duration = Duration::from_secs(30);
const SILENCE: Duration = Duration::from_secs(90);

/// What a ticket opens. It is all decided when the ticket is made, so its holder cannot reach anything else.
pub enum Target {
    Vnc(VncTarget),
    Rdp(remote::RdpTarget),
    Ssh(remote::SshTarget),
}

/// The tickets that nobody has used yet. Each works once.
#[derive(Default)]
pub struct Tickets(Mutex<HashMap<String, (Instant, Target, Holder)>>);

/// Who opens something in which range, to end it when they may not use it any more.
#[derive(Clone, Default)]
pub struct Holder {
    user: String,
    token_key: String,
    range: Option<i64>,
}

impl Holder {
    /// `range` is the number of the range; `None` for a VM that is in no range.
    pub fn new(user: &User, range: Option<i64>) -> Self {
        Self {
            user: user.id().into(),
            token_key: user.token_key().into(),
            range,
        }
    }

    fn still_may(&self, app: &App) -> anyhow::Result<bool> {
        let Some(user) = User::by_id(&app.db, &self.user)? else {
            return Ok(false);
        };
        if user.token_key() != self.token_key {
            return Ok(false);
        }
        let Some(range) = self.range.filter(|_| !user.is_admin()) else {
            return Ok(true);
        };
        Ok(crate::access::accessible_range_numbers(app, &user)?.contains(&range))
    }

    /// Ends when the access has ended.
    async fn lost(self, app: Arc<App>) {
        loop {
            tokio::time::sleep(PING).await;
            let (holder, app) = (self.clone(), app.clone());
            let may = tokio::task::spawn_blocking(move || holder.still_may(&app)).await;
            if matches!(may, Ok(Ok(false))) {
                return;
            }
        }
    }
}

impl Tickets {
    pub fn add(&self, ticket: String, target: Target, holder: Holder) {
        let mut tickets = self.0.lock();
        tickets.retain(|_, (made, ..)| made.elapsed() < TICKET_LIFE);
        tickets.insert(ticket, (Instant::now(), target, holder));
    }

    fn take(&self, ticket: &str) -> Option<(Target, Holder)> {
        let (made, target, holder) = self.0.lock().remove(ticket)?;
        (made.elapsed() < TICKET_LIFE).then_some((target, holder))
    }
}

/// The VNC server of a VM, behind the API of Proxmox.
pub struct VncTarget {
    url: String,
    headers: Vec<(&'static str, String)>,
    insecure: bool,
}

pub fn get_console_websocket_ticket(ctx: &Ctx) -> Answer {
    let proxmox = proxmox::client_for_user(ctx)?;
    let vmid: i64 = ctx
        .query("VMID")
        .parse()
        .map_err(|_| fail(StatusCode::BAD_REQUEST, "Invalid VMID"))?;
    let vm = proxmox::find_vm(&proxmox, vmid).map_err(|e| {
        tracing::error!("console: cannot find VM {vmid}: {e:#}");
        let message = format!("Could not locate VM: {e:#}");
        fail(StatusCode::NOT_FOUND, message)
    })?;
    let no_ticket = |e: &dyn std::fmt::Display| {
        tracing::error!("console: no VNC ticket for VM {vmid}: {e}");
        let message = "Failed to create VNC ticket";
        fail(StatusCode::INTERNAL_SERVER_ERROR, message)
    };
    let options = json!({"websocket": true, "generate-password": true});
    let vnc: Value = proxmox
        .post(&vm.path("/vncproxy"), options)
        .map_err(|e| no_ticket(&e))?;
    let text = |name: &str| vnc[name].as_str().unwrap_or_default().to_owned();
    // Proxmox has sent the port as a number and as a text
    let port = vnc["port"].as_i64().or_else(|| text("port").parse().ok());
    let (ticket, Some(port)) = (text("ticket"), port) else {
        return Err(no_ticket(&"the answer has no port"));
    };
    if ticket.is_empty() {
        return Err(no_ticket(&"the answer has no ticket"));
    }
    let encoded = utf8_percent_encode(&ticket, NON_ALPHANUMERIC);
    let path = vm.path(&format!("/vncwebsocket?port={port}&vncticket={encoded}"));
    let (url, headers) = proxmox.address(&path).map_err(|e| no_ticket(&e))?;
    let target = VncTarget {
        url: url.replacen("http", "ws", 1), // https becomes wss
        headers,
        insecure: proxmox.insecure(),
    };
    let tickets = ctx.app.state::<Tickets>();
    let range = RangeVm::find(&ctx.app.db, "proxmoxID", vmid)?
        .map(|vm| Range::by_id(&ctx.app.db, vm.range()))
        .transpose()?
        .flatten()
        .map(|r| r.range_number());
    let holder = Holder::new(ctx.user()?, range);
    tickets.add(ticket.clone(), Target::Vnc(target), holder);
    let password = text("password");
    json(
        StatusCode::OK,
        &dto::GetConsoleWebsocketTicketResponse {
            ticket,
            password,
            port,
        },
    )
}

/// Opens a WebSocket for VNC, RDP or SSH. The ticket is from `/vm/console/ticket` or `POST /range/connect`.
pub fn vm_console_websocket_handler(ctx: &Ctx) -> Answer {
    let ticket = ctx.query("ticket");
    if ticket.is_empty() {
        return Err(fail(StatusCode::BAD_REQUEST, "Missing ticket"));
    }
    let (target, holder) = ctx
        .app
        .state::<Tickets>()
        .take(ticket)
        .ok_or_else(|| fail(StatusCode::FORBIDDEN, "Invalid or expired ticket"))?;
    let app = ctx.app.clone();
    Ok(Response::takeover(move |request| {
        open(request, target, holder.lost(app))
    }))
}

/// `lost` ends when the user may not use the machine any more.
async fn open(
    request: Request,
    target: Target,
    lost: impl Future<Output = ()> + Send + 'static,
) -> axum::response::Response {
    let (mut parts, _) = request.into_parts();
    let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
        Ok(upgrade) => upgrade.protocols(["binary"]),
        Err(e) => return e.into_response(),
    };
    let vnc = match target {
        Target::Rdp(rdp) => {
            return upgrade.on_upgrade(async move |mut browser| {
                let result = until(lost, rdp.serve(&mut browser)).await;
                close(browser, result).await;
            });
        }
        Target::Ssh(ssh) => {
            return upgrade.on_upgrade(async move |mut browser| {
                let result = until(lost, ssh.serve(&mut browser)).await;
                close(browser, result).await;
            });
        }
        Target::Vnc(vnc) => vnc,
    };
    // Before the browser gets its WebSocket, so that it sees whether there is a console
    let max = Duration::from_secs(30);
    let vm = match timeout(max, vnc.connect()).await {
        Ok(Ok(vm)) => vm,
        error => {
            let error = error.map(|r| r.err());
            tracing::error!("console: no connection to Proxmox: {error:?}");
            let answer = json!({"error": "Failed to connect to Hypervisor"});
            return (StatusCode::BAD_GATEWAY, axum::Json(answer)).into_response();
        }
    };
    upgrade.on_upgrade(async move |mut browser| {
        let (mut to_vm, from_vm) = vm.split();
        let from_vm = from_vm.filter_map(|message| {
            ready(match message {
                Ok(tungstenite::Message::Binary(data)) => Some(Ok(Message::Binary(data))),
                Ok(tungstenite::Message::Text(text)) => Some(Ok(Message::text(text.as_str()))),
                // Often there is no goodbye when a VM goes off
                Ok(tungstenite::Message::Close(_))
                | Err(
                    Error::Io(_) | Error::Protocol(ProtocolError::ResetWithoutClosingHandshake),
                ) => Some(Ok(Message::Close(None))),
                Ok(_) => None, // answered by the library
                Err(e) => Some(Err(e.into())),
            })
        });
        let result = until(lost, relay(&mut browser, from_vm, &mut to_vm)).await;
        let _ = timeout(Duration::from_secs(1), to_vm.close()).await;
        close(browser, result).await;
    })
}

async fn until(
    lost: impl Future<Output = ()>,
    session: impl Future<Output = anyhow::Result<()>>,
) -> anyhow::Result<()> {
    tokio::select! {
        result = session => result,
        () = lost => bail!("you do not have access any more"),
    }
}

impl Machine for &mut SplitSink<VncSocket, tungstenite::Message> {
    async fn send(&mut self, message: Message) -> anyhow::Result<()> {
        let message = match message {
            Message::Text(text) => tungstenite::Message::text(text.as_str()),
            Message::Binary(data) => tungstenite::Message::Binary(data),
            _ => return Ok(()),
        };
        Ok(SinkExt::send(self, message).await?)
    }
}

type VncSocket = WebSocketStream<Either<TlsStream<TcpStream>, TcpStream>>;

impl VncTarget {
    async fn connect(&self) -> anyhow::Result<VncSocket> {
        let mut request = self.url.as_str().into_client_request()?;
        for (name, value) in &self.headers {
            let name = HeaderName::from_static(name);
            request.headers_mut().insert(name, value.parse()?);
        }
        // Proxmox closes the connection without it
        let protocol = HeaderValue::from_static("binary");
        request
            .headers_mut()
            .insert(SEC_WEBSOCKET_PROTOCOL, protocol);

        let host = request.uri().host().context("the address has no host")?;
        let host = host.trim_matches(['[', ']']).to_owned();
        let secure = request.uri().scheme_str() == Some("wss");
        let port = request.uri().port_u16();
        let port = port.unwrap_or(if secure { 443 } else { 80 });
        let tcp = TcpStream::connect((host.as_str(), port)).await?;
        tcp.set_nodelay(true)?;
        let stream = if secure {
            let config = Arc::new(tls::client_config(self.insecure));
            let name = ServerName::try_from(host)?;
            let connector = tokio_rustls::TlsConnector::from(config);
            Either::Left(connector.connect(name, tcp).await?)
        } else {
            Either::Right(tcp)
        };
        let (socket, _) = tokio_tungstenite::client_async(request, stream).await?;
        Ok(socket)
    }
}

/// What gets the messages of the browser.
pub trait Machine {
    fn send(&mut self, message: Message) -> impl Future<Output = anyhow::Result<()>> + Send;
}

/// Passes messages both ways until one side ends or fails. The directions do not wait for each other: a machine that
/// is busy sending may not read.
pub async fn relay(
    browser: &mut WebSocket,
    from_machine: impl Stream<Item = anyhow::Result<Message>>,
    mut to_machine: impl Machine,
) -> anyhow::Result<()> {
    let (mut to_browser, mut from_browser) = browser.split();
    let up = async {
        loop {
            match timeout(SILENCE, from_browser.next()).await {
                Err(_) => bail!("the browser does not answer"),
                Ok(None | Some(Err(_) | Ok(Message::Close(_)))) => return Ok(()), // it has left
                Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => {}
                Ok(Some(Ok(message))) => to_machine.send(message).await?,
            }
        }
    };
    let down = async {
        let mut from_machine = std::pin::pin!(from_machine);
        let mut ping = interval(PING);
        loop {
            let message = tokio::select! {
                message = from_machine.next() => match message {
                    None | Some(Ok(Message::Close(_))) => return Ok(()),
                    Some(message) => message?,
                },
                _ = ping.tick() => Message::Ping(Default::default()),
            };
            if to_browser.send(message).await.is_err() {
                return Ok(());
            }
        }
    };
    tokio::select! {
        result = up => result,
        result = down => result,
    }
}

/// Tells the browser why a session has ended.
async fn close(mut browser: WebSocket, result: anyhow::Result<()>) {
    let (code, reason) = match result {
        Ok(()) => (close_code::NORMAL, String::new()),
        Err(e) => {
            tracing::debug!("remote session ended: {e:#}");
            let mut reason = format!("{e:#}");
            reason.truncate(reason.floor_char_boundary(120)); // a close message holds 123 bytes
            (close_code::ERROR, reason)
        }
    };
    let frame = CloseFrame {
        code,
        reason: reason.into(),
    };
    let goodbye = async {
        if browser.send(Message::Close(Some(frame))).await.is_ok() {
            // Closing with unread messages would lose the reason on its way
            while let Some(Ok(_)) = browser.recv().await {}
        }
    };
    let _ = timeout(Duration::from_secs(1), goodbye).await;
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::app::testing;
    use axum::Json;
    use rustls::pki_types::CertificateDer;
    use std::net::SocketAddr;
    use tokio::net::TcpListener;
    use tokio_tungstenite::MaybeTlsStream;

    pub type Browser = WebSocketStream<MaybeTlsStream<TcpStream>>;

    /// Runs the server and connects a browser with this ticket.
    pub async fn connect(app: &Arc<App>, ticket: &str) -> Result<Browser, tungstenite::Error> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let service =
            crate::server::router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async { axum::serve(listener, service).await });
        let ticket = utf8_percent_encode(ticket, NON_ALPHANUMERIC);
        let url = format!("ws://{address}/api/v2/vm/console/view?ticket={ticket}");
        Ok(tokio_tungstenite::connect_async(url).await?.0)
    }

    fn holder(app: &App) -> Holder {
        let user = User::all(&app.db).unwrap().pop();
        user.map_or_else(Holder::default, |u| Holder::new(&u, None))
    }

    #[test]
    fn access_ends() {
        let t = testing::app("");
        let (mut user, _) = t.user("CO", 2, false);
        let other = t.range("OTHER", 3);
        let own = Holder::new(&user, Some(2));
        let foreign = Holder::new(&user, Some(3));
        assert!(own.still_may(&t.app).unwrap());
        assert!(!foreign.still_may(&t.app).unwrap());
        user.add_to("ranges", other.id());
        t.app.db.save(&mut user).unwrap();
        assert!(foreign.still_may(&t.app).unwrap());
        user.set("tokenKey", "a-new-key-a-new-key-a-new-key-a-new-key");
        t.app.db.save(&mut user).unwrap();
        assert!(!own.still_may(&t.app).unwrap(), "a new password");
    }

    pub async fn connect_to(app: &Arc<App>, target: Target) -> Browser {
        app.state::<Tickets>().add("T".into(), target, holder(app));
        connect(app, "T").await.unwrap()
    }

    /// The next message, without pings. A close message comes as its code and reason.
    pub async fn next(browser: &mut Browser) -> Vec<u8> {
        loop {
            let message = timeout(Duration::from_secs(20), browser.next()).await;
            match message.expect("no message").unwrap().unwrap() {
                tungstenite::Message::Ping(_) => {}
                tungstenite::Message::Close(frame) => {
                    let frame = frame.unwrap();
                    return format!("{} {}", frame.code, frame.reason).into();
                }
                message => return message.into_data().to_vec(),
            }
        }
    }

    pub fn certificate() -> Arc<rustls::ServerConfig> {
        certificate_and_der().0
    }

    pub fn certificate_and_der() -> (Arc<rustls::ServerConfig>, CertificateDer<'static>) {
        let own = rcgen::generate_simple_self_signed(["127.0.0.1".into()]).unwrap();
        let key = own.signing_key.serialize_der().try_into().unwrap();
        let der = own.cert.der().clone();
        let config = rustls::ServerConfig::builder_with_provider(tls::provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![der.clone()], key)
            .unwrap();
        (Arc::new(config), der)
    }

    const TICKET: &str = "PVEVNC:a+b/c==";

    async fn proxmox(request: Request) -> axum::response::Response {
        let path = request.uri().path().to_owned();
        let data = match path.strip_prefix("/api2/json").unwrap() {
            "/cluster/resources" => json!([{"type": "qemu", "vmid": 101, "node": "pve"}]),
            "/nodes/pve/qemu/101/vncproxy" => {
                json!({"ticket": TICKET, "port": "5900", "password": "pw"})
            }
            "/nodes/pve/qemu/101/vncwebsocket" => {
                assert_eq!(
                    request.uri().query(),
                    Some("port=5900&vncticket=PVEVNC%3Aa%2Bb%2Fc%3D%3D")
                );
                assert_eq!(
                    request.headers()["authorization"],
                    "PVEAPIToken=ali@pam!lanista-token=secret"
                );
                let (mut parts, _) = request.into_parts();
                let upgrade = WebSocketUpgrade::from_request_parts(&mut parts, &()).await;
                let upgrade = upgrade.unwrap().protocols(["binary"]);
                return upgrade.on_upgrade(async |mut vnc| {
                    let message = vnc.recv().await.unwrap().unwrap();
                    let answer = [b"vm:", &message.into_data()[..]].concat();
                    vnc.send(Message::Binary(answer.into())).await.unwrap();
                }); // then the VM hangs up
            }
            _ => json!({}),
        };
        Json(json!({ "data": data })).into_response()
    }

    #[test]
    fn a_console_reaches_the_vnc_server() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://{}", listener.local_addr().unwrap());
        let router = axum::Router::new().fallback(proxmox);
        let tls = axum_server::tls_rustls::RustlsConfig::from_config(certificate());
        runtime.spawn(async {
            let server = axum_server::from_tcp_rustls(listener, tls).unwrap();
            server.serve(router.into_make_service()).await
        });
        let t = testing::app(&format!("proxmox_url: {url}\nproxmox_invalid_cert: true\n"));
        let (_, key) = t.user("ALI", 2, false);
        let ticket = |id: &str| {
            let path = format!("/vm/console/ticket?VMID={id}");
            t.call("GET", &path, &key, Value::Null)
        };
        assert_eq!(ticket("x").0, 400);
        assert_eq!(ticket("7").0, 404);
        let want = json!({"ticket": TICKET, "password": "pw", "port": 5900});
        assert_eq!(ticket("101"), (StatusCode::OK, want));

        runtime.block_on(async {
            let mut browser = connect(&t.app, TICKET).await.unwrap();
            let keys = tungstenite::Message::binary(vec![0, 255]);
            browser.send(keys).await.unwrap();
            assert_eq!(next(&mut browser).await, b"vm:\x00\xff");
            assert!(next(&mut browser).await.starts_with(b"1000"));
            // Once only
            assert!(connect(&t.app, TICKET).await.is_err());

            let mut target = VncTarget {
                url: url.replacen("http", "ws", 1),
                headers: Vec::new(),
                insecure: false,
            };
            let error = target.connect().await.err().unwrap();
            assert!(format!("{error:#}").contains("certificate"), "{error:#}");
            target.url = "ws://127.0.0.1:1/".into();
            let tickets = t.state::<Tickets>();
            tickets.add("T".into(), Target::Vnc(target), Holder::default());
            let Err(tungstenite::Error::Http(answer)) = connect(&t.app, "T").await else {
                panic!("a console without Proxmox");
            };
            assert_eq!(answer.status(), 502);
        });
    }

    #[test]
    fn old_tickets() {
        let target = || {
            Target::Vnc(VncTarget {
                url: String::new(),
                headers: Vec::new(),
                insecure: false,
            })
        };
        let tickets = Tickets::default();
        tickets.add("old".into(), target(), Holder::default());
        tickets.0.lock().get_mut("old").unwrap().0 -= TICKET_LIFE;
        assert!(tickets.take("old").is_none());
        tickets.add("older".into(), target(), Holder::default());
        tickets.0.lock().get_mut("older").unwrap().0 -= TICKET_LIFE;
        tickets.add("new".into(), target(), Holder::default());
        assert_eq!(tickets.0.lock().len(), 1);
        assert!(tickets.take("new").is_some() && tickets.take("new").is_none());
    }

    /// Both sides send more than the connections hold, and read only later.
    #[test]
    fn a_busy_machine_does_not_block() {
        let t = testing::app("");
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("ws://{}/", listener.local_addr().unwrap());
            const MESSAGES: usize = 300;
            tokio::spawn(async move {
                let (tcp, _) = listener.accept().await.unwrap();
                #[allow(clippy::result_large_err)] // the type is from the library
                let protocol = |_: &_, mut answer: tungstenite::handshake::server::Response| {
                    let value = HeaderValue::from_static("binary");
                    answer.headers_mut().insert(SEC_WEBSOCKET_PROTOCOL, value);
                    Ok(answer)
                };
                let mut vm = tokio_tungstenite::accept_hdr_async(tcp, protocol)
                    .await
                    .unwrap();
                for _ in 0..MESSAGES {
                    vm.send(tungstenite::Message::binary(vec![1; 64 << 10]))
                        .await
                        .unwrap();
                }
                for _ in 0..MESSAGES {
                    vm.next().await.unwrap().unwrap();
                }
                vm.close(None).await.unwrap();
                while vm.next().await.is_some() {}
            });
            let target = VncTarget {
                url,
                headers: Vec::new(),
                insecure: false,
            };
            let (mut send, mut receive) = connect_to(&t.app, Target::Vnc(target)).await.split();
            let sending = async {
                for _ in 0..MESSAGES {
                    send.send(tungstenite::Message::binary(vec![2; 64 << 10]))
                        .await
                        .unwrap();
                }
            };
            let receiving = async {
                let mut bytes = 0;
                while let Some(Ok(message)) = receive.next().await {
                    bytes += if message.is_binary() {
                        message.len()
                    } else {
                        0
                    };
                }
                bytes
            };
            let both = async { tokio::join!(sending, receiving) };
            let (_, bytes) = timeout(Duration::from_secs(30), both).await.unwrap();
            assert_eq!(bytes, MESSAGES * (64 << 10));
        });
    }
}
