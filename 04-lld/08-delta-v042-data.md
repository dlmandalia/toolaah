# LLD W2/W3 delta v0.42: booking_post data, DDL, DB guards (C-R3-1) v0.4, 28-11-26 — G4 PASS (Indrajit R3)
Nila. Sources: HLD v042 v0.4 + v042b v0.3, Indrajit G4 R3 PASS, PRD `02-prd-booking.md` **v0.47**, ADR-017 :15-16, ADR-021, ADR-027, gates.md 18:33/18:45. Siblings: `08-delta-v042-{api,txn,table,budgets,layout}.md`. **CR-030** approved (gates.md 18:45 O5), **U2.46**, new files only. No W0/W1 edits.

## 1 DDL — `contracts/sql/0204_booking_post.sql`
```
booking_post(
  id bigserial PK, idem_key text NOT NULL UNIQUE,      -- = f(msg_claim key | confirm id)
  dup_key bytea NOT NULL, dup_seq int NOT NULL DEFAULT 0,
  state text NOT NULL CHECK (state IN ('SENDING','ACKED','SEND_UNKNOWN','POSTED','HELD_UNPOSTED','DROPPED')),
  auto_attempts smallint NOT NULL DEFAULT 0 CHECK (auto_attempts BETWEEN 0 AND 3),
  manual_resends int NOT NULL DEFAULT 0 CHECK (manual_resends >= 0),
  attempt_seq int NOT NULL DEFAULT 0 CHECK (attempt_seq >= 0),
  dest_class text NOT NULL DEFAULT 'lks_group' CHECK (dest_class = 'lks_group'),
  chat_jid text NOT NULL, trade_day date NOT NULL,     -- frozen at confirm (Clock IST)
  payload jsonb NOT NULL, payload_sha256 bytea NOT NULL,
  ack_kind text CHECK (ack_kind IN ('device','clerk')),
  ack_outbox_id bigint REFERENCES outbox(id) DEFERRABLE INITIALLY DEFERRED,  -- R2-4 backstop at COMMIT; T3 rejects a missing target immediately (R3-3)
  acked_by text, ack_at timestamptz, seen_in_group boolean, version int NOT NULL DEFAULT 1, created_at, posted_at timestamptz,
  CHECK (state <> 'POSTED' OR (ack_kind IS NOT NULL AND posted_at IS NOT NULL)),
  CHECK (ack_kind <> 'clerk' OR (acked_by IS NOT NULL AND seen_in_group IS TRUE)),
  CHECK (ack_kind <> 'device' OR ack_outbox_id IS NOT NULL))
UNIQUE INDEX uq_bp_dup ON booking_post(dup_key, dup_seq) WHERE state <> 'DROPPED';
INDEX ix_bp_held ON booking_post(state, created_at) WHERE state IN ('HELD_UNPOSTED','SEND_UNKNOWN','ACKED');
booking_alert(booking_post_id, kind CHECK IN ('held','send_unknown','unhanded_60s'), at, retired_at, PRIMARY KEY (booking_post_id, kind));
trade ADD booking_post_id bigint UNIQUE REFERENCES booking_post(id);
outbox ADD booking_post_id bigint REFERENCES booking_post(id), ADD attempt_no int, ADD idem_key text;  -- plain FK (L12)
outbox state CHECK adds 'UNKNOWN','FAILED_PRESEND','RETIRED' (terminal, outside live set);
outbox CHECK (kind <> 'booking_post' OR (booking_post_id IS NOT NULL AND attempt_no IS NOT NULL AND idem_key IS NOT NULL));
UNIQUE INDEX uq_outbox_bp_attempt ON outbox(booking_post_id, attempt_no) WHERE kind='booking_post';
UNIQUE INDEX uq_outbox_live_idem ON outbox(idem_key) WHERE state IN ('NEW','CLAIMED');
gowa_presend_class(class text PK, evidence_ref text NOT NULL);   -- L5; OWNER = migration role (R2-2)
-- seed as migration role: ('local_log', '08-delta-v042-api.md local fsync fail before GOWA'); further rows only via CR migration citing G5 evidence
```
`NEW` is **not** a `booking_post` state (R3-3c, O3): intent inserts `SENDING` + outbox in one COMMIT; no durable NEW. `DROPPED` terminal. Settings seed: `fr60_bullion_jid` into `lks_jid_allowlist` + `allowlist_version` + FR-2 (W5).

