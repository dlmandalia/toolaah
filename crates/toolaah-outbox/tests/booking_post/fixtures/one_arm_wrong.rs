// Lock-order lint fixture (iii), not compiled: the `conflict` arm writes `trade` after `ask`; the other
// arm is valid. Must fail on that arm only.

pub async fn run(tx: &mut Transaction<'_, Postgres>, conflict: bool) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT id FROM booking_post WHERE id = $1 FOR NO KEY UPDATE")
        .execute(&mut **tx)
        .await?;
    if conflict {
        sqlx::query("INSERT INTO ask (q_no) VALUES ($1)").execute(&mut **tx).await?;
        sqlx::query("INSERT INTO trade (booking_post_id) VALUES ($1)")
            .execute(&mut **tx)
            .await?;
    } else {
        sqlx::query("INSERT INTO trade (booking_post_id) VALUES ($1)")
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}
