//! Every test path carries `raw_sql_constraints`, so the gate filter
//! `cargo test -p toolaah-outbox --features pg-tests -- raw_sql_constraints` selects all of them.
//! Data §3 rules by table: outbox (R1-R5, R18, R19, R23), booking_post (R9-R13, R15-R17), trade
//! (R6-R8, R20), setting and gowa_presend_class (R14, R21, R22), owner-only DDL and triggers (R24,
//! R25, `tgenabled`).

#[path = "booking_post.rs"]
mod booking_post;
#[path = "outbox.rs"]
mod outbox;
#[path = "owner.rs"]
mod owner;
#[path = "setting.rs"]
mod setting;
#[path = "trade.rs"]
mod trade;
