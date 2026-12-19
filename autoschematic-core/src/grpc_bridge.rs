use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
#[cfg(unix)]
use tokio::net::UnixListener;
use tokio::sync::Mutex;
#[cfg(unix)]
use tokio_stream::wrappers::UnixListenerStream;
use tonic::{
    Request, Response, Status,
    transport::{Endpoint, Server},
};

use tracing_subscriber::EnvFilter;

use crate::{bundle::UnbundleResponseElement, connector::ConnectorOutbox};

use crate::connector;
use crate::connector::Connector;

pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/connector.rs"));
}
use proto::{
    connector_client::ConnectorClient as GrpcClient,
    connector_server::{Connector as GrpcConnector, ConnectorServer},
    *,
};

#[derive(Clone)]
pub struct GrpcConnectorServer {
    inner: Arc<Mutex<Arc<dyn Connector>>>,
}

#[async_trait]
impl GrpcConnector for GrpcConnectorServer {
    async fn init(&self, _req: Request<Empty>) -> Result<Response<Empty>, Status> {
        Connector::init(&*self.inner.lock().await)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(Empty {}))
    }

    async fn version(&self, _req: Request<Empty>) -> Result<Response<VersionResponse>, Status> {
        let version = Connector::version(&*self.inner.lock().await)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(VersionResponse { version }))
    }

    async fn filter(&self, req: Request<FilterRequest>) -> Result<Response<proto::FilterResponse>, Status> {
        let addr = PathBuf::from(req.into_inner().addr);
        let out = Connector::filter(&*self.inner.lock().await, &addr)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;

        Ok(Response::new(proto::FilterResponse { bitmask: out.into() }))
    }

    async fn list(&self, req: Request<ListRequest>) -> Result<Response<ListResponse>, Status> {
        let sub = PathBuf::from(req.into_inner().subpath);
        let addrs = Connector::list(&*self.inner.lock().await, &sub)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(ListResponse {
            addrs: addrs.into_iter().map(|p| p.to_string_lossy().into()).collect(),
        }))
    }

    async fn subpaths(&self, _req: Request<Empty>) -> Result<Response<SubpathsResponse>, Status> {
        let paths = Connector::subpaths(&*self.inner.lock().await)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(SubpathsResponse {
            subpaths: paths.into_iter().map(|p| p.to_string_lossy().into()).collect(),
        }))
    }

    async fn get(&self, req: Request<GetRequest>) -> Result<Response<GetResponse>, Status> {
        let addr = PathBuf::from(req.into_inner().addr);
        if let Some(resp) = Connector::get(&*self.inner.lock().await, &addr)
            .await
            .map_err(|e| Status::internal(e.to_string()))?
        {
            Ok(Response::new(GetResponse {
                exists: true,
                resource_definition: resp.resource_definition,
                // TODO Maybe this should be bytes, if we're so intent on using a PathBuf?
                virt_addr: resp.virt_addr.unwrap_or_default().to_string_lossy().to_string(),
                outputs: resp.outputs.unwrap_or_default(),
            }))
        } else {
            Ok(Response::new(GetResponse {
                exists: false,
                resource_definition: vec![],
                virt_addr: String::new(),
                outputs: std::collections::HashMap::new(),
            }))
        }
    }

    async fn plan(&self, req: Request<PlanRequest>) -> Result<Response<PlanResponse>, Status> {
        let req = req.into_inner();
        let addr = PathBuf::from(req.addr);
        let current = if req.current.is_empty() { None } else { Some(req.current) };
        let desired = if req.desired.is_empty() { None } else { Some(req.desired) };
        let ops = Connector::plan(&*self.inner.lock().await, &addr, current, desired)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        let ops_proto = ops
            .into_iter()
            .map(|op| proto::PlanResponseElement {
                op_definition: op.op_definition,
                writes_outputs: op.writes_outputs,
                friendly_message: op.friendly_message.unwrap_or_default(),
            })
            .collect();
        Ok(Response::new(PlanResponse { ops: ops_proto }))
    }

    async fn op_exec(&self, req: Request<OpExecRequest>) -> Result<Response<OpExecResponse>, Status> {
        let r = req.into_inner();
        let addr = PathBuf::from(r.addr);
        let out = Connector::op_exec(&*self.inner.lock().await, &addr, &r.op)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        let mut map = std::collections::HashMap::new();
        if let Some(outputs) = out.outputs {
            map = outputs.into_iter().filter_map(|(k, v)| v.map(|s| (k, s))).collect();
        }
        Ok(Response::new(OpExecResponse {
            outputs: map,
            friendly_message: out.friendly_message.unwrap_or_default(),
        }))
    }

    async fn addr_virt_to_phy(&self, req: Request<AddrVirtToPhyRequest>) -> Result<Response<AddrVirtToPhyResponse>, Status> {
        let addr = PathBuf::from(req.into_inner().addr);
        let out = Connector::addr_virt_to_phy(&*self.inner.lock().await, &addr)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        let mut msg = AddrVirtToPhyResponse::default();
        use addr_virt_to_phy_response::Result as R;
        match out {
            connector::VirtToPhyResponse::NotPresent => msg.result = Some(R::NotPresent(Empty {})),
            connector::VirtToPhyResponse::Deferred(reads) => {
                let reads_proto = reads
                    .into_iter()
                    .map(|r| ReadOutput {
                        addr: r.addr.to_string_lossy().into(),
                        key: r.key,
                    })
                    .collect();
                msg.result = Some(R::Deferred(Deferred { reads: reads_proto }));
            }
            connector::VirtToPhyResponse::Present(p) => {
                msg.result = Some(R::Present(proto::Path {
                    path: p.to_string_lossy().into(),
                }));
            }
            connector::VirtToPhyResponse::Null(p) => {
                msg.result = Some(R::Null(proto::Path {
                    path: p.to_string_lossy().into(),
                }));
            }
        }
        Ok(Response::new(msg))
    }

    async fn addr_phy_to_virt(&self, req: Request<AddrPhyToVirtRequest>) -> Result<Response<AddrPhyToVirtResponse>, Status> {
        let addr = PathBuf::from(req.into_inner().addr);
        let opt = Connector::addr_phy_to_virt(&*self.inner.lock().await, &addr)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        if let Some(virt) = opt {
            Ok(Response::new(AddrPhyToVirtResponse {
                has_virt: true,
                virt_addr: virt.to_string_lossy().into(),
            }))
        } else {
            Ok(Response::new(AddrPhyToVirtResponse {
                has_virt: false,
                virt_addr: String::new(),
            }))
        }
    }

    async fn get_skeletons(&self, _req: Request<Empty>) -> Result<Response<GetSkeletonsResponse>, Status> {
        let list = Connector::get_skeletons(&*self.inner.lock().await)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        let skels = list
            .into_iter()
            .map(|s| proto::Skeleton {
                addr: s.addr.to_string_lossy().into(),
                body: s.body,
            })
            .collect();
        Ok(Response::new(GetSkeletonsResponse { skeletons: skels }))
    }

    async fn get_docstring(&self, req: Request<GetDocRequest>) -> Result<Response<GetDocResponse>, Status> {
        let r = req.into_inner();
        let addr = PathBuf::from(r.addr);
        let Some(proto_ident) = r.ident.and_then(|id| id.ident) else {
            return Err(Status::invalid_argument("no ident"));
        };

        let ident = match proto_ident {
            doc_ident::Ident::Struct(s) => connector::DocIdent::Struct { name: s.name },
            doc_ident::Ident::Field(f) => connector::DocIdent::Field {
                parent: f.parent,
                name: f.name,
            },
            doc_ident::Ident::EnumVariant(f) => connector::DocIdent::EnumVariant {
                parent: f.parent,
                name: f.name,
            },
        };

        if let Some(resp) = Connector::get_docstring(&*self.inner.lock().await, &addr, ident)
            .await
            .map_err(|e| Status::internal(e.to_string()))?
        {
            Ok(Response::new(GetDocResponse {
                has_doc: true,
                r#type: resp.r#type,
                markdown: resp.markdown,
                fields: resp.fields,
            }))
        } else {
            Ok(Response::new(GetDocResponse {
                has_doc: false,
                r#type: String::new(),
                markdown: String::new(),
                fields: Vec::new(),
            }))
        }
    }

    async fn eq(&self, req: Request<EqRequest>) -> Result<Response<EqResponse>, Status> {
        let r = req.into_inner();
        let addr = PathBuf::from(r.addr);
        let equal = Connector::eq(&*self.inner.lock().await, &addr, &r.a, &r.b)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(EqResponse { equal }))
    }

    async fn diag(&self, req: Request<DiagRequest>) -> Result<Response<DiagResponse>, Status> {
        let r = req.into_inner();
        let addr = PathBuf::from(r.addr);

        if let Some(resp) = Connector::diag(&*self.inner.lock().await, &addr, &r.a)
            .await
            .map_err(|e| Status::internal(e.to_string()))?
        {
            Ok(Response::new(DiagResponse {
                diagnostics: resp
                    .diagnostics
                    .into_iter()
                    .map(|d| proto::Diagnostic {
                        severity: d.severity.into(),
                        span: Some(proto::DiagnosticSpan {
                            start: Some(proto::DiagnosticPosition {
                                line: d.span.start.line,
                                col: d.span.start.col,
                            }),
                            end: Some(DiagnosticPosition {
                                line: d.span.end.line,
                                col: d.span.end.col,
                            }),
                        }),
                        message: d.message,
                    })
                    .collect(),
            }))
        } else {
            Ok(Response::new(DiagResponse { diagnostics: Vec::new() }))
        }
    }

    async fn task_exec(&self, req: Request<TaskExecRequest>) -> Result<Response<TaskExecResponse>, Status> {
        let r = req.into_inner();
        let addr = PathBuf::from(r.addr);

        let arg = if r.arg.is_empty() { None } else { Some(r.arg) };

        let state = if r.state.is_empty() { None } else { Some(r.state) };

        let resp = Connector::task_exec(&*self.inner.lock().await, &addr, r.body, arg, state)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;

        let modified_files = resp
            .modified_files
            .unwrap_or_default()
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();

        let mut outputs = HashMap::new();

        for (k, v) in resp.outputs.unwrap_or_default() {
            match v {
                Some(v) => {
                    outputs.insert(k, v);
                }
                None => {
                    continue;
                }
            }
        }

        let mut secrets = HashMap::new();

        for (k, v) in resp.secrets.unwrap_or_default() {
            match v {
                Some(v) => {
                    secrets.insert(k.to_string_lossy().to_string(), v);
                }
                None => {
                    secrets.insert(k.to_string_lossy().to_string(), String::new());
                }
            }
        }

        Ok(Response::new(TaskExecResponse {
            next_state: resp.next_state.unwrap_or_default(),
            modified_files,
            outputs,
            secrets,
            friendly_message: resp.friendly_message.unwrap_or_default(),
            delay_until: resp.delay_until.unwrap_or_default(),
        }))
    }

    async fn unbundle(&self, req: Request<UnbundleRequest>) -> Result<Response<UnbundleResponse>, Status> {
        let r = req.into_inner();
        let addr = PathBuf::from(r.addr);
        let bundles = Connector::unbundle(&*self.inner.lock().await, &addr, &r.bundle)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        let out = bundles
            .into_iter()
            .map(|b| proto::UnbundleResponseElement {
                addr: b.addr.to_string_lossy().into(),
                contents: b.contents,
            })
            .collect();
        Ok(Response::new(UnbundleResponse { bundles: out }))
    }
}

