//! The services that take a notification as an HTTP request.

use super::{Payload, TIMEOUT};
use anyhow::{Context, bail, ensure};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use percent_encoding::percent_decode_str;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;
use url::Url;
use url::form_urlencoded::Serializer;

const LOGO: &str =
    "https://raw.githubusercontent.com/haha150/lanista/main/docs/static/img/logo.png";
const FORM: &str = "application/x-www-form-urlencoded";
const JSON: &str = "application/json";

/// An address `service://user:password@host:port/path?key=value`.
pub struct Address {
    pub user: String,
    pub password: String,
    pub host: String,
    pub port: Option<u16>,
    pub path: Vec<String>,
    query: Vec<(String, String)>,
    url: Url,
}

impl Address {
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        // Not the reason alone, but never the text: there are passwords in it
        let url = Url::parse(text).context("the address is no valid URL")?;
        let decode = |text: &str| percent_decode_str(text).decode_utf8_lossy().into_owned();
        Ok(Self {
            user: decode(url.username()),
            password: decode(url.password().unwrap_or_default()),
            host: decode(url.host_str().unwrap_or_default()),
            port: url.port(),
            path: url.path().split('/').skip(1).map(decode).collect(),
            query: url.query_pairs().into_owned().collect(),
            url,
        })
    }

    /// The first of some keys that is set. Upper and lower case are the same.
    pub fn get(&self, keys: &[&str]) -> &str {
        let is_one = |key: &String| keys.iter().any(|k| k.eq_ignore_ascii_case(key));
        self.query
            .iter()
            .find(|(k, _)| is_one(k))
            .map_or("", |(_, v)| v)
    }

    pub fn flag(&self, keys: &[&str], default: bool) -> bool {
        match &*self.get(keys).to_lowercase() {
            "true" | "1" | "yes" | "y" => true,
            "false" | "0" | "no" | "n" => false,
            _ => default,
        }
    }

    fn list(&self, keys: &[&str]) -> Vec<&str> {
        let all = self.get(keys).split(',');
        all.filter(|v| !v.is_empty()).collect()
    }

    fn part(&self, index: usize) -> &str {
        self.path.get(index).map_or("", |p| p)
    }

    fn host_and_port(&self) -> String {
        match self.port {
            Some(port) => format!("{}:{port}", self.host),
            None => self.host.clone(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    /// Takes any certificate.
    pub insecure: bool,
}

impl Request {
    fn new(url: impl Into<String>, content_type: &str, body: String) -> Self {
        Self {
            method: "POST".into(),
            url: url.into(),
            headers: vec![("Content-Type".into(), content_type.into())],
            body,
            insecure: false,
        }
    }

    fn json(url: impl Into<String>, body: &Value) -> Self {
        Self::new(url, JSON, body.to_string())
    }

    fn form(url: impl Into<String>, values: &[(&str, &str)]) -> Self {
        let body = Serializer::new(String::new()).extend_pairs(values).finish();
        Self::new(url, FORM, body)
    }

    fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        let value = value.into();
        if !value.is_empty() {
            self.headers.push((name.into(), value));
        }
        self
    }

    fn login(self, user: &str, password: &str) -> Self {
        let login = BASE64_STANDARD.encode(format!("{user}:{password}"));
        self.header("Authorization", format!("Basic {login}"))
    }

    pub fn send(self) -> anyhow::Result<()> {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .proxy(lanista_core::web_proxy::for_ureq())
            .tls_config(lanista_core::tls::ureq_config(self.insecure))
            .user_agent("lanista")
            .allow_non_standard_methods(true)
            .build()
            .new_agent();
        let mut request = http::Request::builder().method(&*self.method).uri(self.url);
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        let mut answer = agent.run(request.body(self.body)?)?;
        let status = answer.status();
        let text = answer.body_mut().read_to_string().unwrap_or_default();
        // Slack answers with 200 also to an error
        let failed = serde_json::from_str(&text).is_ok_and(|a: Value| a["ok"] == false);
        if !status.is_success() || failed {
            let text: String = text.chars().take(300).collect();
            bail!("the service answers {status}: {text}");
        }
        Ok(())
    }
}

/// Shortens a text. Services refuse longer ones, and with many errors that would be when a message matters most.
fn limit(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let start: String = text.chars().take(max.saturating_sub(5)).collect();
    format!("{start} [...]")
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\'', "&#39;")
        .replace('"', "&#34;")
}

