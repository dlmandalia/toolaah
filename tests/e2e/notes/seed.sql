-- CR-151 (D-631): master rows the notes e2e suite needs on the test stack.
-- Applied by the suite itself (`api::seed` from `Ctx::start`, once per
-- process) to the primary of `compose.test.yml`, not by `tests/site/seed.sql`
-- (protected path; see evidence/CR-151/defects.md). Safe to re-run; ids
-- come from the identity columns. Settings `default_issuer` for this issuer
-- is set right after, from its own statement in `notes/default_issuer.sql`
-- (CR-167), which also decides whether core is restarted.

-- The legal entity every notes party is created under
-- (`PartyCreate.legal_entity_id`). The suite reads its id back by name.
insert into legal_entity (name, gstin)
select 'U322 LKS', '24AAAAA0000A1Z5'
where not exists (select 1 from legal_entity where name = 'U322 LKS');

-- One issuer, so the Q (qty-cut ask) series can be built from the
-- lowest-id issuer. Added only when there is no issuer at all, so it never
-- changes which issuer an existing series binds to.
insert into issuer (legal_co, gstin, fy_series)
select 'U322 LKS', '24AAAAA0000A1Z5', '2026-27'
where not exists (select 1 from issuer);
