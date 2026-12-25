//! Users of the host system.

use crate::app::App;
use crate::programs::run;

pub fn exists(app: &App, name: &str) -> bool {
    run(app.command("/usr/bin/id").args(["--", name])).is_ok()
}

/// Not an error when there is no such user.
pub fn remove(app: &App, name: &str) -> anyhow::Result<()> {
    match run(app.command("/usr/sbin/userdel").args(["-r", "--", name])) {
        Err(e) if e.code == Some(6) => Ok(()),
        Err(e) => {
            tracing::error!(
                "Failed to remove user {name} from host system: {e} {}",
                e.output
            );
            Err(e.into())
        }
        Ok(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn users() {
        let t = crate::app::testing::app("");
        t.program("id", "[ \"$*\" = '-- jd' ]");
        assert!(super::exists(&t, "jd") && !super::exists(&t, "x y"));
        t.program("userdel", "exit $3");
        assert!(super::remove(&t, "6").is_ok() && super::remove(&t, "0").is_ok());
        assert_eq!(
            super::remove(&t, "8").unwrap_err().to_string(),
            "exit status 8"
        );
    }
}
