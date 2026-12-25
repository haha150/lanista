//! The addresses that came from PocketBase and that the web UI and the command-line tool use: sign-in, records and
//! files. The answers and errors have the form of PocketBase. There is nothing here that nobody used.

use crate::access;
use crate::http::{Answer, ApiError, Ctx, Response, json};
use crate::models::{Blueprint, Group, Range, User};
use crate::{signin, sso};
use http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HeaderName,
};
use http::{Method, StatusCode};
use lanista_core::db::picture_type;
use lanista_core::schema::{Collection, Kind};
use lanista_core::{DbError, DbResult, Record};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

/// What has to be escaped in one part of a path.
pub const NOT_IN_PATH: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b'/');

/// Enough for the pictures of all fields together.
const MAX_FORM: u64 = 64 << 20;

/// What people may change here. Everything else has its own address in the API, with its own checks: a blueprint
/// owner who could write `blueprintDirPath` could delete every directory of the server.
fn changeable(collection: &str) -> &'static [&'static str] {
    match collection {
        "users" => &["name", "avatar", "hasCompletedOnboarding"],
        "ranges" => &["name", "description", "purpose", "thumbnail"],
        "blueprints" => &[
            "name",
            "description",
            "version",
            "tags",
            "min_lanista_version",
            "thumbnail",
        ],
        "templates" => &["icon"],
        _ => &[],
    }
}

pub fn not_found() -> ApiError {
    pocketbase(
        StatusCode::NOT_FOUND,
        "The requested resource wasn't found.",
    )
}

fn pocketbase(status: StatusCode, message: &str) -> ApiError {
    ApiError::pocketbase(status, message, json!({}))
}

fn bad_body() -> ApiError {
    pocketbase(
        StatusCode::BAD_REQUEST,
        "Something went wrong while processing your request.",
    )
}

/// Answers everything below `/api/` that is not `/api/v2`.
pub fn handle(ctx: &Ctx) -> Answer {
    let parts: Vec<String> = ctx
        .path
        .split('/')
        .skip(2)
        .map(|p| percent_decode_str(p).decode_utf8_lossy().into_owned())
        .collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let method = match ctx.method {
        Method::HEAD => "GET",
        ref other => other.as_str(),
    };
    match (method, &parts[..]) {
        ("GET", ["health"]) => json(
            StatusCode::OK,
            &json!({"message": "API is healthy.", "code": 200, "data": {}}),
        ),
        ("GET", ["files", collection, id, name]) => file(ctx, collection, id, name),
        (_, ["collections", collection, rest @ ..]) => {
            let collection = Collection::all()
                .iter()
                .find(|c| c.name == *collection || c.id == *collection)
                .ok_or_else(|| pocketbase(StatusCode::NOT_FOUND, "Missing collection context."))?;
            match (method, rest) {
                ("GET", ["records"]) => list(ctx, collection),
                ("GET", ["records", id]) => {
                    let record = visible(ctx, collection, id)?;
                    json(StatusCode::OK, &exported(ctx, &record))
                }
                ("PATCH", ["records", id]) => change(ctx, collection, id),
                ("POST", ["records"]) | ("DELETE", ["records", _]) => Err(superusers_only()),
                (_, [action]) if collection.name == "users" => match (method, *action) {
                    ("POST", "auth-with-password") => signin::with_password(ctx),
                    ("POST", "auth-refresh") => signin::refresh(ctx),
                    ("GET", "auth-methods") => sso::auth_methods(ctx),
                    ("POST", "auth-with-oauth2") => sso::sign_in(ctx),
                    _ => Err(not_found()),
                },
                _ => Err(not_found()),
            }
        }
        _ => Err(not_found()),
    }
}

fn superusers_only() -> ApiError {
    pocketbase(
        StatusCode::FORBIDDEN,
        "Only superusers can perform this action.",
    )
}

