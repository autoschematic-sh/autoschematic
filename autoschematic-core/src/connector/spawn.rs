use std::{
    collections::HashMap,
    fs::create_dir_all,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use crate::{
    config::{Protocol, Spec},
    connector::{Connector, ConnectorInbox, handle::ConnectorHandle},
    grpc_bridge,
    keystore::KeyStore,
    tarpc_bridge,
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

async fn launch_client(spec: &Spec, socket: &Path) -> anyhow::Result<Arc<dyn Connector>> {
    match spec.protocol() {
        Protocol::Tarpc => tarpc_bridge::launch_client(socket).await,
        // A cold Go cache can require downloading modules and compiling the connector.
        Protocol::Grpc if matches!(spec, Spec::GoLocal { .. } | Spec::GoRemote { .. }) => {
            grpc_bridge::launch_client_with_timeout(socket, Duration::from_secs(300)).await
        }
        Protocol::Grpc => grpc_bridge::launch_client(socket).await,
    }
}

#[cfg(unix)]
pub async fn wait_for_socket(socket: &Path, timeout: Duration) -> anyhow::Result<()> {
    tokio::time::timeout(timeout, async {
        while !socket.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connector::{ConnectorOutbox, FilterResponse, GetResourceResponse, OpExecResponse, PlanResponseElement};
    use async_trait::async_trait;

    struct TestConnector(String);

    #[async_trait]
    impl Connector for TestConnector {
        async fn new(name: &str, _: &Path, _: ConnectorOutbox) -> anyhow::Result<Arc<dyn Connector>> {
            Ok(Arc::new(Self(name.to_owned())))
        }

        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }

        async fn version(&self) -> anyhow::Result<String> {
            Ok(self.0.clone())
        }

        async fn filter(&self, _: &Path) -> anyhow::Result<FilterResponse> {
            unimplemented!()
        }

        async fn list(&self, _: &Path) -> anyhow::Result<Vec<PathBuf>> {
            unimplemented!()
        }

        async fn get(&self, _: &Path) -> anyhow::Result<Option<GetResourceResponse>> {
            unimplemented!()
        }

        async fn plan(&self, _: &Path, _: Option<Vec<u8>>, _: Option<Vec<u8>>) -> anyhow::Result<Vec<PlanResponseElement>> {
            unimplemented!()
        }

        async fn op_exec(&self, _: &Path, _: &str) -> anyhow::Result<OpExecResponse> {
            unimplemented!()
        }
    }

    async fn round_trip(protocol: Protocol) -> anyhow::Result<()> {
        create_dir_all(ipc_temp_dir())?;
        let endpoint = random_socket_path();
        let server_endpoint = endpoint.clone();
        let spec = Spec::Binary {
            path: PathBuf::new(),
            protocol: protocol.clone(),
        };
        let server = tokio::spawn(async move {
            let (outbox, _) = tokio::sync::broadcast::channel(1);
            let prefix = Path::new(".");
            match protocol {
                Protocol::Tarpc => tarpc_bridge::launch_server::<TestConnector>("test", prefix, &server_endpoint, outbox).await,
                Protocol::Grpc => grpc_bridge::launch_server::<TestConnector>("test", prefix, &server_endpoint, outbox).await,
            }
        });

        let result = tokio::time::timeout(Duration::from_secs(10), async {
            let client = launch_client(&spec, &endpoint).await?;
            client.init().await?;
            anyhow::ensure!(client.version().await? == "test", "unexpected connector version");
            Ok(())
        })
        .await;

        server.abort();
        let server_result = server.await;
        #[cfg(unix)]
        let _ = std::fs::remove_file(endpoint);
        if let Ok(server_result) = server_result {
            server_result?;
        }
        result?
    }

    #[tokio::test]
    async fn tarpc_round_trip_over_local_transport() -> anyhow::Result<()> {
        round_trip(Protocol::Tarpc).await
    }

    #[tokio::test]
    async fn grpc_round_trip_over_local_transport() -> anyhow::Result<()> {
        round_trip(Protocol::Grpc).await
    }
}
