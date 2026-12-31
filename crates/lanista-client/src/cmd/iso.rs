//! `lanista templates iso`: ISOs for templates that are built from your own media.

use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::cli::{Args, Command, Flag, Matches};
use crate::progress;
use crate::rest::{Body, Client};
use crate::root::Ctx;
use crate::table::Table;
use crate::utils::{base_name, decode, escape, file_error, print_result, read_piece};

/// Must stay below the server's limit of 64 MiB for one request.
const CHUNK: u64 = 32 << 20;

pub fn register(root: &mut Command) {
    root.at(&["templates"]).add(
        Command::new(
            "iso",
            "Manage ISOs used by templates (list, upload, download, rm)",
        )
        .long(
            "Manage ISOs in the Proxmox ISO storage, e.g. the Windows media for the\n\
                 non-evaluation templates. Uploading, downloading and removing are admin-only.",
        )
        .sub(
            Command::new("list", "List ISOs in the Proxmox ISO storage")
                .args(Args::None)
                .run(list),
        )
        .sub(
            Command::new(
                "upload <file.iso>",
                "Upload a local ISO to the Proxmox ISO storage (resumable, checksum-verified)",
            )
            .args(Args::Exact(1))
            .flags([
                Flag::str(
                    "name",
                    "file name in the ISO storage (default: the local file name)",
                ),
                Flag::bool("resume", "continue an interrupted upload"),
            ])
            .run(upload),
        )
        .sub(
            Command::new(
                "download <url>",
                "Have Proxmox download an ISO from a URL into the ISO storage",
            )
            .args(Args::Exact(1))
            .flags([
                Flag::str(
                    "name",
                    "file name in the ISO storage (default: from the URL)",
                ),
                Flag::str("checksum", "expected checksum of the ISO (recommended)"),
                Flag::str(
                    "checksum-algorithm",
                    "md5, sha1, sha224, sha256, sha384 or sha512",
                )
                .default("sha256"),
            ])
            .run(download),
        )
        .sub(
            Command::new(
                "rm <name.iso>",
                "Remove an ISO from the Proxmox ISO storage",
            )
            .args(Args::Exact(1))
            .run(|ctx, m| {
                let answer = ctx.client()?.delete(&path(&m.args[0]));
                print_result(&ctx.finish(answer)?)
            }),
        ),
    );
}

fn path(name: &str) -> String {
    format!("/templates/isos/{}", escape(name))
}

fn list(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Iso {
        volid: String,
        name: String,
        size: u64,
    }
    let answer = ctx.client()?.get("/templates/isos");
    let isos: Vec<Iso> = decode(&ctx.finish(answer)?)?;
    let mut table = Table::new(["ISO", "Size", "Use as iso_file"]);
    for iso in isos {
        table.row([iso.name, human_bytes(iso.size), iso.volid]);
    }
    table.print();
    Ok(())
}

struct Hash(Sha256);

