//! SC-17: after a settle, one post in LKS Delivery that @mentions the
//! sender of the qty-cut message, not the premium confirmer (FR-128).

use super::api::{Ctx, R, Send, check, eventually, no_writes, steadily};
use super::fixture::{GC16_QTY_KG, GC16_SQOFF_MCX_PAISE, TODAY_27_11, X_PHONE, Y_PHONE};
use super::sc16::{confirm, gc16_sale, settled};

/// X cuts the trade by a free-text WA message in LKS Bullion (no fixed
/// words, B3); returns the ask record the bot posts back in the group.
fn wa_cut(ctx: &Ctx, trade: i64) -> R<Send> {
    let reference = ctx.core.trade(trade)?.reference;
    let seen = ctx.stub.sends_to(&ctx.bullion)?.len();
    let rupees = GC16_SQOFF_MCX_PAISE / 100;
    let text = format!("{reference} cut {GC16_QTY_KG} kg, squared off mcx {rupees}");
    ctx.stub.inbound(&ctx.bullion, X_PHONE, &text, None)?;
    ctx.ask_in(&ctx.bullion, seen, None)
}

/// AT-FR-128-a: "after settle: post in LKS Delivery with @mention of
/// qty-cut sender X (not the prem confirmer)".
#[test]
#[ignore = "needs a running compose.test.yml stack; see notes/mod.rs"]
fn at_fr_128_a() -> R<()> {
    check(X_PHONE != Y_PHONE, "X and Y must differ")?;
    let ctx = Ctx::start(TODAY_27_11)?;
    let trade = gc16_sale(&ctx, GC16_QTY_KG)?;
    let ask = wa_cut(&ctx, trade)?;
    confirm(&ctx, &ask)?;
    settled(&ctx, trade, 1)?;
    let posts = eventually("the LKS Delivery post", || {
        let p = ctx.stub.sends_to(&ctx.delivery)?;
        Ok((!p.is_empty()).then_some(p))
    })?;
    steadily("one LKS Delivery post", || {
        let n = ctx.stub.sends_to(&ctx.delivery)?.len();
        check(
            n == 1,
            format!("want exactly 1 LKS Delivery record, got {n}"),
        )
    })?;
    let post = &posts[0];
    check(
        post.message.contains(&format!("@{X_PHONE}")),
        format!("LKS Delivery post lacks @{X_PHONE} (cut sender X): {post:?}"),
    )?;
    check(
        !post.message.contains(&format!("@{Y_PHONE}")),
        format!("LKS Delivery post mentions @{Y_PHONE} (confirmer Y): {post:?}"),
    )
}

/// AT-FR-128-b: "no confirm / no settle: 0 post, 0 writes".
#[test]
#[ignore = "needs a running compose.test.yml stack; see notes/mod.rs"]
fn at_fr_128_b() -> R<()> {
    // (i) the cut is never confirmed; (ii) a reply that settles nothing.
    for reply in [None, Some("let me check with the party first")] {
        let ctx = Ctx::start(TODAY_27_11)?;
        let trade = gc16_sale(&ctx, GC16_QTY_KG)?;
        let before = ctx.core.snapshot(trade)?;
        let ask = wa_cut(&ctx, trade)?;
        if let Some(text) = reply {
            ctx.answer(&ctx.bullion, &ask, text)?;
        }
        steadily(&format!("cut with reply {reply:?}"), || {
            let n = ctx.stub.sends_to(&ctx.delivery)?.len();
            check(n == 0, format!("{n} LKS Delivery records without a settle"))?;
            no_writes("cut without a settle", &before, &ctx.core.snapshot(trade)?)
        })?;
    }
    Ok(())
}