/// A JSON object without empty texts.
fn object(value: Value) -> Value {
    let Value::Object(mut map) = value else {
        return value;
    };
    map.retain(|_, v| v != "");
    map.into()
}

fn icon_fields(icon: &str) -> (&str, &str) {
    if icon.contains("http://") || icon.contains("https://") {
        (icon, "")
    } else {
        ("", icon)
    }
}

/// What to send to an address of `notify.urls`.
pub fn requests(text: &str, payload: &Payload) -> anyhow::Result<Vec<Request>> {
    let service = text.split(':').next().unwrap_or_default();
    let (title, message) = (&*payload.subject, &*payload.message);
    if matches!(service, "http" | "https") {
        let body = serde_json::to_string(payload)?;
        return Ok(vec![Request::new(text, JSON, body)]);
    }
    let a = Address::parse(text)?;
    let request = match service {
        "discord" => return discord(&a, title, message),
        "slack" => slack(&a, title, message)?,
        "telegram" => return telegram(&a, title, message),
        "teams" | "teams+https" => teams(&a, text, message)?,
        "generic" | "generic+http" | "generic+https" => generic(&a, message)?,
        "ntfy" => ntfy(&a, title, message),
        "pushover" => {
            ensure!(!a.host.is_empty(), "the user key is missing");
            ensure!(!a.password.is_empty(), "the token is missing");
            let devices = a.list(&["devices"]).join(",");
            let priority = match a.get(&["priority"]) {
                "" => "0",
                priority => priority,
            };
            let message = limit(message, 1024);
            let values = [
                ("device", &*devices),
                ("user", &a.host),
                ("token", &a.password),
                ("message", &message),
                ("title", title),
                ("priority", priority),
            ];
            Request::form("https://api.pushover.net/1/messages.json", &values)
        }
        "gotify" => {
            let mut path: Vec<_> = a.path.iter().filter(|p| !p.is_empty()).cloned().collect();
            let token = path.pop().context("the token is missing")?;
            let plain = a.flag(&["disabletls"], false);
            let scheme = if plain { "http" } else { "https" };
            path.push("message".into());
            let token: String = Serializer::new(String::new())
                .append_pair("token", &token)
                .finish();
            let url = format!(
                "{scheme}://{}/{}?{token}",
                a.host_and_port(),
                path.join("/")
            );
            let priority: i64 = a.get(&["priority"]).parse().unwrap_or(0);
            let body = json!({"message": message, "title": title, "priority": priority});
            let mut request = Request::json(url, &body);
            // Gotify sends us from HTTP to HTTPS, with a certificate of its own
            request.insecure = plain;
            request
        }
        "pushbullet" => return pushbullet(&a, title, message),
        "mattermost" => {
            ensure!(!a.part(0).is_empty(), "the token is missing");
            let (icon_url, icon) = icon_fields(a.get(&["icon", "icon_emoji", "icon_url"]));
            let body = json!({
                "text": message, "username": a.user, "channel": a.part(1), "icon_url": icon_url, "icon_emoji": icon
            });
            let url = format!("https://{}/hooks/{}", a.host_and_port(), a.part(0));
            Request::json(url, &object(body))
        }
        "rocketchat" => {
            ensure!(!a.part(1).is_empty(), "the tokens are missing");
            let channel = match (a.url.fragment(), a.part(2)) {
                (Some(channel), _) => format!("#{channel}"),
                (None, channel) if channel.is_empty() || channel.starts_with('@') => channel.into(),
                (None, channel) => format!("#{channel}"),
            };
            let body = json!({"text": message, "username": a.user, "channel": channel});
            let (host, path) = (a.host_and_port(), a.path[..2].join("/"));
            Request::json(format!("https://{host}/hooks/{path}"), &object(body))
        }
        "googlechat" | "hangouts" => {
            let (key, token) = (a.get(&["key"]), a.get(&["token"]));
            ensure!(
                !key.is_empty() && !token.is_empty(),
                "key or token is missing"
            );
            let mut url = Url::parse(&format!("https://{}", a.host_and_port()))?;
            url.set_path(a.url.path());
            url.query_pairs_mut()
                .append_pair("key", key)
                .append_pair("token", token);
            Request::json(url, &json!({"text": message}))
        }
        "ifttt" => return ifttt(&a, message),
        "join" => {
            let devices = a.list(&["devices"]).join(",");
            ensure!(!devices.is_empty(), "the devices are missing");
            ensure!(!a.password.is_empty(), "the API key is missing");
            let url = Url::parse_with_params(
                "https://joinjoaomgcd.appspot.com/_ah/api/messaging/v1/sendPush",
                [
                    ("deviceIds", &*devices),
                    ("apikey", &a.password),
                    ("text", message),
                    ("title", title),
                    ("icon", LOGO),
                ],
            )?;
            Request::new(url, "text/plain", String::new())
        }
        "zulip" => {
            ensure!(!a.user.is_empty(), "the address of the bot is missing");
            let (topic, message) = (limit(title, 60), limit(message, 9000));
            let values = [
                ("type", "stream"),
                ("to", a.get(&["stream"])),
                ("content", &message),
                ("topic", &topic),
            ];
            let url = format!("https://{}/api/v1/messages", a.host_and_port());
            Request::form(url, &values).login(&a.user, &a.password)
        }
        _ => bail!("this service is not supported"),
    };
    Ok(vec![request])
}

