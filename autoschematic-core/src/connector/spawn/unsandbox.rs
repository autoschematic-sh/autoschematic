use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread::JoinHandle,
};

use crate::{
    bundle::UnbundleResponseElement,
    config::Spec,
    connector::{
        Connector, ConnectorOutbox, DocIdent, FilterResponse, GetDocResponse, GetResourceResponse, OpExecResponse,
        PlanResponseElement, SkeletonResponse, TaskExecResponse, VirtToPhyResponse,
        handle::{ConnectorHandle, ConnectorHandleStatus},
        spawn::{launch_client, random_error_dump_path, random_socket_path},
    },
    diag::DiagnosticResponse,
    keystore::KeyStore,
    util::{passthrough_env_from_env, passthrough_secrets_from_env},
};
use anyhow::bail;
use async_trait::async_trait;

use once_cell::sync::Lazy;
use process_wrap::tokio::*;
use sysinfo::ProcessRefreshKind;

/// This module handles unsandboxed execution of connector instances.
pub struct UnsandboxConnectorHandle {
    client: Arc<dyn Connector>,
    #[cfg(unix)]
    socket: PathBuf,
    error_dump: PathBuf,
    read_thread: Option<JoinHandle<()>>,
    child: Arc<Mutex<Box<dyn process_wrap::tokio::ChildWrapper>>>,
}

#[async_trait]
impl Connector for UnsandboxConnectorHandle {
    async fn new(_name: &str, _prefix: &Path, _outbox: ConnectorOutbox) -> Result<Arc<dyn Connector>, anyhow::Error> {
        bail!("Connector::new() for UnsandboxConnectorHandle is a stub!")
    }
    async fn init(&self) -> Result<(), anyhow::Error> {
        Connector::init(&self.client).await
    }

    async fn version(&self) -> Result<String, anyhow::Error> {
        Connector::version(&self.client).await
    }

    async fn filter(&self, addr: &Path) -> Result<FilterResponse, anyhow::Error> {
        Connector::filter(&self.client, addr).await
    }

    async fn list(&self, subpath: &Path) -> anyhow::Result<Vec<PathBuf>> {
        Connector::list(&self.client, subpath).await
    }

    async fn subpaths(&self) -> anyhow::Result<Vec<PathBuf>> {
        Connector::subpaths(&self.client).await
    }

    async fn get(&self, addr: &Path) -> Result<Option<GetResourceResponse>, anyhow::Error> {
        Connector::get(&self.client, addr).await
    }

    async fn plan(
        &self,
        addr: &Path,
        current: Option<Vec<u8>>,
        desired: Option<Vec<u8>>,
    ) -> Result<Vec<PlanResponseElement>, anyhow::Error> {
        Connector::plan(&self.client, addr, current, desired).await
    }

    async fn op_exec(&self, addr: &Path, op: &str) -> Result<OpExecResponse, anyhow::Error> {
        Connector::op_exec(&self.client, addr, op).await
    }

    async fn addr_virt_to_phy(&self, addr: &Path) -> Result<VirtToPhyResponse, anyhow::Error> {
        Connector::addr_virt_to_phy(&self.client, addr).await
    }

    async fn addr_phy_to_virt(&self, addr: &Path) -> Result<Option<PathBuf>, anyhow::Error> {
        Connector::addr_phy_to_virt(&self.client, addr).await
    }

    async fn get_skeletons(&self) -> Result<Vec<SkeletonResponse>, anyhow::Error> {
        Connector::get_skeletons(&self.client).await
    }

    async fn get_docstring(&self, addr: &Path, ident: DocIdent) -> Result<Option<GetDocResponse>, anyhow::Error> {
        Connector::get_docstring(&self.client, addr, ident).await
    }

    async fn eq(&self, addr: &Path, a: &[u8], b: &[u8]) -> Result<bool, anyhow::Error> {
        Connector::eq(&self.client, addr, a, b).await
    }

    async fn diag(&self, addr: &Path, a: &[u8]) -> Result<Option<DiagnosticResponse>, anyhow::Error> {
        Connector::diag(&self.client, addr, a).await
    }

    async fn task_exec(
        &self,
        addr: &Path,
        body: Vec<u8>,
        arg: Option<Vec<u8>>,
        state: Option<Vec<u8>>,
    ) -> anyhow::Result<TaskExecResponse> {
        Connector::task_exec(&self.client, addr, body, arg, state).await
    }

    async fn unbundle(&self, addr: &Path, resource: &[u8]) -> Result<Vec<UnbundleResponseElement>, anyhow::Error> {
        Connector::unbundle(&self.client, addr, resource).await
    }
}

