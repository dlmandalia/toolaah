//! U1.59 M25 trades routes and re-allot SSE tests (AT-FR-10-a, AT-FR-30-a, AT-NFR-2-a), and the
//! CR-121 getTrade `peti_count` / `allotted_bars` tests (`stock.rs`; FR-125).
//! Select with `-E 'test(/trades/)'`.

mod fakes;
mod stock;
mod trades;
