//! Push shape: batches of at most 500 rows in order (04-lld/01-budgets-edge M27) and idempotent
//! re-runs so an outbox retry converges.

use toolaah_sheet::mirror::{Access, MAX_BATCH_ROWS, Mirror, Principal};

use crate::fake::{Call, FakeSheet, block_on, core, row};

fn rows_json(n: usize) -> String {
    let rows: Vec<String> = (0..n)
        .map(|i| format!(r#"{{"id":"R-{i}","cells":["c{i}"]}}"#))
        .collect();
    format!(r#"{{"tab":"trades","rows":[{}]}}"#, rows.join(","))
}

#[test]
fn mirror_batches_at_most_500_rows() {
    assert_eq!(MAX_BATCH_ROWS, 500);
    let sheet = FakeSheet::with_access(&[(core(), Access::Edit)]);
    let mirror = Mirror::new(sheet.clone(), core());

    assert_eq!(block_on(mirror.mirror(rows_json(1001))), Ok(()));
    assert_eq!(sheet.writes(), vec![500, 500, 1]);
    let rows = sheet.rows("trades");
    assert_eq!(rows.len(), 1001);
    assert_eq!(rows[0], row("R-0", &["c0"]));
    assert_eq!(rows[1000], row("R-1000", &["c1000"]));

    // Zero rows: no write call.
    sheet.clear_calls();
    assert_eq!(block_on(mirror.mirror(rows_json(0))), Ok(()));
    assert_eq!(sheet.writes(), Vec::<usize>::new());
}

#[test]
fn mirror_push_is_idempotent() {
    let person = Principal::Person("p@example.test".to_owned());
    let bot = Principal::Bot("bot".to_owned());
    // The core starts without Edit; the mirror grants it.
    let start = [
        (core(), Access::Read),
        (person.clone(), Access::Edit),
        (bot.clone(), Access::Edit),
    ];
    let once = FakeSheet::with_access(&start);
    let twice = FakeSheet::with_access(&start);
    let payload = rows_json(7);

    assert_eq!(
        block_on(Mirror::new(once.clone(), core()).mirror(payload.clone())),
        Ok(())
    );
    let mirror = Mirror::new(twice.clone(), core());
    assert_eq!(block_on(mirror.mirror(payload.clone())), Ok(()));
    twice.clear_calls();
    assert_eq!(block_on(mirror.mirror(payload)), Ok(()));

    assert_eq!(once.snapshot(), twice.snapshot());
    assert_eq!(once.access_of(&core()), Access::Edit);
    assert_eq!(once.access_of(&bot), Access::Read);
    // The re-run changes no access, only re-upserts the same rows.
    assert_eq!(
        twice.calls(),
        vec![
            Call::ListAccess,
            Call::Write {
                tab: "trades".to_owned(),
                rows: 7
            }
        ]
    );
}
