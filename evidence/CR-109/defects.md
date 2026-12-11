# CR-109 defects: methods escalated

Issue #710. `toolaah_pricing::calc::PriceCalc` is the single `impl Pricing`. It routes
`FixedMcx` / `UnfixedMcxLater` to `net::price_net` (FR-78), `SpotUsd` to `spot::price` (FR-58)
and `round_inr` to `round_inr::round_inr` (FR-45). No formula was written for a case without a
written rule (issue: "Do not invent a business rule").

## Escalated

| # | Method / variant | Behaviour | Owner |
|---|---|---|---|
| 1 | `Pricing::price` on `PricingType::Outright` | Returns `Err(PricingErr::BadPricingType)`, the same as `net::price_net` and `spot::price` already return for OUTRIGHT. `gst_incl_price_paise` is not read. | Dipen via Lakshmana |

### 1. OUTRIGHT has no written pricing rule

The quoted sources:

- `03-hld-channels.md:12` gives only the WA wording, and cites FR-57:
  ```text
  |outright|Bullion|`with GST price <n>` e.g. "2 peti with GST price 180300 Parekh brothers Rajkot" (B4)|FR-57|
  ```
- `02-prd.md:40`, FR-57, is about the one-trade model, not a price rule:
  ```text
  |FR-57|BG-3|SYS SHALL model buy and sell as one trade (side=buy\|sell, one counterparty, same columns and logic) (ADR-010).|Same cols+logic both sides.|
  ```
- `decisions/ADR-010-one-trade-entity.md:35` lists OUTRIGHT buy as an open gap:
  > Gaps to fill with a sample from Dipen: sell SPOT_USD, sell with unknown party, OUTRIGHT buy, PRICE_FIX on a buy, stop-sell order.

What is missing: a written rule that turns `gst_incl_price_paise` (the GST-inclusive price per
unit) into the pre-GST `Net.net` rate and the exact `Net.value`, including:

- the GST rate source (a constant such as M08's 3% `GST_RATE_BP`, the trade's tax profile, or
  another setting);
- the rounding point (whether the pre-GST rate is rounded to paise before `value`, or `value` is
  kept exact until the single FR-45 rounding).

Until that rule is written, OUTRIGHT trades cannot be priced through the `Pricing` slot and the
caller gets `BadPricingType`.

## Not escalated

No other method or variant was escalated. `FixedMcx`, `UnfixedMcxLater` and `SpotUsd` delegate to
existing tested functions, and `round_inr` delegates to `round_inr::round_inr`.
