use crate::ipc::dispatch::{self, AppContext};
use crate::ipc::protocol::ApiResult;
use crossbeam_channel::{Receiver, Sender, unbounded};
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

#[derive(Debug)]
pub struct RpcResponseMsg {
    pub id: u64,
    pub tag: String,
    pub cmd: String,
    pub result: ApiResult<Value>,
}

struct RpcWorkItem {
    id: u64,
    tag: String,
    cmd: String,
    params: Value,
}

/// Non-blocking multi-threaded RPC client running our verified Rust backend services
/// (`crate::ipc::dispatch::dispatch`) on a 4-thread pool and waking `egui::Context`
/// on completion so the UI thread never blocks and idles at 0.0% CPU.
pub struct RpcClient {
    work_tx: Sender<RpcWorkItem>,
    resp_rx: Receiver<RpcResponseMsg>,
    next_id: AtomicU64,
    egui_ctx: Arc<RwLock<Option<egui::Context>>>,
}

impl RpcClient {
    pub fn start(app_ctx: Arc<AppContext>, num_workers: usize) -> Self {
        let (work_tx, work_rx) = unbounded::<RpcWorkItem>();
        let (resp_tx, resp_rx) = unbounded::<RpcResponseMsg>();
        let egui_ctx: Arc<RwLock<Option<egui::Context>>> = Arc::new(RwLock::new(None));

        for idx in 0..num_workers.max(2) {
            let rx = work_rx.clone();
            let tx = resp_tx.clone();
            let ctx = Arc::clone(&app_ctx);
            let repaint_ctx = Arc::clone(&egui_ctx);
            std::thread::Builder::new()
                .name(format!("rpc-worker-{idx}"))
                .spawn(move || {
                    while let Ok(item) = rx.recv() {
                        let result = dispatch::dispatch(&item.cmd, item.params, &ctx);
                        let _ = tx.send(RpcResponseMsg {
                            id: item.id,
                            tag: item.tag,
                            cmd: item.cmd,
                            result,
                        });
                        if let Some(ec) = repaint_ctx.read().unwrap().as_ref() {
                            ec.request_repaint();
                        }
                    }
                })
                .expect("failed to spawn rpc worker thread");
        }

        Self {
            work_tx,
            resp_rx,
            next_id: AtomicU64::new(1),
            egui_ctx,
        }
    }

    pub fn attach_egui_ctx(&self, ctx: egui::Context) {
        *self.egui_ctx.write().unwrap() = Some(ctx);
    }

    /// Submit a non-blocking backend IPC command. Responses arrive via `drain_responses()`
    /// routed to `LauncherApp` and the views' `on_rpc_response(...)`.
    pub fn call(
        &self,
        tag: impl Into<String>,
        cmd: impl Into<String>,
        params: Value,
    ) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let _ = self.work_tx.send(RpcWorkItem {
            id,
            tag: tag.into(),
            cmd: cmd.into(),
            params,
        });
        id
    }

    pub fn drain_responses(&self) -> Vec<RpcResponseMsg> {
        let mut out = Vec::new();
        while let Ok(msg) = self.resp_rx.try_recv() {
            out.push(msg);
        }
        out
    }
}