/// Every line is an embedded message. Ten of them and 6000 characters fit into a request.
fn discord(a: &Address, title: &str, message: &str) -> anyhow::Result<Vec<Request>> {
    const MAX_LINE: usize = 2000;
    ensure!(!a.host.is_empty(), "the ID of the web hook is missing");
    ensure!(!a.user.is_empty(), "the token is missing");
    let color = a.get(&["color"]);
    let color = u32::from_str_radix(color.trim_start_matches("0x"), 16).unwrap_or(0x50_D9FF);
    let parts: Vec<String> = if a.flag(&["splitlines"], true) {
        let lines = message.lines().filter(|l| !l.is_empty());
        lines.map(|l| limit(l, MAX_LINE)).collect()
    } else {
        let all: Vec<char> = message.chars().collect();
        all.chunks(MAX_LINE).map(|c| c.iter().collect()).collect()
    };
    let mut batches: Vec<Vec<Value>> = Vec::new();
    let mut length = 0;
    for part in parts {
        length += part.chars().count();
        if batches.last().is_none_or(|b| b.len() == 10) || length > 5500 {
            length = part.chars().count();
            batches.push(Vec::new());
        }
        let mut embed = json!({"description": part, "color": color});
        if let Some(batch) = batches.last_mut() {
            if batch.is_empty() {
                embed["title"] = title.into();
            }
            batch.push(embed);
        }
    }
    let url = format!("https://discord.com/api/webhooks/{}/{}", a.host, a.user);
    let body = |embeds: Vec<Value>| {
        object(json!({
            "embeds": embeds, "username": a.get(&["username"]), "avatar_url": a.get(&["avatar", "avatarurl"])
        }))
    };
    let requests = batches.into_iter().map(|b| Request::json(&url, &body(b)));
    Ok(requests.collect())
}

