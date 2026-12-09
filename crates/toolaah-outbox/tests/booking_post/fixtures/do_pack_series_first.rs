// Lock-order lint fixture (CR-095 a), not compiled, linted under the DO target: a `pack`-shaped fn
// that locks `series` before the `invoice FOR UPDATE`. Must fail with `invoice after series`.

const DOC_INSERT_SQL: &str = "INSERT INTO doc (kind, issuer_id, vault_id, number, current_ver) VALUES ('DO', $1, $2, $3, 1) RETURNING id";
const DOC_VERSION_INSERT_SQL: &str = "INSERT INTO doc_version (doc_id, ver, asset_sha256, state, template_ver, snapshot) VALUES ($1, 1, sha256(convert_to($2, 'UTF8')), 'ISSUED', 0, $2::jsonb) RETURNING id";
const SERIES_LOCK_SQL: &str =
    "SELECT id FROM series WHERE issuer_id = $1 AND kind = 'DO' AND fy = $2 FOR UPDATE";
const INVOICE_LOCK_SQL: &str =
    "SELECT id, invoice_no, do_id FROM invoice WHERE id = $1 AND is_current FOR UPDATE";
const DO_NUMBER_INSERT_SQL: &str = "INSERT INTO do_number (series_id, n, rev, state, doc_version_id) VALUES ($1, $2, $3, 'ISSUED', $4)";
const INVOICE_STAMP_SQL: &str = "UPDATE invoice SET do_id = $2, version = version + 1 WHERE id = $1 AND is_current AND do_id IS NULL";

async fn pack(tx: &mut Transaction<'static, Postgres>) -> Result<(), Error> {
    let doc_id: i64 = sqlx::query_scalar(DOC_INSERT_SQL).fetch_one(&mut **tx).await?;
    let ver_id: i64 = sqlx::query_scalar(DOC_VERSION_INSERT_SQL)
        .bind(doc_id)
        .fetch_one(&mut **tx)
        .await?;
    let series_id: i64 = sqlx::query_scalar(SERIES_LOCK_SQL).fetch_one(&mut **tx).await?;
    sqlx::query(INVOICE_LOCK_SQL).execute(&mut **tx).await?;
    sqlx::query(DO_NUMBER_INSERT_SQL)
        .bind(series_id)
        .bind(ver_id)
        .execute(&mut **tx)
        .await?;
    sqlx::query(INVOICE_STAMP_SQL).execute(&mut **tx).await?;
    Ok(())
}
