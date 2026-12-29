//! Finds and downloads Lanista releases on GitHub.

use anyhow::{Context, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::io::{Read, Write};
use std::time::Duration;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Asset {
    pub name: String,
    /// The address in the API, which also works for private repositories.
    pub url: String,
    pub browser_download_url: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Release {
    pub tag_name: String,
    #[serde(rename = "html_url")]
    pub page: String,
    pub prerelease: bool,
    pub draft: bool,
    pub assets: Vec<Asset>,
}

/// Where releases come from.
pub struct Source {
    pub api_base: String,
    pub repo: String,
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.into())
}

impl Default for Source {
    /// The official repository. LANISTA_REPO and LANISTA_API_BASE point to another one.
    fn default() -> Self {
        Self {
            api_base: env_or("LANISTA_API_BASE", "https://api.github.com"),
            repo: env_or("LANISTA_REPO", "haha150/lanista"),
        }
    }
}

fn get(url: &str, accept: &str) -> anyhow::Result<ureq::Body> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15 * 60)))
        .http_status_as_error(false)
        .proxy(crate::web_proxy::for_ureq())
        .tls_config(crate::tls::ureq_config(false))
        .build()
        .new_agent();
    let mut request = agent
        .get(url)
        .header("Accept", accept)
        .header("User-Agent", "lanista");
    let token = env_or("GITHUB_TOKEN", &env_or("GH_TOKEN", ""));
    if !token.is_empty() {
        request = request.header("Authorization", format!("Bearer {token}")); // for a private fork
    }
    let response = request.call().with_context(|| format!("GET {url}"))?;
    if response.status() != 200 {
        bail!("GET {url}: {}", response.status());
    }
    Ok(response.into_body())
}

impl Source {
    /// The release with this tag, or without a tag the newest one that is not a draft or a test version.
    pub fn find(&self, tag: &str) -> anyhow::Result<Release> {
        let base = format!(
            "{}/repos/{}/releases",
            self.api_base.trim_end_matches('/'),
            self.repo
        );
        let json = "application/vnd.github+json";
        if !tag.is_empty() {
            return Ok(serde_json::from_reader(
                get(&format!("{base}/tags/{tag}"), json)?.into_reader(),
            )?);
        }
        let all: Vec<Release> =
            serde_json::from_reader(get(&format!("{base}?per_page=30"), json)?.into_reader())?;
        all.into_iter()
            .find(|r| !r.draft && !r.prerelease && !r.tag_name.contains("beta"))
            .with_context(|| format!("no releases found for {}", self.repo))
    }
}

impl Release {
    /// Writes a file of the release to `to` and compares it with the checksums of the release. Do not use what was
    /// written when this returns an error.
    pub fn fetch(&self, name: &str, to: &mut impl Write) -> anyhow::Result<()> {
        let file = self.assets.iter().find(|a| a.name == name);
        let sums = self
            .assets
            .iter()
            .find(|a| a.name.ends_with("_checksums.txt"));
        let (Some(file), Some(sums)) = (file, sums) else {
            bail!("release {} has no {name} or checksums file", self.tag_name);
        };
        let mut text = String::new();
        sums.open()?.read_to_string(&mut text)?;
        let want = checksum_for(&text, name)?;
        let (mut body, mut hash, mut buffer) = (file.open()?, Sha256::new(), vec![0; 1 << 16]);
        loop {
            let n = body.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hash.update(&buffer[..n]);
            to.write_all(&buffer[..n])?;
        }
        let got = hex::encode(hash.finalize());
        if got != want {
            bail!("checksum mismatch for {name}: got {got}, want {want}");
        }
        Ok(())
    }
}

impl Asset {
    fn open(&self) -> anyhow::Result<impl Read + use<>> {
        let url = if self.url.is_empty() {
            &self.browser_download_url
        } else {
            &self.url
        };
        Ok(get(url, "application/octet-stream")?.into_reader())
    }
}

/// The SHA-256 of a file in the output of `sha256sum`.
pub fn checksum_for(checksums: &str, name: &str) -> anyhow::Result<String> {
    checksums
        .lines()
        .find_map(
            |line| match line.split_whitespace().collect::<Vec<_>>()[..] {
                [sum, file] if file.trim_start_matches('*') == name && sum.len() == 64 => {
                    Some(sum.to_lowercase())
                }
                _ => None,
            },
        )
        .with_context(|| format!("no checksum for {name} in the release checksums file"))
}

/// Reads `v1.2.3` with anything after it. The flag is true for test versions (`v1.2.3-beta1`, `v1.2.3-dev`), which
/// come before `v1.2.3`; a build between releases (`v1.2.3-4-gabcdef`) comes after it.
fn parse(version: &str) -> Option<([u64; 3], bool)> {
    let version = version.trim().trim_start_matches('v').split('+').next()?;
    let (numbers, suffix) = version.split_once('-').unwrap_or((version, ""));
    let numbers: Vec<u64> = numbers
        .split('.')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    Some((
        numbers.try_into().ok()?,
        ["beta", "rc", "dev"].iter().any(|t| suffix.starts_with(t)),
    ))
}

