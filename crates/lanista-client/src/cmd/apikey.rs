use anyhow::{Result, anyhow, bail};

use crate::cli::{Command, Matches};
use crate::root::{self, Ctx};
use crate::{info, utils};

pub fn register(root: &mut Command) {
    root.add(
        Command::new("apikey", "Store your Lanista API key in the system keyring")
            .long(
                "This command stores the Lanista API key in the system\n\
                 keyring. This is implemented differently on different OS's but\n\
                 is more secure than writing unencrypted to a file.",
            )
            .run(run),
    );
}

fn run(ctx: &mut Ctx, _: &Matches) -> Result<()> {
    if std::env::var("LANISTA_API_KEY").is_ok_and(|key| !key.is_empty()) {
        bail!(
            "LANISTA_API_KEY environment variable is already set. No need to store in system keyring."
        );
    }
    info!("Enter your Lanista API Key for {}: ", ctx.url);
    let key = utils::read_word();
    if !key.is_empty() {
        ctx.api_key = key;
    } else if ctx.api_key.is_empty() {
        bail!("No API key was entered");
    }
    root::store_api_key(ctx).map_err(|e| {
        anyhow!(
            "Failed to set the api key in the in system keyring.\
             \nYou can set the LANISTA_API_KEY env variable if you are on a headless system.\n\n{e}"
        )
    })?;
    info!("Lanista API key set successfully");
    Ok(())
}
