//! Version, license, sign-in test and the description of the API.

use crate::http::{Answer, Ctx, Response, fail, json};
use crate::updates::Updates;
use crate::{dto::VersionResponse, records};
use http::StatusCode;
use serde_json::json;

/// What the server says about itself. There are no license keys: everybody may use everything.
pub const EDITION: &str = "Lanista open-source edition (AGPL-3.0)";

const OPENAPI: &str = include_str!("../../../docs/static/api/lanista.openapi.yaml");

/// Who sent the request, to test a sign-in.
pub fn whoami(ctx: &Ctx) -> Answer {
    let auth = ctx.auth.as_ref();
    let auth = auth.ok_or_else(|| fail(StatusCode::UNAUTHORIZED, "Authentication failed."))?;
    let user = records::with_relations(ctx, auth)?;
    json(
        StatusCode::OK,
        &json!({"user": user.to_json(), "range": ctx.range}),
    )
}

pub fn openapi(_: &Ctx) -> Answer {
    Ok(Response::bytes(StatusCode::OK, "text/yaml", OPENAPI))
}

pub fn version(ctx: &Ctx) -> Answer {
    let version = &ctx.app.version;
    let mut response = VersionResponse {
        version: version.clone(),
        result: format!("Lanista Server {version} - {EDITION}"),
        ..Default::default()
    };
    if ctx.caller_is_admin() && ctx.app.config().check_for_updates {
        ctx.app.state::<Updates>().add(&mut response, version);
    }
    json(StatusCode::OK, &response)
}

pub fn get_license(_: &Ctx) -> Answer {
    json(
        StatusCode::OK,
        &json!({
            "entitlements": [],
            "licensed_to": "everyone",
            "active": true,
            "message": EDITION,
            "expires_at": null,
        }),
    )
}

#[cfg(test)]
mod tests {
    use crate::app::testing;
    use serde_json::json;

    #[test]
    fn about_the_server() {
        let t = testing::app("");
        let (_, key) = t.user("JD", 2, false);
        let get = |path| t.call("GET", path, &key, json!(null));
        let (status, body) = get("/");
        assert_eq!(
            (status.as_u16(), &body["version"]),
            (200, &t.version.clone().into())
        );
        assert!(body.get("latestVersion").is_none());
        let license = get("/license").1;
        assert_eq!(license["message"], super::EDITION);
        assert_eq!(license["active"], true);
        assert!(get("/openapi").1.as_str().unwrap().starts_with("openapi:"));
        let me = get("/whoami").1;
        assert_eq!(me["user"]["userID"], "JD");
        assert_eq!(me["user"]["expand"]["ranges"][0]["rangeID"], "JD");
        assert_eq!(me["range"]["rangeID"], "JD");
        assert!(me["user"].get("email").is_none() && me["user"].get("hashedAPIKey").is_none());
    }
}
