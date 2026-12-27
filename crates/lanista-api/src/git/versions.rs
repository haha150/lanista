//! Which GitLab the Git server gets. Every Lanista comes with one that was tested. GitLab closes security holes about
//! twice a month, so admins can also install a newer patch of the same minor version, without waiting for a new Lanista.
//! A new minor version only comes with Lanista: our settings are tested with it, and GitLab must not skip some of them.

use super::Saved;
use anyhow::{Context, bail, ensure};
use http::HeaderMap;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// The playbook reads the same file.
const IMAGES: &str = include_str!(
    "../../../../lanista-server/ansible/range-management/tasks/lanista/git/images.yml"
);
const REPOSITORY: &str = "gitlab/gitlab-ce";
const TAG_END: &str = "-ce.0";
const REQUEST_TIME: Duration = Duration::from_secs(20);
const TIME: Duration = Duration::from_secs(60);
/// GitLab has about 2000 tags, and the ones that we want come first.
const PAGES: usize = 30;

/// An image of GitLab, always with its digest: a tag can get other content later.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Image {
    pub version: String,
    /// Empty when Lanista did not save it yet.
    pub digest: String,
}

/// `19.6.4` and nothing else.
type Numbers = [u32; 3];

pub(super) fn numbers(version: &str) -> Option<Numbers> {
    let all: Vec<u32> = version
        .split('.')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    let all: Numbers = all.try_into().ok()?;
    // Without this, "+19.06.4" would be one too
    (all.map(|n| n.to_string()).join(".") == version).then_some(all)
}

fn minor([major, minor, _]: Numbers) -> String {
    format!("{major}.{minor}")
}

fn is_digest(text: &str) -> bool {
    let hash = text.strip_prefix("sha256:").unwrap_or("");
    hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The image that this Lanista comes with.
pub(super) static OWN: LazyLock<Image> = LazyLock::new(|| {
    let value = |name: &str| {
        let mut lines = IMAGES.lines();
        lines.find_map(|l| l.strip_prefix(name)?.strip_prefix(": "))
    };
    let digest = value("git_image").and_then(|image| image.split_once('@'));
    Image {
        version: value("git_image_version")
            .unwrap_or("")
            .trim_matches('"')
            .into(),
        digest: digest.map_or("", |(_, digest)| digest).into(),
    }
});

/// The version between the two that GitLab must not skip. They are always x.2, x.5, x.8 and x.11, and a major version ends
/// with x.11: https://docs.gitlab.com/update/upgrade_paths/
pub(super) fn stop_between(from: Numbers, to: Numbers) -> Option<String> {
    let months = |[major, minor, _]: Numbers| major * 12 + minor;
    let mut between = months(from) + 1..months(to);
    let stop = between.find(|n| n % 3 == 2)?;
    Some(format!("{}.{}", stop / 12, stop % 12))
}

/// What a deployment installs: the newest of what is there, what this Lanista has, and what Docker Hub has. Never an older one
/// than what is there: GitLab cannot go back, because the new version has changed the database.
pub(super) fn choose(saved: &Saved, found: Option<Image>) -> anyhow::Result<Image> {
    let there = saved.image();
    let mut image = OWN.clone();
    for other in [Some(there.clone()), found].into_iter().flatten() {
        if numbers(&other.version) > numbers(&image.version) {
            image = other;
        }
    }
    let (Some(new), Some(own)) = (numbers(&image.version), numbers(&OWN.version)) else {
        bail!("the version of GitLab is not valid");
    };
    ensure!(
        minor(new) == minor(own),
        "The Git server has GitLab {}, but this Lanista only knows GitLab {}. Update Lanista first",
        image.version,
        minor(own)
    );
    if let Some(stop) = numbers(&there.version).and_then(|old| stop_between(old, new)) {
        bail!(
            "GitLab {} cannot be updated to {} directly: GitLab {stop} must come first. Install a Lanista version that has \
             GitLab {stop}, run lanista git deploy, and then update Lanista again. Nothing was changed",
            there.version,
            image.version
        );
    }
    ensure!(
        is_digest(&image.digest),
        "the digest of GitLab {} is missing or not valid",
        image.version
    );
    Ok(image)
}

/// Is this a patch of the minor version that this Lanista has?
pub(super) fn fits(version: &str) -> bool {
    let minor = |version| numbers(version).map(minor);
    minor(version).is_some() && minor(version) == minor(&OWN.version)
}

/// Docker Hub. Anonymous, and nothing about this server is sent.
pub(super) struct Registry {
    pub tokens: String,
    pub images: String,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            tokens: "https://auth.docker.io".into(),
            images: "https://registry-1.docker.io".into(),
        }
    }
}

