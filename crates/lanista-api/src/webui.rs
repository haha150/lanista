//! The web UI and the test page for consoles, both part of the program.

use crate::http::{Answer, Ctx, Response};
use crate::records::not_found;
use http::{Method, StatusCode};
use percent_encoding::percent_decode_str;

/// Names and contents, sorted by name.
type Files = &'static [(&'static str, &'static [u8])];

/// Empty without the feature `embed-webui`.
static WEBUI: Files = include!(concat!(env!("OUT_DIR"), "/webui_files.rs"));
const DOCS: &str = "https://github.com/haha150/lanista/blob/main/docs/README.md";
static CONSOLE_TEST: Files = &[(
    "index.html",
    include_bytes!("../../../lanista-api/console_page/index.html"),
)];

/// Answers everything that is not below `/api` and `/guacamole`.
pub fn serve(ctx: &Ctx) -> Answer {
    let (root, path) = ctx.path[1..]
        .split_once('/')
        .unwrap_or((&ctx.path[1..], ""));
    if root == "lanista" && matches!(ctx.method, Method::GET | Method::HEAD) {
        return Ok(Response::redirect(StatusCode::TEMPORARY_REDIRECT, DOCS));
    }
    let files = match root {
        "ui" => WEBUI,
        "console_test" if std::env::var("LANISTA_DEBUG").is_ok_and(|v| v == "1") => CONSOLE_TEST,
        _ => &[],
    };
    if files.is_empty() || !matches!(ctx.method, Method::GET | Method::HEAD) {
        return Err(not_found());
    }
    if !ctx.path[1..].contains('/') {
        let to = format!("/{root}/");
        return Ok(Response::redirect(StatusCode::TEMPORARY_REDIRECT, &to));
    }
    let path = percent_decode_str(path).decode_utf8_lossy();
    match find(files, &path) {
        Found::File(name, content) => {
            Ok(Response::bytes(StatusCode::OK, content_type(name), content))
        }
        Found::Elsewhere(path) => {
            let path = percent_encoding::utf8_percent_encode(&path, crate::records::NOT_IN_PATH);
            let to = format!("/{root}/{path}");
            Ok(Response::redirect(StatusCode::MOVED_PERMANENTLY, &to))
        }
        Found::Nothing => Err(not_found()),
    }
}

#[derive(Debug, PartialEq)]
enum Found {
    File(&'static str, &'static [u8]),
    /// Every file has one address; this is the right one.
    Elsewhere(String),
    Nothing,
}

fn find(files: Files, path: &str) -> Found {
    let get = |name: &str| {
        let i = files.binary_search_by_key(&name, |f| f.0).ok()?;
        Some(Found::File(files[i].0, files[i].1))
    };
    let name = path.trim_end_matches('/');
    if let Some(file) = get(name) {
        if name != path {
            return Found::Elsewhere(name.to_owned());
        }
        return match name.strip_suffix("index.html") {
            Some(directory) => Found::Elsewhere(directory.to_owned()),
            None => file,
        };
    }
    if !name.is_empty() {
        let directory = format!("{name}/");
        if files.iter().any(|f| f.0.starts_with(&directory)) {
            if name == path {
                return Found::Elsewhere(directory);
            }
            if let Some(index) = get(&format!("{directory}index.html")) {
                return index;
            }
        }
    }
    // The web UI has addresses of its own for its pages
    get("index.html").unwrap_or(Found::Nothing)
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "text/xml; charset=utf-8",
        "json" | "map" | "jsonschema" => "application/json",
        "yaml" | "yml" => "application/yaml",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_files_like_before() {
        let files: Files = &[
            ("a/index.html", b"a"),
            ("assets/x.js", b"x"),
            ("index.html", b"i"),
        ];
        let to = |path: &str| Found::Elsewhere(path.into());
        let index = || Found::File("index.html", b"i");
        assert_eq!(find(files, ""), index());
        assert_eq!(find(files, "assets/x.js"), Found::File("assets/x.js", b"x"));
        assert_eq!(find(files, "range/whatever"), index());
        assert_eq!(find(files, "assets/"), index());
        assert_eq!(find(files, "../x"), index());
        assert_eq!(find(files, "a/"), Found::File("a/index.html", b"a"));
        assert_eq!(find(files, "a"), to("a/"));
        assert_eq!(find(files, "a/index.html"), to("a/"));
        assert_eq!(find(files, "index.html"), to(""));
        assert_eq!(find(files, "assets/x.js/"), to("assets/x.js"));
        assert_eq!(find(&[], "x"), Found::Nothing);
    }

    #[test]
    fn the_docs_are_on_github() {
        let t = crate::app::testing::app("");
        let get = |path: &str| t.call("GET", path, "", serde_json::Value::Null).0;
        assert_eq!(get("//lanista/docs/intro"), 307);
        assert_eq!(get("//other"), 404);
    }

    #[cfg(feature = "embed-webui")]
    #[test]
    fn the_web_ui_is_there() {
        let t = crate::app::testing::app("");
        let get = |path: &str| t.call("GET", path, "", serde_json::Value::Null);
        let (status, index) = get("//ui/");
        let index = index.as_str().unwrap().to_owned();
        assert!(
            status == 200
                && index.contains("src=\"/ui/assets/")
                && index.contains("<div id=\"root\">")
        );
        assert_eq!(get("//ui/range/whatever").1, index);
        assert_eq!(get("//ui").0, 307);
        let asset = WEBUI.iter().find(|f| f.0.starts_with("assets/")).unwrap();
        assert_eq!(get(&format!("//ui/{}", asset.0)).0, 200);
    }
}