fn slack(a: &Address, title: &str, message: &str) -> anyhow::Result<Request> {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            "(?:(xox.|hook)[-:]|:?)([A-Z0-9]{9,})([-/,])([A-Z0-9]{9,})([-/,])([A-Za-z0-9]{24,})",
        )
        .expect("a valid pattern")
    });
    // The old form is slack://botname@token-a/token-b/token-c
    let is_old = !a.part(0).is_empty();
    let (token, channel, old_name) = if is_old {
        (
            format!("{}/{}", a.host, a.path.join("/")),
            "webhook",
            &*a.user,
        )
    } else {
        (format!("{}:{}", a.user, a.password), &*a.host, "")
    };
    let found = TOKEN.captures(&token).context("invalid token")?;
    ensure!(found[3] == found[5], "invalid token: different separators");
    let parts = [&found[2], &found[4], &found[6]];
    let mut lines: Vec<String> = message.split('\n').map(str::to_owned).collect();
    if lines.len() > 100 {
        let rest = lines.split_off(99).join("\n"); // Slack takes no more
        lines.push(rest);
    }
    let color = a.get(&["color"]);
    let attachments: Vec<_> = lines
        .iter()
        .map(|l| {
            let mut attachment = json!({"text": l});
            if !color.is_empty() {
                attachment["color"] = color.into();
            }
            attachment
        })
        .collect();
    let (icon_url, icon) = icon_fields(a.get(&["icon", "icon_emoji", "icon_url"]));
    let name = match a.get(&["botname", "username"]) {
        "" => old_name,
        name => name,
    };
    let body = object(json!({
        "text": title,
        "username": name,
        "attachments": attachments,
        "thread_ts": a.get(&["thread_ts"]),
        "channel": if channel == "webhook" { "" } else { channel },
        "icon_url": icon_url,
        "icon_emoji": icon,
    }));
    Ok(match found.get(1).map(|kind| kind.as_str()) {
        Some(kind) if kind != "hook" => {
            Request::json("https://slack.com/api/chat.postMessage", &body).header(
                "Authorization",
                format!("Bearer {kind}-{}", parts.join("-")),
            )
        }
        _ => {
            let url = format!("https://hooks.slack.com/services/{}", parts.join("/"));
            Request::json(url, &body)
        }
    })
}

fn telegram(a: &Address, title: &str, message: &str) -> anyhow::Result<Vec<Request>> {
    ensure!(!a.password.is_empty(), "invalid token");
    let chats = a.list(&["chats", "channels"]);
    ensure!(!chats.is_empty(), "the channels are missing");
    let mode = a.get(&["parsemode"]);
    // 4096 are allowed, with the title
    let message = limit(message, 3800);
    let (mode, text) = match &*mode.to_lowercase() {
        "" | "none" => (
            "HTML",
            format!("<b>{}</b>\n{}", escape_html(title), escape_html(&message)),
        ),
        "html" => ("HTML", format!("<b>{}</b>\n{message}", escape_html(title))),
        _ => (mode, message),
    };
    let url = format!(
        "https://api.telegram.org/bot{}:{}/sendMessage",
        a.user, a.password
    );
    let requests = chats.into_iter().map(|chat| {
        let (id, thread) = chat.split_once(':').unwrap_or((chat, ""));
        let mut body = json!({
            "text": text, "chat_id": id, "parse_mode": mode,
            "disable_web_page_preview": !a.flag(&["preview"], true),
            "disable_notification": !a.flag(&["notification"], true),
        });
        if let Ok(thread) = thread.parse::<i64>() {
            body["message_thread_id"] = thread.into();
        }
        Request::json(&url, &body)
    });
    Ok(requests.collect())
}

