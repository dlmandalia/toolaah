//! #954 (CR-201 defect (a), evidence/CR-201/defects.md): `toolaah_app` write grants on
//! `party_contact` and `party_send_switch` (contracts/sql/0230_party_contact_dml_grants.sql).
//!
//! `pin` reads 0230 and needs no database, so it runs in plain `cargo test --workspace`. `db` runs
//! the real `PgContactStore` and `PgSendSwitchStore` as `toolaah_app`: each test creates its own
//! database `toolaah_cr201_*` from the URL in `TOOLAAH_TEST_PG_URL`, applies every
//! `contracts/sql/*.sql` in filename order as that (owner) role, runs the writes on `toolaah_app`
//! connections, then drops it with `DROP DATABASE … WITH (FORCE)`. A missing variable or server
//! fails every database test; see README.md.
//!
//! Every test path carries `cr201_grants`, so `-- cr201_grants` selects them all.

mod pin;

#[cfg(feature = "postgres")]
mod db;
#[cfg(feature = "postgres")]
mod harness;

/// Without the `postgres` feature the crate has no PostgreSQL client, so the target compiles only
/// this database test, which fails when run instead of passing with nothing checked.
#[cfg(not(feature = "postgres"))]
#[test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
fn cr201_grants_needs_postgres_feature() {
    panic!(
        "cr201_grants needs `--features postgres` (the sqlx client) and TOOLAAH_TEST_PG_URL \
         (see crates/toolaah-party/tests/cr201_grants/README.md)"
    );
}
