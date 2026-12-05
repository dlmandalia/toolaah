//! ORDER: 94
//! Wires the M32 query escalate routes (U2.53). Red stub: types and seam only, no routes yet.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::Router;
use toolaah_ports::Error;
use toolaah_types::AskId;

use super::invoice::Actor;

/// Boxed `Send` future of an [`EscalateApi`] call.
pub type QeFut<T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send>>;

/// Result of an escalate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EscalateReply {
    Escalated { banner_id: i64, outbox_id: i64 },
    NotOpen,
}

/// One banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BannerItem {
    pub ask_id: i64,
    pub at: String,
    pub actor: String,
}

/// One page of banners.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BannerPage {
    pub items: Vec<BannerItem>,
    pub next_cursor: Option<String>,
}

/// A destination class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestClass {
    LksGroup,
    DipenAdmin,
}

/// Result of a dest-jid write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DestJidReply {
    Saved { allowlist_version: i64 },
    Pinned,
}

/// The U2.51 logic behind the routes.
pub trait EscalateApi: Send + Sync {
    fn escalate(&self, ask_id: AskId, actor: Actor) -> QeFut<EscalateReply>;
    fn banners(&self, cursor: Option<String>) -> QeFut<BannerPage>;
    fn put_dest_jid(
        &self,
        jid: String,
        class: DestClass,
        expected_version: i32,
        actor: Actor,
    ) -> QeFut<DestJidReply>;
}

/// Routes relative to `/v1`.
pub fn router(api: Arc<dyn EscalateApi>) -> Router {
    let _ = api;
    Router::new()
}