/// Launch the gRPC server over the platform’s local connector transport.
pub async fn launch_server<C: Connector>(name: &str, prefix: &Path, socket: &Path, outbox: ConnectorOutbox) -> Result<()> {
    let conn_impl = C::new(name, prefix, outbox).await.context("Failed to initialize connector")?;
    let svc = ConnectorServer::new(GrpcConnectorServer {
        inner: Arc::new(Mutex::new(conn_impl)),
    });

    #[cfg(unix)]
    let incoming = UnixListenerStream::new(UnixListener::bind(socket).context("bind failed")?);
    #[cfg(windows)]
    let incoming = windows::incoming(socket)?;
    Server::builder()
        .add_service(svc)
        .serve_with_incoming(incoming)
        .await
        .context("gRPC server error")?;
    Ok(())
}

#[derive(Clone)]
pub struct GrpcConnectorClient {
    inner: Arc<Mutex<GrpcClient<tonic::transport::Channel>>>,
}

impl GrpcConnectorClient {
    pub async fn connect(socket: &Path) -> Result<Self> {
        Self::connect_with_timeout(socket, Duration::from_secs(5)).await
    }

    async fn connect_with_timeout(socket: &Path, timeout: Duration) -> Result<Self> {
        #[cfg(unix)]
        let channel = Endpoint::try_from(format!("unix://{}", socket.display()))?
            .connect_timeout(timeout)
            .connect()
            .await
            .context("gRPC dial failed")?;
        #[cfg(windows)]
        let channel = {
            let path = socket.to_owned();
            Endpoint::from_static("http://localhost")
                .connect_timeout(timeout)
                .connect_with_connector(tower::service_fn(move |_| {
                    let path = path.clone();
                    async move {
                        crate::connector::spawn::pipe::connect(&path)
                            .await
                            .map(hyper_util::rt::TokioIo::new)
                    }
                }))
                .await
                .with_context(|| format!("gRPC dial failed for {socket:?}"))?
        };
        Ok(Self {
            inner: Arc::new(Mutex::new(GrpcClient::new(channel))),
        })
    }
}