/// The access rules. `change` asks for the right to write.
fn may(ctx: &Ctx, record: &Record, change: bool) -> DbResult<bool> {
    // An admin who acts for somebody else still has the own rights here, as in PocketBase
    let Some(auth) = &ctx.auth else {
        return Ok(false);
    };
    if auth.is_admin() {
        return Ok(true);
    }
    let owner = record.get_str("owner") == auth.id();
    Ok(match record.collection_name() {
        "users" => record.id() == auth.id(),
        "ranges" if change => {
            auth.ranges().iter().any(|r| r == record.id())
                || access::groups_of(&ctx.app, auth)?
                    .iter()
                    .any(|g| manages(g, auth) && g.ranges().iter().any(|r| r == record.id()))
        }
        "ranges" => access::accessible_range_numbers(&ctx.app, auth)?
            .contains(&record.get_int("rangeNumber")),
        "blueprints" if change => owner,
        "blueprints" => {
            let blueprint = Blueprint::from(record.clone());
            let shared = blueprint.shared_groups();
            owner
                || blueprint.shared_users().iter().any(|u| u == auth.id())
                || access::groups_of(&ctx.app, auth)?
                    .iter()
                    .any(|g| shared.iter().any(|s| s == g.id()))
        }
        "templates" | "sources" => owner && !change,
        _ => false,
    })
}

fn manages(group: &Group, user: &User) -> bool {
    group.managers().iter().any(|m| m == user.id())
}

fn has_rules(collection: &Collection) -> bool {
    matches!(
        collection.name.as_str(),
        "users" | "ranges" | "blueprints" | "templates" | "sources"
    )
}

/// The record, when the sender may see it.
fn visible(ctx: &Ctx, collection: &Collection, id: &str) -> Result<Record, ApiError> {
    if !has_rules(collection) {
        return Err(superusers_only());
    }
    match ctx.app.db.find_by_id(&collection.name, id)? {
        Some(record) if may(ctx, &record, false)? => Ok(record),
        _ => Err(not_found()),
    }
}

/// People see their own e-mail address, and others only when these allow it.
fn exported(ctx: &Ctx, record: &Record) -> Value {
    match &ctx.auth {
        Some(auth) if **auth == *record => record.to_json_with_email(),
        _ => record.to_json(),
    }
}

fn list(ctx: &Ctx, collection: &Collection) -> Answer {
    if !has_rules(collection) {
        return Err(superusers_only());
    }
    let filter = parse_filter(&collection.name, ctx.query("filter"))?;
    let mut found = Vec::new();
    if ctx.auth.is_some() {
        for record in ctx
            .app
            .db
            .find_where(&collection.name, "1 ORDER BY rowid", &[])?
        {
            let wanted = filter
                .as_ref()
                .is_none_or(|(field, value)| record.get(field) == value);
            if wanted && may(ctx, &record, false)? {
                found.push(record);
            }
        }
    }
    let number = |name| ctx.query(name).parse::<usize>().unwrap_or(0);
    let page = number("page").max(1);
    let per_page = match number("perPage") {
        0 => 30,
        n => n.min(1000),
    };
    let skip_total = matches!(ctx.query("skipTotal"), "1" | "true");
    let (items, pages) = match skip_total {
        true => (json!(-1), json!(-1)),
        false => (json!(found.len()), json!(found.len().div_ceil(per_page))),
    };
    let records: Vec<_> = found
        .iter()
        .skip((page - 1).saturating_mul(per_page))
        .take(per_page)
        .map(|r| exported(ctx, r))
        .collect();
    json(
        StatusCode::OK,
        &json!({"items": records, "page": page, "perPage": per_page, "totalItems": items, "totalPages": pages}),
    )
}

/// `field = "value"`: the only kind of filter that anything sends.
fn parse_filter(collection: &str, text: &str) -> Result<Option<(String, Value)>, ApiError> {
    static FILTER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^\s*\(?\s*(\w+)\s*=\s*("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|true|false|-?\d+(?:\.\d+)?)\s*\)?\s*$"#)
            .expect("a constant")
    });
    if text.trim().is_empty() {
        return Ok(None);
    }
    let bad = || bad_body();
    let parts = FILTER.captures(text).ok_or_else(bad)?;
    let rule = Collection::find(collection)
        .and_then(|c| c.field(&parts[1]))
        .filter(|f| !f.hidden && !matches!(f.kind, Kind::Json { .. } | Kind::Relation { .. }))
        // Otherwise somebody could guess an address that is not shown
        .filter(|f| f.name != "email")
        .ok_or_else(bad)?;
    let raw = &parts[2];
    let value = match raw.chars().next() {
        Some(quote @ ('"' | '\'')) => {
            raw[1..raw.len() - 1].replace(&format!("\\{quote}"), &quote.to_string())
        }
        _ => raw.to_owned(),
    };
    Ok(Some((
        rule.name.clone(),
        normalized(collection, &rule.name, value.into()),
    )))
}

