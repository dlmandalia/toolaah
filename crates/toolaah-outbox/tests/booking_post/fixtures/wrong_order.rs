// Lock-order lint fixture (i), not compiled: `trade` before `booking_post` on the only path. Must fail.

pub async fn run(tx: &mut Transaction<'_, Postgres>) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO trade (booking_post_id) VALUES ($1)")
        .bind(1_i64)
        .execute(&mut **tx)
        .await?;
    sqlx::query("SELECT id FROM booking_post WHERE id = $1 FOR NO KEY UPDATE")
        .bind(1_i64)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
