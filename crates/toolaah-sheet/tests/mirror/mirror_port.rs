//! `Mirror::mirror` fits the `toolaah_ports::Sheet::mirror` signature. The impl here is test-only;
//! `import`, `shadow_diff` and `rollback` belong to U1.68, U1.69 and U1.70.

use async_trait::async_trait;
use toolaah_ports::{Error, ErrorCode, Sheet, WriteCtx};
use toolaah_sheet::mirror::{Access, Mirror};

use crate::fake::{FakeSheet, block_on, core, row};

/// Test-only `Sheet`: `mirror` delegates to the M27 mirror; the rest are other units'.
struct PortSheet {
    mirror: Mirror<FakeSheet>,
}

#[async_trait]
impl Sheet for PortSheet {
    async fn mirror(&self, payload: String) -> Result<(), Error> {
        self.mirror.mirror(payload).await
    }

    async fn import(&self, _ctx: &WriteCtx) -> Result<(), Error> {
        Err(Error::new(ErrorCode::Internal, "import is U1.68"))
    }

    async fn shadow_diff(&self) -> Result<u32, Error> {
        Err(Error::new(ErrorCode::Internal, "shadow_diff is U1.69"))
    }

    async fn rollback(&self, _ctx: &WriteCtx) -> Result<(), Error> {
        Err(Error::new(ErrorCode::Internal, "rollback is U1.70"))
    }
}

#[test]
fn mirror_implements_port_against_mock() {
    let sheet = FakeSheet::with_access(&[(core(), Access::Edit)]);
    let port = PortSheet {
        mirror: Mirror::new(sheet.clone(), core()),
    };
    let dyn_port: &dyn Sheet = &port;
    let payload = r#"{"tab":"stock","rows":[{"id":"S-1","cells":["bar","999.9"]}]}"#;

    assert_eq!(block_on(dyn_port.mirror(payload.to_owned())), Ok(()));
    assert_eq!(sheet.rows("stock"), vec![row("S-1", &["bar", "999.9"])]);
    assert_eq!(sheet.writes(), vec![1]);

    let other = block_on(dyn_port.shadow_diff()).map_err(|e| e.code);
    assert_eq!(other, Err(ErrorCode::Internal));
}
