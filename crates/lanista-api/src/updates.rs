//! Looks up once a day whether there is a newer Lanista. Admins see it in the web UI and in `lanista version`. Nothing
//! about this server is sent. `check_for_updates: false` in config.yml turns it off.

use crate::app::App;
use crate::dto::VersionResponse;
use lanista_core::release::{Release, Source, newer};
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::{Duration, Instant};

const HOUR: Duration = Duration::from_secs(60 * 60);

/// The latest release, and when we looked.
#[derive(Default)]
pub struct Updates(Mutex<Option<(Release, Instant)>>);

impl Updates {
    /// Runs every hour, so a server that had no internet does not wait a day for the next try.
    fn tick(&self, find: impl FnOnce() -> anyhow::Result<Release>, now: Instant) {
        let looked = self.0.lock().as_ref().map(|(_, at)| *at);
        if looked.is_some_and(|at| now.duration_since(at) < 24 * HOUR) {
            return;
        }
        match find() {
            Ok(latest) => *self.0.lock() = Some((latest, now)),
            Err(e) => tracing::debug!("Could not look for a new version: {e:#}"),
        }
    }

    /// The newest version, when it is newer than this one.
    pub fn newer_than(&self, current: &str) -> Option<String> {
        let latest = self.0.lock();
        let (latest, _) = latest.as_ref()?;
        newer(&latest.tag_name, current).then(|| latest.tag_name.clone())
    }

    /// Tells about a newer version, if there is one.
    pub fn add(&self, response: &mut VersionResponse, current: &str) {
        if let Some((latest, _)) = &*self.0.lock()
            && newer(&latest.tag_name, current)
        {
            response.latest_version = latest.tag_name.clone();
            response.latest_url = latest.page.clone();
        }
    }
}

pub fn register_job(app: &Arc<App>) {
    if app.is_root {
        return; // it does not answer that question
    }
    let job = app.clone();
    app.scheduler
        .register("lanista-update-check", HOUR, move || {
            look(&job, || Source::default().find(""), Instant::now());
            Ok(())
        });
}

fn look(app: &App, find: impl FnOnce() -> anyhow::Result<Release>, now: Instant) {
    if app.config().check_for_updates {
        app.state::<Updates>().tick(find, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use serde_json::json;

    #[test]
    fn update_check() {
        let t = testing::app("");
        let (_, user) = t.user("BOB", 2, false);
        let (_, admin) = t.user("ADM", 3, true);
        let updates = t.state::<Updates>();
        let (now, asked) = (Instant::now(), std::cell::Cell::new(0));
        let tick = |hours: u32, works: bool| {
            let find = || {
                asked.set(asked.get() + 1);
                anyhow::ensure!(works, "no internet");
                Ok(Release {
                    tag_name: "v99.0.0".into(),
                    page: "https://example.test/".into(),
                    ..Default::default()
                })
            };
            updates.tick(find, now + hours * HOUR);
            asked.get()
        };
        assert_eq!(tick(0, false), 1);
        assert_eq!(tick(1, true), 2, "tries again after an hour");
        assert_eq!(tick(2, true), 2);
        assert_eq!(tick(26, true), 3);
        let latest = |key: &str| t.call("GET", "/", key, json!(null)).1["latestVersion"].clone();
        assert_eq!(latest(&admin), "v99.0.0");
        assert_eq!(latest(&user), json!(null));
        let mut response = VersionResponse::default();
        updates.add(&mut response, "v99.0.0+abc");
        assert_eq!(response.latest_version, "");

        let t = testing::app("check_for_updates: false");
        let (_, admin) = t.user("ADM", 3, true);
        look(&t, || unreachable!("asks GitHub"), now);
        t.state::<Updates>().tick(
            || {
                Ok(Release {
                    tag_name: "v99.0.0".into(),
                    ..Default::default()
                })
            },
            now,
        );
        assert_eq!(
            t.call("GET", "/", &admin, json!(null))
                .1
                .get("latestVersion"),
            None
        );
    }
}