/// The value in the form the database has it.
fn normalized(collection: &str, field: &str, value: Value) -> Value {
    let mut record = Record::new(collection);
    record.set(field, value).get(field).clone()
}

fn change(ctx: &Ctx, collection: &Collection, id: &str) -> Answer {
    if !has_rules(collection) || collection.name == "sources" {
        return Err(superusers_only());
    }
    let name = collection.name.as_str();
    let mut values = Map::new();
    let mut files = Vec::new();
    let content_type = ctx.header(CONTENT_TYPE);
    if content_type.starts_with("multipart/") {
        let form = ctx.form(MAX_FORM).map_err(|_| bad_body())?;
        for f in &collection.fields {
            if form.has(&f.name) {
                let text = form.value(&f.name);
                let value = match f.kind {
                    Kind::Json { .. } => serde_json::from_str(text).unwrap_or_else(|_| text.into()),
                    _ => text.into(),
                };
                values.insert(f.name.clone(), value);
            }
            if let Some(upload) = form.file(&f.name)
                && matches!(f.kind, Kind::File { .. })
            {
                let content = std::fs::read(upload.file.path())?;
                files.push((f.name.clone(), upload.name.clone(), content));
            }
        }
    } else {
        let body = ctx.body_bytes(MAX_FORM).map_err(|_| bad_body())?;
        if !body.trim_ascii().is_empty() {
            values = serde_json::from_slice(&body).map_err(|_| bad_body())?;
        }
    }

    // In one transaction, so that a right or a value that changes meanwhile counts
    let saved = ctx.app.db.transaction(|db| {
        let mut record = match db.find_by_id(name, id)? {
            Some(r) if may(ctx, &r, true)? => r,
            _ => return Err(not_found()),
        };
        for (field, value) in values {
            let Some(rule) = collection.field(&field) else {
                continue; // unknown fields do nothing, as in PocketBase
            };
            let is_file = matches!(rule.kind, Kind::File { .. });
            let same = normalized(name, &field, value.clone()) == *record.get(&field);
            if same || (rule.hidden && field != "password") {
                continue;
            }
            if !changeable(name).contains(&field.as_str()) {
                return Err(not_found());
            }
            // The name of a file comes from the server
            if is_file && value.as_str() != Some("") && !value.is_null() {
                return Err(invalid(&field, "Invalid value."));
            }
            record.set(&field, value);
        }
        for (field, file_name, content) in files {
            if !changeable(name).contains(&field.as_str()) {
                return Err(not_found());
            }
            record.set_file(&field, &file_name, content);
        }
        db.save(&mut record).map_err(|e| match e {
            DbError::Invalid { field, message } => invalid(&field, &message),
            other => other.into(),
        })?;
        Ok(record)
    })?;
    json(StatusCode::OK, &exported(ctx, &saved))
}

fn invalid(field: &str, message: &str) -> ApiError {
    let mut letters = message.chars();
    let message: String = letters
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .chain(letters)
        .collect();
    let code = match message.as_str() {
        "Cannot be blank." => "validation_required",
        "Value must be unique." => "validation_not_unique",
        _ => "validation_invalid_value",
    };
    ApiError::pocketbase(
        StatusCode::BAD_REQUEST,
        "Failed to update record.",
        json!({field: {"code": code, "message": message}}),
    )
}

