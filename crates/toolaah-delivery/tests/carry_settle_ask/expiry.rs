//! Req 14.11 and Req 7: the filling-delivery EXPIRED write is the only one for `carry_settle`
//! asks, and every other ask-expiry statement carries the exclusion (txn.md §3 M2).

use toolaah_delivery::carry_settle_ask::{
    ASK_EXPIRY_EXCLUDE_CARRY_SETTLE, EXPIRE_CARRY_SETTLE_ASK_ON_FILL_SQL,
    expire_carry_settle_ask_on_fill,
};
use toolaah_ports::Param;

use crate::{Call, Fake, T1, World, block_on};

#[test]
fn carry_settle_ask_expire_on_fill_sql_exact() {
    assert_eq!(
        EXPIRE_CARRY_SETTLE_ASK_ON_FILL_SQL,
        "UPDATE ask SET state = 'EXPIRED', version = version + 1, updated_at = now() WHERE kind = 'carry_settle' AND payload->>'trade_id' = $1 AND state = 'OPEN'"
    );
}

#[test]
fn carry_settle_ask_expiry_exclusion_const_exact() {
    assert_eq!(
        ASK_EXPIRY_EXCLUDE_CARRY_SETTLE,
        "AND kind NOT IN ('carry_settle','net_fix')"
    );
}

#[test]
fn carry_settle_ask_expire_on_fill_binds_trade_text_and_never_commits() {
    let fake = Fake::new(World::with_open_ask());
    let mut tx = fake.tx_box();
    assert_eq!(
        block_on(expire_carry_settle_ask_on_fill(&mut tx, T1)),
        Ok(1)
    );
    assert_eq!(
        fake.log(),
        vec![
            Call::Begin,
            Call::Sql(
                EXPIRE_CARRY_SETTLE_ASK_ON_FILL_SQL,
                vec![Param::Text("42".into())]
            ),
        ]
    );
    assert_eq!(fake.commits(), 0);
    block_on(tx.commit()).unwrap();
    assert_eq!(fake.world().asks[0].state, "EXPIRED");
    let mut tx = fake.tx_box();
    assert_eq!(
        block_on(expire_carry_settle_ask_on_fill(&mut tx, T1)),
        Ok(0),
        "no OPEN ask left"
    );
}