pub async fn launch_server_binary(
    spec: &Spec,
    shortname: &str,
    prefix: &Path,
    env: &HashMap<String, String>,
    _outbox: ConnectorOutbox,
    keystore: Option<Arc<dyn KeyStore>>,
) -> anyhow::Result<UnsandboxConnectorHandle> {
    let mut env = env.clone();

    let socket = random_socket_path();
    let error_dump = random_error_dump_path();

    if let Some(ref keystore) = keystore {
        env = keystore.unseal_env_map(&env)?;
    } else {
        env = passthrough_secrets_from_env(&env)?;
    }

    env = passthrough_env_from_env(&env)?;

    if let Some(spec_pre_command) = spec.pre_command()? {
        let mut command = CommandWrap::with_new(spec_pre_command.binary, |command| {
            command.args(spec_pre_command.args);
            command.stderr(io::stderr());
            command.stdout(io::stderr());
            command.kill_on_drop(true);
        });

        #[cfg(unix)]
        {
            command.wrap(ProcessGroup::leader());
        }
        #[cfg(windows)]
        {
            command.wrap(JobObject);
        }

        let status = command.spawn()?.wait().await?;

        if !status.success() {
            bail!(
                "launch_server_binary: pre_command failed: \n {:?} \n {:?}",
                command.command(),
                status.code()
            )
        }
    }

    let spec_command = spec.command()?;

    let mut command = CommandWrap::with_new(spec_command.binary, |command| {
        command.args(spec_command.args);
        command.args([shortname.into(), prefix.into(), socket.clone(), error_dump.clone()]);
        command.stdout(io::stderr());
        command.stderr(io::stderr());
        command.kill_on_drop(true);

        for (key, val) in env {
            command.env(key, val);
        }
    });

    #[cfg(unix)]
    {
        command.wrap(ProcessGroup::leader());
    }
    #[cfg(windows)]
    {
        command.wrap(JobObject);
    }

    let mut child = command.spawn()?;

    tracing::info!("Launching client at {:?}", socket);

    let client = tokio::select! {
        result = launch_client(spec, &socket) => result,
        status = child.wait() => status.map_err(anyhow::Error::from).and_then(|status| {
            bail!("Connector {shortname} exited before opening its endpoint ({status})")
        }),
    };
    let client = match client {
        Ok(client) => client,
        Err(err) => {
            let _ = child.start_kill();
            return Err(err);
        }
    };

    tracing::info!("Launched client.");

    Ok(UnsandboxConnectorHandle {
        client: Arc::new(client),
        #[cfg(unix)]
        socket,
        error_dump,
        read_thread: None,
        child: Arc::new(child.into()),
    })
}

impl UnsandboxConnectorHandle {
    fn start_kill(&self) -> io::Result<()> {
        let mut child = self.child.lock().unwrap();
        if child.id().is_some() {
            // Kill the whole process group or job, including children of go run.
            child.start_kill()?;
        }
        Ok(())
    }
}

impl Drop for UnsandboxConnectorHandle {
    fn drop(&mut self) {
        if let Err(err) = self.start_kill() {
            tracing::debug!("Could not stop connector on drop: {err}");
        }

        #[cfg(unix)]
        match std::fs::remove_file(&self.socket) {
            Ok(_) => {}
            Err(e) => tracing::warn!("Couldn't remove socket {:?}: {}", self.socket, e),
        }

        match std::fs::remove_file(&self.error_dump) {
            Ok(_) => {}
            Err(e) => tracing::debug!("Couldn't remove error_dump {:?}: {}", self.error_dump, e),
        }

        if self.read_thread.is_some() {}
    }
}

pub static SYSINFO: Lazy<Arc<tokio::sync::Mutex<sysinfo::System>>> =
    Lazy::new(|| Arc::new(tokio::sync::Mutex::new(sysinfo::System::new())));

fn running_pid(child: &mut dyn ChildWrapper) -> Option<u32> {
    // A zombie still has a PID and can appear in sysinfo with zero RSS. Reap the
    // leader via Tokio so its PID is cleared before a subsequent kill or drop.
    let leader = child.inner_mut();
    match leader.try_wait() {
        Ok(Some(_)) => return None,
        Ok(None) => {}
        Err(err) => tracing::debug!("Could not check connector exit status: {err}"),
    }
    leader.id()
}

#[async_trait]
impl ConnectorHandle for UnsandboxConnectorHandle {
    async fn status(&self) -> ConnectorHandleStatus {
        let Some(pid) = running_pid(self.child.lock().unwrap().as_mut()) else {
            return ConnectorHandleStatus::Dead;
        };

        let pid = sysinfo::Pid::from_u32(pid);

        let mut system = SYSINFO.lock().await;
        system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );

        if let Some(p) = system.process(pid) {
            ConnectorHandleStatus::Alive {
                memory: p.memory(),
                cpu_usage: p.cpu_usage(),
            }
        } else {
            ConnectorHandleStatus::Dead
        }
    }

    async fn kill(&self) -> anyhow::Result<()> {
        self.start_kill()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn sampling_reaps_an_exited_connector() -> anyhow::Result<()> {
        let mut command = CommandWrap::with_new(std::env::current_exe()?, |command| {
            command.arg("--list").stdout(std::process::Stdio::null());
        });
        #[cfg(unix)]
        command.wrap(ProcessGroup::leader());
        #[cfg(windows)]
        command.wrap(JobObject);
        let mut child = command.spawn()?;
        tokio::time::timeout(Duration::from_secs(5), async {
            while running_pid(child.as_mut()).is_some() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await?;
        assert!(child.id().is_none());
        assert!(running_pid(child.as_mut()).is_none());
        Ok(())
    }
}
