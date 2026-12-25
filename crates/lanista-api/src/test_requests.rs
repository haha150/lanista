//! Calls handlers in tests without the route table, so that a test can give them stand-ins for Ansible and Proxmox.

use crate::app::testing::TestApp;
use crate::http::{Answer, ApiError, Content, Ctx};
use axum::body::Body;
use serde_json::Value;

/// Signs in with `key`, finds the parameters of the address, and runs `handler`. Returns the status and the JSON.
pub fn call(
    t: &TestApp,
    (method, path): (&str, &str),
    key: &str,
    body: Value,
    handler: impl FnOnce(&Ctx) -> Answer,
) -> (u16, Value) {
    let runtime = t.run(tokio::runtime::Handle::current);
    let _inside = runtime.enter(); // reading the body needs it
    let body = match body {
        Value::Null => Body::empty(),
        body => body.to_string().into(),
    };
    let request = http::Request::builder()
        .method(method)
        .uri(format!("/api/v2{path}"))
        .header("X-API-KEY", key)
        .body(body)
        .unwrap();
    let mut ctx = Ctx::new(t.app.clone(), ([127, 0, 0, 1], 1).into(), request);
    let answer = crate::middleware::before(&mut ctx).and_then(|_| {
        crate::routes::find(&mut ctx);
        handler(&ctx)
    });
    let response = answer.unwrap_or_else(ApiError::into_response);
    let Content::Bytes(content) = response.content else {
        panic!("not a simple answer")
    };
    let text = String::from_utf8_lossy(&content);
    let value = serde_json::from_str(&text).unwrap_or_else(|_| text.into());
    (response.status.as_u16(), value)
}