fn wire_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    #[cfg(windows)]
    return path.replace('\\', "/");

    #[cfg(unix)]
    path.into_owned()
}

#[async_trait]
impl Connector for GrpcConnectorClient {
    async fn new(_name: &str, _prefix: &Path, _outbox: ConnectorOutbox) -> Result<Arc<dyn Connector>> {
        bail!("GrpcConnectorClient::new() is a stub!");
    }

    async fn init(&self) -> Result<()> {
        self.inner.lock().await.init(Request::new(Empty {})).await?;
        Ok(())
    }

    async fn version(&self) -> Result<String> {
        let res = self.inner.lock().await.version(Request::new(Empty {})).await?;
        Ok(res.into_inner().version)
    }

    async fn filter(&self, addr: &Path) -> Result<connector::FilterResponse> {
        let req = FilterRequest { addr: wire_path(addr) };

        let resp = self.inner.lock().await.filter(Request::new(req)).await?.into_inner();

        Ok(connector::FilterResponse::from(resp.bitmask))
    }

    async fn list(&self, subpath: &Path) -> Result<Vec<PathBuf>> {
        let req = ListRequest {
            subpath: wire_path(subpath),
        };
        let resp = self.inner.lock().await.list(Request::new(req)).await?.into_inner();
        Ok(resp.addrs.into_iter().map(PathBuf::from).collect())
    }

