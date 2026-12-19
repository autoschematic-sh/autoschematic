use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    config::{self, AutoschematicConfig},
    connector::{
        Connector, ConnectorInbox, FilterResponse,
        handle::{ConnectorHandle, ConnectorHandleStatus},
        spawn::spawn_connector,
    },
    connector_util::check_connector_host_version_match,
    error::AutoschematicError,
    keystore::KeyStore,
    util::parse_env_file,
};

use anyhow::Context;
use dashmap::DashMap;
use serde::Serialize;
use tokio::task::JoinSet;

#[derive(Debug, Clone, Serialize)]
pub enum InitStatus {
    Offline,
    Spawning,
    Initializing,
    Error(String),
    Running,
}

#[derive(Debug, Serialize)]
pub struct TopResponse {
    pub handle_status: ConnectorHandleStatus,
    pub init_status: InitStatus,
}

#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub struct ConnectorCacheKey {
    pub prefix: PathBuf,
    pub shortname: String,
}

pub type ConnectorCacheValue = (Arc<dyn ConnectorHandle>, ConnectorInbox);

#[derive(Default)]
pub struct ConnectorCache {
    cache: Arc<DashMap<ConnectorCacheKey, ConnectorCacheValue>>,
    init_status: Arc<DashMap<ConnectorCacheKey, InitStatus>>,
    /// Used to cache the results of Connector::filter(addr), which are assumed to be
    /// static. Since filter() is the most common call, this can speed up workflows by
    /// avoiding calling out to the connectors so many times.
    filter_cache: Arc<DashMap<ConnectorCacheKey, HashMap<PathBuf, FilterResponse>>>,
    // TODO add doc_cache
    // binary_cache: BinaryCache,
}

/// A ConnectorCache represents a handle to multiple Connector instances. The server, CLI, and LSP
/// implementations all use a ConnectorCache to initialize connectors on-demand.
impl ConnectorCache {
    pub async fn top(&self) -> HashMap<ConnectorCacheKey, TopResponse> {
        let mut res = HashMap::new();

        // Note: This looks redundant, but avoids a lifetime issue with DashMap: Map not being general enough...
        let keys: Vec<ConnectorCacheKey> = self.cache.iter().map(|kv| kv.key().clone()).collect();

        for key in keys {
            if let Some(connector) = self.cache.get(&key).map(|kv| kv.0.clone()) {
                let init_status = match self.init_status.get(&key) {
                    Some(init_status) => init_status.value().clone(),
                    None => InitStatus::Initializing,
                };

                res.insert(
                    key,
                    TopResponse {
                        handle_status: connector.status().await,
                        init_status,
                    },
                );
            }
        }

        res
    }

    pub async fn get_connector(&self, name: &str, prefix: &Path) -> Option<(Arc<dyn Connector>, ConnectorInbox)> {
        let key = ConnectorCacheKey {
            shortname: name.into(),
            prefix: prefix.into(),
        };

        if let Some(entry) = self.cache.get(&key) {
            let (connector, inbox) = &*entry;
            Some((connector.clone(), inbox.resubscribe()))
        } else {
            None
        }
    }

