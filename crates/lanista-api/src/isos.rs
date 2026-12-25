//! ISO files for templates from your own media, in the ISO storage of Proxmox.
//!
//! Uploads come in chunks, so that an interrupted one can go on. All users share the storage, so only admins change it.

use crate::app::App;
use crate::dto::{CompleteISOUploadRequest, DownloadISORequest, ISOChunkResponse, ISOItem};
use crate::http::{Answer, ApiError, Ctx, fail, failed, json, ok};
use crate::models::User;
use crate::packer_builds::user_path;
use anyhow::{Context, ensure};
use http::StatusCode;
use lanista_core::Proxmox;
use lanista_core::proxmox::PveError;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json as object};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

const MAX_CHUNK: u64 = 64 << 20;

/// The storage of `proxmox_iso_storage_pool`.
pub struct IsoStorage {
    proxmox: Proxmox,
    node: String,
    name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Content {
    pub volid: String,
    format: String,
    size: i64,
}

impl IsoStorage {
    pub fn open(app: &App) -> anyhow::Result<Self> {
        let (proxmox, config) = (app.root_proxmox()?, app.config());
        let (node, name) = (
            config.proxmox_node.clone(),
            config.proxmox_iso_storage_pool.clone(),
        );
        // Ask for both first: their errors say what is wrong with the configuration
        match proxmox.get::<Value>(&format!("/nodes/{node}/status")) {
            Err(PveError::Api(e)) if e.status == StatusCode::UNAUTHORIZED => {}
            status => drop(status.context("unable to get node")?),
        }
        let storage = Self {
            proxmox,
            node,
            name,
        };
        let status = storage.proxmox.get::<Value>(&storage.path("/status"));
        status.context("unable to get ISO storage")?;
        Ok(storage)
    }

    fn path(&self, rest: &str) -> String {
        format!("/nodes/{}/storage/{}{rest}", self.node, self.name)
    }

    /// How Proxmox calls the file: `local:iso/NAME`.
    pub fn volume(&self, name: &str) -> String {
        format!("{}:iso/{name}", self.name)
    }

    pub fn list(&self) -> anyhow::Result<Vec<Content>> {
        let content: Option<_> = self
            .proxmox
            .get(&self.path("/content"))
            .context("unable to list ISO storage")?;
        Ok(content.unwrap_or_default())
    }

    /// Copies a file into the storage, and waits until Proxmox has checked it.
    pub fn upload(&self, file: &Path, name: &str, sha256: &str) -> anyhow::Result<()> {
        let fields = [
            ("content", "iso"),
            ("checksum-algorithm", "sha256"),
            ("checksum", sha256),
        ];
        let upload = self.path("/upload");
        let task = self
            .proxmox
            .upload(&upload, &fields, name, fs::File::open(file)?);
        let task: String = task.context("upload to Proxmox failed")?;
        let (interval, max) = (Duration::from_secs(2), Duration::from_secs(30 * 60));
        self.proxmox
            .wait(&task, interval, max)
            .context("Proxmox upload task failed")
    }
}

/// Only plain file names that end in `.iso` or `.img`.
pub fn check_name(name: &str) -> anyhow::Result<()> {
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._+-]{0,200}\.(iso|img)$").expect("pattern")
    });
    ensure!(
        NAME.is_match(name) && !name.contains(".."),
        "invalid ISO name {name:?}: use letters, digits, '.', '_', '-', '+', ending in .iso"
    );
    Ok(())
}

fn check_url(url: &str) -> anyhow::Result<()> {
    let is_web = || {
        let (scheme, rest) = url.split_once("://")?;
        let host = !rest.is_empty() && !rest.starts_with(['/', '?', '#', ':']);
        let http = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
        (http && host && !url.contains(char::is_control)).then(|| url::Url::parse(url).ok())?
    };
    ensure!(is_web().is_some(), "invalid URL {url:?}: must be http(s)");
    Ok(())
}

pub fn file_sha256(path: &Path) -> anyhow::Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}

fn staging_path(app: &App, user: &User, name: &str) -> PathBuf {
    user_path(app, user, "packer/tmp/iso-uploads").join(format!("{name}.part"))
}

