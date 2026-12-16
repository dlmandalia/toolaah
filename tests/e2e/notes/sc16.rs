//! SC-16: a qty cut settles kg x (sell net - buyback net) only after the
//! buyback premium is confirmed in the group, every time (FR-126).

use super::api::{Booking, Ctx, R, Send, check, eventually, fail, no_writes, steadily};
use super::fixture::{
    DATE_30_11, GC16_AMOUNT_RUPEE, GC16_BUYBACK_NET_PAISE, GC16_BUYBACK_PREM_RUPEE, GC16_QTY_KG,
    GC16_SELL_MCX_PAISE, GC16_SELL_NET_PAISE, GC16_SELL_PREM_PAISE, GC16_SQOFF_MCX_PAISE, KG_E4,
    TODAY_27_11, X_PHONE,
};
use super::json::Value;

/// A GC-16 sale of `kg` kg to a new client. Returns the trade id.
pub fn gc16_sale(ctx: &Ctx, kg: i64) -> R<i64> {
    let client = ctx.core.create_party("client")?;
    ctx.core.book(&Booking {
        side: "sell",
        party: client,
        qty_e4: kg * KG_E4,
        mcx_paise: GC16_SELL_MCX_PAISE,
        premium_paise: GC16_SELL_PREM_PAISE,
        promised_date: DATE_30_11,
    })
}

/// X cuts `kg` kg from the UI at the GC-16 sq-off MCX; returns the ask
/// record posted in LKS Bullion.
pub fn ui_cut(ctx: &Ctx, trade: i64, kg: i64) -> R<Send> {
    let seen = ctx.stub.sends_to(&ctx.bullion)?.len();
    let q_no = ctx
        .core
        .qty_cut(trade, kg * KG_E4, GC16_SQOFF_MCX_PAISE, X_PHONE)?;
    ctx.ask_in(&ctx.bullion, seen, Some(&q_no))
}

/// Y confirms the GC-16 buyback premium on `ask`.
pub fn confirm(ctx: &Ctx, ask: &Send) -> R<()> {
    ctx.answer(&ctx.bullion, ask, &GC16_BUYBACK_PREM_RUPEE.to_string())
}

/// Waits for the trade's `n`-th settlement.
pub fn settled(ctx: &Ctx, trade: i64, n: usize) -> R<Vec<Value>> {
    eventually(&format!("settlement #{n} of trade {trade}"), || {
        let rows = ctx.core.settlements(trade)?;
        Ok((rows.len() >= n).then_some(rows))
    })
}

fn field(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_i64)
}

/// AT-FR-126-a (GC-16): "35 x (153752-152739)=35,455 receivable after
/// buyback prem confirmed; MCX leg qty=35, P&L=35,455".
#[test]
#[ignore = "needs a running compose.test.yml stack; see notes/mod.rs"]
fn at_fr_126_a() -> R<()> {
    let ctx = Ctx::start(TODAY_27_11)?;
    let trade = gc16_sale(&ctx, GC16_QTY_KG)?;
    let ask = ui_cut(&ctx, trade, GC16_QTY_KG)?;
    confirm(&ctx, &ask)?;
    let rows = settled(&ctx, trade, 1)?;
    check(rows.len() == 1, format!("want 1 settlement, got {rows:?}"))?;
    let s = &rows[0];
    check(
        field(s, "qty") == Some(GC16_QTY_KG * KG_E4),
        format!("settlement qty, want 35 kg: {s:?}"),
    )?;
    check(
        field(s, "sell_net_paise") == Some(GC16_SELL_NET_PAISE)
            && field(s, "buyback_net_paise") == Some(GC16_BUYBACK_NET_PAISE),
        format!("settlement nets, want 153752 / 152739: {s:?}"),
    )?;
    check(
        field(s, "amount_rupee") == Some(GC16_AMOUNT_RUPEE) && GC16_AMOUNT_RUPEE == 35_455,
        format!("settlement amount_rupee, want 35455 receivable: {s:?}"),
    )?;
    let notes = eventually("the DN of the GC-16 settlement", || {
        let n = ctx.core.notes(trade)?;
        Ok((!n.is_empty()).then_some(n))
    })?;
    check(notes.len() == 1, format!("want one note, got {notes:?}"))?;
    let note = &notes[0];
    check(
        note.get("type").and_then(Value::as_str) == Some("DN")
            && field(note, "amount_rupee") == Some(35_455)
            && field(note, "qty") == Some(GC16_QTY_KG * KG_E4),
        format!("want a DN of 35455 on 35 kg: {note:?}"),
    )
}