    async fn subpaths(&self) -> Result<Vec<PathBuf>> {
        let resp = self.inner.lock().await.subpaths(Request::new(Empty {})).await?.into_inner();
        Ok(resp.subpaths.into_iter().map(PathBuf::from).collect())
    }

    async fn get(&self, addr: &Path) -> Result<Option<connector::GetResourceResponse>> {
        let req = GetRequest { addr: wire_path(addr) };
        let resp = self.inner.lock().await.get(Request::new(req)).await?.into_inner();
        if !resp.exists {
            return Ok(None);
        }
        let virt_addr = if resp.virt_addr.is_empty() {
            None
        } else {
            Some(resp.virt_addr.into())
        };
        let outputs = if resp.outputs.is_empty() { None } else { Some(resp.outputs) };
        Ok(Some(connector::GetResourceResponse {
            resource_definition: resp.resource_definition,
            virt_addr,
            outputs,
        }))
    }

    async fn plan(
        &self,
        addr: &Path,
        current: Option<Vec<u8>>,
        desired: Option<Vec<u8>>,
    ) -> Result<Vec<connector::PlanResponseElement>> {
        let req = PlanRequest {
            addr: wire_path(addr),
            current: current.unwrap_or_default(),
            desired: desired.unwrap_or_default(),
        };
        let resp = self.inner.lock().await.plan(Request::new(req)).await?.into_inner();
        Ok(resp
            .ops
            .into_iter()
            .map(|o| connector::PlanResponseElement {
                op_definition: o.op_definition,
                writes_outputs: o.writes_outputs,
                friendly_message: if o.friendly_message.is_empty() {
                    None
                } else {
                    Some(o.friendly_message)
                },
            })
            .collect())
    }

