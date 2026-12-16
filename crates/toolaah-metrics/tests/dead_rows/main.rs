//! CR-168 (D-648): `DeadRows`, the in-process count of outbox rows that became `DEAD`
//! (`outbox_dead_total`), and its one process-wide instance.

use std::sync::Arc;

use toolaah_metrics::metrics::{DEAD_ROWS, DeadRows};

#[test]
fn dead_rows_record_returns_the_new_total_and_get_reads_it() {
    let rows = DeadRows::new();
    assert_eq!(rows.get(), 0);
    assert_eq!(rows.record(), 1);
    assert_eq!(rows.record(), 2);
    assert_eq!(rows.get(), 2);
    assert_eq!(DeadRows::default().get(), 0);
}

#[test]
fn dead_rows_counts_every_record_across_threads() {
    let rows = Arc::new(DeadRows::new());
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let rows = Arc::clone(&rows);
            std::thread::spawn(move || {
                for _ in 0..250 {
                    rows.record();
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
    assert_eq!(rows.get(), 1_000);
}

#[test]
fn dead_rows_process_wide_instance_is_one_counter() {
    let before = DEAD_ROWS.get();
    let shared: Arc<DeadRows> = Arc::clone(&DEAD_ROWS);
    let total = shared.record();
    assert!(total > before, "{total} after {before}");
    assert!(DEAD_ROWS.get() >= total);
}