impl std::io::Write for Hash {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.update(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn upload(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let file_name = &m.args[0];
    let name = if m.str("name").is_empty() {
        base_name(file_name)
    } else {
        m.str("name").to_owned()
    };
    let path = path(&name);
    let client = ctx.client()?.timeout(Duration::from_secs(10 * 60));
    let mut file = File::open(file_name).map_err(|e| file_error("open", file_name.as_ref(), &e))?;
    let total = file.metadata()?.len();

    progress!("Hashing {file_name} ...\n");
    let mut hash = Hash(Sha256::new());
    std::io::copy(&mut file, &mut hash).map_err(|e| file_error("read", file_name.as_ref(), &e))?;
    let sum = hex::encode(hash.0.finalize());

    let resume = m.bool("resume");
    let mut offset = 0;
    if resume {
        offset = put_chunk(&client, &path, None, vec![])?;
        if offset > total {
            offset = 0;
        }
        progress!("Resuming at {}\n", human_bytes(offset));
    }
    let start = Instant::now();
    // An empty file is one empty piece
    while offset < total || (total == 0 && !resume) {
        file.seek(SeekFrom::Start(offset))?;
        let piece = read_piece(&mut file, CHUNK)?;
        offset = put_chunk(&client, &path, Some(offset), piece)
            .map_err(|e| anyhow::anyhow!("{e} (resume with --resume)"))?;
        let rate = offset as f64 / start.elapsed().as_secs_f64();
        progress!(
            "\r  {} / {}  ({}/s)   ",
            human_bytes(offset),
            human_bytes(total),
            human_bytes(rate as u64)
        );
        if total == 0 {
            break;
        }
    }
    progress!(
        "\nVerifying and moving the ISO into Proxmox storage (this can take a few minutes) ...\n"
    );
    let answer = client.post(&format!("{path}/complete"), &json!({"sha256": sum}));
    print_result(&ctx.finish(answer)?)
}

/// Sends one piece, and returns how much the server has. Without an offset, it only asks for that.
fn put_chunk(client: &Client, path: &str, offset: Option<u64>, data: Vec<u8>) -> Result<u64> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Staged {
        size: u64,
        error: String,
    }
    let offset = offset.map_or("-1".to_owned(), |offset| offset.to_string());
    let reply = client.send(
        "PUT",
        &format!("{path}?offset={offset}"),
        &Body::Data("application/octet-stream", data),
    )?;
    match reply.status {
        200 => Ok(decode::<Staged>(&reply.body)
            .context("the server gave an unexpected answer")?
            .size),
        409 => {
            let error = decode::<Staged>(&reply.body).unwrap_or_default().error;
            bail!("server rejected chunk at offset {offset}: {error}")
        }
        status => bail!(
            "upload failed ({status}): {}",
            String::from_utf8_lossy(&reply.body)
        ),
    }
}

fn download(ctx: &mut Ctx, m: &Matches) -> Result<()> {
    let mut body = json!({"url": m.args[0]});
    for (field, flag) in [
        ("name", "name"),
        ("checksum", "checksum"),
        ("checksum_algorithm", "checksum-algorithm"),
    ] {
        if !m.str(flag).is_empty() {
            body[field] = m.str(flag).into();
        }
    }
    let answer = ctx.client()?.post("/templates/isos/download", &body);
    print_result(&ctx.finish(answer)?)
}

fn human_bytes(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let power = n.ilog2() / 10;
    let unit = ["K", "M", "G", "T", "P", "E"][power as usize - 1];
    format!("{:.1} {unit}iB", n as f64 / 1024_f64.powi(power as i32))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::testing::serve;

    /// Follows the server's rules: pieces are only added at the end, and offset -1 asks for the size.
    #[test]
    fn chunks() {
        let staged = Arc::new(Mutex::new(vec![]));
        let on_server = staged.clone();
        let url = serve(move |request| {
            let mut staged = on_server.lock().unwrap();
            let offset: i64 = request
                .path
                .split_once("?offset=")
                .unwrap()
                .1
                .parse()
                .unwrap();
            let size = staged.len();
            if offset == 0 {
                staged.clear();
            } else if offset != -1 && offset != size as i64 {
                return (
                    409,
                    format!(r#"{{"size":{size},"error":"offset mismatch"}}"#).into_bytes(),
                );
            }
            staged.extend(request.body);
            (200, format!(r#"{{"size":{}}}"#, staged.len()).into_bytes())
        });
        let client = Client::new(&url, "JD.x", "", false).unwrap();
        let put = |offset, data: &[u8]| {
            put_chunk(&client, "/x", offset, data.to_vec()).map_err(|e| e.to_string())
        };
        assert_eq!(put(Some(0), b"hello "), Ok(6));
        assert_eq!(put(Some(6), b"world"), Ok(11));
        assert_eq!(put(None, b""), Ok(11));
        assert_eq!(
            put(Some(3), b"zz"),
            Err("server rejected chunk at offset 3: offset mismatch".to_owned())
        );
        assert_eq!(*staged.lock().unwrap(), b"hello world");
    }

    #[test]
    fn sizes() {
        for (n, want) in [
            (0, "0 B"),
            (1023, "1023 B"),
            (1024, "1.0 KiB"),
            (1 << 20, "1.0 MiB"),
            (5 << 30, "5.0 GiB"),
            (u64::MAX, "16.0 EiB"),
        ] {
            assert_eq!(human_bytes(n), want);
        }
    }
}
