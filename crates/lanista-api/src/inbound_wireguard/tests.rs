use super::*;
use crate::app::testing;
use std::os::unix::fs::symlink;

const CONFIG: &str = "# generated for a test range
[Interface]
PrivateKey = private-placeholder
Address = 10.254.254.3/32

[Peer]
PublicKey = public-placeholder
Endpoint = 203.0.113.10:51002
AllowedIPs = 10.254.254.1/32, 10.2.10.0/24
PersistentKeepalive = 25
";

const ROUTE: &str = "/range/wireguard";

#[test]
fn only_public_client_fields() {
    assert_eq!(
        parse_client(2, CONFIG).unwrap(),
        json!({
            "client":2, "address":"10.254.254.3/32", "endpoint":"203.0.113.10:51002",
            "allowedIPs":"10.254.254.1/32, 10.2.10.0/24", "serverPublicKey":"public-placeholder"
        })
    );
    assert!(parse_client(1, "[Interface]\nPrivateKey = x\n").is_err());
    assert!(parse_client(1, "[Interface]\nAddress = a\nPublicKey = x\n").is_err());
}

#[test]
fn list_filters_names_and_sorts_numerically() {
    let t = testing::app("");
    let (_, key) = t.user("JD", 2, false);
    let get = || t.call("GET", ROUTE, &key, Value::Null);
    assert_eq!(get().0, StatusCode::NOT_FOUND);
    let dir = t.path("ranges/JD/inbound-wireguard");
    fs::create_dir_all(&dir).unwrap();
    assert_eq!(get().0, StatusCode::NOT_FOUND);
    for name in [
        "client-0.conf",
        "client-x.conf",
        "client-01.conf",
        "server.key",
        "client-1000.conf",
    ] {
        fs::write(dir.join(name), "ignored").unwrap();
    }
    fs::create_dir(dir.join("client-3.conf")).unwrap();
    for n in [10, 2] {
        fs::write(dir.join(format!("client-{n}.conf")), CONFIG).unwrap();
    }
    let (status, body) = get();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["result"],
        json!({"rangeID":"JD", "clients":[
            parse_client(2, CONFIG).unwrap(), parse_client(10, CONFIG).unwrap()
        ]})
    );
    fs::write(dir.join("client-4.conf"), "garbage").unwrap();
    assert_eq!(get().0, StatusCode::INTERNAL_SERVER_ERROR);
}

#[test]
fn download_requires_access_and_valid_client() {
    let t = testing::app("");
    let (_, key) = t.user("JD", 2, false);
    let (_, other) = t.user("AB", 3, false);
    let post = |body| t.call("POST", ROUTE, &key, body);
    assert_eq!(post(Value::Null).0, StatusCode::NOT_FOUND);
    let dir = t.path("ranges/JD/inbound-wireguard");
    fs::create_dir_all(&dir).unwrap();
    for n in [1, 7, 250] {
        fs::write(
            dir.join(format!("client-{n}.conf")),
            format!("{CONFIG}# {n}"),
        )
        .unwrap();
    }
    for n in [Value::Null, json!(0), json!(7), json!(250)] {
        let body = if n.is_null() {
            Value::Null
        } else {
            json!({"client":n})
        };
        let expected = n.as_i64().unwrap_or(1).max(1);
        assert_eq!(
            post(body),
            (
                StatusCode::OK,
                json!({"result":{
                    "rangeID":"JD", "client":expected, "wireGuardConfig":format!("{CONFIG}# {expected}")
                }})
            )
        );
    }
    for n in [json!(-1), json!(251), json!("../7"), json!(1.5)] {
        assert_eq!(post(json!({"client":n})).0, StatusCode::BAD_REQUEST);
    }
    let (status, body) = post(json!({"client":2}));
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("3 inbound WireGuard client(s)")
    );
    for method in ["GET", "POST"] {
        let (status, _) = t.call(method, "/range/wireguard?rangeID=JD", &other, Value::Null);
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
}

#[test]
fn refuses_links_and_traversal() {
    let t = testing::app("");
    let path = t.path("ranges/team/JD/inbound-wireguard");
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("client-2.conf"), CONFIG).unwrap();
    assert_eq!(list_clients(&t, "team/JD").unwrap().len(), 1);
    assert!(list_clients(&t, "../ranges/team/JD").is_err());
    let outside = t.path("outside");
    fs::write(&outside, CONFIG).unwrap();
    symlink(&outside, path.join("client-1.conf")).unwrap();
    assert!(read_client(&t, "team/JD", 1).is_err());
    assert!(list_clients(&t, "team/JD").is_err());
    fs::remove_file(path.join("client-1.conf")).unwrap();
    symlink(t.path("ranges/team/JD"), t.path("ranges/AB")).unwrap();
    assert!(list_clients(&t, "AB").is_err());
    fs::create_dir(t.path("ranges/CD")).unwrap();
    symlink(path, t.path("ranges/CD/inbound-wireguard")).unwrap();
    assert!(list_clients(&t, "CD").is_err() && read_client(&t, "CD", 2).is_err());
}