fn teams(a: &Address, text: &str, message: &str) -> anyhow::Result<Request> {
    let url = if let Some(rest) = text.strip_prefix("teams+") {
        // The address of the web hook itself
        rest.split('?').next().unwrap_or_default().to_owned()
    } else {
        // The old form is teams://group@tenant:id@owner
        let (group, tenant, id, owner) = if a.password.is_empty() {
            (&*a.user, &*a.host, a.part(0), a.part(1))
        } else {
            let (group, tenant) = a.user.split_once('@').context("invalid address")?;
            (group, tenant, &*a.password, &*a.host)
        };
        let parts = [group, tenant, id, owner];
        ensure!(
            parts.iter().all(|p| p.len() >= 32),
            "a part of the token is missing"
        );
        let host = match a.get(&["host"]) {
            "" => "outlook.office.com",
            host => host,
        };
        let path = if host == "outlook.office.com" {
            "webhook"
        } else {
            "webhookb2"
        };
        format!("https://{host}/{path}/{group}@{tenant}/IncomingWebhook/{id}/{owner}")
    };
    let title = a.get(&["title"]);
    let sections: Vec<_> = message
        .split('\n')
        .map(|line| object(json!({"text": line, "startGroup": false})))
        .collect();
    let summary: String = if title.is_empty() {
        let first = message.lines().next().unwrap_or_default();
        first.chars().take(21).collect()
    } else {
        title.into()
    };
    let body = json!({
        "@type": "MessageCard", "@context": "http://schema.org/extensions", "markdown": true, "title": title,
        "themeColor": a.get(&["color"]), "summary": summary, "sections": sections,
    });
    Ok(Request::json(url, &object(body)))
}

/// A web hook with a body of the user's choice.
fn generic(a: &Address, message: &str) -> anyhow::Result<Request> {
    const KEYS: &[&str] = &[
        "contenttype",
        "disabletls",
        "template",
        "title",
        "titlekey",
        "messagekey",
        "method",
    ];
    let mut url = a.url.clone();
    let (mut own, mut extra, mut headers) = (Vec::new(), Map::new(), Vec::new());
    for (key, value) in &a.query {
        if let Some(name) = key.strip_prefix('@') {
            headers.push((header_name(name), value.clone()));
        } else if let Some(name) = key.strip_prefix('$') {
            extra.insert(name.into(), value.clone().into());
        } else if !KEYS.contains(&&*key.to_lowercase()) {
            own.push((key, value));
        }
    }
    url.set_query(None);
    if !own.is_empty() {
        url.query_pairs_mut().extend_pairs(own);
    }
    let plain = a.url.scheme() == "generic+http" || a.flag(&["disabletls"], false);
    let scheme = if plain { "http" } else { "https" };
    let (_, rest) = url.as_str().split_once(':').context("invalid address")?;
    let or = |key: &str, default: &str| match a.get(&[key]) {
        "" => default.to_owned(),
        value => value.to_owned(),
    };
    let body = match a.get(&["template"]) {
        "" => message.to_owned(),
        "json" | "JSON" => {
            extra
                .entry(or("messagekey", "message"))
                .or_insert_with(|| message.into());
            Value::from(extra).to_string()
        }
        other => bail!("template {other:?} is not known"),
    };
    let content_type = or("contenttype", JSON);
    let mut request = Request::new(format!("{scheme}:{rest}"), &content_type, body)
        .header("Accept", &content_type);
    request.method = or("method", "POST").to_uppercase();
    for (name, value) in headers {
        request
            .headers
            .retain(|(n, _)| !n.eq_ignore_ascii_case(&name));
        request.headers.push((name, value));
    }
    Ok(request)
}

/// `accessToken` is `Access-Token`.
fn header_name(key: &str) -> String {
    let mut name = String::new();
    for c in key.chars() {
        let is_start = name.is_empty() || name.ends_with('-');
        if c.is_ascii_uppercase() && !is_start {
            name.push('-');
        }
        name.push(if is_start { c.to_ascii_uppercase() } else { c });
    }
    name
}

