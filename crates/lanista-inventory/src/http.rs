//! A small HTTP/1.1 client: requests to one server from several threads, over connections that are kept open.
//!
//! The usual libraries hide the reason in the status line ("500 QEMU guest agent is not running"), where Proxmox puts its error
//! messages. The error texts are those of Go's `net/http`.

use std::io::{self, BufRead as _, BufReader, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs as _};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};

use crate::tls;

const MAX_REDIRECTS: usize = 10;
const MAX_HEAD: u64 = 1 << 20;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

pub struct Client {
    tls: Arc<ClientConfig>,
    /// Whether connecting may only take a certain time. The Go program had no limit together with `--trust-invalid-certs`.
    limit_connecting: bool,
    idle: Mutex<Vec<Connection>>,
}

pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    /// Only sent to the server of the first request, not to where that redirects.
    pub secret_headers: &'a [(&'a str, &'a str)],
    pub json: Option<&'a str>,
}

pub struct Response {
    pub code: u16,
    /// Code and reason, such as `500 no such pool`.
    pub status: String,
    pub location: Option<String>,
    /// The answer, or why it did not arrive completely.
    pub body: Result<Vec<u8>, String>,
}

impl Client {
    pub fn new(tls: Arc<ClientConfig>, limit_connecting: bool) -> Self {
        Self {
            tls,
            limit_connecting,
            idle: Mutex::default(),
        }
    }

    /// Sends a request and follows redirects: Proxmox answers `http://` with one to `https://`.
    pub fn send(&self, request: &Request<'_>) -> Result<Response, String> {
        let mut address = request.url.to_owned();
        let mut method = request.method;
        let mut json = request.json;
        let mut url = Url::parse(&address)?;
        let first_host = url.host.clone();
        for _ in 0..=MAX_REDIRECTS {
            let headers = if url.host == first_host {
                request.secret_headers
            } else {
                &[]
            };
            let response = head(method, &url, headers, json)
                .and_then(|request| self.exchange(&url, &request))
                .map_err(|error| wrap(method, &address, &error))?;
            let Some(location) = response
                .location
                .as_deref()
                .filter(|_| matches!(response.code, 301..=303 | 307 | 308))
            else {
                return Ok(response);
            };
            address = url.join(location);
            url = Url::parse(&address)?;
            if response.code <= 303 {
                method = "GET";
                json = None;
            }
        }
        Err(wrap(method, &address, "stopped after 10 redirects"))
    }

    fn exchange(&self, url: &Url, request: &str) -> Result<Response, String> {
        if !matches!(url.scheme.as_str(), "http" | "https") {
            return Err(format!("unsupported protocol scheme {:?}", url.scheme));
        }
        if url.host.is_empty() {
            return Err("http: no Host in request URL".into());
        }
        // The server may have closed a kept connection in the meantime; then nothing was answered, and a new one is needed.
        while let Some(mut connection) = self.take_idle(&url.origin()) {
            if let Ok(true) = connection.ask(request) {
                return self.receive(connection);
            }
        }
        let mut connection = self.connect(url)?;
        match connection.ask(request) {
            Ok(true) => self.receive(connection),
            Ok(false) => Err("EOF".into()),
            Err(error) => Err(connection.io_error(&error)),
        }
    }

    fn receive(&self, mut connection: Connection) -> Result<Response, String> {
        let (response, reusable) = connection.receive()?;
        if reusable {
            self.idle
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(connection);
        }
        Ok(response)
    }

    fn take_idle(&self, origin: &str) -> Option<Connection> {
        let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        let index = idle
            .iter()
            .rposition(|connection| connection.origin == origin)?;
        Some(idle.swap_remove(index))
    }

