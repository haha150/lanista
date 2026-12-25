//! Notifications by e-mail: just enough SMTP to hand a text to a mail server.

use super::services::Address;
use super::{Payload, TIMEOUT};
use anyhow::{Context, bail, ensure};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use rustls::pki_types::ServerName;
use rustls::{ClientConnection, StreamOwned};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

struct Session(BufReader<Box<dyn Stream>>);

impl Session {
    /// Sends a line, and returns the answer when it has the expected code. `what` is for the error: the line can be a
    /// password.
    fn say(&mut self, what: &str, line: &str, expected: &str) -> anyhow::Result<String> {
        let stream = self.0.get_mut();
        stream.write_all(format!("{line}\r\n").as_bytes())?;
        stream.flush()?;
        self.listen(what, expected)
    }

    fn listen(&mut self, what: &str, expected: &str) -> anyhow::Result<String> {
        let mut answer = String::new();
        loop {
            let start = answer.len();
            let read = (&mut self.0).take(4096).read_line(&mut answer)?;
            ensure!(read > 0, "the mail server ended the connection ({what})");
            // `250-` goes on, `250 ` is the last line
            if answer.as_bytes().get(start + 3) != Some(&b'-') {
                break;
            }
            ensure!(answer.len() < 1 << 16, "the answer to {what} is too long");
        }
        ensure!(
            answer.starts_with(expected),
            "{what}: the mail server answers {}",
            answer.trim_end()
        );
        Ok(answer)
    }
}

fn encrypt(stream: TcpStream, host: &str) -> anyhow::Result<Box<dyn Stream>> {
    let config = Arc::new(lanista_core::tls::client_config(false));
    let name = ServerName::try_from(host.to_owned()).context("invalid name of the mail server")?;
    let connection = ClientConnection::new(config, name)?;
    Ok(Box::new(StreamOwned::new(connection, stream)))
}

fn connect(host: &str, port: u16) -> anyhow::Result<TcpStream> {
    let addresses = (host, port)
        .to_socket_addrs()
        .context("cannot find the mail server")?;
    let mut last = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, TIMEOUT) {
            Ok(stream) => {
                stream.set_read_timeout(Some(TIMEOUT))?;
                stream.set_write_timeout(Some(TIMEOUT))?;
                return Ok(stream);
            }
            Err(e) => last = Some(e),
        }
    }
    match last {
        Some(e) => Err(e).context("cannot connect to the mail server"),
        None => bail!("the mail server has no address"),
    }
}

pub fn send(a: &Address, payload: &Payload) -> anyhow::Result<()> {
    let address = |text: &str| {
        // A plus in an address becomes a space in a URL
        let text = text.trim().replace(' ', "+");
        ensure!(
            !text.is_empty() && !text.contains(|c: char| c.is_control() || matches!(c, '<' | '>')),
            "invalid e-mail address"
        );
        Ok(text)
    };
    let from = address(a.get(&["fromaddress", "from"])).context("fromAddress")?;
    let to = a.get(&["toaddresses", "to"]).split(',').map(address);
    let to = to
        .collect::<anyhow::Result<Vec<_>>>()
        .context("toAddresses")?;
    let port = a.port.unwrap_or(25);
    let client = match a.get(&["clienthost"]) {
        "" => "localhost".to_owned(),
        "auto" => nix::unistd::gethostname()?.to_string_lossy().into_owned(),
        name => name.to_owned(),
    };
    ensure!(!client.contains(char::is_control), "invalid clientHost");
    let hello = format!("EHLO {client}");
    let encryption = a.get(&["encryption"]).to_lowercase();
    let mut encrypted =
        encryption == "implicittls" || port == 465 && matches!(&*encryption, "" | "auto");

    let stream = connect(&a.host, port)?;
    let first: Box<dyn Stream> = if encrypted {
        encrypt(stream.try_clone()?, &a.host)?
    } else {
        Box::new(stream.try_clone()?)
    };
    let mut session = Session(BufReader::new(first));
    session.listen("connect", "220")?;
    let mut features = session.say("EHLO", &hello, "250")?;
    let has = |features: &str, name: &str| features.to_uppercase().contains(name);
    if !encrypted && a.flag(&["usestarttls", "starttls"], true) {
        if has(&features, "STARTTLS") {
            session.say("STARTTLS", "STARTTLS", "220")?;
            // What came before the encryption does not count
            session = Session(BufReader::new(encrypt(stream, &a.host)?));
            features = session.say("EHLO", &hello, "250")?;
            encrypted = true;
        } else {
            tracing::warn!("the mail server has no encryption");
        }
    }
    log_in(&mut session, a, encrypted)?;

    let name = a.get(&["fromname"]).replace(char::is_control, "");
    let eight_bit = if has(&features, "8BITMIME") {
        " BODY=8BITMIME"
    } else {
        ""
    };
    for to in &to {
        session.say(
            "MAIL FROM",
            &format!("MAIL FROM:<{from}>{eight_bit}"),
            "250",
        )?;
        session.say("RCPT TO", &format!("RCPT TO:<{to}>"), "25")?;
        session.say("DATA", "DATA", "354")?;
        let mut text = format!(
            "Subject: {}\nDate: {}\nTo: {to}\nFrom: {name} <{from}>\nMIME-Version: 1.0\n\
             Content-Type: text/plain; charset=\"UTF-8\"\nContent-Transfer-Encoding: 8bit\n",
            payload.subject,
            chrono::Local::now().to_rfc2822()
        );
        for line in payload.message.lines() {
            // A line with one dot would be the end, and longer ones than 998 are not allowed
            let characters: Vec<char> = line.chars().collect();
            let parts = characters.chunks(240).map(String::from_iter);
            let line = parts.collect::<Vec<_>>().join("\n");
            text += "\n";
            text += &line;
        }
        let text = text.replace('\n', "\r\n").replace("\r\n.", "\r\n..");
        session.say("the message", &format!("{text}\r\n."), "250")?;
    }
    // The mail is on its way, also when this fails
    let _ = session.say("QUIT", "QUIT", "221");
    Ok(())
}