fn ntfy(a: &Address, title: &str, message: &str) -> Request {
    let scheme = match a.get(&["scheme"]) {
        "" => "https",
        scheme => scheme,
    };
    let host = if a.host.is_empty() {
        "ntfy.sh".into()
    } else {
        a.host_and_port()
    };
    let url = format!("{scheme}://{host}/{}", a.url.path().trim_start_matches('/'));
    let priority = match a.get(&["priority"]) {
        "" => "Default",
        priority => priority,
    };
    let mut request = Request::new(url, "text/plain; charset=utf-8", message.into())
        .header("Title", title)
        .header("Priority", priority)
        .header("X-Icon", LOGO);
    for (name, keys) in [
        ("Tags", &["tags"] as &[_]),
        ("Delay", &["delay", "at", "in"]),
        ("Actions", &["actions"]),
        ("Click", &["click"]),
        ("Attach", &["attach"]),
        ("Filename", &["filename"]),
        ("Email", &["email"]),
    ] {
        request = request.header(name, a.get(keys));
    }
    for name in ["Cache", "Firebase"] {
        if !a.flag(&[name], true) {
            request = request.header(name, "no");
        }
    }
    if a.password.is_empty() {
        request
    } else {
        request.login(&a.user, &a.password)
    }
}

fn pushbullet(a: &Address, title: &str, message: &str) -> anyhow::Result<Vec<Request>> {
    ensure!(a.host.len() == 34, "the token has a wrong length");
    let mut targets: Vec<String> = a.path.iter().filter(|p| !p.is_empty()).cloned().collect();
    targets.extend(a.url.fragment().map(|channel| format!("#{channel}")));
    if targets.is_empty() {
        targets.push(String::new()); // all devices
    }
    let requests = targets.iter().map(|target| {
        let (mut email, mut channel, mut device) = ("", "", "");
        if let Some(name) = target.strip_prefix('#') {
            channel = name;
        } else if target.contains('@') {
            email = target;
        } else {
            device = target;
        }
        let body = json!({
            "type": "note", "title": title, "body": message, "email": email, "channel_tag": channel,
            "device_iden": device
        });
        Request::json("https://api.pushbullet.com/v2/pushes", &body).header("Access-Token", &a.host)
    });
    Ok(requests.collect())
}

