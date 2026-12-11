# LLD W2/W3 delta v0.48: invoice + query_escalate data, DDL, DB guards v0.3, 29-11-26
Nila. Sources: HLD v0.6 + v048b v0.3, ADR-029, ADR-017 :16, ADR-021 :13, ADR-020 :20, CR-032, PRD disk **v0.52** (HLD/ADR cite v0.51). Rulings, per Lakshmana ruling, relayed, gates.md 08:29 / 08:35 / 08:50 / 08:53. Indrajit G4 R1 M1–M10; G4 R2-1..R2-3 (this v0.3). Siblings: `09-delta-v048-{api,txn,table,budgets,layout}.md`. **CR-032**, **U2.50**, new files only. No W0/W1 edits.

## 1 DDL — `contracts/sql/0206_invoice.sql` + `0207_dest_jid_banner.sql`
```
invoice(
  id bigserial PK, issuer_id bigint NOT NULL, invoice_no text NOT NULL, fy text NOT NULL,
  status text NOT NULL CHECK (status IN ('RECEIVED','CURRENT','SUPERSEDED')),
  is_current boolean NOT NULL, CHECK (is_current = (status='CURRENT')),
  party_id bigint, booking_id bigint, do_id bigint,
  CHECK (NOT is_current OR (party_id IS NOT NULL AND (booking_id IS NOT NULL OR do_id IS NOT NULL))),  -- R3-1
  chain_root_id bigint, superseded_by_id bigint, document_date date, payload jsonb, version int NOT NULL DEFAULT 1, created_at,
  supersedes_id bigint REFERENCES invoice(id), CHECK (supersedes_id IS DISTINCT FROM id))  -- M7 self-ref
UNIQUE (issuer_id, invoice_no, fy);  -- fy from Clock (doc date else today_ist), frozen
UNIQUE INDEX uq_inv_supersedes ON invoice(supersedes_id) WHERE supersedes_id IS NOT NULL;
UNIQUE INDEX uq_inv_chain ON invoice(chain_root_id) WHERE is_current;
UNIQUE INDEX uq_inv_live_booking ON invoice(party_id, booking_id) WHERE is_current AND booking_id IS NOT NULL;
UNIQUE INDEX uq_inv_live_do ON invoice(do_id) WHERE is_current AND do_id IS NOT NULL;  -- CR-082 0221
invoice_bar(invoice_id bigint NOT NULL REFERENCES invoice(id), bar_no text NOT NULL, weight_e4 bigint NOT NULL,
  PRIMARY KEY (invoice_id, bar_no));  -- CR-082 0221; BEFORE INSERT trg_inv_bar_ins: issued invoice -> toolaah:invoice_issued,
  -- > 128 rows per invoice -> toolaah:invoice_bar_cap; app SELECT, INSERT only (no UPDATE/DELETE/TRUNCATE)
invoice_adjust(id bigserial PK, old_invoice_id bigint NOT NULL REFERENCES invoice(id),
  new_invoice_id bigint NOT NULL REFERENCES invoice(id), delta_paise bigint NOT NULL /*new−old net, api*/, actor text, at timestamptz,
  UNIQUE (old_invoice_id, new_invoice_id));           -- append-only; posted amounts never rewritten
invoice_bind_prompt(token text PK, old_invoice_id bigint NOT NULL, new_invoice_id bigint NOT NULL, at timestamptz,
  UNIQUE (old_invoice_id, new_invoice_id));           -- M6; dup prompt = NFR-17 same token
note: status CHECK adds 'ADJUSTED'; ADD adjusted_in_invoice_id bigint REFERENCES invoice(id);
dest_jid(jid text PK, class text NOT NULL CHECK (class IN ('lks_group','dipen_admin')),
  allowlist_version int NOT NULL CHECK (allowlist_version >= 1));  -- R2-2; INSERT starts at 1 (M7)
banner(ask_id bigint PK REFERENCES ask(id), at timestamptz NOT NULL, actor text NOT NULL);
outbox ADD ask_id bigint, ADD dest_class text, ADD dest_jid text;  -- dest_jid stamped in the CLAIM UPDATE (R2-1)
outbox.idem_key already exists (v0.42). For sheet-mirror: CHECK (kind <> 'invoice_sheet_mirror' OR idem_key IS NOT NULL);
UNIQUE INDEX uq_outbox_inv_sheet ON outbox(idem_key) WHERE kind='invoice_sheet_mirror';  -- G4 R2-2; key = confirm pair
outbox CHECK (kind <> 'query_escalate' OR (ask_id IS NOT NULL AND dest_class='dipen_admin'));
outbox CHECK (kind <> 'query_escalate' OR state <> 'DEAD');
UNIQUE INDEX uq_outbox_qe_live ON outbox(ask_id) WHERE kind='query_escalate' AND state IN ('NEW','CLAIMED');
outbox CHECK (kind <> 'query_escalate' OR state <> 'CLAIMED'
  OR (allowlist_version IS NOT NULL AND claim_until IS NOT NULL));  -- immediate; one UPDATE NEW→CLAIMED must include the stamps (R2-1). Enqueue leaves both NULL.
```
CR-082 (0221, ADR-024 amended 07-12 06:45): one live invoice per DO, so `uq_inv_live_do` is keyed on `do_id` alone (0221 aborts if two CURRENT rows already share a `do_id`). 0221 also lets `trg_inv_issued_immut` (0215) accept a `do_id` change from NULL to a value, or to the same value, on an issued row (the M16 pack stamp); every other content column stays frozen. `invoice_bar` holds the payload `bars` (one multi-row INSERT in the ingest txn; see `12-delta-v061-data.md`).
`gowa_presend_class` is the v0.42 L5 table (0204; migration-owned, non-editable; no second list). `NEW` on this kind is only a crash artefact of the escalate txn. Money: paise `i64`, `i128` intermediate, no floats (NFR-16).