    async fn op_exec(&self, addr: &Path, op: &str) -> Result<connector::OpExecResponse> {
        let req = OpExecRequest {
            addr: wire_path(addr),
            op: op.into(),
        };
        let resp = self.inner.lock().await.op_exec(Request::new(req)).await?.into_inner();
        let outputs = if resp.outputs.is_empty() {
            None
        } else {
            Some(resp.outputs.into_iter().map(|(k, v)| (k, Some(v))).collect())
        };
        let friendly = if resp.friendly_message.is_empty() {
            None
        } else {
            Some(resp.friendly_message)
        };
        Ok(connector::OpExecResponse {
            outputs,
            friendly_message: friendly,
        })
    }

    async fn addr_virt_to_phy(&self, addr: &Path) -> Result<connector::VirtToPhyResponse> {
        let req = AddrVirtToPhyRequest { addr: wire_path(addr) };
        let msg = self
            .inner
            .lock()
            .await
            .addr_virt_to_phy(Request::new(req))
            .await?
            .into_inner();
        use proto::addr_virt_to_phy_response::Result as R;
        match msg.result.ok_or_else(|| anyhow::anyhow!("no result"))? {
            R::NotPresent(_) => Ok(connector::VirtToPhyResponse::NotPresent),
            R::Deferred(d) => Ok(connector::VirtToPhyResponse::Deferred(
                d.reads
                    .into_iter()
                    .map(|r| crate::template::ReadOutput {
                        addr: PathBuf::from(r.addr),
                        key: r.key,
                    })
                    .collect(),
            )),
            R::Present(p) => Ok(connector::VirtToPhyResponse::Present(PathBuf::from(p.path))),
            R::Null(p) => Ok(connector::VirtToPhyResponse::Null(PathBuf::from(p.path))),
        }
    }

    async fn addr_phy_to_virt(&self, addr: &Path) -> Result<Option<PathBuf>> {
        let req = AddrPhyToVirtRequest { addr: wire_path(addr) };
        let resp = self
            .inner
            .lock()
            .await
            .addr_phy_to_virt(Request::new(req))
            .await?
            .into_inner();
        if resp.has_virt {
            Ok(Some(PathBuf::from(resp.virt_addr)))
        } else {
            Ok(None)
        }
    }

    async fn get_skeletons(&self) -> Result<Vec<connector::SkeletonResponse>> {
        let resp = self
            .inner
            .lock()
            .await
            .get_skeletons(Request::new(Empty {}))
            .await?
            .into_inner();
        Ok(resp
            .skeletons
            .into_iter()
            .map(|s| connector::SkeletonResponse {
                addr: PathBuf::from(s.addr),
                body: s.body,
            })
            .collect())
    }

    async fn get_docstring(&self, addr: &Path, ident: connector::DocIdent) -> Result<Option<connector::GetDocResponse>> {
        let ident = match ident {
            connector::DocIdent::Struct { name } => proto::DocIdent {
                ident: Some(doc_ident::Ident::Struct(StructIdent { name })),
            },
            connector::DocIdent::Field { parent, name } => proto::DocIdent {
                ident: Some(doc_ident::Ident::Field(FieldIdent { parent, name })),
            },
            connector::DocIdent::EnumVariant { parent, name } => proto::DocIdent {
                ident: Some(doc_ident::Ident::EnumVariant(EnumVariantIdent { parent, name })),
            },
        };

        let req = GetDocRequest {
            addr: wire_path(addr),
            ident: Some(ident),
        };

        let resp = self.inner.lock().await.get_docstring(Request::new(req)).await?.into_inner();

        if resp.has_doc {
            Ok(Some(connector::GetDocResponse {
                r#type: resp.r#type,
                markdown: resp.markdown,
                fields: resp.fields,
            }))
        } else {
            Ok(None)
        }
    }

