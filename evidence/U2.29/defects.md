# U2.29 defects (missing prerequisites)

Checked 2026-12-04 against `origin/main` `bcf3342`.

## D1: `AskKind::SettlePrem` is not in `toolaah_ports` (open, stand-in used)

`contracts/ports/src/dto.rs` `AskKind` has Alias, Merge, Gst, Unit, Ambiguous,
Do, File and Dup only. The router needs to tell a `settle_prem` answer apart
from every M20 kind (F12), and `contracts/**` is outside the owned paths.

Stand-in: `toolaah_wa_flow::qty_cut::InboundAskKind` (`SettlePrem` or
`Ask(AskKind)`) in `crates/toolaah-wa-flow/src/qty_cut/mod.rs`. Fix (owner: M00
/ M20): add `AskKind::SettlePrem` (sql/0005 `ask.kind` `settle_prem`), then
replace `InboundAskKind` with `AskKind` and match `AskKind::SettlePrem` in
`QtyCutRouter::answer`.

The M38 items are on `main` and are used directly, with no stand-in:
`SettleService::qty_cut` (open the `settle_prem` ask), `SettleService::confirm`
and `MockSettleService`.

## D2: `SettleService::qty_cut` takes no chat jid (open, not blocking)

`04-lld/05-delta-v027-notes.md` §2 lists six hand-off fields (trade id,
`trade.version`, qty, sq-off MCX, cut msg id, sender X); all six travel through
`qty_cut(ctx, trade, expected, cut)` (`ctx.actor` = X, `ctx.msg_id` = cut msg id,
`expected` = `trade.version`). The port has no chat parameter, so
`QtyCutIntent::chat_jid` is carried but not forwarded; M38 decides where the
ask is posted. If M38 needs the cut's chat, the port should gain it (owner: M38).