    pub async fn get_or_spawn_connector(
        &self,
        config: &AutoschematicConfig,
        prefix: &str,
        connector_def: &config::Connector,
        keystore: Option<Arc<dyn KeyStore>>,
        do_init: bool,
    ) -> Result<(Arc<dyn Connector>, ConnectorInbox), AutoschematicError> {
        let key = ConnectorCacheKey {
            shortname: connector_def.shortname.clone(),
            prefix: prefix.into(),
        };

        let Some(prefix_def) = config.prefixes.get(prefix) else {
            return Err(anyhow::anyhow!(format!("No such prefix {}", prefix)).into());
        };

        let spec = &connector_def.spec;

        let mut env = HashMap::new();

        if let Some(ref env_file) = prefix_def.env_file {
            for (k, v) in parse_env_file(&std::fs::read_to_string(env_file).context(format!("Reading env file {}", env_file))?)
            {
                env.insert(k, v);
            }
        }

        for (k, v) in &prefix_def.env {
            env.insert(k.into(), v.into());
        }

        if let Some(ref env_file) = connector_def.env_file {
            for (k, v) in parse_env_file(&std::fs::read_to_string(env_file).context(format!("Reading env file {}", env_file))?)
            {
                env.insert(k, v);
            }
        }

        for (k, v) in &connector_def.env {
            env.insert(k.into(), v.into());
        }

        if let Some((connector, inbox)) = self.cache.get(&key).map(|entry| {
            let (connector, inbox) = &*entry;
            (connector.clone(), inbox.resubscribe())
        }) {
            let need_init = match self.init_status.entry(key.clone()) {
                dashmap::Entry::Occupied(status_ref) => match status_ref.get() {
                    InitStatus::Offline => do_init,
                    InitStatus::Spawning => do_init,
                    InitStatus::Initializing => false,
                    InitStatus::Error(_) => do_init,
                    InitStatus::Running => false,
                },
                dashmap::Entry::Vacant(vacant_entry) => {
                    vacant_entry.insert(InitStatus::Offline);
                    do_init
                }
            };

            if need_init {
                // Keep the handle available for offline operations even if initialization fails.
                let _ = self.initialize(&key, connector.as_ref()).await;
            }

            Ok((connector, inbox))
        } else {
            self.init_status.insert(key.clone(), InitStatus::Spawning);
            // In order for the first process that invokes connector_init to receive the earliest messages from the inbox,
            //  we need to pass the original inbox, and not the resubscribed copy.
            // Hence the song and dance below with the Arc and resubscribe().
            let (connector, inbox) = spawn_connector(&connector_def.shortname, spec, &PathBuf::from(prefix), &env, keystore)
                .await
                .context("spawn_connector()")?;

            check_connector_host_version_match(&connector_def.shortname, &connector).await?;

            if do_init {
                let _ = self.initialize(&key, connector.as_ref()).await;
            } else {
                self.init_status.insert(key.clone(), InitStatus::Offline);
            }

            let connector_arc = Arc::new(connector);

            self.cache.insert(key, (connector_arc.clone(), inbox.resubscribe()));

            Ok((connector_arc, inbox))
        }
    }

    async fn initialize(&self, key: &ConnectorCacheKey, connector: &dyn ConnectorHandle) -> anyhow::Result<()> {
        self.init_status.insert(key.clone(), InitStatus::Initializing);
        let result = connector.init().await;
        self.filter_cache.remove(key);
        let status = match &result {
            Ok(()) => InitStatus::Running,
            Err(err) => {
                tracing::error!(
                    "In prefix {}: failed to init connector {}: {err:#}",
                    key.prefix.display(),
                    key.shortname
                );
                InitStatus::Error(format!("{err:#?}"))
            }
        };
        self.init_status.insert(key.clone(), status);
        result
    }

    pub async fn init_connector(&self, name: &str, prefix: &Path) -> Option<anyhow::Result<()>> {
        let key = ConnectorCacheKey {
            shortname: name.into(),
            prefix: prefix.into(),
        };

        let connector = self.cache.get(&key)?.0.clone();
        Some(self.initialize(&key, connector.as_ref()).await)
    }

    /// Since Connector::filter() must be a static function by contract,
    /// we cache its results to avoid expensive RPC calls.
    /// Note that this does not initialize connectors if they aren't yet present.
    /// Also, note that calling init() on a connector will invalidate the cached filter data.
    pub async fn filter_cached(&self, name: &str, prefix: &Path, addr: &Path) -> anyhow::Result<FilterResponse> {
        let key = ConnectorCacheKey {
            shortname: name.into(),
            prefix: prefix.into(),
        };

        // Get the cached value of Connector::filter(addr) for connector `name` at prefix `prefix`, or fetch it and cache it.
        if let Some(value) = self.filter_cache.get(&key).and_then(|cache| cache.get(addr).copied()) {
            Ok(value)
        } else if let Some(connector) = self.cache.get(&key).map(|entry| entry.0.clone()) {
            let res = connector.filter(addr).await?;
            self.filter_cache.entry(key.clone()).or_default().insert(addr.into(), res);
            Ok(res)
        } else {
            Ok(FilterResponse::none())
        }
    }

    pub async fn filter_all_cached(
        &self,
        autoschematic_config: &AutoschematicConfig,
        addr: &Path,
    ) -> anyhow::Result<FilterResponse> {
        for (prefix_name, prefix_def) in &autoschematic_config.prefixes {
            for connector_def in &prefix_def.connectors {
                match self
                    .filter_cached(&connector_def.shortname, &PathBuf::from(prefix_name), addr)
                    .await?
                {
                    FilterResponse::None => continue,
                    resp => return Ok(resp),
                }
            }
        }
        Ok(FilterResponse::None)
    }

