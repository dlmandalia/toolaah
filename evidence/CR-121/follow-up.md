# CR-121 follow-up: wire `PgTradeView` into core-bin

CR-121 adds the read model and the HTTP seam for `peti_count` and `allotted_bars` on
`GET /v1/trades/{id}` (FR-125, D-604), but the live server does not send them yet.

- `crates/toolaah-api/src/routes/trades.rs`: `getTrade` calls `TradeReader::get_view` once. The
  default `get_view` wraps `get` with `stock: None`, so a reader that does not override it sends
  neither field.
- `crates/toolaah-read/src/trade_view/`: `PgTradeView::new(pool).get(id)` reads the trade's qty and
  commodity and its live (`state <> 'REVERSED'`) bars in one READ ONLY transaction and computes the
  peti count with `toolaah_stock::peti::peti_count`.

The live reader is `PgTradeReader` in `crates/toolaah-core-bin/src/wire/trades.rs` (CR-115). It does
not override `get_view`, so the live U3.22 run shows neither field until a follow-up CR:

1. gives `PgTradeReader` a `PgTradeView` built on the reads pool in `wire/trades.rs` (core-bin
   already depends on `toolaah-read` with `toolaah-read/postgres`; `state.rs` / `app.rs` only if
   the pool must be handed in differently);
2. overrides `PgTradeReader::get_view` to call `get(id)` and `PgTradeView::get(id)` and map the
   `TradeStockView` into `TradeView { trade, stock: Some(TradeStock { .. }) }`, field for field;
3. adds a `wire_trades` test that `GET /v1/trades/{id}` on a silver trade of 30.0 / 30.001 / 955 kg
   returns `peti_count` 1 / 2 / 32 and lists the bars after an allot.

That wiring is outside CR-121's owned paths (`crates/toolaah-api/**`, `crates/toolaah-read/**`,
`contracts/openapi/**`, `evidence/CR-121/**`), so this CR leaves `crates/toolaah-core-bin/`
unchanged; `cargo check -p toolaah-core-bin` passes on this branch without it.