    fn connect(&self, url: &Url) -> Result<Connection, String> {
        let host = url.host.as_str();
        let addresses = (host, url.port)
            .to_socket_addrs()
            .map_err(|_| format!("dial tcp: lookup {host}: no such host"))?;
        let mut first_error = None;
        for address in addresses {
            let result = if self.limit_connecting {
                TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)
            } else {
                TcpStream::connect(address)
            };
            match result {
                Ok(stream) => return self.secure(stream, url),
                Err(error) if error.kind() == ErrorKind::TimedOut && self.limit_connecting => {
                    first_error.get_or_insert(format!("dial tcp {address}: i/o timeout"));
                }
                Err(error) => {
                    first_error
                        .get_or_insert(format!("dial tcp {address}: connect: {}", io_text(&error)));
                }
            }
        }
        Err(first_error.unwrap_or_else(|| format!("dial tcp: lookup {host}: no such host")))
    }

    fn secure(&self, stream: TcpStream, url: &Url) -> Result<Connection, String> {
        // Only a small delay is lost if this does not work.
        let _ = stream.set_nodelay(true);
        let stream = if url.scheme == "https" {
            Stream::Tls(Box::new(self.handshake(stream, &url.host)?))
        } else {
            Stream::Plain(stream)
        };
        Ok(Connection {
            origin: url.origin(),
            stream: BufReader::new(stream),
        })
    }

    fn handshake(
        &self,
        mut stream: TcpStream,
        host: &str,
    ) -> Result<StreamOwned<ClientConnection, TcpStream>, String> {
        let name = ServerName::try_from(host.to_owned())
            .map_err(|_| format!("tls: invalid server name {host:?}"))?;
        let mut session = ClientConnection::new(Arc::clone(&self.tls), name)
            .map_err(|error| tls::error_text(&error))?;
        let timeout = self.limit_connecting.then_some(HANDSHAKE_TIMEOUT);
        let result = (|| {
            stream.set_read_timeout(timeout)?;
            session.write_tls(&mut stream)?;
            // Asking a server without TLS is a common mistake, and worth a clear message.
            let mut start = [0; 5];
            if stream.peek(&mut start)? == start.len() && &start == b"HTTP/" {
                return Err(io::Error::other(
                    "http: server gave HTTP response to HTTPS client",
                ));
            }
            while session.is_handshaking() {
                session.complete_io(&mut stream)?;
            }
            stream.set_read_timeout(None)
        })();
        match result {
            Ok(()) => Ok(StreamOwned::new(session, stream)),
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
                    && timeout.is_some() =>
            {
                Err("net/http: TLS handshake timeout".into())
            }
            Err(error) => Err(socket_error(&error, &stream)),
        }
    }
}

/// Go puts the request in front of the error.
fn wrap(method: &str, url: &str, error: &str) -> String {
    let method = if method == "POST" { "Post" } else { "Get" };
    format!("{method} {url:?}: {error}")
}

/// The request with its body, or the error of a header that would break it.
fn head(
    method: &str,
    url: &Url,
    headers: &[(&str, &str)],
    json: Option<&str>,
) -> Result<String, String> {
    let mut out = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\n",
        url.target, url.authority
    );
    out.push_str("User-Agent: lanista-dynamic-inventory\r\nAccept: application/json\r\n");
    for (name, value) in headers {
        if value
            .bytes()
            .any(|byte| byte.is_ascii_control() && byte != b'\t')
        {
            return Err(format!("net/http: invalid header field value for {name:?}"));
        }
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(json) = json {
        out.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            json.len()
        ));
    }
    out.push_str("\r\n");
    out.push_str(json.unwrap_or_default());
    Ok(out)
}

enum Stream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buffer),
            // Many servers end the connection without ending TLS first.
            Self::Tls(stream) => match stream.read(buffer) {
                Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(0),
                result => result,
            },
        }
    }
}

impl Stream {
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.write_all(data),
            Self::Tls(stream) => stream.write_all(data).and_then(|()| stream.flush()),
        }
    }

    fn socket(&self) -> &TcpStream {
        match self {
            Self::Plain(stream) => stream,
            Self::Tls(stream) => &stream.sock,
        }
    }
}

struct Connection {
    origin: String,
    stream: BufReader<Stream>,
}

impl Connection {
    /// Sends a request and waits for the first byte of the answer; false when the server closed the connection instead.
    fn ask(&mut self, request: &str) -> io::Result<bool> {
        self.stream.get_mut().write(request.as_bytes())?;
        Ok(!self.stream.fill_buf()?.is_empty())
    }

    fn io_error(&self, error: &io::Error) -> String {
        socket_error(error, self.stream.get_ref().socket())
    }

