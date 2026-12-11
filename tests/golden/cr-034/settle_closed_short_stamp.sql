UPDATE trade SET closed_short_at = clock_timestamp(), short_closed_qty = $2, version = version + 1 WHERE id = $1 AND closed_short_at IS NULL
