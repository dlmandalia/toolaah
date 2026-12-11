//! `DoApprove::approve` has the `DoService::approve` shape: a test-only adapter delegates in one line.

use async_trait::async_trait;
use toolaah_do::approve::DoApprove;
use toolaah_ports::{DoCreate, DoService, DoWarning, DocRef, Error, ErrorCode, Source, WriteCtx};
use toolaah_types::{DocId, Version};

use crate::{FakeStore, World, block_on, draft, svc};

struct Adapter(DoApprove<FakeStore>);

#[async_trait]
impl DoService for Adapter {
    async fn checks(&self, _body: &DoCreate) -> Result<Option<DoWarning>, Error> {
        Err(Error::new(ErrorCode::Internal, "checks is U1.34"))
    }

    async fn pack(&self, _ctx: &WriteCtx, _body: DoCreate) -> Result<DocRef, Error> {
        Err(Error::new(ErrorCode::Internal, "pack is U1.35"))
    }

    async fn approve(&self, ctx: &WriteCtx, id: DocId) -> Result<DocRef, Error> {
        self.0.approve(ctx, id).await
    }
}

#[test]
fn approve_implements_port_against_mock() {
    let world = World::with(&[(11, draft(1, 1))]);
    let adapter = Adapter(svc(&world));
    let port: &dyn DoService = &adapter;

    let mut ctx = WriteCtx::new(Source::Wa, "+919800000003");
    ctx.msg_id = Some("wamid.port".into());
    let got = block_on(port.approve(&ctx, DocId::new(11))).unwrap();
    assert_eq!(got, DocRef::new(DocId::new(11), Version::new(2)));
    assert_eq!(
        world.calls(),
        vec!["tx", "read", "mark", "append", "commit"]
    );
}