## 2 DB guards — `contracts/sql/0208_invoice_query_guards.sql`
Triggers `SECURITY INVOKER` plpgsql, raise `P0001` `toolaah:<rule>` (app -> 2024). Attacked by raw SQL as `toolaah_app` (§3). Cross-row rules are **CONSTRAINT TRIGGER DEFERRABLE INITIALLY DEFERRED** (C-R3-T2), SQL comment on each.
|trigger|on|rule|
|---|---|---|
|T1 `trg_inv_transition`|BEFORE UPDATE invoice|RECEIVED->CURRENT, CURRENT->SUPERSEDED only; `version+1`; issuer/no/fy/date immutable; `chain_root_id` immutable once set; `supersedes_id` set-once; `do_id` set-once (NULL to value only; CR-082 0221); SUPERSEDED final|
|T2 `trg_inv_current_parent`|**CONSTRAINT TRIGGER DEFERRABLE INITIALLY DEFERRED** AFTER UPDATE invoice WHEN CURRENT and supersedes_id NOT NULL|at COMMIT, that old row is SUPERSEDED (order-independent)|
|T2c `trg_inv_no_cycle`|**CONSTRAINT TRIGGER DEFERRABLE INITIALLY DEFERRED** AFTER INSERT OR UPDATE invoice WHEN supersedes_id NOT NULL|walk the chain; reject a cycle longer than self-ref (M7; self-ref is the CHECK)|
|T3 `trg_inv_no_del`|BEFORE DELETE invoice|deny always (teardown = DROP DATABASE)|
|T4 `trg_adjust_append`|BEFORE UPDATE OR DELETE invoice_adjust|deny (append-only)|
|T5 `trg_note_adjusted`|BEFORE UPDATE note|ISSUED->ADJUSTED only; `adjusted_in_invoice_id` set-once, **immutable**; missing invoice row rejected immediately|
|T5b `trg_note_adj_ref`|**CONSTRAINT TRIGGER DEFERRABLE INITIALLY DEFERRED** AFTER UPDATE note WHEN ADJUSTED|stored ref must link the **old** invoice; a later 83->84 must not rewrite a DN already adjusted in 83|
|T6 `trg_dest_jid_pin`|BEFORE INSERT OR UPDATE OR DELETE dest_jid|INSERT: `allowlist_version=1`. UPDATE: must be `OLD+1`. FR-60 Bullion JID not removable / not declassed while any `booking_post` is live|
|T7 `trg_outbox_qe`|BEFORE UPDATE outbox **WHEN (OLD.kind='query_escalate' OR NEW.kind='query_escalate')**|allowed: NEW->CLAIMED, CLAIMED->{DONE,UNKNOWN,FAILED_PRESEND,HELD}, UNKNOWN->DONE (late ack). **No NEW->UNKNOWN / NEW->HELD** (M2 pick: handoff is one txn, CLAIM then UNKNOWN; see txn §5). Never back to NEW, never DEAD. `kind,ask_id,dest_class` immutable; `dest_jid` immutable once set. Same-state non-immutable updates allowed|
|T8 `trg_outbox_qe_del`|BEFORE DELETE outbox WHEN kind='query_escalate'|allow only terminal AND age > 90 d AND no live lease|
|T9 `trg_qe_banner`|**CONSTRAINT TRIGGER DEFERRABLE INITIALLY DEFERRED** AFTER INSERT OR UPDATE outbox WHEN kind='query_escalate' (M1, FR-151)|at COMMIT, that `ask_id` has a `banner` row and the ask is ESCALATED. Keep unique `ask_id` and app insert-fail rollback. A later worker cannot supply a missing first-COMMIT banner|