## 2 DB guards — `contracts/sql/0205_booking_post_guards.sql` (C-R3-1, L1, R2)
Triggers `SECURITY INVOKER` plpgsql, raise `P0001` `toolaah:<rule>` (app -> 2017). Attacked by raw SQL as `toolaah_app` (§3).
|trigger|on|rule|
|---|---|---|
|T1 `trg_outbox_bp_attempt`|BEFORE INSERT outbox WHEN kind='booking_post'|parent `FOR KEY SHARE`; parent `state='SENDING'` and `NEW.attempt_no=attempt_seq`; `NEW.idem_key=booking_post.idem_key`|
|T2 `trg_outbox_bp_no_requeue`|BEFORE UPDATE outbox **WHEN (OLD.kind='booking_post' OR NEW.kind='booking_post')**; UNKNOWN->DONE parent guard = **`CONSTRAINT TRIGGER trg_outbox_bp_unknown_done DEFERRABLE INITIALLY DEFERRED` (C-R3-T2 pick **(b)**, at COMMIT, order-independent)**|allowed: NEW->CLAIMED, CLAIMED->{DONE,UNKNOWN,FAILED_PRESEND}, {NEW,CLAIMED}->RETIRED, UNKNOWN->DONE (parent POSTED/ACKED checked deferred). UNKNOWN otherwise terminal. Same-state non-immutable updates allowed. Never back to NEW, never DEAD. **`kind`,`booking_post_id`,`attempt_no`,`idem_key` immutable**. SQL comment in `0205_booking_post_guards.sql`: "C-R3-T2 (b): deferred, order-independent; prior-txn POSTED/ACKED cleanup allowed; parent still SENDING rejected at COMMIT."|
|T3 `trg_bp_transition`|BEFORE UPDATE booking_post|edge set = table §2; `NEW.version=OLD.version+1`; POSTED/DROPPED final; `auto_attempts` may drop to 0 only if `manual_resends=OLD.manual_resends+1`; **`attempt_seq` monotonic (`NEW>=OLD`, R2-4)**; `dup_key`,`trade_day`,`payload_sha256`,`idem_key` immutable. `dup_seq=OLD.dup_seq+1` only on the ACKED "distinct" edge. If `ack_outbox_id` set, T3 **immediately** rejects a missing outbox row (SELECT no row) or a mismatched `booking_post_id`; the deferred FK is a COMMIT backstop (R3-3). Same-state non-immutable col updates allowed|
|T4 `trg_trade_bp_posted`|BEFORE INSERT trade WHEN booking_post_id NOT NULL, **and BEFORE UPDATE OF booking_post_id**|INSERT: parent `state='POSTED'` and `trade.trade_day=booking_post.trade_day`. UPDATE OF `booking_post_id`: **deny**|
|T5 `trg_bp_dup_vs_trade`|BEFORE INSERT booking_post|23505 if a non-VOID trade already has `(dup_key, dup_seq)`|
|T6 `trg_setting_bullion_pin`|BEFORE **INSERT OR UPDATE OR DELETE** setting WHEN key='lks_jid_allowlist'|reject if `fr60_bullion_jid` would be absent while any `booking_post.state NOT IN ('POSTED','DROPPED')`. App locks `booking_post FOR SHARE` first; trigger reads plain. Race vs uncommitted intent is benign (handoff fails closed)|
|T7 `trg_outbox_bp_no_del` / `trg_bp_no_del`|BEFORE DELETE outbox WHEN kind='booking_post'; BEFORE DELETE booking_post|outbox: allow only if `state IN ('DONE','UNKNOWN','FAILED_PRESEND','RETIRED') AND created_at < now()-interval '90 days' AND parent.state IN ('POSTED','DROPPED')` (R2-3, F14). **booking_post: deny always**|
Plus plain FK `outbox(booking_post_id) REFERENCES booking_post(id)`, `uq_outbox_bp_attempt`, `uq_outbox_live_idem`, `trade.booking_post_id UNIQUE`, deferred `booking_post.ack_outbox_id` FK (§1).

## 3 Raw-SQL tests (U3.28; reject unless noted)
R1 attempt_no <> attempt_seq · R2 insert when parent HELD_UNPOSTED · R3 UNKNOWN outbox -> NEW · R4 set DEAD · R5 two live rows same idem_key · R6 trade whose parent is SENDING · R7 trade with a different trade_day · R8 2nd trade same booking_post_id · R9 auto_attempts=4 · R10 POSTED->SENDING · R11 version not +1 · R12 auto_attempts reset without manual_resends+1 · R13 new booking_post with a dup_key already in trade · R14 remove Bullion JID while live · R15 clerk ack without acked_by/seen_in_group · R16 dest_class='wa_jid' · R17 **allowed:** re-confirm same dup_key after DROPPED · R18 DELETE a CLAIMED booking outbox row · R19 UPDATE kind generic -> booking_post, or mutate immutable cols · R20 UPDATE trade SET booking_post_id=… · R21 DELETE or INSERT lks_jid_allowlist while live · R22 toolaah_app write gowa_presend_class · **R23** two statements (C-R3-T2): (1) UPDATE parent POSTED, then UPDATE outbox UNKNOWN->DONE — allowed at COMMIT; (2) UPDATE outbox UNKNOWN->DONE with parent still SENDING — rejected at COMMIT · **R24** TRUNCATE booking_post/outbox as toolaah_app → permission denied (R2-2) · **R25** `ALTER TABLE … DISABLE TRIGGER` as toolaah_app → permission denied. Teardown = DROP DATABASE / template, not DELETE (T7 denies).

## 4 Threat model (R2-2)
Migration role owns the tables, trigger functions T1-T7, and the `gowa_presend_class` seed (app as owner would defeat REVOKE). `toolaah_app` is not owner and has no TRUNCATE, TRIGGER, or REFERENCES; no DELETE on `booking_post`; DELETE on outbox only via the ops-prune role (T7 predicate). **Row triggers do not fire on TRUNCATE** — revoke is the guard. Superuser / migration bypass (`session_replication_role=replica` included) is **acknowledged and accepted**: ops-only, audited, not an app path. CI + startup: `pg_trigger.tgenabled='O'` for T1-T7 (U2.47 / U3.28).
