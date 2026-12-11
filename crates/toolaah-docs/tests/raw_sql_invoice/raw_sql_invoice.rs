//! Data §3 rules by table: invoice (R1-R8, R24, R25, R28), invoice_adjust and the DN pointer
//! (R9-R12), owner-only operations and the migration-owned catalog (R13, R21-R23, `tgenabled`),
//! the sheet-mirror outbox row (R30), the CR-082 DO link and `invoice_bar` (0221), the CR-091
//! `toolaah_app` grants on `do_number`, `note_number` and `settlement` (0224), and the CR-104 DO
//! revision read and pair lock `do_id`.

#[path = "adjust.rs"]
mod adjust;
#[path = "cr082.rs"]
mod cr082;
#[path = "cr091.rs"]
mod cr091;
#[path = "cr104.rs"]
mod cr104;
#[path = "invoice.rs"]
mod invoice;
#[path = "owner.rs"]
mod owner;
#[path = "sheet_mirror.rs"]
mod sheet_mirror;
