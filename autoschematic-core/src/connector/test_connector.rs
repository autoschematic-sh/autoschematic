use super::{
    Connector, ConnectorOutbox, FilterResponse, GetResourceResponse, OpExecResponse, PlanResponseElement,
    handle::{ConnectorHandle, ConnectorHandleStatus},
};
use async_trait::async_trait;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) struct TestConnector {
    pub name: String,
    pub fail_init: bool,
}

#[async_trait]
impl Connector for TestConnector {
    async fn new(name: &str, _: &Path, _: ConnectorOutbox) -> anyhow::Result<Arc<dyn Connector>> {
        Ok(Arc::new(Self {
            name: name.to_owned(),
            fail_init: false,
        }))
    }

    async fn init(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.fail_init, "fixture init failed");
        Ok(())
    }

    async fn version(&self) -> anyhow::Result<String> {
        Ok(self.name.clone())
    }

    async fn filter(&self, _: &Path) -> anyhow::Result<FilterResponse> {
        Ok(FilterResponse::Resource)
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

#[async_trait]
impl ConnectorHandle for TestConnector {
    async fn status(&self) -> ConnectorHandleStatus {
        ConnectorHandleStatus::Alive {
            memory: 42,
            cpu_usage: 0.0,
        }
    }

    async fn kill(&self) -> anyhow::Result<()> {
        Ok(())
    }
}
