//! Running the API.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use anyhow::{Context, Result};
use lanista_api::{App, server, startup};
use lanista_core::Config;
use tokio::signal::unix::{SignalKind, signal};

use crate::{INSTALL_PATH, VERSION, cert};

/// How long open connections, and after them the jobs, have to finish when the server stops.
const GRACE: Duration = Duration::from_secs(1);
const JOBS_GRACE: Duration = Duration::from_secs(5);

/// Runs the API until a signal stops it.
pub fn serve() -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    // Preparing the server may already need the runtime
    let context = runtime.enter();
    let app = App::open(Path::new(INSTALL_PATH), &VERSION)?;
    startup::prepare(&app)?;
    tracing::info!("Lanista open-source edition: all features enabled");
    app.scheduler.start();

    let config = app.config();
    let nodes = Path::new("/etc/pve/nodes");
    let certificate = cert::choose(nodes, &config.proxmox_node, Path::new(INSTALL_PATH))?;
    let pair = certificate
        .read()
        .with_context(|| format!("could not read {}", certificate.cert.display()))?;
    let tls = runtime
        .block_on(cert::load(&pair))
        .with_context(|| format!("could not use {}", certificate.cert.display()))?;
    runtime.spawn(cert::follow(
        nodes.to_owned(),
        config.proxmox_node.clone(),
        pair,
        tls.clone(),
        cert::CHECK_EVERY,
    ));
    let address = address(app.is_root, &config)?;
    tracing::debug!("Starting server on {address}");
    let handle = axum_server::Handle::new();
    runtime.spawn(stop_on_signal(handle.clone()));
    let result = runtime
        .block_on(server::serve(app.clone(), address, tls, handle))
        .context("Failed to start the server");

    drop(context);
    runtime.shutdown_timeout(GRACE); // for handlers that still work or wait
    stop_jobs(app);
    result
}

/// The service for everybody listens on all addresses. The one that runs as root only does that when the administrator
/// chose it.
fn address(is_root: bool, config: &Config) -> Result<SocketAddr> {
    let (ip, port) = match is_root {
        false => (Ipv4Addr::UNSPECIFIED, config.port),
        true if config.expose_admin_port => (Ipv4Addr::UNSPECIFIED, config.admin_port),
        true => (Ipv4Addr::LOCALHOST, config.admin_port),
    };
    Ok(SocketAddr::from((
        ip,
        u16::try_from(port).context("the port is not between 1 and 65535")?,
    )))
}

async fn stop_on_signal(handle: axum_server::Handle<SocketAddr>) {
    let (Ok(mut terminate), Ok(mut interrupt)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) else {
        return tracing::error!("cannot wait for signals"); // which then stop the program at once
    };
    tokio::select! {
        _ = terminate.recv() => {}
        _ = interrupt.recv() => {}
    }
    tracing::info!("Stopping the server");
    handle.graceful_shutdown(Some(GRACE));
}

/// Ends the jobs. One that takes long must not hold up a restart.
fn stop_jobs(app: Arc<App>) {
    let (done, wait) = mpsc::channel();
    std::thread::spawn(move || {
        app.scheduler.stop();
        let _ = done.send(());
    });
    if wait.recv_timeout(JOBS_GRACE).is_err() {
        tracing::warn!("Some jobs were still at work when the server stopped");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let mut config = Config {
            port: 9000,
            admin_port: 9001,
            ..Config::default()
        };
        assert_eq!(address(false, &config).unwrap().to_string(), "0.0.0.0:9000");
        assert_eq!(
            address(true, &config).unwrap().to_string(),
            "127.0.0.1:9001"
        );
        config.expose_admin_port = true;
        assert_eq!(address(true, &config).unwrap().to_string(), "0.0.0.0:9001");
    }
}
