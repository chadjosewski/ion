use std::sync::Arc;
use tokio::sync::{oneshot, Mutex};

use crate::commands::server::ServerConfig;

/// A server child owned by the exit-watcher task. The handle only carries
/// the channels needed to stop it and to learn when it has gone.
pub struct ServerHandle {
    pub id: u64,
    pub pid: Option<u32>,
    pub config: ServerConfig,
    pub started_at: std::time::SystemTime,
    /// Fire to make the watcher force-kill the child.
    pub kill_tx: Option<oneshot::Sender<()>>,
    /// Resolves once the watcher has reaped the child.
    pub exited_rx: oneshot::Receiver<()>,
}

pub struct AppState {
    pub server: Arc<Mutex<Option<ServerHandle>>>,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            server: Arc::new(Mutex::new(None)),
        }
    }
}
