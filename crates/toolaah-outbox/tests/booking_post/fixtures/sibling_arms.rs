// Lock-order lint fixture (ii), not compiled: each arm is valid F8, but joining the two sibling arms
// (`ask`, `outbox`, then `trade`, `allocation`) would look decreasing. Must pass.

pub async fn by_if(tx: &mut Transaction<'_, Postgres>, conflict: bool) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT id FROM booking_post WHERE id = $1 FOR NO KEY UPDATE")
        .execute(&mut **tx)
        .await?;
    if conflict {
        sqlx::query("INSERT INTO ask (q_no) VALUES ($1)").execute(&mut **tx).await?;
        sqlx::query("UPDATE outbox SET state = 'DONE' WHERE id = $1")
            .execute(&mut **tx)
            .await?;
    } else {
        sqlx::query("INSERT INTO trade (booking_post_id) VALUES ($1)")
            .execute(&mut **tx)
            .await?;
        sqlx::query("UPDATE allocation SET state = 'COMMITTED' WHERE trade_id = $1")
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query("UPDATE ledger_head SET last_seq = last_seq WHERE id = 1")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub async fn by_match(tx: &mut Transaction<'_, Postgres>, ask: Option<i64>) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT id FROM booking_post WHERE id = $1 FOR NO KEY UPDATE")
        .execute(&mut **tx)
        .await?;
    match ask {
        Some(id) => {
            sqlx::query("UPDATE ask SET state = 'EXPIRED' WHERE id = $1")
                .bind(id)
                .execute(&mut **tx)
                .await?;
            sqlx::query("UPDATE outbox SET state = 'RETIRED' WHERE id = $1")
                .execute(&mut **tx)
                .await?;
        }
        None => {
            sqlx::query("INSERT INTO trade (booking_post_id) VALUES ($1)")
                .execute(&mut **tx)
                .await?;
        }
    }
    Ok(())
}