/// AT-FR-126-b: "buyback prem unconfirmed or no confirm: asked in group, 0
/// writes, 0 settle, 0 note".
#[test]
#[ignore = "needs a running compose.test.yml stack; see notes/mod.rs"]
fn at_fr_126_b() -> R<()> {
    // (i) no reply at all; (ii) a reply that is not a premium confirm.
    for reply in [None, Some("ok, will check the rate later")] {
        let ctx = Ctx::start(TODAY_27_11)?;
        let trade = gc16_sale(&ctx, GC16_QTY_KG)?;
        let before = ctx.core.snapshot(trade)?;
        let ask = ui_cut(&ctx, trade, GC16_QTY_KG)?;
        if let Some(text) = reply {
            ctx.answer(&ctx.bullion, &ask, text)?;
        }
        steadily(&format!("cut with reply {reply:?}"), || {
            let asks = ctx
                .stub
                .sends_to(&ctx.bullion)?
                .into_iter()
                .filter(|s| s.message_id == ask.message_id)
                .count();
            check(
                asks == 1,
                format!("want the one ask in the group, saw {asks}"),
            )?;
            no_writes("unconfirmed cut", &before, &ctx.core.snapshot(trade)?)
        })?;
        let snap = ctx.core.snapshot(trade)?;
        check(
            snap.settlements == 0 && snap.notes == 0,
            format!("unconfirmed cut settled: {snap:?}"),
        )?;
    }
    Ok(())
}

/// AT-FR-126-c: "2nd settle (same party/book): new ask; prior confirm not
/// cached or reused; no confirm->0 writes".
#[test]
#[ignore = "needs a running compose.test.yml stack; see notes/mod.rs"]
fn at_fr_126_c() -> R<()> {
    let ctx = Ctx::start(TODAY_27_11)?;
    let trade = gc16_sale(&ctx, 2 * GC16_QTY_KG)?;
    let first = ui_cut(&ctx, trade, GC16_QTY_KG)?;
    confirm(&ctx, &first)?;
    settled(&ctx, trade, 1)?;

    let before = ctx.core.snapshot(trade)?;
    let second = ui_cut(&ctx, trade, GC16_QTY_KG)?;
    if second.message_id == first.message_id || second.message == first.message {
        return fail(format!(
            "second cut reused the first ask: {first:?} / {second:?}"
        ));
    }
    steadily("second cut without a confirm", || {
        no_writes(
            "second cut, no confirm",
            &before,
            &ctx.core.snapshot(trade)?,
        )
    })?;
    let rows = ctx.core.settlements(trade)?;
    check(
        rows.len() == 1,
        format!("prior confirm reused: {} settlements", rows.len()),
    )
}

/// AT-FR-126-d: "partial cut (book 60, cut 35): settle qty=35, P&L on 35
/// only; remainder 25 stays open".
#[test]
#[ignore = "needs a running compose.test.yml stack; see notes/mod.rs"]
fn at_fr_126_d() -> R<()> {
    let ctx = Ctx::start(TODAY_27_11)?;
    let trade = gc16_sale(&ctx, 60)?;
    let ask = ui_cut(&ctx, trade, GC16_QTY_KG)?;
    confirm(&ctx, &ask)?;
    let rows = settled(&ctx, trade, 1)?;
    check(rows.len() == 1, format!("want 1 settlement, got {rows:?}"))?;
    let s = &rows[0];
    check(
        field(s, "qty") == Some(GC16_QTY_KG * KG_E4) && field(s, "amount_rupee") == Some(35_455),
        format!("want qty 35 kg and 35455 (35 kg only): {s:?}"),
    )?;
    let open = eventually("trade qty down to 25 kg", || {
        let t = ctx.core.trade(trade)?;
        Ok((t.qty_e4 != 60 * KG_E4).then_some(t.qty_e4))
    })?;
    check(
        open == 25 * KG_E4,
        format!("remainder {open} e-4 kg, want 25 kg open"),
    )?;
    // CR-167 (CR-165 defects row 5): end only once this settle's LKS
    // Delivery post is in the stub, so it cannot land in the next AT's
    // window after that AT's reset.
    let reference = ctx.core.trade(trade)?.reference;
    eventually(
        &format!("the LKS Delivery post for trade {reference:?}"),
        || {
            let posts = ctx.stub.sends_to(&ctx.delivery)?;
            Ok(posts
                .into_iter()
                .find(|p| !reference.is_empty() && p.message.contains(&reference)))
        },
    )
    .map(|_| ())
}
