//! In-process event bus; the API exposes it to the UI as Server-Sent Events.

use serde::Serialize;
use tokio::sync::broadcast;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    #[serde(rename_all = "camelCase")]
    Download { download: serde_json::Value },
    #[serde(rename_all = "camelCase")]
    DownloadRemoved { id: String },
    #[serde(rename_all = "camelCase")]
    LibraryScan { running: bool, scanned: u64, matched: u64, message: Option<String> },
    #[serde(rename_all = "camelCase")]
    Notice { level: String, message: String },
}

#[derive(Clone)]
pub struct EventBus {
    tx: broadcast::Sender<Event>,
}

impl EventBus {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(512);
        Self { tx }
    }
    pub fn emit(&self, e: Event) {
        let _ = self.tx.send(e);
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}
