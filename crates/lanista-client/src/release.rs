//! Finds and downloads Lanista releases.

use std::io::{Read, Write};
use std::time::Duration;

use anyhow::{Result, anyhow, bail, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;

use crate::{rest, utils};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Asset {
    pub name: String,
    /// Address in the API, which works for private repositories too.
    pub url: String,
    pub browser_download_url: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Release {
    pub tag_name: String,
    pub prerelease: bool,
    pub draft: bool,
    pub assets: Vec<Asset>,
}

/// Where releases come from.
pub struct Source {
    pub api: String,
    pub repo: String,
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default.to_owned())
}

fn get(address: &str, accept: &str) -> Result<impl Read + use<>> {
    let url = Url::parse(address)?;
    let agent = rest::agent(&url, "", true, Some(Duration::from_secs(15 * 60)))?;
    let mut request = agent
        .get(url.as_str())
        .header("Accept", accept)
        .header("User-Agent", "lanista");
    let token = env_or("GITHUB_TOKEN", &env_or("GH_TOKEN", ""));
    if !token.is_empty() {
        request = request.header("Authorization", format!("Bearer {token}")); // for a private fork
    }
    let answer = request
        .call()
        .map_err(|e| anyhow!("Get \"{url}\": {}", rest::network_error(&e, &url, "")))?;
    ensure!(answer.status() == 200, "GET {address}: {}", answer.status());
    Ok(answer.into_body().into_reader())
}

fn get_all(address: &str, accept: &str) -> Result<Vec<u8>> {
    let mut data = vec![];
    get(address, accept)?.read_to_end(&mut data)?;
    Ok(data)
}

impl Source {
    /// The official repository. LANISTA_REPO and LANISTA_API_BASE point to another one.
    pub fn from_env() -> Self {
        Source {
            api: env_or("LANISTA_API_BASE", "https://api.github.com"),
            repo: env_or("LANISTA_REPO", "haha150/lanista"),
        }
    }

    /// The release with this tag, or the newest one that is not a draft or test version.
    pub fn find(&self, tag: &str) -> Result<Release> {
        const JSON: &str = "application/vnd.github+json";
        let base = format!(
            "{}/repos/{}/releases",
            self.api.trim_end_matches('/'),
            self.repo
        );
        if !tag.is_empty() {
            return utils::decode(&get_all(
                &format!("{base}/tags/{}", utils::escape(tag)),
                JSON,
            )?);
        }
        let all: Vec<Release> = utils::decode(&get_all(&format!("{base}?per_page=30"), JSON)?)?;
        let mut stable = all
            .into_iter()
            .filter(|r| !r.draft && !r.prerelease && !r.tag_name.contains("beta"));
        stable
            .next()
            .ok_or_else(|| anyhow!("no releases found for {}", self.repo))
    }
}

impl Asset {
    fn address(&self) -> &str {
        if self.url.is_empty() {
            &self.browser_download_url
        } else {
            &self.url
        }
    }
}

impl Release {
    /// Writes one file of the release, and compares it with the checksums file of the release. Don't use what was
    /// written when it returns an error.
    pub fn fetch(&self, name: &str, to: &mut impl Write) -> Result<()> {
        const BYTES: &str = "application/octet-stream";
        let file = self.assets.iter().find(|asset| asset.name == name);
        let sums = self
            .assets
            .iter()
            .find(|asset| asset.name.ends_with("_checksums.txt"));
        let (Some(file), Some(sums)) = (file, sums) else {
            bail!("release {} has no {name} or checksums file", self.tag_name);
        };
        let want = checksum_for(
            &String::from_utf8_lossy(&get_all(sums.address(), BYTES)?),
            name,
        )?;
        let mut from = get(file.address(), BYTES)?;
        let (mut hash, mut buffer) = (Sha256::new(), vec![0; 1 << 16]);
        loop {
            let n = from.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hash.update(&buffer[..n]);
            to.write_all(&buffer[..n])?;
        }
        let got = hex::encode(hash.finalize());
        ensure!(
            got == want,
            "checksum mismatch for {name}: got {got}, want {want}"
        );
        Ok(())
    }
}

/// Finds the checksum of a file in the output of `sha256sum`.
fn checksum_for(sums: &str, name: &str) -> Result<String> {
    let found = sums.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let (sum, file) = (words.next()?, words.next()?);
        let fits = file.strip_prefix('*').unwrap_or(file) == name
            && sum.len() == 64
            && words.next().is_none();
        fits.then(|| sum.to_lowercase())
    });
    found.ok_or_else(|| anyhow!("no checksum for {name} in the release checksums file"))
}

/// Reads v1.2.3, with anything after it. A test version (v1.2.3-beta1) comes before v1.2.3, a build between
/// releases (v1.2.3-4-gabcdef) after it.
fn parse(version: &str) -> Option<([u64; 3], bool)> {
    let version = version.trim();
    let version = version
        .strip_prefix('v')
        .unwrap_or(version)
        .split('+')
        .next()?;
    let (numbers, suffix) = version.split_once('-').unwrap_or((version, ""));
    let numbers: Vec<u64> = numbers
        .split('.')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    Some((
        numbers.try_into().ok()?,
        !["beta", "rc", "dev"].iter().any(|t| suffix.starts_with(t)),
    ))
}

