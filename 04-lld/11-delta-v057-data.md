# LLD W2/W3 delta v0.57: allocation weight + FR-162 field v0.2, 03-12-26
Nila. Source: HLD **v0.6**, PRD reports **v0.58** FR-160..162. Rulings, per Lakshmana ruling, relayed, gates.md **23:35–23:37**. Indrajit G3 v0.6 **PASS 23:37** (relayed Vishwakarma; carries **r1–r3**; q1/q2/q4 kept; q3 refuse overturned). Batched with `10-delta-v053-*` (FR-158/159 write path). Siblings: `11-delta-v057-{api,layout}.md`. **No new table.** Combined multi-peti settlement format is Open — **not designed**.

## 1 Peti vs gold (HLD v0.6; Lakshmana 23:36; r3)
Keyed by the commodity row at **stamp time**, not a name literal, and **not** by commodity at render (M4). **Peti iff the allocation's stamped `package_qty IS NOT NULL`**. Gold / no-peti iff that stamp is NULL. Never read `commodity.package_qty` at render (a later gold↔peti Settings change must not flip old messages). New commits stamp `allocation.package_qty` from the commodity row (ADR-007; silver default 30 kg, 4 dp). **Not** a hardcoded 30. CR-036 (U1.23, **Approved** 23:41): hook from `commit/**`.

**0211 exact order (M4, do not re-sequence):** (1) `SELECT` pre-check that no commodity violates `(package_name IS NULL)=(package_qty IS NULL)`; abort migration if any · (2) `ALTER TABLE allocation ADD COLUMN package_qty bigint NULL CHECK (package_qty > 0)` · (3) `UPDATE allocation a SET package_qty=c.package_qty FROM trade t JOIN commodity c ON c.id=t.commodity_id WHERE a.trade_id=t.id AND a.package_qty IS NULL AND c.package_qty IS NOT NULL` (offline in migration; no stamped trade exists after 0209 backfill no-op, so the 2028 allocation guard does not fire) · (4) `ALTER TABLE commodity ADD CONSTRAINT ... CHECK ((package_name IS NULL)=(package_qty IS NULL))`. Gold seed has both NULL (r3; G7 8). G7 5 + a **legacy-row** test (backfilled silver renders peti).

## 2 FR-160 — party line (verbatim rules)
Per party, in one message: booked, actual, and EXTRA or SHORT. Actual = sum of allotted `bar.weight` (bigint 1e-4) for that party in the message.

Peti: booked = (peti count for that party) × stamped `package_qty`. PRD: A 2 peti, actual 60.4 → booked 60, actual 60.4, EXTRA 0.4; B 1 peti, 29.8 → booked 30, SHORT 0.2. Gold: booked = the party's booked qty (no peti multiply); same EXTRA/SHORT tokens; no peti words, no 30 kg/peti line.

**Sign rule.** Magnitude = `abs(actual - booked)` in 1e-4. actual > booked → token `EXTRA` + unsigned qty. actual < booked → token `SHORT` + unsigned qty. Equal → no token (diff 0, omitted). Never `EXTRA -n`, never `SHORT -n`, never a negative mix of token and sign.

## 3 FR-161 — per-bar diff (peti only)
For each allotted bar of a **peti** commodity: `diff = actual - package_qty` (stamped), 1e-4 integer arithmetic, **no float**. Test: 30.25 → +0.25; 29.90 → −0.10 (SD col I). Display is a signed number (`+` / `−`); do not also prefix EXTRA/SHORT. **Gold messages omit this line.**

**q4 / m6:** render from 1e-4 ints, no float. Party EXTRA/SHORT **trimmed** (PRD `0.4`). Per-bar diff **fixed 2 dp** (`+0.25`, `-0.10`). Minus glyph is ASCII `-` (U+002D), not U+2212. Rate in templates / parse is `@1,52,000` (Indian comma grouping).

## 4 FR-162 kinds + history (HLD v0.6 §4)
Three kinds only (CHECK / INSERT trigger on `event`, not free text as SoT):

|kind|display template|maps to|
|---|---|---|
|`EXTRA_BILLED`|`Extra billed @{rate} inv {N}`|FR-55; rate + invoice id from the **same-txn** invoice line (q2: 0212 WHEN-guarded trigger on `after` jsonb, not an FK)|
|`SHORT_CARRY_FWD`|`Short carry fwd`|FR-158 carry; no `closed_short`; no rate/inv|
|`SHORT_PRICE_DIFF`|`Short price diff @{rate}`|FR-159 settle; stamp + FR-127 note in the same txn; rate required|

History and q1/r1/r2 gating: `10-delta-v053-txn.md` §6 (`action='extra_short_settlement'`; latest = max `seq`; later short after carry **appends**, not refused; no new table). SQL `0212` (U2.56): **partial** index `ON event (object_id, seq DESC) WHERE object_type='trade' AND action='extra_short_settlement'` (m1; read repeats both constants); INSERT trigger enforces kind/CHECK + q2 EXISTS on the invoice line.

## 5 Tests (U3.31, also as `toolaah_app`)
G7 (HLD v0.6 §6): (1) each kind accepted; display matches template (rate 1,52,000 / inv 83). (2) any other text, and a 4th kind, rejected (parse + trigger; 2029). (3) per-bar 30.25−30=+0.25 and 29.90−30=−0.10 exactly (1e-4, no float; peti only). (4) party lines as §2 (EXTRA 0.4, SHORT 0.2, never a negative mix). (5) mutating `commodity.package_qty` after commit does not change a stamped message. (6) second short on a `SHORT_CARRY_FWD` trade appends; field = latest; history still has carry; not refused. (7) UPDATE/DELETE of a settlement event rejected. (8) gold allocation message: booked vs actual + EXTRA/SHORT, no peti count, no FR-161 line. Also: q1/m3 duplicate same-key → 200 stored, different key → 2030; q2 EXTRA_BILLED rate == invoice line; r3 gold both-NULL after 0211 step 1+4; r2 under trade X; M4 legacy silver allocation renders peti.
