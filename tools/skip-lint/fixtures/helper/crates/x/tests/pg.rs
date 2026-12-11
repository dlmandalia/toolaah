#[path = "../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

#[test]
fn helper_skip() {
    let Ok(_url) = std::env::var("TOOLAAH_TEST_DB_URL") else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return;
    };
}