/// Whether version a is newer than version b. False when one of them is not a version.
pub fn is_newer(a: &str, b: &str) -> bool {
    parse(a).zip(parse(b)).is_some_and(|(a, b)| a > b)
}

/// The version without the commit it was built from.
pub fn short(version: &str) -> &str {
    version.trim().split('+').next().unwrap_or_default()
}

#[cfg(test)]
pub mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::testing::serve;

    #[test]
    fn newer() {
        for (a, b, want) in [
            ("v0.7.0", "v0.6.0+abc", true),
            ("v0.10.0", "v0.9.9", true),
            ("v1.0.0", "0.99.0", true),
            ("v0.6.1", "v0.6.0", true),
            ("v0.6.0", "v0.6.0+abc", false),
            ("v0.6.0", "v0.7.0", false),
            ("v0.6.0", "v0.6.0-5-gabc-dirty", false),
            ("v0.7.0", "v0.6.0-5-gabc", true),
            ("v0.7.0", "v0.7.0-beta1", true),
            ("v0.7.0-beta1", "v0.7.0", false),
            ("v0.7.0", "v0.7.0-dev+abc", true),
            ("v0.7.0-dev", "v0.7.0", false),
            ("v0.7.0", "", false),
            ("v0.7.0", "dev", false),
            ("latest", "v0.6.0", false),
            ("v0.7", "v0.6.0", false),
        ] {
            assert_eq!(is_newer(a, b), want, "{a} {b}");
        }
    }

    #[test]
    fn checksums() {
        let sums = format!(
            "{}  lanista-server\n{} *lanista-client_linux-amd64\n",
            "a".repeat(64),
            "B".repeat(64)
        );
        assert_eq!(
            checksum_for(&sums, "lanista-client_linux-amd64").unwrap(),
            "b".repeat(64)
        );
        assert!(checksum_for(&sums, "missing").is_err());
    }

    /// A pretend GitHub whose releases have one file. Changing the content makes it differ from the checksum.
    pub fn github(name: &str, content: &[u8]) -> (Source, Arc<Mutex<Vec<u8>>>) {
        let shared = Arc::new(Mutex::new(content.to_vec()));
        let sums = format!("{}  {name}\n", hex::encode(Sha256::digest(content)));
        let (name, served) = (name.to_owned(), shared.clone());
        let api = serve(move |request| {
            let host = request
                .headers
                .iter()
                .find_map(|h| h.to_lowercase().strip_prefix("host: ").map(str::to_owned));
            let host = host.unwrap();
            let release = |tag: &str| {
                serde_json::json!({"tag_name": tag, "assets": [
                    {"name": name, "url": format!("http://{host}/file")},
                    {"name": format!("{tag}_checksums.txt"), "url": format!("http://{host}/sums")},
                ]})
            };
            match request.path.as_str() {
                "/repos/o/r/releases?per_page=30" => {
                    let all = serde_json::json!([
                        {"tag_name": "v9.0.0-beta1"}, {"tag_name": "v8.0.0", "draft": true},
                        {"tag_name": "v7.0.0", "prerelease": true}, release("v0.3.0"), release("v0.2.0"),
                    ]);
                    (200, all.to_string().into_bytes())
                }
                "/repos/o/r/releases/tags/v0.2.0" => {
                    (200, release("v0.2.0").to_string().into_bytes())
                }
                "/file" => {
                    let accept = "accept: application/octet-stream";
                    let found = request
                        .headers
                        .iter()
                        .any(|h| h.eq_ignore_ascii_case(accept));
                    assert!(found, "{:?}", request.headers);
                    (200, served.lock().unwrap().clone())
                }
                "/sums" => (200, sums.clone().into_bytes()),
                _ => (404, vec![]),
            }
        });
        (
            Source {
                api,
                repo: "o/r".to_owned(),
            },
            shared,
        )
    }

    #[test]
    fn finds_and_fetches() {
        let (source, content) = github("f", b"the server");
        let release = source.find("").unwrap();
        assert_eq!(release.tag_name, "v0.3.0");
        assert_eq!(source.find("v0.2.0").unwrap().tag_name, "v0.2.0");
        assert!(
            source
                .find("v404.0.0")
                .unwrap_err()
                .to_string()
                .ends_with("/releases/tags/v404.0.0: 404 Not Found")
        );
        let mut got = vec![];
        release.fetch("f", &mut got).unwrap();
        assert_eq!(got, b"the server");
        assert!(release.fetch("other", &mut got).is_err());
        *content.lock().unwrap() = b"tampered".to_vec();
        assert!(
            release
                .fetch("f", &mut got)
                .unwrap_err()
                .to_string()
                .contains("checksum mismatch")
        );
    }
}