    async fn eq(&self, addr: &Path, a: &[u8], b: &[u8]) -> Result<bool> {
        let req = EqRequest {
            addr: wire_path(addr),
            a: a.to_vec(),
            b: b.to_vec(),
        };
        let resp = self.inner.lock().await.eq(Request::new(req)).await?.into_inner();
        Ok(resp.equal)
    }

    async fn diag(&self, addr: &Path, a: &[u8]) -> Result<Option<connector::DiagnosticResponse>> {
        let req = DiagRequest {
            addr: wire_path(addr),
            a: a.to_vec(),
        };

        let resp = self.inner.lock().await.diag(Request::new(req)).await?.into_inner();

        if resp.diagnostics.is_empty() {
            Ok(None)
        } else {
            Ok(Some(connector::DiagnosticResponse {
                diagnostics: resp
                    .diagnostics
                    .into_iter()
                    .map(|d| crate::diag::Diagnostic {
                        severity: u8::try_from(d.severity).unwrap_or(1u8),
                        span: crate::diag::DiagnosticSpan {
                            start: crate::diag::DiagnosticPosition {
                                line: d.span.unwrap().start.unwrap().line,
                                col: d.span.unwrap().start.unwrap().col,
                            },
                            end: crate::diag::DiagnosticPosition {
                                line: d.span.unwrap().end.unwrap().line,
                                col: d.span.unwrap().end.unwrap().col,
                            },
                        },
                        message: d.message,
                    })
                    .collect(),
            }))
        }

        // let diag_out = msg
        //     .diagnostics
        //     .unwrap_or_default()
        //     .diagnostics
        //     .into_iter()
        //     .map(|d| crate::diag::Diagnostic {
        //         severity: u8::try_from(d.severity).unwrap_or(1u8),
        //         span: crate::diag::DiagnosticSpan {
        //             start: crate::diag::DiagnosticPosition {
        //                 line: d.span.unwrap().start.unwrap().line,
        //                 col: d.span.unwrap().start.unwrap().col,
        //             },
        //             end: crate::diag::DiagnosticPosition {
        //                 line: d.span.unwrap().end.unwrap().line,
        //                 col: d.span.unwrap().end.unwrap().col,
        //             },
        //         },
        //         message: d.message,
        //     })
        //     .collect();
        // Ok(connector::DiagnosticResponse { diagnostics: diag_out })
    }

    async fn task_exec(
        &self,
        addr: &Path,
        body: Vec<u8>,
        arg: Option<Vec<u8>>,
        state: Option<Vec<u8>>,
    ) -> anyhow::Result<connector::TaskExecResponse> {
        let req = TaskExecRequest {
            addr: wire_path(addr),
            body,
            arg: arg.unwrap_or_default(),
            state: state.unwrap_or_default(),
        };

        let resp = self.inner.lock().await.task_exec(Request::new(req)).await?.into_inner();

        let mut outputs = HashMap::new();

        for (k, v) in resp.outputs {
            if v.is_empty() {
                continue;
            }
            outputs.insert(k, Some(v));
        }

        let mut secrets = HashMap::new();

        for (k, v) in resp.secrets {
            if v.is_empty() {
                continue;
            }
            secrets.insert(PathBuf::from(k), Some(v));
        }

        let next_state = if resp.next_state.is_empty() {
            None
        } else {
            Some(resp.next_state)
        };

        let modified_files = if resp.modified_files.is_empty() {
            None
        } else {
            Some(resp.modified_files.iter().map(PathBuf::from).collect())
        };

        let friendly_message = if resp.friendly_message.is_empty() {
            None
        } else {
            Some(resp.friendly_message)
        };

        let delay_until = if resp.delay_until == 0 { None } else { Some(resp.delay_until) };

        // TODO grpc task_exec isn't plugged in yet!
        Ok(connector::TaskExecResponse {
            next_state,
            modified_files,
            outputs: Some(outputs),
            secrets: Some(secrets),
            friendly_message,
            delay_until,
        })
    }

