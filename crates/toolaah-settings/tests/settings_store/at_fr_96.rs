//! AT-FR-96-a: a confirmed change is stored as a new version plus one versioned event (old/new, who,
//! when); version 1 is never updated or deleted.

use toolaah_ports::{Settings, Source};

use crate::{ACTOR, NOW, Plan, assert_setting, block_on, json, row, store, v, wa_ctx};

const KEY: &str = "unit.default";

#[test]
fn settings_store_at_fr_96_a() {
    let (store, seen) = store(vec![row(KEY, 1, r#""gram""#)], Plan::ok(Some(v(1))));

    let got = block_on(store.set(&wa_ctx(), KEY, v(1), r#""tola""#.to_owned()));
    assert_setting(got, KEY, 2, r#""tola""#);

    // The seam has no update/delete; exactly one new row was inserted.
    let inserts = seen.inserts();
    assert_eq!(inserts.len(), 1);
    assert_eq!(inserts[0].key, KEY);
    assert_eq!(inserts[0].ver, v(2));
    assert_eq!(json(&inserts[0].value), json(r#""tola""#));
    assert_eq!(inserts[0].set_by, ACTOR);
    assert_eq!(inserts[0].set_at, NOW);

    let events = seen.events();
    assert_eq!(events.len(), 1);
    let e = &events[0];
    assert_eq!(e.action, "setting.set");
    assert_eq!(e.object_type, "setting");
    assert_eq!(e.object_id, KEY);
    assert_eq!(e.version, v(2));
    assert_eq!(e.at, NOW);
    assert_eq!(e.at, inserts[0].set_at);
    assert_eq!(e.actor, ACTOR);
    assert_eq!(e.source, Source::Wa);
    assert_eq!(e.msg_id.as_deref(), Some("wamid.HBgM001"));
    assert_eq!(
        json(e.before.as_deref().unwrap()),
        json(r#"{"value":"gram","version":1}"#)
    );
    assert_eq!(
        json(e.after.as_deref().unwrap()),
        json(r#"{"value":"tola","version":2}"#)
    );
    assert_eq!(e.parse, None);
    assert_eq!(e.unit_snapshot, None);
    assert_eq!(e.asset_sha256, None);

    assert_eq!(seen.commits(), 1);
    assert_eq!(
        seen.calls(),
        ["tx", "current_version", "insert", "append", "commit"]
    );
    assert_setting(store.get(KEY), KEY, 2, r#""tola""#);
}
