// Lock-order lint fixture (CR-095 b), not compiled, linted under the DO target: a
// `reissue_do`-shaped fn that inserts the new `do_number` before it locks `series`. Must fail with
// `series after do_number`.

async fn reissue_do(tx: &mut Transaction<'static, Postgres>) -> Result<(), Error> {
    sqlx::query("SELECT version, current_ver FROM doc WHERE id = $1 AND kind = 'DO' FOR UPDATE")
        .execute(&mut **tx)
        .await?;
    sqlx::query("SELECT id, state FROM doc_version WHERE doc_id = $1 AND ver = $2 FOR UPDATE")
        .execute(&mut **tx)
        .await?;
    sqlx::query("UPDATE doc_version SET state = 'SUPERSEDED', version = version + 1 WHERE id = $1")
        .execute(&mut **tx)
        .await?;
    sqlx::query("INSERT INTO doc_version (doc_id, ver, state) VALUES ($1, $2, 'ISSUED')")
        .execute(&mut **tx)
        .await?;
    sqlx::query("INSERT INTO do_number (series_id, n, rev, state, doc_version_id) VALUES ($1, $2, $3, 'ISSUED', $4)")
        .execute(&mut **tx)
        .await?;
    sqlx::query("SELECT id FROM series WHERE issuer_id = $1 AND kind = 'DO' AND fy = $2 FOR UPDATE")
        .execute(&mut **tx)
        .await?;
    sqlx::query("UPDATE doc SET number = $2, version = version + 1 WHERE id = $1")
        .execute(&mut **tx)
        .await?;
    Ok(())
}