    async fn unbundle(&self, addr: &Path, bundle: &[u8]) -> Result<Vec<UnbundleResponseElement>> {
        let req = UnbundleRequest {
            addr: wire_path(addr),
            bundle: bundle.to_vec(),
        };
        let resp = self.inner.lock().await.unbundle(Request::new(req)).await?.into_inner();
        Ok(resp
            .bundles
            .into_iter()
            .map(|b| UnbundleResponseElement {
                addr: PathBuf::from(b.addr),
                contents: b.contents,
            })
            .collect())
    }
}

pub async fn launch_client(socket: &Path) -> Result<Arc<dyn Connector>, anyhow::Error> {
    launch_client_with_timeout(socket, Duration::from_secs(5)).await
}

pub(crate) async fn launch_client_with_timeout(socket: &Path, timeout: Duration) -> Result<Arc<dyn Connector>> {
    #[cfg(unix)]
    crate::connector::spawn::wait_for_socket(socket, timeout).await?;

    let connector_client = GrpcConnectorClient::connect_with_timeout(socket, timeout).await?;

    Ok(Arc::new(connector_client) as Arc<dyn Connector>)
}

pub async fn grpc_connector_main<T: Connector>() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_thread_ids(false)
        // .with_ansi(false)
        .with_writer(std::io::stderr)
        .with_env_filter(EnvFilter::from_default_env())
        .compact()
        .init();

    let args: Vec<String> = std::env::args().collect();

    let name = args[1].clone();
    let prefix = PathBuf::from(&args[2]);
    let socket = PathBuf::from(&args[3]);
    let error_dump = PathBuf::from(&args[4]);

    match std::panic::catch_unwind(async move || {
        let (outbox, _inbox) = tokio::sync::broadcast::channel(64);
        launch_server::<T>(&name, &prefix, &socket, outbox).await
    }) {
        Ok(res) => match res.await {
            Ok(_) => {
                tracing::error!("launch_server returned for some reason?");
                Ok(())
            }
            Err(e) => {
                std::fs::write(error_dump, format!("{e:?}")).expect("Failed to write error dump!");
                tracing::error!("launch_server threw an error: {:?}", e);
                Err(e)
            }
        },
        Err(e) => {
            std::fs::write(error_dump, format!("{e:?}")).expect("Failed to write error dump!");
            tracing::error!("launch_server panicked: {:?}", e);
            bail!("launch_server panicked: {:?}", e);
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::{
        io,
        path::Path,
        pin::Pin,
        task::{Context, Poll},
    };

    use futures::{Stream, stream};
    use tokio::{
        io::{AsyncRead, AsyncWrite, ReadBuf},
        net::windows::named_pipe::NamedPipeServer,
    };
    use tonic::transport::server::Connected;

    use crate::connector::spawn::pipe;

    pub(super) fn incoming(path: &Path) -> io::Result<impl Stream<Item = io::Result<PipeStream>>> {
        let listener = pipe::listen(path, true)?;
        let path = path.to_owned();
        Ok(stream::try_unfold(listener, move |listener| {
            let path = path.clone();
            async move {
                listener.connect().await?;
                let next = pipe::listen(&path, false)?;
                Ok(Some((PipeStream(listener), next)))
            }
        }))
    }

    pub(super) struct PipeStream(NamedPipeServer);

    impl Connected for PipeStream {
        type ConnectInfo = ();

        fn connect_info(&self) {}
    }

    impl AsyncRead for PipeStream {
        fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_read(cx, buf)
        }
    }

    impl AsyncWrite for PipeStream {
        fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
            Pin::new(&mut self.0).poll_write(cx, buf)
        }

        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_flush(cx)
        }

        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_shutdown(cx)
        }
    }
}