/// Adds a chunk when `offset` is the size of the file; 0 starts again. Returns the new size. An error comes with the size
/// that is there, so that the sender can go on from it.
fn append_chunk(path: &Path, offset: u64, chunk: impl Read) -> Result<u64, (u64, anyhow::Error)> {
    let open = || -> std::io::Result<(fs::File, u64)> {
        if let Some(directory) = path.parent() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(directory)?;
        }
        if offset == 0 {
            let _ = fs::remove_file(path);
        }
        let mut open = fs::OpenOptions::new();
        let mut file = open
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(path)?;
        let size = file.seek(SeekFrom::End(0))?;
        Ok((file, size))
    };
    let (mut file, size) = open().map_err(|e| (0, e.into()))?;
    let add = || {
        ensure!(
            size == offset,
            "offset {offset} does not match staged size {size}"
        );
        let added = std::io::copy(&mut chunk.take(MAX_CHUNK + 1), &mut file)?;
        ensure!(added <= MAX_CHUNK, "chunk larger than {MAX_CHUNK} bytes");
        Ok(size + added)
    };
    let added = add();
    added.map_err(|e| {
        let _ = file.set_len(size); // half a chunk
        (size, e)
    })
}

/// The user and the name of the file in the address.
fn admin_and_name(ctx: &Ctx) -> Result<(&User, &str), ApiError> {
    let user = require_admin(ctx)?;
    let name = ctx.param("name");
    check_name(name).map_err(bad_request)?;
    Ok((user, name))
}

fn require_admin(ctx: &Ctx) -> Result<&User, ApiError> {
    let user = ctx.user()?;
    if user.is_admin() {
        return Ok(user);
    }
    Err(fail(
        StatusCode::FORBIDDEN,
        "only admins can change the shared ISO storage",
    ))
}

fn bad_request(e: anyhow::Error) -> ApiError {
    fail(StatusCode::BAD_REQUEST, format!("{e:#}"))
}

pub fn list_isos(ctx: &Ctx) -> Answer {
    let content = IsoStorage::open(&ctx.app)?.list()?;
    let isos = content.into_iter().filter(|c| c.format == "iso").map(|c| {
        let name = c.volid.split_once(':').map_or(c.volid.as_str(), |(_, n)| n);
        ISOItem {
            name: name.strip_prefix("iso/").unwrap_or(name).into(),
            size: c.size,
            volid: c.volid,
        }
    });
    json(StatusCode::OK, &isos.collect::<Vec<_>>())
}

/// `?offset=-1` asks how much is there, to go on with an interrupted upload.
pub fn put_iso_chunk(ctx: &Ctx) -> Answer {
    let (user, name) = admin_and_name(ctx)?;
    let path = staging_path(&ctx.app, user, name);
    let answer = |status, size: u64, error: String| {
        let size = i64::try_from(size).unwrap_or(i64::MAX);
        json(status, &ISOChunkResponse { size, error })
    };
    let offset = match ctx.query("offset").parse::<i64>() {
        Ok(-1) => {
            let size = fs::metadata(path).map_or(0, |m| m.len());
            return answer(StatusCode::OK, size, String::new());
        }
        offset => offset.ok().and_then(|o| u64::try_from(o).ok()),
    };
    let missing = || {
        fail(
            StatusCode::BAD_REQUEST,
            "offset query parameter is required",
        )
    };
    match append_chunk(&path, offset.ok_or_else(missing)?, ctx.body()) {
        Ok(size) => answer(StatusCode::OK, size, String::new()),
        Err((size, e)) => answer(StatusCode::CONFLICT, size, format!("{e:#}")),
    }
}

pub fn complete_iso_upload(ctx: &Ctx) -> Answer {
    let (user, name) = admin_and_name(ctx)?;
    let bad = |text: String| fail(StatusCode::BAD_REQUEST, text);
    let what = || bad("sha256 (hex) or size is required".into());
    let body: CompleteISOUploadRequest = ctx.json().map_err(|_| what())?;
    if body.sha256.len() != 64 && (!body.sha256.is_empty() || body.size <= 0) {
        return Err(what());
    }
    let path = staging_path(&ctx.app, user, name);
    if let Ok(file) = fs::metadata(&path)
        && body.size > 0
        && i64::try_from(file.len()) != Ok(body.size)
    {
        let message = format!(
            "the upload is not complete: got {} of {} bytes",
            file.len(),
            body.size
        );
        return Err(bad(message));
    }
    let missing = |_| {
        fail(
            StatusCode::NOT_FOUND,
            format!("no staged upload for {name}"),
        )
    };
    let sum = file_sha256(&path).map_err(missing)?;
    if !body.sha256.is_empty() && !sum.eq_ignore_ascii_case(&body.sha256) {
        let _ = fs::remove_file(&path);
        return Err(bad(format!(
            "checksum mismatch: got {sum}, staged upload discarded"
        )));
    }
    let storage = IsoStorage::open(&ctx.app)?;
    storage.upload(&path, name, &sum)?;
    let _ = fs::remove_file(&path);
    ok(storage.volume(name))
}