/// A picture. Whoever knows its name may see it, because `<img>` sends no sign-in; the name has a random part.
fn file(ctx: &Ctx, collection: &str, id: &str, name: &str) -> Answer {
    let collection = Collection::all()
        .iter()
        .find(|c| c.name == collection || c.id == collection)
        .ok_or_else(not_found)?;
    let record = ctx.app.db.find_by_id(&collection.name, id)?;
    let record = record.ok_or_else(not_found)?;
    // Not the logs
    let field = ["avatar", "thumbnail", "icon"]
        .into_iter()
        .find(|f| !name.is_empty() && record.get_str(f) == name)
        .ok_or_else(not_found)?;
    let path = ctx.app.db.file_path(&record, field).ok_or_else(not_found)?;
    let content = std::fs::read(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => not_found(),
        _ => e.into(),
    })?;
    let kind = match picture_type(&content) {
        "" => "application/octet-stream",
        known => known,
    };
    // An SVG picture can have scripts, see also the policy below
    let shown = matches!(
        kind,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    ) && !matches!(ctx.query("download"), "1" | "t" | "true");
    let disposition = if shown { "inline" } else { "attachment" };
    Ok(Response::bytes(StatusCode::OK, kind, content)
        .header(
            CONTENT_DISPOSITION,
            &format!(
                "{disposition}; filename={}",
                utf8_percent_encode(name, NOT_IN_PATH)
            ),
        )
        .header(
            CONTENT_SECURITY_POLICY,
            "default-src 'none'; media-src 'self'; style-src 'unsafe-inline'; sandbox",
        )
        .header(
            CACHE_CONTROL,
            "max-age=2592000, stale-while-revalidate=86400",
        )
        .header(HeaderName::from_static("x-content-type-options"), "nosniff"))
}

/// The address of the picture of a range; empty when it has none.
pub fn range_thumbnail_url(range: &Range) -> String {
    match range.thumbnail() {
        "" => String::new(),
        name => format!(
            "/api/files/ranges/{}/{}",
            range.id(),
            utf8_percent_encode(name, NOT_IN_PATH)
        ),
    }
}

