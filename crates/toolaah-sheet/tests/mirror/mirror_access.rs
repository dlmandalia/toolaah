//! AT-FR-106-a (user edit denied) and AT-FR-66-a (bot sheet write refused).

use toolaah_sheet::mirror::{Access, Mirror, Principal};

use crate::fake::{Call, FakeSheet, Refused, block_on, core, row};

const PAYLOAD: &str = r#"{"tab":"trades","rows":[{"id":"T-1","cells":["2026-11-28","ACME","10"]},{"id":"T-2","cells":["2026-11-28","BETA","5"]}]}"#;

#[test]
fn mirror_at_fr_106_a_user_edit_denied() {
    let person = Principal::Person("clerk@example.test".to_owned());
    let sheet = FakeSheet::with_access(&[(core(), Access::Edit), (person.clone(), Access::Edit)]);
    // The person can edit before the mirror runs.
    assert_eq!(
        sheet.try_edit(&person, "trades", row("T-9", &["x"])),
        Ok(())
    );
    let mirror = Mirror::new(sheet.clone(), core());

    assert_eq!(block_on(mirror.mirror(PAYLOAD.to_owned())), Ok(()));

    assert_eq!(
        sheet.try_edit(&person, "trades", row("T-1", &["edited"])),
        Err(Refused)
    );
    assert_eq!(sheet.access_of(&person), Access::Read);
    assert_eq!(sheet.access_of(&core()), Access::Edit);
    let rows = sheet.rows("trades");
    assert!(rows.contains(&row("T-1", &["2026-11-28", "ACME", "10"])));
    assert!(rows.contains(&row("T-2", &["2026-11-28", "BETA", "5"])));
}

#[test]
fn mirror_at_fr_66_a_bot_sheet_write_refused() {
    let bot = Principal::Bot("bot-sheet-writer".to_owned());
    let person = Principal::Person("viewer@example.test".to_owned());
    let sheet = FakeSheet::with_access(&[
        (core(), Access::Edit),
        (bot.clone(), Access::Edit),
        (person.clone(), Access::Edit),
    ]);
    assert_eq!(sheet.try_edit(&bot, "trades", row("B-1", &["x"])), Ok(()));
    let mirror = Mirror::new(sheet.clone(), core());

    assert_eq!(block_on(mirror.switch_off_bots()), Ok(()));

    assert_eq!(
        sheet.try_edit(&bot, "trades", row("B-2", &["x"])),
        Err(Refused)
    );
    assert_eq!(sheet.access_of(&bot), Access::Read);
    // People and the core are untouched by the switch-off.
    assert_eq!(sheet.access_of(&person), Access::Edit);
    assert_eq!(sheet.access_of(&core()), Access::Edit);
    assert_eq!(sheet.access_changes(), 1);

    sheet.clear_calls();
    assert_eq!(block_on(mirror.switch_off_bots()), Ok(()));
    assert_eq!(sheet.access_changes(), 0);
    assert_eq!(sheet.calls(), vec![Call::ListAccess]);

    assert_eq!(block_on(mirror.mirror(PAYLOAD.to_owned())), Ok(()));
    assert_eq!(sheet.writes(), vec![2]);
    assert_eq!(sheet.access_of(&bot), Access::Read);
}