pub fn download_iso(ctx: &Ctx) -> Answer {
    require_admin(ctx)?;
    let invalid = |_| fail(StatusCode::BAD_REQUEST, "invalid body");
    let mut body: DownloadISORequest = ctx.json().map_err(invalid)?;
    check_url(&body.url).map_err(bad_request)?;
    if body.name.is_empty() {
        let path = body
            .url
            .split('?')
            .next()
            .unwrap_or_default()
            .trim_end_matches('/');
        body.name = path.rsplit('/').next().unwrap_or_default().into();
    }
    check_name(&body.name).map_err(bad_request)?;
    let storage = IsoStorage::open(&ctx.app)?;
    let mut data = object!({"content": "iso", "filename": body.name, "url": body.url});
    if !body.checksum.is_empty() {
        let algorithm = Some(body.checksum_algorithm).filter(|a| !a.is_empty());
        data["checksum"] = body.checksum.into();
        data["checksum-algorithm"] = algorithm.unwrap_or_else(|| "sha256".into()).into();
    }
    let started = storage
        .proxmox
        .post::<Value>(&storage.path("/download-url"), data);
    started.map_err(failed("Proxmox download failed to start"))?;
    ok(format!(
        "Proxmox is downloading {} to {} (check with `lanista templates iso list`)",
        body.url,
        storage.volume(&body.name)
    ))
}

