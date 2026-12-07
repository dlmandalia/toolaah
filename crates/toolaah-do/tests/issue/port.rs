use async_trait::async_trait;
use toolaah_ports::{DoCreate, DoService, DoWarning, DocRef, Error, ErrorCode, WriteCtx};
use toolaah_types::{DocId, Version};

use crate::{Issuer, block_on, body, ctx, t, world};

/// Test-only port adapter: what the integrator's `impl DoService` does for `pack`.
struct Port {
    issuer: Issuer,
}

#[async_trait]
impl DoService for Port {
    async fn checks(&self, _body: &DoCreate) -> Result<Option<DoWarning>, Error> {
        Ok(None)
    }

    async fn pack(&self, ctx: &WriteCtx, body: DoCreate) -> Result<DocRef, Error> {
        self.issuer.pack(ctx, body).await
    }

    async fn approve(&self, _ctx: &WriteCtx, _id: DocId) -> Result<DocRef, Error> {
        Err(Error::new(ErrorCode::Internal, "stub"))
    }
}

#[test]
fn issue_implements_port_against_mock() {
    let (issuer, store, _) = world();
    store.trade(1, "GST/26-27/77");
    store.trade(2, "GST/26-27/77");
    let port = Port { issuer };
    let svc: &dyn DoService = &port;

    let req = body(vec![t(2), t(1)]);
    block_on(svc.checks(&req)).unwrap();
    let r = block_on(svc.pack(&ctx(), req)).unwrap();
    assert_eq!(r.version, Version::INITIAL);
    assert_eq!(store.doc(r.id).number, "77");
    assert_eq!(
        store.calls(),
        [
            "open_pack",
            "facts",
            "replay",
            "invoice_no",
            "trade_terms",
            "trade_terms",
            "number_state",
            "insert"
        ]
    );
    assert_eq!(store.writes(), 1);
    assert_eq!(
        block_on(svc.approve(&ctx(), r.id)).unwrap_err().code,
        ErrorCode::Internal
    );
}
