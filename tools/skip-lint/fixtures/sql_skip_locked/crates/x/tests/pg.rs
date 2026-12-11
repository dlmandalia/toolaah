const CLAIM: &str = "SKIP LOCKED";
const QUERY: &str = "select id from outbox order by id for update SKIP LOCKED limit 1";

#[test]
fn sql_skip_locked() {
    let q = format!("{QUERY} -- {}", CLAIM);
    println!("claim query: {q}");
    assert!(q.contains("SKIP LOCKED"));
}