fn ifttt(a: &Address, message: &str) -> anyhow::Result<Vec<Request>> {
    let events = a.list(&["events"]);
    ensure!(!events.is_empty(), "the events are missing");
    ensure!(!a.host.is_empty(), "the ID of the web hook is missing");
    let mut body = json!({});
    for name in ["value1", "value2", "value3"] {
        body[name] = a.get(&[name]).into();
    }
    let index = match a.get(&["messagevalue"]) {
        "" | "0" => "2",
        index @ ("1" | "2" | "3") => index,
        _ => bail!("messagevalue must be 1, 2 or 3"),
    };
    body[format!("value{index}")] = message.into();
    let url = |event| {
        format!(
            "https://maker.ifttt.com/trigger/{event}/with/key/{}",
            a.host
        )
    };
    Ok(events
        .into_iter()
        .map(|event| Request::json(url(event), &body))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(address: &str) -> Request {
        let payload = Payload {
            subject: "Title".into(),
            message: "a\n<b>".into(),
            ..Payload::default()
        };
        let mut requests = requests(address, &payload).unwrap();
        assert_eq!(requests.len(), 1, "{address}");
        requests.remove(0)
    }

    fn body(request: &Request) -> Value {
        serde_json::from_str(&request.body).unwrap()
    }

    #[test]
    fn addresses_of_services() {
        let uuid = "11111111-4444-4444-8444-cccccccccccc";
        let id = "a".repeat(32);
        let token = "x".repeat(34);
        for (address, url) in [
            (
                "discord://tok@123",
                "https://discord.com/api/webhooks/123/tok".into(),
            ),
            (
                "slack://AAAAAAAAA/BBBBBBBBB/123456789123456789123456",
                concat!(
                    "https://hooks.slack.com/",
                    "services/AAAAAAAAA/BBBBBBBBB/123456789123456789123456"
                )
                .into(),
            ),
            (
                "slack://xoxb:AAAAAAAAA-BBBBBBBBB-123456789123456789123456@C1",
                "https://slack.com/api/chat.postMessage".into(),
            ),
            (
                "telegram://1:tok@telegram?chats=@x",
                "https://api.telegram.org/bot1:tok/sendMessage".into(),
            ),
            (
                &format!("teams://{uuid}@{uuid}/{id}/{uuid}?host=x.office.com"),
                format!("https://x.office.com/webhookb2/{uuid}@{uuid}/IncomingWebhook/{id}/{uuid}"),
            ),
            (
                "ntfy://ntfy.x:8443/topic",
                "https://ntfy.x:8443/topic".into(),
            ),
            (
                "gotify://g.x:1/sub/Atoken",
                "https://g.x:1/sub/message?token=Atoken".into(),
            ),
            (
                &format!("pushbullet://{token}"),
                "https://api.pushbullet.com/v2/pushes".into(),
            ),
            (
                "mattermost://bot@m.x/tok/chan",
                "https://m.x/hooks/tok".into(),
            ),
            (
                "rocketchat://r.x:3/a/b/chan",
                "https://r.x:3/hooks/a/b".into(),
            ),
            (
                "hangouts://chat.x/v1/s?key=k&token=t",
                "https://chat.x/v1/s?key=k&token=t".into(),
            ),
            (
                "ifttt://key/?events=e",
                "https://maker.ifttt.com/trigger/e/with/key/key".into(),
            ),
            (
                "generic://h.x/p?a=b&template=json&$c=d",
                "https://h.x/p?a=b".into(),
            ),
            ("generic+http://h.x/p", "http://h.x/p".into()),
        ] {
            assert_eq!(one(address).url, url, "{address}");
        }
        for bad in [
            "script:///bin/sh",
            "slack://x/y/z",
            "telegram://1:t@telegram",
            "nothing",
            "discord://x",
        ] {
            assert!(requests(bad, &Payload::default()).is_err(), "{bad}");
        }
    }

    #[test]
    fn bodies() {
        let discord = body(&one("discord://tok@123"));
        let color = 0x50_D9FF;
        let expected = json!({"embeds": [
            {"title": "Title", "description": "a", "color": color}, {"description": "<b>", "color": color}
        ]});
        assert_eq!(discord, expected);
        let telegram = body(&one("telegram://1:tok@telegram?channels=@x:7"));
        assert_eq!(telegram["text"], "<b>Title</b>\na\n&lt;b&gt;");
        assert_eq!(
            (&telegram["chat_id"], &telegram["message_thread_id"]),
            (&json!("@x"), &json!(7))
        );
        let generic = one("generic://h.x/p?template=json&$c=d&@accessToken=t");
        assert_eq!(body(&generic), json!({"message": "a\n<b>", "c": "d"}));
        assert!(
            generic
                .headers
                .contains(&("Access-Token".into(), "t".into()))
        );
        let ntfy = one("ntfy://u:p@h/t?tags=x&cache=no");
        for header in [
            ("Authorization", "Basic dTpw"),
            ("Tags", "x"),
            ("Cache", "no"),
            ("Title", "Title"),
        ] {
            assert!(
                ntfy.headers.contains(&(header.0.into(), header.1.into())),
                "{header:?}"
            );
        }
    }

    #[test]
    fn long_messages() {
        let payload = Payload {
            message: "x".repeat(3000) + "\n" + &"y\n".repeat(30),
            ..Payload::default()
        };
        let all = requests("discord://tok@123", &payload).unwrap();
        assert_eq!(all.len(), 4);
        for request in &all {
            assert!(body(request)["embeds"].as_array().unwrap().len() <= 10);
        }
        assert_eq!(limit("äöüäöü", 6), "äöüäöü");
        assert_eq!(limit("äöüäöüä", 6), "ä [...]");
    }
}