fn log_in(session: &mut Session, a: &Address, encrypted: bool) -> anyhow::Result<()> {
    let kind = match &*a.get(&["auth"]).to_lowercase() {
        "" | "unknown" if a.user.is_empty() => return Ok(()),
        "none" => return Ok(()),
        "" | "unknown" => "plain".to_owned(),
        kind => kind.to_owned(),
    };
    ensure!(
        encrypted || matches!(&*a.host, "localhost" | "127.0.0.1" | "::1"),
        "the password would be sent without encryption"
    );
    let (user, password) = (&a.user, &a.password);
    let line = match &*kind {
        "plain" => {
            let login = BASE64_STANDARD.encode(format!("\0{user}\0{password}"));
            format!("AUTH PLAIN {login}")
        }
        "oauth2" => {
            let login = format!("user={user}\x01auth=Bearer {password}\x01\x01");
            format!("AUTH XOAUTH2 {}", BASE64_STANDARD.encode(login))
        }
        _ => bail!("auth={kind} is not supported"),
    };
    session.say("AUTH", &line, "235")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn sends_a_mail() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let (mut all, mut in_data) = (Vec::new(), false);
            stream.write_all(b"220 hello\r\n").unwrap();
            for line in lines {
                let line = line.unwrap();
                let answer = match line.split(' ').next().unwrap() {
                    "." => "250 taken",
                    _ if in_data => "",
                    "EHLO" => "250-test\r\n250 8BITMIME",
                    "AUTH" => "235 ok",
                    "DATA" => "354 go on",
                    "QUIT" => "221 bye",
                    _ => "250 ok",
                };
                in_data = (in_data || line == "DATA") && line != ".";
                if !answer.is_empty() {
                    stream
                        .write_all(format!("{answer}\r\n").as_bytes())
                        .unwrap();
                }
                let is_end = line == "QUIT";
                all.push(line);
                if is_end {
                    break;
                }
            }
            all
        });
        let payload = Payload {
            subject: "Title".into(),
            message: "one\n.\nthree".into(),
            ..Payload::default()
        };
        let url = format!("smtp://u:p@127.0.0.1:{port}/?from=a@x&to=b+c@x&fromname=Me");
        send(&Address::parse(&url).unwrap(), &payload).unwrap();
        let lines = server.join().unwrap();
        for expected in [
            "AUTH PLAIN AHUAcA==",
            "RCPT TO:<b+c@x>",
            "Subject: Title",
            "From: Me <a@x>",
        ] {
            assert!(lines.iter().any(|l| l == expected), "{expected} {lines:?}");
        }
        assert_eq!(
            lines[lines.len() - 6..],
            ["", "one", "..", "three", ".", "QUIT"]
        );

        for bad in [
            "smtp://h/?to=a@x",
            "smtp://h/?from=a@x",
            "smtp://h/?from=a@x&to=b%0Ax",
        ] {
            assert!(send(&Address::parse(bad).unwrap(), &payload).is_err());
        }
    }
}
