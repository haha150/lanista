use std::io::Cursor;
use std::sync::Arc;

use super::*;
use crate::testing::serve;

#[derive(Clone, Default)]
struct Out(Arc<Mutex<Vec<u8>>>);

impl Write for Out {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        lock(&self.0).extend(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A Lanista that notes the requests. It does not describe its API, so the description of this program is used.
struct Lanista {
    ctx: Ctx,
    requests: Arc<Mutex<Vec<String>>>,
}

fn lanista() -> Lanista {
    let requests = Arc::new(Mutex::new(vec![]));
    let log = requests.clone();
    let url = serve(move |r| {
        let (method, path) = (r.method, r.path.replace("/api/v2", ""));
        let body = String::from_utf8_lossy(&r.body).into_owned();
        let what = format!("{method} {path}");
        if path != "/openapi" {
            lock(&log).push(format!("{what} {body}").trim().to_owned());
        }
        let (status, answer) = match what.as_str() {
            "GET /openapi" => (404, r#"{"error":"not found"}"#.to_owned()),
            "GET /range/config?rangeID=RA" => (200, r#"{"result":"lanista:\n  - x\n"}"#.into()),
            "GET /range?rangeID=RA" => (
                200,
                r#"{"rangeID":"RA","rangeState":"ERROR","VMs":[{}]}"#.into(),
            ),
            "GET /range?rangeID=RB" => (200, r#"{"rangeID":"RB","rangeState":"DEPLOYING"}"#.into()),
            w if w.starts_with("GET /range/logs") => (
                200,
                r#"{"result":"TASK [x]\n\nfatal: [RA-web]: FAILED! => {}\nPLAY RECAP\n"}"#.into(),
            ),
            w if w.starts_with("DELETE /range/RB/vms") => {
                (409, r#"{"error":"testing is on"}"#.into())
            }
            _ => (200, r#"{"result":"ok"}"#.into()),
        };
        (status, answer.into_bytes())
    });
    let ctx = Ctx {
        url,
        api_key: "JD.k".into(),
        ..Ctx::default()
    };
    Lanista { ctx, requests }
}

/// The answers to these messages, by ID.
fn talk(ctx: &Ctx, options: Options, messages: &[Value]) -> Vec<Value> {
    let out = Out::default();
    let server = Server {
        tools: Tools::new(ctx, options),
        out: Mutex::new(Box::new(out.clone())),
        cancelled: Mutex::default(),
        closing: AtomicBool::new(false),
    };
    let lines: String = messages.iter().map(|m| format!("{m}\n")).collect();
    server.serve(Cursor::new(lines));
    let text = String::from_utf8(lock(&out.0).clone()).unwrap();
    let mut answers: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    answers.sort_by_key(|a| a["id"].as_i64());
    answers
}

const NORMAL: Options = Options {
    read_only: false,
    allow_secrets: false,
};

fn request(id: i64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

/// The text of a tool, and whether it is an error.
fn call(ctx: &Ctx, options: Options, tool: &str, arguments: Value) -> (String, bool) {
    let message = request(
        1,
        "tools/call",
        json!({"name": tool, "arguments": arguments}),
    );
    let answer = talk(ctx, options, &[message]).remove(0);
    let result = &answer["result"];
    let text = result["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("{answer}"));
    (text.to_owned(), result["isError"] == true)
}

#[test]
fn both_forms_of_the_protocol() {
    let ctx = Ctx::default();
    let new = json!({VERSION: WITHOUT_START, CAPABILITIES: {}});
    let answers = talk(
        &ctx,
        NORMAL,
        &[
            request(1, "initialize", json!({"protocolVersion": "2025-06-18"})),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            request(2, "initialize", json!({"protocolVersion": "1999-01-01"})),
            request(3, "ping", json!(null)),
            request(4, "tools/list", json!({})),
            request(5, "server/discover", json!({"_meta": new})),
            request(6, "tools/list", json!({"_meta": new})),
            request(7, "tools/list", json!({"_meta": {VERSION: "1999-01-01"}})),
            request(8, "tools/list", json!({"_meta": {VERSION: WITHOUT_START}})),
            request(9, "resources/list", json!({})),
            request(10, "tools/call", json!({"name": "x"})),
        ],
    );
    assert_eq!(answers.len(), 10);
    let result = |id: usize| &answers[id - 1]["result"];
    let error = |id: usize| answers[id - 1]["error"]["code"].as_i64().unwrap();
    assert_eq!(result(1)["protocolVersion"], "2025-06-18");
    assert_eq!(result(1)["serverInfo"]["name"], "lanista");
    assert_eq!(result(2)["protocolVersion"], "2025-11-25");
    assert_eq!(result(3), &json!({}));
    assert_eq!(result(4)["tools"].as_array().unwrap().len(), 7);
    assert!(result(4)["resultType"].is_null());
    assert_eq!(result(5)["supportedVersions"][0], WITHOUT_START);
    for id in [5, 6] {
        assert_eq!(result(id)["resultType"], "complete");
        assert!(result(id)["ttlMs"].is_number() && result(id)["cacheScope"].is_string());
    }
    assert_eq!(answers[6]["error"]["data"]["requested"], "1999-01-01");
    assert_eq!(
        [error(7), error(8), error(9), error(10)],
        [-32022, -32602, -32601, -32602]
    );
}

#[test]
fn wrong_input_and_cancelled_calls() {
    let answers = talk(
        &Ctx::default(),
        NORMAL,
        &[json!([]), json!({"id": 1, "result": {}})],
    );
    assert_eq!(answers.len(), 2);
    assert_eq!(answers[0]["error"]["code"], -32600);
    let l = lanista();
    let wait = json!({"name": "lanista_wait", "arguments": {"for": "range", "rangeID": "RB"}, "_meta": {"progressToken": "p"}});
    // The input ends, so that the call ends early; but nobody wants its answer any more
    let answers = talk(
        &l.ctx,
        NORMAL,
        &[
            request(5, "tools/call", wait),
            json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 5}}),
        ],
    );
    assert!(
        answers
            .iter()
            .all(|a| a["method"] == "notifications/progress"),
        "{answers:?}"
    );
}

#[test]
fn every_call_has_a_place() {
    let spec = spec::Spec::own();
    assert!(spec.operations.len() > 160);
    for o in &spec.operations {
        assert!(!o.id.is_empty() && !o.summary.is_empty(), "{}", o.call());
        assert!(
            o.describe().len() < 12_000,
            "{} is described in {} characters",
            o.id,
            o.describe().len()
        );
        assert!(o.kind != spec::Kind::Read || o.method == "GET" || o.method == "POST");
        for part in o.path.split('/').filter_map(|p| p.strip_prefix('{')) {
            let name = part.trim_end_matches('}');
            assert!(
                o.parameters.iter().any(|p| p.in_path && p.name == name),
                "{}: {name}",
                o.call()
            );
        }
    }
    // Names of calls in the guide must exist
    let guide = guide::page("start").unwrap();
    let names = regex::Regex::new(r"`([a-z]+[A-Z][A-Za-z]+)`").unwrap();
    let mut count = 0;
    for found in names.captures_iter(guide) {
        count += 1;
        assert!(spec.find(&found[1]).is_some(), "{}", &found[1]);
    }
    assert!(count > 8);
    for (query, want) in [
        ("deploy range", "deployRange"),
        ("snapshots", "snapshotsTake"),
        ("turn off vms", "powerOffRange"),
        ("what would a deploy change", "planRange"),
    ] {
        let found = spec.search(query);
        let at = found.iter().position(|o| o.id == want);
        assert!(at.is_some_and(|at| at < 12), "{query}: {at:?}");
    }
}

#[test]
fn calls() {
    let l = lanista();
    let range = |id: &str| json!({"rangeID": id});
    let make = |tool: &str, arguments: Value| call(&l.ctx, NORMAL, tool, arguments);
    assert_eq!(
        make(
            "lanista_read",
            json!({"operation": "getConfig", "parameters": range("RA")})
        ),
        ("lanista:\n  - x\n".into(), false)
    );
    let config = json!({"operation": "putConfig", "parameters": range("RA"), "body": {"file": "lanista: []", "force": true}});
    assert_eq!(make("lanista_change", config), ("ok".into(), false));
    let deploy = json!({"operation": "POST /range/deploy", "body": {"tags": "all"}});
    assert_eq!(make("lanista_change", deploy), ("ok".into(), false));
    let destroy = json!({"operation": "deleteRangeVMs", "parameters": range("RB")});
    let (text, failed) = make("lanista_delete", destroy.clone());
    assert!(
        failed && text.contains("409") && text.contains("testing is on"),
        "{text}"
    );
    let done = std::mem::take(&mut *lock(&l.requests));
    assert_eq!(done[0], "GET /range/config?rangeID=RA");
    assert!(
        done[1].starts_with("PUT /range/config?rangeID=RA --lanista-"),
        "{}",
        done[1]
    );
    assert!(
        done[1].contains("name=\"file\"; filename=") && done[1].contains("\r\nlanista: []\r\n")
    );
    assert_eq!(done[2], r#"POST /range/deploy {"tags":"all"}"#);
    assert_eq!(done[3], "DELETE /range/RB/vms");

    // None of these reaches the server
    let read_only = || Options {
        read_only: true,
        allow_secrets: false,
    };
    for (tool, arguments, why) in [
        ("lanista_read", destroy.clone(), "lanista_delete"),
        ("lanista_change", destroy.clone(), "lanista_delete"),
        ("lanista_read", json!({"operation": "nope"}), "lanista_find"),
        // Not the default range in the place of the one that was meant
        (
            "lanista_wait",
            json!({"for": "range", "range": "JD"}),
            "rangeID",
        ),
        (
            "lanista_change",
            json!({"operation": "deployRange", "rangeID": "JD"}),
            "parameters",
        ),
        (
            "lanista_read",
            json!({"operation": "listRange", "parameters": {"range": "RA"}}),
            "no parameter",
        ),
        (
            "lanista_change",
            json!({"operation": "deployRange", "body": {"tag": "all"}}),
            "no field",
        ),
        (
            "lanista_change",
            json!({"operation": "createGoldenRange", "body": {}}),
            "needs the field",
        ),
        (
            "lanista_delete",
            json!({"operation": "destroyVM"}),
            "needs the parameter vmID",
        ),
        (
            "lanista_delete",
            json!({"operation": "destroyVM", "parameters": {"vmID": ".."}}),
            "wrong value",
        ),
        (
            "lanista_change",
            json!({"operation": "getApiKey"}),
            "hidden",
        ),
        ("lanista_change", json!({"operation": "addUser"}), "hidden"),
        (
            "lanista_read",
            json!({"operation": "getMachineCredentials"}),
            "command line",
        ),
        ("lanista_wait", json!({"for": "x"}), "must be"),
        ("lanista_guide", json!({"topic": "../x"}), "Topics"),
    ] {
        let (text, failed) = make(tool, arguments);
        assert!(failed && text.contains(why), "{why}: {text}");
    }
    let message = request(
        1,
        "tools/call",
        json!({"name": "lanista_delete", "arguments": destroy}),
    );
    assert_eq!(
        talk(&l.ctx, read_only(), &[message])[0]["error"]["code"],
        -32602
    );
    assert!(lock(&l.requests).is_empty());

    let secret = || Options {
        read_only: false,
        allow_secrets: true,
    };
    let key = json!({"operation": "GET /user/apikey"});
    assert_eq!(
        call(&l.ctx, secret(), "lanista_change", key),
        ("ok".into(), false)
    );
}

#[test]
fn presets_and_addresses() {
    let mut l = lanista();
    (l.ctx.range, l.ctx.user) = ("RX".into(), "BO".into());
    let make = |operation: &str, parameters: Value| {
        let arguments = json!({"operation": operation, "parameters": parameters});
        assert!(!call(&l.ctx, NORMAL, "lanista_read", arguments).1);
        lock(&l.requests).pop().unwrap()
    };
    assert_eq!(
        make("getConfig", json!({})),
        "GET /range/config?rangeID=RX&userID=BO"
    );
    assert_eq!(
        make("getConfig", json!({"rangeID": "R&y=1"})),
        "GET /range/config?rangeID=R%26y%3D1&userID=BO"
    );
    assert!(make("GET /golden", json!({})).contains("userID=BO"));
    let path = make("GET /exercises/{name}", json!({"name": "a/b c?d"}));
    assert!(path.starts_with("GET /exercises/a%2Fb%20c%3Fd?"), "{path}");
}

#[test]
fn waiting() {
    let l = lanista();
    let wait = |range: &str| {
        let (text, failed) = call(
            &l.ctx,
            NORMAL,
            "lanista_wait",
            json!({"for": "range", "rangeID": range, "seconds": 0}),
        );
        assert!(!failed, "{text}");
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let report = wait("RA");
    assert_eq!(
        (&report["done"], &report["state"]),
        (&true.into(), &"ERROR".into())
    );
    assert_eq!(report["errors"], json!(["fatal: [RA-web]: FAILED! => {}"]));
    assert_eq!(report["log"][2], "PLAY RECAP");
    assert_eq!(wait("RB")["done"], false);
}

#[test]
fn finding() {
    let ctx = lanista().ctx;
    let find = |options: Options, query: &str| {
        call(&ctx, options, "lanista_find", json!({"query": query})).0
    };
    let all = find(NORMAL, "");
    assert!(
        all.contains("## Range Management") && all.len() < 24_000,
        "{}",
        all.len()
    );
    assert!(!all.contains("getApiKey") && !all.contains("addTemplateFromTar"));
    let reading = find(
        Options {
            read_only: true,
            allow_secrets: false,
        },
        "",
    );
    assert!(reading.contains("listRange:") && !reading.contains("deployRange:"));
    assert!(find(NORMAL, "zzzz").contains("Nothing found"));
    let about = call(
        &ctx,
        NORMAL,
        "lanista_describe",
        json!({"operation": "createRangeLink"}),
    )
    .0;
    assert!(
        about.contains("peerRangeID: string") && about.contains("lanista_change"),
        "{about}"
    );
    println!("{about}\n{all}");
}
