//! Smoke: the replication model is built from `SyncMode` (M1, topology is data).

use toolaah_model_check::check;
use toolaah_model_check::replication::{ReplicationModel, SyncMode};

#[test]
#[allow(non_snake_case)]
fn model_check_stateright_parameterised_by__smoke() {
    let mut seen = Vec::new();
    for mode in SyncMode::ALL {
        let model = ReplicationModel::new(mode).with_max_txns(1);
        let topology = model.topology();
        let out = check(model);
        assert!(out.passed(), "{out}");
        seen.push((mode, topology, out.unique_states));
    }
    let get = |m: SyncMode| seen.iter().find(|(mode, _, _)| *mode == m).unwrap();
    assert_eq!(get(SyncMode::Vps).1, (1, 1));
    assert_eq!(get(SyncMode::Any1).1, (2, 1));
    assert_eq!(get(SyncMode::Any2).1, (2, 2));
    assert_eq!(get(SyncMode::Async).1, (1, 0));
    assert_ne!(
        get(SyncMode::Any1).2,
        get(SyncMode::Any2).2,
        "any1 and any2 must explore different state spaces: {seen:?}"
    );
    assert_ne!(get(SyncMode::Vps).2, get(SyncMode::Async).2, "{seen:?}");
}
