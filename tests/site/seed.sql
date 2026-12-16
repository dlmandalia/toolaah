-- Full test stack seed (CR-124, 03-hld-test.md §2). Applied by the toolaah-db-seed step in
-- compose.test.yml after every contracts/sql/NNNN_*.sql. The FR-60 group JIDs the notes ATs read
-- from Settings (tests/e2e/notes/fixture.rs), and a new lks_jid_allowlist version listing both,
-- with the matching allowlist_version bump (G5). default_issuer (D-631, CR-165) is issuer id 1: the
-- one issuer the notes suite's tests/e2e/notes/seed.sql inserts on this fresh stack, where no other
-- issuer exists. Fixed test values; safe to re-run.
insert into setting (key, ver, value, set_by) values
    ('fr60_bullion_jid', 1, '"120363000000000101@g.us"', 'system'),
    ('fr60_delivery_jid', 1, '"120363000000000102@g.us"', 'system'),
    ('lks_jid_allowlist', 2, '["120363000000000101@g.us", "120363000000000102@g.us"]', 'system'),
    ('allowlist_version', 2, '2', 'system'),
    ('default_issuer', 1, '"1"', 'system')
on conflict (key, ver) do nothing;