    /// Reads an answer, and tells whether the connection can be used again.
    fn receive(&mut self) -> Result<(Response, bool), String> {
        const BROKEN: &str = "net/http: HTTP/1.x transport connection broken:";
        loop {
            let mut limit = MAX_HEAD;
            let line = self.line(&mut limit)?;
            let malformed =
                |what: &str, text: &str| format!("{BROKEN} malformed HTTP {what} {text:?}");
            let (version, status) = line
                .split_once(' ')
                .ok_or_else(|| malformed("response", &line))?;
            let status = status.trim_start_matches(' ');
            let code = status.split(' ').next().unwrap_or_default();
            let code: u16 = Some(code)
                .filter(|code| code.len() == 3 && code.bytes().all(|byte| byte.is_ascii_digit()))
                .and_then(|code| code.parse().ok())
                .ok_or_else(|| malformed("status code", code))?;
            if !version.starts_with("HTTP/1.") {
                return Err(malformed("version", version));
            }

            let mut length = None;
            let mut chunked = false;
            let mut location = None;
            let mut keep = version != "HTTP/1.0";
            loop {
                let line = self.line(&mut limit)?;
                if line.is_empty() {
                    break;
                }
                let (name, value) = line
                    .split_once(':')
                    .ok_or_else(|| format!("{BROKEN} malformed MIME header line: {line}"))?;
                let value = value.trim();
                match name.to_ascii_lowercase().as_str() {
                    "content-length" => {
                        let number = value
                            .parse::<u64>()
                            .map_err(|_| format!("{BROKEN} bad Content-Length {value:?}"))?;
                        length = Some(number);
                    }
                    "transfer-encoding" => chunked = value.eq_ignore_ascii_case("chunked"),
                    "connection" => {
                        keep = !value.eq_ignore_ascii_case("close")
                            && (keep || value.eq_ignore_ascii_case("keep-alive"))
                    }
                    "location" => location = Some(value.to_owned()),
                    _ => {}
                }
            }
            if code < 200 {
                continue;
            }

            let mut body = Vec::new();
            let result = if matches!(code, 204 | 304) {
                Ok(())
            } else if chunked {
                self.chunks(&mut body)
            } else if let Some(length) = length {
                self.exactly(length, &mut body)
            } else {
                keep = false;
                self.stream
                    .read_to_end(&mut body)
                    .map(|_| ())
                    .map_err(|error| self.io_error(&error))
            };
            let reusable = keep && result.is_ok();
            return Ok((
                Response {
                    code,
                    status: status.to_owned(),
                    location,
                    body: result.map(|()| body),
                },
                reusable,
            ));
        }
    }

    /// A line without its end.
    fn line(&mut self, limit: &mut u64) -> Result<String, String> {
        let mut line = Vec::new();
        let result = self
            .stream
            .by_ref()
            .take(*limit)
            .read_until(b'\n', &mut line);
        *limit -= result.map_err(|error| self.io_error(&error))? as u64;
        if line.pop() != Some(b'\n') {
            return Err(match limit {
                0 => {
                    format!("net/http: server response headers exceeded {MAX_HEAD} bytes; aborted")
                }
                _ => "unexpected EOF".into(),
            });
        }
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        Ok(String::from_utf8_lossy(&line).into_owned())
    }

    fn exactly(&mut self, length: u64, body: &mut Vec<u8>) -> Result<(), String> {
        let result = self.stream.by_ref().take(length).read_to_end(body);
        match result {
            Ok(read) if read as u64 == length => Ok(()),
            Ok(_) => Err("unexpected EOF".into()),
            Err(error) => Err(self.io_error(&error)),
        }
    }

    fn chunks(&mut self, body: &mut Vec<u8>) -> Result<(), String> {
        loop {
            let mut limit = MAX_HEAD;
            let line = self.line(&mut limit)?;
            let size = line.split(';').next().unwrap_or_default().trim();
            let size = u64::from_str_radix(size, 16).map_err(|_| "invalid byte in chunk length")?;
            self.exactly(size, body)?;
            // Trailers may follow the last chunk.
            while !self.line(&mut limit)?.is_empty() {
                if size > 0 {
                    return Err("malformed chunked encoding".into());
                }
            }
            if size == 0 {
                return Ok(());
            }
        }
    }
}