pub fn delete_iso(ctx: &Ctx) -> Answer {
    let (_, name) = admin_and_name(ctx)?;
    let storage = IsoStorage::open(&ctx.app)?;
    let volume = storage.volume(name);
    let deleted = storage
        .proxmox
        .delete::<Value>(&storage.path(&format!("/content/{volume}")));
    deleted.map_err(failed("delete failed"))?;
    ok(format!("deleted {volume}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use axum::body::Body;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn names_and_addresses() {
        for good in [
            "Win11_25H2_English_x64.iso",
            "windows-server-2022.iso",
            "a.b+c.img",
        ] {
            assert!(check_name(good).is_ok(), "{good}");
        }
        let long = "a".repeat(300) + ".iso";
        for bad in [
            "", ".iso", "../x.iso", "a/b.iso", "x.exe", "a..b.iso", "-x.iso", "x y.iso",
            "x.iso;rm", "x.iso\n", &long,
        ] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        assert!(check_url("https://example.org/a.iso").is_ok());
        assert!(check_url("HTTP://10.0.0.1:8000/a.iso?x=1").is_ok());
        for bad in [
            "file:///etc/passwd",
            "ftp://x/a.iso",
            "https://",
            "https:///a.iso",
            "https:x/a.iso",
            "not a url",
            "",
            "https://x/a\n.iso",
        ] {
            assert!(check_url(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn chunks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/x.iso.part");
        let data = b"lanista".repeat(1000);
        assert_eq!(append_chunk(&path, 0, &data[..3000]).unwrap(), 3000);
        assert_eq!(
            append_chunk(&path, 1234, &data[3000..]).unwrap_err().0,
            3000
        );
        assert_eq!(append_chunk(&path, 3000, &data[3000..]).unwrap(), 7000);
        assert_eq!(
            file_sha256(&path).unwrap(),
            hex::encode(Sha256::digest(&data))
        );
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let too_much = std::io::repeat(0).take(MAX_CHUNK + 1);
        assert_eq!(append_chunk(&path, 7000, too_much).unwrap_err().0, 7000);
        assert_eq!(fs::metadata(&path).unwrap().len(), 7000);
        assert_eq!(append_chunk(&path, 0, &data[..10]).unwrap(), 10);
    }

    #[test]
    fn uploads_in_steps() {
        let t = testing::app("");
        let (_, admin) = t.user("AA", 2, true);
        let (_, user) = t.user("BB", 3, false);
        let put = |key: &str, address: &str, body: &'static [u8]| {
            let request = http::Request::put(format!("/api/v2/templates/isos/{address}"));
            let request = request
                .header("X-API-KEY", key)
                .body(Body::from(body))
                .unwrap();
            let (status, answer) = t.send(request);
            (
                status.as_u16(),
                serde_json::from_slice::<Value>(&answer).unwrap(),
            )
        };
        assert_eq!(put(&user, "a.iso?offset=0", b"x").0, 403);
        assert_eq!(put(&admin, "a.exe?offset=0", b"x").0, 400);
        assert_eq!(put(&admin, "..%2Fa.iso?offset=0", b"x").0, 400);
        for bad in ["", "?offset=many", "?offset=-2"] {
            assert_eq!(put(&admin, &format!("a.iso{bad}"), b"x").0, 400, "{bad}");
        }
        assert_eq!(
            put(&admin, "a.iso?offset=-1", b""),
            (200, object!({"size": 0}))
        );
        assert_eq!(
            put(&admin, "a.iso?offset=0", b"abc"),
            (200, object!({"size": 3}))
        );
        let (status, answer) = put(&admin, "a.iso?offset=1", b"abc");
        assert_eq!((status, &answer["size"]), (409, &object!(3)));
        assert_eq!(
            put(&admin, "a.iso?offset=-1", b""),
            (200, object!({"size": 3}))
        );

        let complete = |body: Value| {
            let (status, answer) = t.call("POST", "/templates/isos/a.iso/complete", &admin, body);
            (
                status.as_u16(),
                answer["error"].as_str().unwrap_or_default().to_owned(),
            )
        };
        assert_eq!(complete(object!({})).0, 400);
        assert_eq!(complete(object!({"sha256": "abc", "size": 3})).0, 400);
        assert!(
            complete(object!({"size": 4}))
                .1
                .contains("got 3 of 4 bytes")
        );
        assert!(
            complete(object!({"sha256": "0".repeat(64)}))
                .1
                .starts_with("checksum mismatch")
        );
        assert_eq!(
            complete(object!({"size": 3})),
            (404, "no staged upload for a.iso".into())
        );
    }

    /// Uploads, lists, downloads and deletes with a pretend Proxmox.
    #[test]
    fn the_storage() {
        const TASK: &str = "UPID:pve:0:0:0:imgcopy::root@pam:";
        let p = crate::proxmox::pretend::start(|what, _| match what {
            "GET /nodes/pve/status" | "GET /nodes/pve/storage/local/status" => Ok(object!({})),
            "GET /nodes/pve/storage/local/content" => Ok(object!([
                {"volid": "local:iso/a.iso", "format": "iso", "size": 5},
                {"volid": "local:vztmpl/b.tar", "format": "tgz", "size": 6}
            ])),
            w if w.starts_with("GET") => Err("storage is gone".into()),
            _ => Ok(object!(TASK)),
        });
        let t = p.app("proxmox_node: pve\n");
        let (user, key) = t.user("AA", 2, true);
        let call = |method: &str, path: &str, body: Value| {
            let (status, answer) = t.call(method, &format!("/templates/isos{path}"), &key, body);
            (status.as_u16(), answer)
        };
        let all = object!([{"volid": "local:iso/a.iso", "name": "a.iso", "size": 5}]);
        assert_eq!(call("GET", "", object!(null)), (200, all));

        let path = staging_path(&t, &user, "a.iso");
        append_chunk(&path, 0, &b"abc"[..]).unwrap();
        let done = (200, object!({"result": "local:iso/a.iso"}));
        assert_eq!(call("POST", "/a.iso/complete", object!({"size": 3})), done);
        assert!(!path.exists());

        let url = "https://example.org/dir/c.iso?x=1";
        assert_eq!(
            call("POST", "/download", object!({"url": url, "checksum": "ab"})).0,
            200
        );
        assert_eq!(
            call("POST", "/download", object!({"url": "file:///c.iso"})).0,
            400
        );
        assert_eq!(
            call(
                "POST",
                "/download",
                object!({"url": "https://example.org/c"})
            )
            .0,
            400
        );
        let deleted = (200, object!({"result": "deleted local:iso/a.iso"}));
        assert_eq!(call("DELETE", "/a.iso", object!(null)), deleted);
        let changes = p.changes();
        assert_eq!(changes[0], "POST /nodes/pve/storage/local/upload");
        let (_, download) = changes[1].split_once("download-url ").unwrap();
        let sent = object!({"content": "iso", "filename": "c.iso", "url": url, "checksum": "ab", "checksum-algorithm": "sha256"});
        assert_eq!(serde_json::from_str::<Value>(download).unwrap(), sent);
        assert_eq!(
            changes[2],
            "DELETE /nodes/pve/storage/local/content/local:iso/a.iso"
        );
    }
}
