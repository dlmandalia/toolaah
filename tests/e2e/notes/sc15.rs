//! SC-15: a future sale gets no bars, pack list or pack-list ask before
//! its delivery day (FR-124); blank silver peti is ceil(kg/30) (FR-125).

use super::api::{Booking, Ctx, R, check, fail, no_writes};
use super::fixture::{
    BAR_E4, DATE_27_11, DATE_30_11, DAY_30_11, GC16_SELL_MCX_PAISE, GC16_SELL_PREM_PAISE,
    TODAY_27_11,
};

/// A future silver sale of one peti promised 30-11, with a 30 kg bar in
/// stock that would fit it. Returns `(client, sale)`.
fn future_sale(ctx: &Ctx) -> R<(i64, i64)> {
    let supplier = ctx.core.create_party("supplier")?;
    let buy = ctx.core.book(&Booking {
        side: "buy",
        party: supplier,
        qty_e4: BAR_E4,
        mcx_paise: GC16_SELL_MCX_PAISE,
        premium_paise: GC16_SELL_PREM_PAISE,
        promised_date: DATE_27_11,
    })?;
    ctx.core.receive(buy, &[BAR_E4])?;
    let client = ctx.core.create_party("client")?;
    let sale = ctx.core.book(&Booking {
        side: "sell",
        party: client,
        qty_e4: BAR_E4,
        mcx_paise: GC16_SELL_MCX_PAISE,
        premium_paise: GC16_SELL_PREM_PAISE,
        promised_date: DATE_30_11,
    })?;
    Ok((client, sale))
}

/// Stub records that send or ask for a pack list.
fn pack_sends(ctx: &Ctx) -> R<usize> {
    Ok(ctx.stub.sends()?.iter().filter(|s| s.is_pack()).count())
}

/// AT-FR-124-a: "sale promised 30-11, today 27-11 (fake clock): 0 bars, no
/// packing list, no pack-list ask".
#[test]
#[ignore = "needs a running compose.test.yml stack; see notes/mod.rs"]
fn at_fr_124_a() -> R<()> {
    let ctx = Ctx::start(TODAY_27_11)?;
    let (_, sale) = future_sale(&ctx)?;
    // The normal post-COMMIT re-allot for the new sale has run.
    let t = ctx.core.reallot_done(sale)?;
    check(t.bar_count()? == 0, format!("future sale {sale} has bars"))?;
    let snap = ctx.core.snapshot(sale)?;
    check(
        snap.pack_events == 0,
        format!("future sale {sale} has a pack-list part or ask: {snap:?}"),
    )?;
    let packs = pack_sends(&ctx)?;
    check(
        packs == 0,
        format!("{packs} pack-list sends for a future sale"),
    )
}

/// AT-FR-124-b: "on delivery day 30-11: allot allowed".
#[test]
#[ignore = "needs a running compose.test.yml stack; see notes/mod.rs"]
fn at_fr_124_b() -> R<()> {
    let ctx = Ctx::start(TODAY_27_11)?;
    let (client, sale) = future_sale(&ctx)?;
    ctx.core.reallot_done(sale)?;
    ctx.clock.set(DAY_30_11)?;
    let resp = ctx.core.allot_run(DATE_30_11, client, 1)?;
    check(
        resp.is_success(),
        format!(
            "allot on the delivery day -> {}: {}",
            resp.status, resp.body
        ),
    )?;
    let bars = ctx.core.trade(sale)?.bar_count()?;
    check(
        bars > 0,
        format!("sale {sale} has no bars after the 30-11 allot"),
    )
}

/// AT-FR-124-c: "allot or pack-list ask before due day: 0 writes, 0 bars,
/// 0 pack".
#[test]
#[ignore = "needs a running compose.test.yml stack; see notes/mod.rs"]
fn at_fr_124_c() -> R<()> {
    let ctx = Ctx::start(TODAY_27_11)?;
    let (client, sale) = future_sale(&ctx)?;
    ctx.core.reallot_done(sale)?;
    let before = ctx.core.snapshot(sale)?;

    let allot = ctx.core.allot_run(DATE_27_11, client, 1)?;
    if allot.is_success() {
        return fail(format!(
            "explicit allot of a future sale -> {} (want a refusal): {}",
            allot.status, allot.body
        ));
    }
    let after_allot = ctx.core.snapshot(sale)?;
    no_writes("explicit allot before the due day", &before, &after_allot)?;

    let vault = ctx.core.vault()?;
    let pack = ctx.core.request_do(sale, vault)?;
    let after_pack = ctx.core.snapshot(sale)?;
    no_writes(
        &format!(
            "DO / pack-list request before the due day (-> {})",
            pack.status
        ),
        &before,
        &after_pack,
    )?;
    check(after_pack.bars == 0, "future sale has bars")?;
    let packs = pack_sends(&ctx)?;
    check(
        packs == 0,
        format!("{packs} pack-list sends before the due day"),
    )
}

/// AT-FR-125-a (GC-17): "blank silver peti: ceil(kg/30): 30.0->1;
/// 30.001->2; 955->32".
#[test]
#[ignore = "needs a running compose.test.yml stack; see notes/mod.rs"]
fn at_fr_125_a() -> R<()> {
    let ctx = Ctx::start(TODAY_27_11)?;
    // GC-17 (annex §2) as (qty in 1e-4 kg, peti): 30.0 -> 1, 30.001 -> 2,
    // 955 -> 32.
    const GC17: [(i64, i64); 3] = [(300_000, 1), (300_010, 2), (9_550_000, 32)];
    let client = ctx.core.create_party("client")?;
    for (qty_e4, want) in GC17 {
        let id = ctx.core.book(&Booking {
            side: "sell",
            party: client,
            qty_e4,
            mcx_paise: GC16_SELL_MCX_PAISE,
            premium_paise: GC16_SELL_PREM_PAISE,
            promised_date: DATE_30_11,
        })?;
        let peti = ctx.core.trade(id)?.peti_count()?;
        check(
            peti == want,
            format!("silver {qty_e4} e-4 kg, peti blank: peti {peti}, want {want}"),
        )?;
    }
    Ok(())
}
