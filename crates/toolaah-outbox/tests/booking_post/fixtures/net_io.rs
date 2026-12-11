// No-net-IO lint fixture, not compiled: a txn file that makes an HTTP call. Must fail.

pub async fn run(tx: &mut Transaction<'_, Postgres>) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT id FROM booking_post WHERE id = $1 FOR NO KEY UPDATE")
        .execute(&mut **tx)
        .await?;
    let _ = reqwest::Client::new().get("http://127.0.0.1:1/").send().await;
    Ok(())
}
