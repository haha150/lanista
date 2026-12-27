use anyhow::{Result, anyhow, bail};

use crate::cli::{Command, Matches};
use crate::root::{self, Ctx};
use crate::{info, utils, warn};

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
             \nWithout a keyring, use `lanista config set api_key` or the LANISTA_API_KEY env variable.\n\n{e}"
        )
    })?;
    info!("Lanista API key set successfully");
    if ctx.key_in_file {
        warn!(
            "The API key in your config file wins over this one. Remove it with: lanista config unset api_key"
        );
    }
    Ok(())
}