## 3 Raw-SQL tests (U3.30 as `toolaah_app`; reject unless noted)
R1 CURRENT neither booking/DO · R2 CURRENT `party_id` NULL · R3/R4 two CURRENT same live key · R5 two CURRENT same `chain_root_id` · R6 `is_current` vs status drift · R7 `(issuer,no,fy)` clash · R8 `supersedes_id` clash / cycle (CHECK + T2c) · R9 second adjust · R10 UPDATE/DELETE invoice_adjust · R11 ADJUSTED without stored ref · R12 rewrite DN pointer · R13 DELETE CURRENT invoice · R14 dest_jid same JID two classes · R15 write without version bump · R16 remove Bullion JID while live · R17 `query_escalate` -> NEW or DEAD · R18 two live outbox same `ask_id` · R19 CLAIMED with null `allowlist_version` or `claim_until` · R20 DELETE live `query_escalate` · **R21** TRUNCATE invoice/outbox/dest_jid/banner/note denied · **R22** `DISABLE TRIGGER` as app denied · R23 app INSERT into a migration-owned catalog · R24 **allowed:** party+booking 5 and party+DO 5 both CURRENT · R25 **allowed:** first-CURRENT, no `supersedes_id` · **R26** INSERT `query_escalate` without a banner → P0001 (M1) · **R27** app INSERT/UPDATE/DELETE `gowa_presend_class` denied (M4) · **R28** `supersedes_id = id` → CHECK · **R29** dest_jid INSERT with `allowlist_version<>1` · **R30** second `invoice_sheet_mirror` row with the same `idem_key` (G4 R2-2). Teardown = DROP DATABASE / template, not DELETE.

## 4 Threat model (v0.42 lesson)
Migration role owns tables, T1–T9 + T2c, `dest_jid` seed (FR-60), and `gowa_presend_class` (no `toolaah_app` write; L5). `toolaah_app` is not owner: no TRUNCATE, TRIGGER, or REFERENCES; no DELETE on `invoice` / `banner` / `dest_jid`. **Row triggers do not fire on TRUNCATE** — revoke is the guard. Superuser / `session_replication_role=replica` bypass is **acknowledged and accepted**: ops-only, audited. CI + startup: `pg_trigger.tgenabled='O'` for T1–T9 + T2c (U2.52 / U3.30).
