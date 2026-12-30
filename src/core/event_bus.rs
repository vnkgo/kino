use crate::core::db::CatalogSyncStatus;
use crate::core::mpv_engine::MpvStateSnapshot;
use serde_json::Value;
use std::sync::{Arc, OnceLock};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

#[derive(Debug, Clone)]
pub enum CoreActionResult {
    HomeLoaded {
        server_id: String,
        bundle: Value,
        from_cache: bool,
        error: Option<String>,
    },
    ItemsLoaded {
        request_tag: String,
        server_id: String,
        payload: Value,
        from_cache: bool,
        error: Option<String>,
    },
    DetailLoaded {
        server_id: String,
        item_id: String,
        detail: Option<Value>,
        error: Option<String>,
    },
    Generic {
        tag: String,
        payload: Value,
        error: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub enum CoreEvent {
    MpvState(MpvStateSnapshot),
    MpvLoaded,
    MpvEof,
    MpvError(String),
    MpvStopped,
    CatalogSyncProgress(CatalogSyncStatus),
    TextureDecoded {
        key: String,
        width: usize,
        height: usize,
        rgba: Vec<u8>,
        byte_size: usize,
    },
    Toast {
        message: String,
        is_error: bool,
    },
    ActionResult(CoreActionResult),
}

#[derive(Clone)]
pub struct CoreEventBus {
    tx: UnboundedSender<CoreEvent>,
    egui_ctx: Arc<OnceLock<egui::Context>>,
}

impl CoreEventBus {
    pub fn new() -> (Self, UnboundedReceiver<CoreEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (
            Self {
                tx,
                egui_ctx: Arc::new(OnceLock::new()),
            },
            rx,
        )
    }

    pub fn noop() -> Self {
        let (tx, _rx) = mpsc::unbounded_channel();
        Self {
            tx,
            egui_ctx: Arc::new(OnceLock::new()),
        }
    }

    pub fn set_egui_ctx(&self, ctx: egui::Context) {
        let _ = self.egui_ctx.set(ctx);
    }

    pub fn emit(&self, ev: CoreEvent) {
        let _ = self.tx.send(ev);
        if let Some(ctx) = self.egui_ctx.get() {
            ctx.request_repaint();
        }
    }

    pub fn request_repaint(&self) {
        if let Some(ctx) = self.egui_ctx.get() {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_bus_delivers_events_without_egui_ctx() {
        let (bus, mut rx) = CoreEventBus::new();
        bus.emit(CoreEvent::MpvLoaded);
        bus.emit(CoreEvent::Toast {
            message: "ok".into(),
            is_error: false,
        });
        bus.emit(CoreEvent::MpvEof);

        assert!(matches!(rx.try_recv().unwrap(), CoreEvent::MpvLoaded));
        assert!(matches!(rx.try_recv().unwrap(), CoreEvent::Toast { is_error: false, .. }));
        assert!(matches!(rx.try_recv().unwrap(), CoreEvent::MpvEof));
    }
}