fn socket_error(error: &io::Error, socket: &TcpStream) -> String {
    if let Some(error) = error
        .get_ref()
        .and_then(|error| error.downcast_ref::<rustls::Error>())
    {
        return tls::error_text(error);
    }
    if error.kind() == ErrorKind::UnexpectedEof {
        return "EOF".into();
    }
    match (
        error.raw_os_error(),
        socket.local_addr(),
        socket.peer_addr(),
    ) {
        (Some(_), Ok(local), Ok(peer)) => {
            format!("read tcp {local}->{peer}: read: {}", io_text(error))
        }
        _ => io_text(error),
    }
}

/// The texts of the system, which differ between C libraries, as Go has them.
fn io_text(error: &io::Error) -> String {
    match error.kind() {
        ErrorKind::ConnectionRefused => "connection refused".into(),
        ErrorKind::ConnectionReset => "connection reset by peer".into(),
        ErrorKind::HostUnreachable => "no route to host".into(),
        ErrorKind::NetworkUnreachable => "network is unreachable".into(),
        ErrorKind::TimedOut => "connection timed out".into(),
        ErrorKind::BrokenPipe => "broken pipe".into(),
        _ => error.to_string(),
    }
}

#[derive(Debug)]
struct Url {
    scheme: String,
    /// Name or address, without brackets.
    host: String,
    port: u16,
    /// Host and port as written.
    authority: String,
    /// Path and query.
    target: String,
}

impl Url {
    fn parse(text: &str) -> Result<Self, String> {
        let problem = |what: &str| format!("parse {text:?}: {what}");
        if text.bytes().any(|byte| byte.is_ascii_control()) {
            return Err(problem("net/url: invalid control character in URL"));
        }
        let is_scheme = |scheme: &&str| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte))
        };
        let (scheme, rest) = match text.split_once(':') {
            Some((scheme, rest)) if is_scheme(&scheme) => (scheme.to_ascii_lowercase(), rest),
            Some(("", _)) => return Err(problem("missing protocol scheme")),
            Some((start, _)) if !start.contains('/') => {
                return Err(problem("first path segment in URL cannot contain colon"));
            }
            _ => (String::new(), text),
        };
        let default_port = if scheme == "http" { 80 } else { 443 };
        let rest = rest.strip_prefix("//").unwrap_or_default();
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, target) = rest.split_at(end);
        let authority = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) if !port.contains(']') => (host, port),
            _ => (authority, ""),
        };
        let port = if port.is_empty() {
            default_port
        } else {
            port.parse().map_err(|_| {
                problem(&format!("invalid port {:?} after host", format!(":{port}")))
            })?
        };
        let target = target.split('#').next().unwrap_or_default();
        Ok(Self {
            scheme,
            host: host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_ascii_lowercase(),
            port,
            authority: authority.to_owned(),
            target: escape_target(
                if target.starts_with('/') {
                    target.to_owned()
                } else {
                    format!("/{target}")
                }
                .as_str(),
            ),
        })
    }

    fn origin(&self) -> String {
        format!("{}://{}:{}", self.scheme, self.host, self.port)
    }

    /// The address that a redirect from here points to.
    fn join(&self, location: &str) -> String {
        if let Some(rest) = location.strip_prefix("//") {
            format!("{}://{rest}", self.scheme)
        } else if location.starts_with('/') {
            format!("{}://{}{location}", self.scheme, self.authority)
        } else if location.contains("://") {
            location.to_owned()
        } else {
            let path = self.target.split('?').next().unwrap_or_default();
            let directory = path.rfind('/').map_or("/", |end| &path[..=end]);
            format!("{}://{}{directory}{location}", self.scheme, self.authority)
        }
    }
}

/// Keeps what is already encoded; only what would break the request line is changed.
fn escape_target(target: &str) -> String {
    let mut out = String::with_capacity(target.len());
    for byte in target.bytes() {
        if byte <= b' ' || byte >= 0x7f || b"\"<>\\^`{|}".contains(&byte) {
            out.push_str(&format!("%{byte:02X}"));
        } else {
            out.push(char::from(byte));
        }
    }
    out
}

