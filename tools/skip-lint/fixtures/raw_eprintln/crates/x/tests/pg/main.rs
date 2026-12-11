fn db() -> Option<String> {
    match std::env::var("TOOLAAH_TEST_DB_URL") {
        Ok(url) => Some(url),
        Err(_) => {
            eprintln!(
                "SKIP db: TOOLAAH_TEST_DB_URL unset"
            );
            None
        }
    }
}

#[test]
fn raw_eprintln_skip() {
    let Some(_url) = db() else { return };
}
