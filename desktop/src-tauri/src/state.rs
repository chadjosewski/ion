use std::sync::Arc;
use tokio::process::Child;
use tokio::sync::Mutex;

use crate::commands::server::ServerConfig;

pub struct ServerHandle {
    pub child: Child,
    pub config: ServerConfig,
    pub started_at: std::time::SystemTime,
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