/// Encodes a value for the query of a URL.
pub fn escape_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte))
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    /// Answers each connection with the next of `answers`, whatever is asked, and closes it.
    fn serve(answers: Vec<&'static [u8]>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            for answer in answers {
                let mut stream = listener.accept().unwrap().0;
                let _ = stream.read(&mut [0; 4096]).unwrap();
                stream.write_all(answer).unwrap();
            }
        });
        url
    }

    fn get(url: &str) -> Result<Response, String> {
        let client = Client::new(tls::client_config(true).unwrap(), false);
        client.send(&Request {
            method: "GET",
            url,
            secret_headers: &[],
            json: None,
        })
    }

    fn body(answer: &'static [u8]) -> Result<String, String> {
        get(&serve(vec![answer]))
            .unwrap()
            .body
            .map(|body| String::from_utf8(body).unwrap())
    }

    #[test]
    fn bodies() {
        assert_eq!(
            body(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nabc").as_deref(),
            Ok("ab")
        );
        assert_eq!(body(b"HTTP/1.0 200 OK\r\n\r\nabc").as_deref(), Ok("abc"));
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n1;x=y\r\nd\r\n0\r\nTrailer: x\r\n\r\n";
        assert_eq!(body(chunked).as_deref(), Ok("abcd"));
        assert_eq!(
            body(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nabc"),
            Err("unexpected EOF".into())
        );
        assert_eq!(
            body(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 204 No Content\r\n\r\n").as_deref(),
            Ok("")
        );
    }

    #[test]
    fn reason_is_kept() {
        let response = get(&serve(vec![
            b"HTTP/1.1 500 no such pool 'x'\r\nContent-Length: 0\r\n\r\n",
        ]))
        .unwrap();
        assert_eq!(
            (response.code, response.status.as_str()),
            (500, "500 no such pool 'x'")
        );
    }

    #[test]
    fn broken_answers() {
        let error = |answer| {
            let url = serve(vec![answer]);
            get(&url)
                .err()
                .unwrap()
                .strip_prefix(&format!("Get {url:?}: "))
                .unwrap()
                .to_owned()
        };
        assert_eq!(error(b""), "EOF");
        let broken = "net/http: HTTP/1.x transport connection broken: malformed HTTP";
        assert_eq!(
            error(b"garbage\r\n"),
            format!("{broken} response \"garbage\"")
        );
        assert_eq!(
            error(b"HTTP/1.1 20 x\r\n"),
            format!("{broken} status code \"20\"")
        );
    }

    #[test]
    fn redirects() {
        let url = serve(vec![
            b"HTTP/1.1 301 Moved\r\nLocation: /b\r\nContent-Length: 0\r\n\r\n",
            b"HTTP/1.1 200 OK\r\n\r\nx",
        ]);
        assert_eq!(get(&url).unwrap().body.unwrap(), b"x");
        let again: &[u8] = b"HTTP/1.1 302 Found\r\nLocation: /\r\nContent-Length: 0\r\n\r\n";
        assert!(
            get(&serve(vec![again; 11]))
                .err()
                .unwrap()
                .ends_with("stopped after 10 redirects")
        );
    }

    #[test]
    fn nobody_listens() {
        let address = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let want =
            format!("Get \"http://{address}/x\": dial tcp {address}: connect: connection refused");
        assert_eq!(get(&format!("http://{address}/x")).err().unwrap(), want);
    }

    #[test]
    fn urls() {
        let url = Url::parse("https://user:pw@[::1]:8006/api2/json?a=b c#x").unwrap();
        assert_eq!(
            (url.host.as_str(), url.port, url.target.as_str()),
            ("::1", 8006, "/api2/json?a=b%20c")
        );
        assert_eq!(url.authority, "[::1]:8006");
        assert_eq!(url.join("x"), "https://[::1]:8006/api2/x");
        assert_eq!(url.join("https://b/"), "https://b/");
        assert_eq!(Url::parse("http://pve").unwrap().port, 80);
        let error = Url::parse("10.0.0.1:8006/x").unwrap_err();
        assert_eq!(
            error,
            "parse \"10.0.0.1:8006/x\": first path segment in URL cannot contain colon"
        );
        assert_eq!(
            get("pve:8006/x").err().unwrap(),
            "Get \"pve:8006/x\": unsupported protocol scheme \"pve\""
        );
        assert_eq!(escape_query("a/b c&é"), "a%2Fb+c%26%C3%A9");
    }
}