    pub async fn clear_filter_cache(&self, name: &str, prefix: &Path) {
        let key = ConnectorCacheKey {
            shortname: name.into(),
            prefix: prefix.into(),
        };

        self.filter_cache.remove(&key);
    }

    /// Drop all entries in the connector and filter caches.
    /// This should in theory kill all connectors that encapsulate running processes
    /// by calling their Drop impl.
    pub async fn clear(&self) {
        let keys: Vec<ConnectorCacheKey> = self.cache.iter().map(|kv| kv.key().clone()).collect();

        let mut joinset = JoinSet::new();

        for key in keys {
            if let Some(kv) = self.cache.get(&key) {
                let connector = kv.0.clone();
                joinset.spawn(async move { connector.kill().await });
            }
        }

        joinset.join_all().await;

        self.cache.clear();
        self.init_status.clear();
        self.filter_cache.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connector::test_connector::TestConnector;

    #[tokio::test]
    async fn explicit_init_updates_status_and_invalidates_cached_filters() {
        let cache = ConnectorCache::default();
        let key = ConnectorCacheKey {
            prefix: "dev".into(),
            shortname: "test".into(),
        };
        for fail_init in [true, false] {
            let connector = TestConnector {
                name: key.shortname.clone(),
                fail_init,
            };
            cache
                .cache
                .insert(key.clone(), (Arc::new(connector), tokio::sync::broadcast::channel(1).1));
            cache
                .filter_cached(&key.shortname, &key.prefix, Path::new("widget"))
                .await
                .unwrap();
            assert!(cache.filter_cache.contains_key(&key));

            let result = cache.init_connector(&key.shortname, &key.prefix).await.unwrap();
            assert_eq!(result.is_err(), fail_init);
            assert!(!cache.filter_cache.contains_key(&key));
            let top = cache.top().await;
            assert!(matches!(top[&key].handle_status, ConnectorHandleStatus::Alive { .. }));
            if fail_init {
                assert!(matches!(top[&key].init_status, InitStatus::Error(_)));
            } else {
                assert!(matches!(top[&key].init_status, InitStatus::Running));
            }
        }
        cache.clear().await;
        assert!(cache.init_status.is_empty());
        assert!(cache.top().await.is_empty());
    }
}

// TODO we'll revisit this later...
// #[async_trait]
// impl Connector for Arc<ConnectorCache> {
//     async fn new(name: &str, prefix: &Path, outbox: ConnectorOutbox) -> Result<Arc<dyn Connector>, anyhow::Error>
//     where
//         Self: Sized,
//     {
//         bail!("ConnectorCache::new() is a stub!")
//         // let connector_cache = ConnectorCache::default();
//         // Ok(Arc::new(connector_cache))
//     }

//     async fn init(&self) -> anyhow::Result<()> {
//         let mut joinset: JoinSet<anyhow::Result<()>> = JoinSet::new();

//         for (prefix, prefix_def) in &self.config.prefixes {
//             for connector_def in &prefix_def.connectors {
//                 let cache = self.clone();
//                 let prefix = prefix.clone();
//                 let connector_def = connector_def.clone();

//                 joinset.spawn(async move {
//                     cache
//                         .get_or_spawn_connector(
//                             &connector_def.shortname,
//                             &connector_def.spec,
//                             &PathBuf::from(prefix),
//                             &connector_def.env,
//                             cache.keystore.clone(),
//                             true,
//                         )
//                         .await?;
//                     Ok(())
//                 });
//             }
//         }

//         while let Some(res) = joinset.join_next().await {}

//         Ok(())
//     }

//     async fn filter(&self, addr: &Path) -> Result<FilterResponse, anyhow::Error> {
//         let keys: Vec<ConnectorCacheKey> = self.cache.iter().map(|kv| kv.key().clone()).collect();

//         let mut joinset: JoinSet<anyhow::Result<FilterResponse>> = JoinSet::new();

//         for key in keys {
//             let cache = self.clone();
//             let cache_addr = addr.to_owned();
//             joinset.spawn(async move { cache.filter_cached(&key.shortname, &key.prefix, &cache_addr).await });
//         }

//         while let Some(res) = joinset.join_next().await {
//             match res?? {
//                 FilterResponse::None => continue,
//                 other => return Ok(other),
//             }
//         }

//         Ok(FilterResponse::None)
//     }
// }