/// The user with the records of the own ranges and groups in `expand`.
pub fn with_relations(ctx: &Ctx, user: &User) -> DbResult<User> {
    let mut user = user.clone();
    let ranges = ctx.app.db.related(&user, "ranges")?;
    user.set_expand("ranges", &ranges);
    // Who acts for somebody else does not see the groups
    if ctx.user.as_ref() == Some(&user) {
        let groups = ctx.app.db.related(&user, "groups")?;
        user.set_expand("groups", &groups);
    }
    Ok(user)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{self, TestApp};
    use crate::models::Table;
    use axum::body::Body;
    use axum::extract::Request;

    fn call(t: &TestApp, method: &str, path: &str, key: &str, body: Value) -> (u16, Value) {
        let (status, body) = t.call(method, &format!("//api/{path}"), key, body);
        (status.as_u16(), body)
    }

    fn png() -> Vec<u8> {
        b"\x89PNG\r\n\x1a\nrest".to_vec()
    }

    #[test]
    fn who_sees_what() {
        let t = testing::app("");
        let (jd, jd_key) = t.user("JD", 2, false);
        let (_, admin) = t.user("AD", 3, true);
        let path = "collections/users/records";

        assert_eq!(call(&t, "GET", "health", "", Value::Null).0, 200);
        let (status, all) = call(&t, "GET", path, "", Value::Null);
        assert_eq!((status, &all["totalItems"]), (200, &json!(0)));
        let (_, own) = call(&t, "GET", path, &jd_key, Value::Null);
        assert_eq!(own["totalItems"], 1);
        assert_eq!(own["items"][0]["email"], "JD@example.com");
        for secret in [
            "password",
            "tokenKey",
            "hashedAPIKey",
            "proxmoxPassword",
            "proxmoxTokenSecret",
        ] {
            assert!(own["items"][0].get(secret).is_none(), "{secret}");
        }
        let (_, all) = call(
            &t,
            "GET",
            &format!("{path}?perPage=1&page=2"),
            &admin,
            Value::Null,
        );
        assert_eq!(
            (&all["totalItems"], &all["totalPages"]),
            (&json!(2), &json!(2))
        );
        assert_eq!(all["items"][0]["userID"], "AD");

        let one = format!("{path}/{}", jd.id());
        assert_eq!(call(&t, "GET", &one, "", Value::Null).0, 404);
        assert_eq!(call(&t, "GET", &one, &jd_key, Value::Null).0, 200);
        let (_, seen) = call(&t, "GET", &one, &admin, Value::Null);
        assert!(seen.get("email").is_none());

        assert_eq!(
            call(
                &t,
                "GET",
                "collections/nothing/records",
                &admin,
                Value::Null
            )
            .0,
            404
        );
        assert_eq!(
            call(&t, "GET", "collections/groups/records", &admin, Value::Null).0,
            403
        );
        assert_eq!(call(&t, "POST", path, &admin, json!({})).0, 403);
        assert_eq!(call(&t, "DELETE", &one, &admin, Value::Null).0, 403);
        assert_eq!(call(&t, "GET", "realtime", &admin, Value::Null).0, 404);
    }

    #[test]
    fn filters() {
        let t = testing::app("");
        let (_, key) = t.user("JD", 2, false);
        t.range("OTHER", 9);
        let find = |filter: &str| {
            let filter: String = url::form_urlencoded::byte_serialize(filter.as_bytes()).collect();
            let path = format!("collections/ranges/records?perPage=1&filter={filter}");
            let (status, body) = call(&t, "GET", &path, &key, Value::Null);
            (status, body["totalItems"].clone())
        };
        assert_eq!(find(r#"rangeID = "JD""#), (200, json!(1)));
        assert_eq!(find("(rangeNumber=2)"), (200, json!(1)));
        assert_eq!(find("testingEnabled = false"), (200, json!(1)));
        assert_eq!(find("rangeID = 'OTHER'"), (200, json!(0)));
        for bad in [
            r#"rangeID = "JD" || 1=1"#,
            "nothing = 1",
            "rangeID ~ 'J'",
            r#"rangeID = "J"D""#,
        ] {
            assert_eq!(find(bad).0, 400, "{bad}");
        }
        assert!(parse_filter("users", "tokenKey = 'a'").is_err());
        assert!(parse_filter("users", "email = 'a'").is_err());
        let (_, value) = parse_filter("ranges", r#"name = "a \"b\"""#)
            .unwrap()
            .unwrap();
        assert_eq!(value, r#"a "b""#);
    }

    #[test]
    fn people_change_only_what_they_may() {
        let t = testing::app("");
        let (jd, key) = t.user("JD", 2, false);
        let (_, other) = t.user("OT", 3, false);
        let (_, admin) = t.user("AD", 4, true);
        let path = format!("collections/users/records/{}", jd.id());
        let ok = json!({"name": "New", "isAdmin": false, "tokenKey": "x", "nothing": 1});
        let (status, body) = call(&t, "PATCH", &path, &key, ok);
        assert_eq!((status, &body["name"]), (200, &json!("New")));
        let locked = [
            json!({"isAdmin": true}),
            json!({"userID": "XX"}),
            json!({"quotaRAM": 100}),
            json!({"password": "another-one"}),
            json!({"email": "new@example.com"}),
            json!({"ranges": []}),
            json!({"proxmoxUsername": "root"}),
        ];
        for body in locked {
            for key in [&key, &admin] {
                assert_eq!(call(&t, "PATCH", &path, key, body.clone()).0, 404, "{body}");
            }
        }
        assert_eq!(
            call(&t, "PATCH", &path, &other, json!({"name": "x"})).0,
            404
        );
        assert_eq!(call(&t, "PATCH", &path, "", json!({"name": "x"})).0, 404);
        assert_eq!(call(&t, "PATCH", &path, &key, json!([1])).0, 400);
        let now = User::by_id(&t.db, jd.id()).unwrap().unwrap();
        assert!(!now.is_admin() && now.name() == "New" && now.token_key() == jd.token_key());

        let range = Range::find(&t.db, "rangeID", "JD").unwrap().unwrap();
        let path = format!("collections/ranges/records/{}", range.id());
        assert_eq!(
            call(&t, "PATCH", &path, &key, json!({"description": "d"})).0,
            200
        );
        assert_eq!(
            call(&t, "PATCH", &path, &other, json!({"description": "d"})).0,
            404
        );
        assert_eq!(
            call(
                &t,
                "PATCH",
                &path,
                &key,
                json!({"inactivityShutdownTimeout": "9h"})
            )
            .0,
            404
        );
        let (status, body) = call(&t, "PATCH", &path, &key, json!({"name": ""}));
        assert_eq!(
            (status, &body["data"]["name"]["code"]),
            (400, &json!("validation_required"))
        );
        assert_eq!(
            call(&t, "PATCH", &path, &key, json!({"thumbnail": "../../x"})).0,
            400
        );
    }

    #[test]
    fn blueprint_owners_cannot_move_the_directory() {
        let t = testing::app("");
        let (jd, key) = t.user("JD", 2, false);
        let (mut friend, friend_key) = t.user("FR", 3, false);
        let mut group = Group::create();
        group.set("name", "g").add_to("members", friend.id());
        t.db.save(&mut group).unwrap();
        friend.add_to("groups", group.id());
        t.db.save(&mut friend).unwrap();
        let mut b = Blueprint::create();
        b.set("blueprintID", "jd/one")
            .set("name", "One")
            .set("owner", jd.id());
        b.set("blueprintDirPath", "/somewhere");
        t.db.save(&mut b).unwrap();
        let path = format!("collections/blueprints/records/{}", b.id());
        assert_eq!(call(&t, "GET", &path, &friend_key, Value::Null).0, 404);
        b.add_to("sharedGroups", group.id());
        t.db.save(&mut b).unwrap();
        assert_eq!(call(&t, "GET", &path, &friend_key, Value::Null).0, 200);
        assert_eq!(
            call(&t, "PATCH", &path, &friend_key, json!({"name": "x"})).0,
            404
        );
        assert_eq!(
            call(
                &t,
                "PATCH",
                &path,
                &key,
                json!({"tags": ["a"], "version": "1.2.0"})
            )
            .0,
            200
        );
        for field in [
            "blueprintDirPath",
            "config_path",
            "blueprint_path",
            "source",
            "owner",
        ] {
            assert_eq!(
                call(&t, "PATCH", &path, &key, json!({field: "/etc"})).0,
                404,
                "{field}"
            );
        }
        let now = Blueprint::by_id(&t.db, b.id()).unwrap().unwrap();
        assert_eq!(now.blueprint_dir_path(), "/somewhere");
    }

    #[test]
    fn pictures() {
        let t = testing::app("");
        let (_, key) = t.user("JD", 2, false);
        let range = Range::find(&t.db, "rangeID", "JD").unwrap().unwrap();
        assert_eq!(range_thumbnail_url(&range), "");
        let send = |content: &[u8]| {
            let mut body = b"--x\r\nContent-Disposition: form-data; name=\"thumbnail\"; filename=\"My pic.png\"\r\n\r\n".to_vec();
            body.extend(content);
            body.extend(b"\r\n--x--\r\n");
            let request = Request::builder()
                .method("PATCH")
                .uri(format!("/api/collections/ranges/records/{}", range.id()))
                .header("X-API-KEY", &key)
                .header("Content-Type", "multipart/form-data; boundary=x")
                .body(Body::from(body))
                .unwrap();
            t.send(request).0.as_u16()
        };
        assert_eq!(send(b"<html>"), 400);
        assert_eq!(send(&png()), 200);
        let range = Range::by_id(&t.db, range.id()).unwrap().unwrap();
        let url = range_thumbnail_url(&range);
        let get = |url: &str| t.send(Request::builder().uri(url).body(Body::empty()).unwrap());
        let (status, content) = get(&url);
        assert_eq!((status.as_u16(), content), (200, png()));
        for other in ["wrong.png", "", "..%2f..%2fdata.db"] {
            let url = format!("/api/files/ranges/{}/{other}", range.id());
            assert_eq!(get(&url).0.as_u16(), 404, "{url}");
        }
    }
}
