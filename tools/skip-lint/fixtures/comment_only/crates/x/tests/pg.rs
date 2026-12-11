//! Without `TOOLAAH_TEST_DB_URL` each test prints `SKIP db` and returns.

/// `None` (after a `SKIP` line) when the variable is unset.
fn db() -> Option<String> {
    // println!("SKIP pg: old raw skip, kept here as a comment");
    /* eprintln!("SKIP db: also a comment") */
    std::env::var("TOOLAAH_TEST_DB_URL").ok()
}

#[test]
fn comment_only() {
    let _ = db();
}