/// Is version `a` newer than version `b`? False when one of them is not a version.
pub fn newer(a: &str, b: &str) -> bool {
    let (Some((a, a_test)), Some((b, b_test))) = (parse(a), parse(b)) else {
        return false;
    };
    match a.cmp(&b) {
        Ordering::Equal => b_test && !a_test,
        order => order == Ordering::Greater,
    }
}

/// The version without the commit it was built from.
pub fn short(version: &str) -> &str {
    version.trim().split('+').next().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    #[test]
    fn compares_versions() {
        for (a, b) in [
            ("v1.2.4", "v1.2.3"),
            ("v1.10.0", "1.9.9+abc"),
            ("v1.2.3", "v1.2.3-beta1"),
            ("v1.2.3", "v1.2.3-dev+abc"),
        ] {
            assert!(newer(a, b) && !newer(b, a), "{a} {b}");
        }
        for (a, b) in [
            ("v1.2.3", "v1.2.3-4-gabc"),
            ("dev", "v1.0.0"),
            ("v1.0.0", "dev"),
            ("v1.2.3", "v1.2.3"),
        ] {
            assert!(!newer(a, b), "{a} {b}");
        }
        assert_eq!(short("v1.2.3+abc "), "v1.2.3");
    }

    /// Needs the internet: `cargo test -p lanista-core -- --ignored`.
    #[test]
    #[ignore = "needs the internet"]
    fn finds_and_fetches_the_newest_release() {
        let release = Source::default().find("").unwrap();
        let sums = release
            .assets
            .iter()
            .find(|a| a.name.ends_with("_checksums.txt"))
            .unwrap();
        let mut text = String::new();
        sums.open().unwrap().read_to_string(&mut text).unwrap();
        let name = text
            .lines()
            .filter_map(|l| l.split_whitespace().nth(1))
            .find(|n| n.contains("client"))
            .unwrap();
        release.fetch(name, &mut Vec::new()).unwrap();
    }

    /// A pretend GitHub with these answers. For all other addresses it says 404.
    fn serve(answers: impl FnOnce(&str) -> Vec<(&'static str, String)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let answers = answers(&address);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let mut lines = Vec::new();
                while !lines.ends_with(b"\r\n\r\n") {
                    if stream.read_until(b'\n', &mut lines).unwrap() == 0 {
                        break;
                    }
                }
                let lines = String::from_utf8(lines).unwrap();
                let path = lines.split(' ').nth(1).unwrap_or("");
                let (status, text) = match answers.iter().find(|(p, _)| *p == path) {
                    Some((_, text)) => (200, text.as_str()),
                    None => (404, ""),
                };
                let length = text.len();
                let answer = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{text}"
                );
                stream.get_mut().write_all(answer.as_bytes()).unwrap();
            }
        });
        address
    }

    #[test]
    fn finds_and_fetches() {
        let api_base = serve(|address| {
            let release = |tag: &str| {
                json!({"tag_name": tag, "assets": [
                    {"name": "f", "url": format!("{address}/f")},
                    {"name": "bad", "url": format!("{address}/bad")},
                    {"name": "x_checksums.txt", "url": format!("{address}/sums")},
                ]})
            };
            let all = json!([
                {"tag_name": "v9.0.0-beta1"}, {"tag_name": "v8.0.0", "draft": true},
                {"tag_name": "v7.0.0", "prerelease": true}, release("v0.3.0"), release("v0.2.0"),
            ]);
            let sum = hex::encode(Sha256::digest("the server"));
            vec![
                ("/repos/o/r/releases?per_page=30", all.to_string()),
                (
                    "/repos/o/r/releases/tags/v0.2.0",
                    release("v0.2.0").to_string(),
                ),
                ("/f", "the server".into()),
                ("/bad", "tampered".into()),
                ("/sums", format!("{sum}  f\n{sum}  bad\n")),
            ]
        });
        let source = Source {
            api_base,
            repo: "o/r".into(),
        };
        let release = source.find("").unwrap();
        assert_eq!(release.tag_name, "v0.3.0");
        assert_eq!(source.find("v0.2.0").unwrap().tag_name, "v0.2.0");
        assert!(source.find("v404.0.0").is_err());
        let mut got = Vec::new();
        release.fetch("f", &mut got).unwrap();
        assert_eq!(got, b"the server");
        for (name, want) in [("bad", "checksum mismatch"), ("none", "has no none")] {
            let error = release
                .fetch(name, &mut Vec::new())
                .unwrap_err()
                .to_string();
            assert!(error.contains(want), "{error}");
        }
    }

    #[test]
    fn finds_checksums() {
        let sum = "A".repeat(64);
        let text = format!("{sum}  other\n{sum} *lanista\nshort  x\n");
        assert_eq!(checksum_for(&text, "lanista").unwrap(), "a".repeat(64));
        assert!(checksum_for(&text, "x").is_err());
    }
}
