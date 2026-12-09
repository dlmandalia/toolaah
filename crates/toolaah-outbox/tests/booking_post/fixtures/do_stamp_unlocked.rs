// Lock-order lint fixture (CR-095 c), not compiled, linted under the DO target: the `UPDATE invoice`
// stamp after `series` with only a `FOR SHARE` (no `FOR UPDATE`) of `invoice` earlier on the path.
// The re-touch rule does not cover it, so it must fail with `invoice after series`.

async fn pack(tx: &mut Transaction<'static, Postgres>) -> Result<(), Error> {
    sqlx::query("INSERT INTO doc (kind, issuer_id, vault_id, number, current_ver) VALUES ('DO', $1, $2, $3, 1)")
        .execute(&mut **tx)
        .await?;
    sqlx::query("INSERT INTO doc_version (doc_id, ver, state) VALUES ($1, 1, 'ISSUED')")
        .execute(&mut **tx)
        .await?;
    sqlx::query("SELECT id, do_id FROM invoice WHERE id = $1 AND is_current FOR SHARE")
        .execute(&mut **tx)
        .await?;
    sqlx::query("SELECT id FROM series WHERE issuer_id = $1 AND kind = 'DO' AND fy = $2 FOR UPDATE")
        .execute(&mut **tx)
        .await?;
    sqlx::query("UPDATE invoice SET do_id = $2, version = version + 1 WHERE id = $1 AND do_id IS NULL")
        .execute(&mut **tx)
        .await?;
    Ok(())
}