struct Session<'a> {
    registry: &'a Registry,
    agent: ureq::Agent,
    token: String,
    end: Instant,
}

impl Registry {
    /// The newest patch of our minor version.
    pub fn newest(&self) -> anyhow::Result<String> {
        self.open()?.newest()
    }

    /// The same with its digest.
    pub fn find(&self) -> anyhow::Result<Image> {
        let session = self.open()?;
        let version = session.newest()?;
        let digest = session.digest(&version)?;
        Ok(Image { version, digest })
    }

    fn open(&self) -> anyhow::Result<Session<'_>> {
        #[derive(Deserialize)]
        struct Answer {
            token: String,
        }
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(REQUEST_TIME))
            .http_status_as_error(false)
            .proxy(lanista_core::web_proxy::for_ureq())
            .tls_config(lanista_core::tls::ureq_config(false))
            .build()
            .new_agent();
        let mut session = Session {
            registry: self,
            agent,
            token: String::new(),
            end: Instant::now() + TIME,
        };
        let url = format!(
            "{}/token?service=registry.docker.io&scope=repository:{REPOSITORY}:pull",
            self.tokens
        );
        session.token = session.json::<Answer>(&url)?.1.token;
        Ok(session)
    }
}

impl Session<'_> {
    fn send(&self, method: &str, url: &str) -> anyhow::Result<http::Response<ureq::Body>> {
        ensure!(Instant::now() < self.end, "Docker Hub is too slow");
        let mut request = http::Request::builder()
            .method(method)
            .uri(url)
            .header("User-Agent", "lanista");
        if !self.token.is_empty() {
            request = request.header("Authorization", format!("Bearer {}", self.token));
        }
        if method == "HEAD" {
            // The list of all processors, as in images.yml. Without these, Docker Hub answers with the digest of something else.
            let list = "application/vnd.docker.distribution.manifest.list.v2+json";
            request = request.header(
                "Accept",
                format!("{list}, application/vnd.oci.image.index.v1+json"),
            );
        }
        let answer = self.agent.run(request.body(())?);
        let answer = answer.with_context(|| format!("{method} {url}"))?;
        ensure!(
            answer.status() == 200,
            "{method} {url}: {}",
            answer.status()
        );
        Ok(answer)
    }

    fn json<T: serde::de::DeserializeOwned>(&self, url: &str) -> anyhow::Result<(HeaderMap, T)> {
        let (head, mut body) = self.send("GET", url)?.into_parts();
        let data = body.with_config().limit(4 << 20).read_to_vec()?;
        let data = serde_json::from_slice(&data);
        Ok((head.headers, data.with_context(|| format!("GET {url}"))?))
    }

    fn newest(&self) -> anyhow::Result<String> {
        #[derive(Deserialize)]
        struct Page {
            tags: Vec<String>,
        }
        let own = numbers(&OWN.version).context("the version of GitLab is not valid")?;
        let ours = format!("{}.", minor(own));
        // The tags are sorted as text. This is not a tag, but the registry begins with what follows it.
        let (mut last, mut newest) = (ours.clone(), None);
        for _ in 0..PAGES {
            let url = format!(
                "{}/v2/{REPOSITORY}/tags/list?n=100&last={}",
                self.registry.images,
                utf8_percent_encode(&last, NON_ALPHANUMERIC)
            );
            let (headers, page) = self.json::<Page>(&url)?;
            let versions = page.tags.iter().filter_map(|t| t.strip_suffix(TAG_END));
            newest = versions
                .filter(|v| fits(v))
                .filter_map(numbers)
                .chain(newest)
                .max();
            let more = headers.contains_key("link");
            let end = page.tags.last().filter(|_| more);
            let Some(end) = end.filter(|t| t.starts_with(&ours) || **t < ours) else {
                let [major, minor, patch] =
                    newest.with_context(|| format!("Docker Hub has no GitLab {ours}x"))?;
                return Ok(format!("{major}.{minor}.{patch}"));
            };
            ensure!(*end != last, "Docker Hub gives the same tags again");
            last.clone_from(end);
        }
        bail!("Docker Hub has too many tags")
    }

    fn digest(&self, version: &str) -> anyhow::Result<String> {
        let url = format!(
            "{}/v2/{REPOSITORY}/manifests/{version}{TAG_END}",
            self.registry.images
        );
        // HEAD does not count as a download, which Docker Hub limits
        let answer = self.send("HEAD", &url)?;
        let digest = answer.headers().get("docker-content-digest");
        let digest = digest.and_then(|d| d.to_str().ok()).unwrap_or("");
        ensure!(is_digest(digest), "HEAD {url}: there is no valid digest");
        Ok(digest.to_owned())
    }
}
