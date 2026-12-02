use std::{
    collections::HashMap,
    fs::create_dir_all,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    config::Spec,
    connector::{ConnectorInbox, handle::ConnectorHandle},
    keystore::KeyStore,
};
use anyhow::Context;
use rand::{Rng, distr::Alphanumeric};

#[cfg(target_os = "linux")]
pub mod sandbox;

pub mod unsandbox;

#[cfg(target_os = "linux")]
/// On Linux, the sandbox can be opted into by setting AUTOSCHEMATIC_SANDBOX=true
/// See autoschematic-core/src/connector/spawn/sandbox.rs for the sandboxing implementation.
pub fn is_sandbox_enabled() -> bool {
    match std::env::var("AUTOSCHEMATIC_SANDBOX") {
        Ok(s) if s == "true" => true,
        Ok(s) if s == "false" => false,
        Ok(_) => true,
        Err(_) => false,
    }
}

pub fn have_squashfs() -> Option<PathBuf> {
    match std::env::var("AUTOSCHEMATIC_SANDBOX_ROOT") {
        Ok(s) => Some(PathBuf::from(s)),
        Err(_) => None,
    }
}

pub async fn spawn_connector(
    shortname: &str,
    spec: &Spec,
    prefix: &Path,
    env: &HashMap<String, String>,
    keystore: Option<Arc<dyn KeyStore>>,
) -> Result<(Arc<dyn ConnectorHandle>, ConnectorInbox), anyhow::Error> {
    let (outbox, inbox) = tokio::sync::broadcast::channel(64);

    create_dir_all(ipc_temp_dir())?;

    #[cfg(target_os = "linux")]
    return Ok((
        if is_sandbox_enabled() {
            let new_root = std::env::var("AUTOSCHEMATIC_SANDBOX_ROOT")?;
            let repo_path = crate::util::repo_root()?.canonicalize()?;
            Arc::new(
                sandbox::launch_server_binary_sandboxed(
                    spec,
                    shortname,
                    prefix,
                    env,
                    outbox,
                    keystore,
                    new_root.into(),
                    repo_path,
                )
                .await
                .context("launch_server_binary_sandboxed()")?,
            ) as Arc<dyn ConnectorHandle>
        } else {
            Arc::new(
                unsandbox::launch_server_binary(spec, shortname, prefix, env, outbox, keystore)
                    .await
                    .context("launch_server_binary()")?,
            ) as Arc<dyn ConnectorHandle>
        },
        inbox,
    ));

    #[cfg(not(target_os = "linux"))]
    return Ok((
        Arc::new(
            unsandbox::launch_server_binary(spec, shortname, prefix, env, outbox, keystore)
                .await
                .context("launch_server_binary()")?,
        ) as Arc<dyn ConnectorHandle>,
        inbox,
    ));
}

fn ipc_temp_dir() -> PathBuf {
    #[cfg(unix)]
    return PathBuf::from("/tmp/autoschematic");

    #[cfg(windows)]
    return std::env::temp_dir().join("autoschematic");
}

#[cfg(unix)]
pub async fn wait_for_socket(socket: &Path, timeout: std::time::Duration) -> anyhow::Result<()> {
    tokio::time::timeout(timeout, async {
        while !socket.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .with_context(|| format!("Timed out waiting for socket {socket:?} after {timeout:?}"))
}

#[cfg(windows)]
pub(crate) mod pipe {
    use std::{io, path::Path, time::Duration};
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions};

    pub async fn connect(path: &Path) -> io::Result<NamedPipeClient> {
        loop {
            match ClientOptions::new().open(path) {
                Ok(client) => return Ok(client),
                Err(err) if err.kind() == io::ErrorKind::NotFound || err.raw_os_error() == Some(231) => {
                    // ERROR_PIPE_BUSY can occur while the server creates its next instance.
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Err(err) => return Err(err),
            }
        }
    }

    pub fn listen(path: &Path, first: bool) -> io::Result<NamedPipeServer> {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create(path)
    }
}

fn random_socket_path() -> PathBuf {
    let socket_id: String = rand::rng().sample_iter(&Alphanumeric).take(20).map(char::from).collect();
    #[cfg(unix)]
    let socket = ipc_temp_dir().join(format!("{socket_id}.sock"));
    #[cfg(windows)]
    let socket = PathBuf::from(format!(r"\\.\pipe\autoschematic-{socket_id}"));
    tracing::info!("Creating connector endpoint at {:?}", socket);
    socket
}

fn random_error_dump_path() -> PathBuf {
    let dump_id: String = rand::rng().sample_iter(&Alphanumeric).take(20).map(char::from).collect();
    ipc_temp_dir().join(format!("{dump_id}.dump"))
}
