# PRD: toolaah (repo dlmandalia/toolaah; G2, track L) v0.41, 27-11-26
Bharata/Dipen(Hanuman). In: 01-brd.md v0.16, S v0.6, Dipen 00:04-21:06, ADR-011. SYS=the system; IF x, SYS SHALL=IF x THEN.

## 1 Scope
Precious-metals trades. Locked DB; WA+UI; one writer. One flow per commodity; unit/rate from its table. v1: all commodities. Host: NFR-22. AI: gpt-6-luna -> Claude Haiku -> local Qwen -> group, via ai-adapter, order in Settings (FR-13, FR-120). Out: payment/credit (ph.6), invoice gen (D6), limit/stop orders, user mgmt (logins, roles).
Channels: 02-prd-channels.md; confirmations: 02-prd-confirm.md (ADR-011).

## 2 Stories
BG-1: versioned events. BG-2: WA <60 s. BG-3: bar used once. BG-4: FIFO least-excess per co. BG-5: versioned DB docs. BG-6: Excel-like UI; Settings. BG-7: shadow+rollback.

## 3 FRs
|id|BG|EARS|Test|
|---|---|---|---|
|FR-1|BG-1|SYS SHALL accept business writes only via the core API (WA, UI).|Direct write refused.|
|FR-2|BG-1|WHEN a write applies, SYS SHALL append 1 event (actor, channel, time, before/after, ver, hash-chain).|1 event; chain ok; no UPDATE/DELETE.|
|FR-4|BG-1|SYS SHALL treat all WA-group and UI users as masters; no role, party-scope or field-level rules.|Any UI user edits any field.|
|FR-7|BG-1|WHEN any user submits a trade, SYS SHALL record it, as INCOMPLETE in pending if counterparty or price is missing.|Buy/sell saved; INCOMPLETE until filled.|
|FR-10|BG-1|IF a UI save has a stale expected_version, SYS SHALL return 409, no write.|2nd save 409.|
|FR-15|BG-3|IF bar weight is outside the commodity Setting (Ag +-0.001 kg, Au +-1 g), SYS SHALL block and flag.|Ag 0.0011 kg off blocks; Au 1.1 g blocks, 0.9 g ok.|
|FR-16|BG-3|WHEN a trade saves, SYS SHALL require qty > 0.|qty 0: rejected.|
|FR-17|BG-3|WHILE more deliveries are expected, SYS SHALL keep delivered+pending=qty on both sides, PART_DELIVERED while pending>0 (final short: FR-56).|Both: 7/4 -> 3 pending.|
|FR-18|BG-4|WHEN allocating, SYS SHALL order priced trades FIFO by trade date, serial tie-break, both sides.|Both-side fixtures match.|
|FR-22|BG-4|WHEN a user edits or swaps a bar after allocation or DO (invoiced too), SYS SHALL apply it and re-allot in 1 txn, impact shown.|Post-DO edit: applied, re-allotted, vN+1.|
|FR-25|BG-5|SYS SHALL issue a DO for every delivery.|Delivery with no DO fails check.|
|FR-26|BG-5|WHEN any field of an issued DO or proforma is edited, SYS SHALL issue vN+1, keeping vN SUPERSEDED.|vN sha256 unchanged.|
|FR-28|BG-5|WHEN a user uploads the day's invoices and DOs at end of day (WA or UI), SYS SHALL check each against the DB and report missing, altered, extra and value diff over Rs 1.|Missing+altered+extra+Rs 2 diff: 4 flags; Rs 1: none.|
|FR-30|BG-6|SYS SHALL let any UI user edit any field of any record (no locked fields), running validation, re-allot and vN+1.|Issued-DO rate edit: vN+1, re-allot.|
|FR-33|BG-6|SYS SHALL provide list, add, edit, dashboard (net qty/value by counterparty and period) and Settings on Dipen's UI (DF-5; Q10).|G6 once UI shared; totals = fixture.|
|FR-34|BG-6|SYS SHALL hold each commodity's unit in a commodity table: silver kg, gold g.|No unit literal in code.|
|FR-38|BG-1|WHEN a unit changes, SYS SHALL leave past records unchanged and open an edit in the saved unit.|g->kg: old rows same; edit opens in g.|
|FR-39|BG-3|WHEN mixed units meet, SYS SHALL convert by exact decimal factor, never float.|500 g+0.5 kg=1000 g; 1.0005 kg=1000.5 g.|
|FR-41|BG-7|WHILE in shadow, SYS SHALL import all sheet history, run live inputs as non-master and log diffs vs sheet.|5 days, 0 unexplained.|
|FR-45|BG-5|WHEN computing final INR (bill, proforma, DO, settlement), SYS SHALL round to whole INR, .50 up, show round-off, no mid-step round.|10.49->10; 10.50->11; 10.51->11.|
|FR-47|BG-5|SYS SHALL number proformas per issuer company, sequential per FY from the last number (seed in Settings), never reusing one.|Seed 77->78; 2 issuers no dup; cancelled not reused.|
|FR-48|BG-3|WHEN a trade is cancelled, SYS SHALL cancel only open qty, unwinding dependents in reverse order.|History kept; docs keep nos.|
|FR-50|BG-3|WHEN part of a trade is fixed, SYS SHALL add a fix line under the one row, fixed+open=qty.|Fix 4/10: 4+6, 1 row.|
|FR-51|BG-3|SYS SHALL give every bar or box a bar no. (box = bar).|Box saved with bar no.|
|FR-55|BG-5|WHEN delivered weight exceeds trade qty, SYS SHALL bill the extra at the invoice extra-weight rate, else a delivery-day rate.|7@R1, del 7.2, extra R2: 0.2 at R2; none: delivery-day.|
|FR-56|BG-5|WHEN a final delivery is short, SYS SHALL close the trade (pending 0, not PART_DELIVERED) and credit the short at the trade rate.|7@R1, del 6.8 final: closed, 0.2 at R1.|
|FR-57|BG-3|SYS SHALL model buy and sell as one trade (side=buy\|sell, one counterparty, same columns and logic) (ADR-010).|Same cols+logic both sides.|
|FR-58|BG-5|WHEN price_method=SPOT, SYS SHALL set INR = (USD spot+premium) x commodity constants x USD/INR + duty, then GST, fixed at deal time; sell fields = purchase sheet.|53.17+0.55, FX 94.53, duty 24612, 1000 kg -> 193,514,699 (FR-45).|
|FR-59|BG-5|SYS SHALL tax all sales (incl. spot) GST 3% + TDS, and all purchases (incl. spot) TDS only, TDS at party rate (default 0.10%, editable per trade) on pre-GST value, .50 up (FR-45), no TCS.|Sell 100k SPOT: GST 3000, TDS 100, TCS 0; buy 0.05%: TDS 50.|
|FR-67|BG-1|IF a record is corrected or undone, SYS SHALL add a reversing event and keep the old one.|Undo: reversing event; original kept.|
|FR-68|BG-1|IF MCX is given without premium, SYS SHALL save the trade INCOMPLETE awaiting premium, with no allotment, DO or net, listed in pending.|MCX only: INCOMPLETE, in pending, no alloc.|
|FR-69|BG-1|WHEN the premium arrives (reply or new msg), SYS SHALL complete the awaiting trade with net = MCX + premium.|Reply prem: net set, trade complete.|
|FR-77|BG-3|SYS SHALL price on the commodity's rate basis: gold per 10 g, silver per kg.|100 g @70000/10 g = 700000.|
|FR-78|BG-3|WHEN price_method=MCX_PREM and priced, SYS SHALL set net = MCX + premium.|MCX 70000 + prem -400: net 69600.|
|FR-79|BG-3|WHEN a delivery is recorded, SYS SHALL set delivery_date to the physical handover date, not the DO/invoice date.|date = handover, not DO date.|
|FR-80|BG-3|SYS SHALL set DELIVERED only on physical release, not on DO sent or invoiced.|DO-sent != DELIVERED.|
|FR-81|BG-3|SYS SHALL run a nightly 21:00 IST check: bars/lots, excess = sum of allocations, Sheet mirror = DB.|Seeded mismatch flagged.|
|FR-82|BG-4|IF a trade is unpriced, SYS SHALL give it no bars.|0 alloc rows.|
|FR-83|BG-4|WHEN choosing bars, SYS SHALL minimise carried excess per legal co.|Exact optimum on fixture.|
|FR-84|BG-4|SYS SHALL keep valid pinned bars and allocate around them.|Pin kept after re-run.|
|FR-85|BG-4|SYS SHALL run every flow through one code path for all commodities.|E2E passes Ag+Au.|
|FR-86|BG-4|SYS SHALL keep the excess ledger per legal co in commodity unit, 4 dp.|Ledger 4 dp.|
|FR-87|BG-4|WHEN old-sheet excess imports, SYS SHALL store it as a note only (no money), cleared by hand.|Note has no money effect.|
|FR-89|BG-5|SYS SHALL order each delivery: allotment, then invoice made from it in accounting software (not SYS), then DO linked to that invoice no. entered in SYS.|No invoice no.: DO refused; invoice bars = allotted.|
|FR-90|BG-5|IF price is unfixed, invoice no. unlinked, invoice bars or totals differ from allotted, or collector mismatches, SYS SHALL block the DO; these code checks replace Shabari.|Each case blocks; Aadhaar last-4 only.|
|FR-91|BG-5|IF a DO mixes issuers, counterparty companies or logistics firms, SYS SHALL reject it.|Mixed rejected; multi-rate ok.|
|FR-93|BG-5|WHEN allotted, SYS SHALL build proforma and allotment files from the DB, 1 date per file.|<=10 MB, sha256.|
|FR-94|BG-5|WHEN a DO or proforma issues, SYS SHALL copy its rates, formula and tax-config onto the doc.|Later config change: doc same.|
|FR-95|BG-6|WHEN a UI write applies, SYS SHALL audit source=ui, timestamp and before/after.|Event: source=ui, time, before/after.|
|FR-96|BG-6|WHEN a unit change is confirmed in the WA group (FR-5), SYS SHALL store it as a versioned event (old/new, who, when).|Event has old/new unit, who, when.|
|FR-97|BG-3|WHEN any trade record saves, SYS SHALL store its commodity and unit in force.|All rows carry both.|
|FR-98|BG-7|WHILE in shadow, SYS SHALL measure sheet reply time and error rate.|Baseline report.|
|FR-99|BG-5|WHEN an issued DO is edited, SYS SHALL burn its no. and give vN+1 the next suffix (-R1, -R2..), never reused.|Edit DO 77: 77-R1; again: 77-R2; 77 not reused.|
|FR-100|BG-5|SYS SHALL default a DO's no. to its linked invoice no., in the DO no. format set in Settings.|Inv GST/26-27/77: DO 77; format changed: new DOs follow it.|
|FR-101|BG-3|WHEN an MCX fix arrives for a party with several open trades, SYS SHALL apply it to the oldest, asking in the group if premiums differ.|2 open: oldest fixed; prems differ: ask.|
|FR-102|BG-3|IF a bar matches supplier+brand+bar no., SYS SHALL flag it until a user marks same or distinct.|Decision stored; leading zeros kept.|
|FR-103|BG-3|SYS SHALL count bars as stock only after receipt, never from a counterparty DO alone.|DO-only bar not allocatable.|
|FR-104|BG-3|SYS SHALL give every buy type a matching sell type (trade-types.md).|Unmatched type fails.|
|FR-105|BG-3|WHEN a trade saves, SYS SHALL require one GST company of the party.|2 GSTins, no pick: rejected.|

DEFAULT: DF-5 UI = Dipen's (Q10); DF-7 spot delivery date default today.

## 4 NFRs
|id|BG|EARS|Test|
|---|---|---|---|
|NFR-2|BG-2|SYS SHALL commit a field save p95 <= 300 ms, run any re-allot it triggers after commit with the result shown p95 <= 1.5 s, and open the dashboard p95 <= 1 s; tails TBD-G4.|Load test meets all 3.|
|NFR-4|BG-1|SYS SHALL pass the same tests on Linux and Windows via Docker Desktop WSL2.|CI both.|
|NFR-5|BG-2|SYS SHALL implement the core in native Rust, no managed runtime; Node WA edge only.|Dep audit.|
|NFR-6|BG-1|SYS SHALL keep secrets out of images and git (mounted per-site secret files ok), keep the DB off-internet and send AI only leftover text.|Secret/port scan; payload audit.|
|NFR-7|BG-7|WHEN shadow ends and monthly, SYS SHALL report actual host and AI cost per call; no cap.|Report exists.|
|NFR-8|BG-3|WHEN an event is acked, SYS SHALL have it durable in 2 locations (RPO=0: Dipen's PC + sync standby), losing none if one node fails.|Kill node after ack: event on standby.|
|NFR-10|BG-7|IF the host fails, SYS SHALL recover within RTO 30 min by manual promote (ADR-006).|Drill <=30 min; no auto-failover.|
|NFR-11|BG-7|SYS SHALL deploy from one Compose file (postgres+standby, core, wa-bridge, ai-adapter).|Fresh host: up, restore, healthy.|
|NFR-13|BG-1|SYS SHALL keep secrets in per-site files mounted into containers, never in images or env vars.|No secret in layers or env.|
|NFR-15|BG-3|SYS SHALL persist data on named volumes only.|Down/up: data intact.|
|NFR-16|BG-3|WHILE writes race on a bar, number or serial, SYS SHALL let exactly one win.|2 claims 1 bar: 1 winner; parallel DO nos unique.|
|NFR-18|BG-3|IF SYS crashes mid-write, it SHALL recover with no partial state.|Crash mid file/commit: same doc and no.|
|NFR-19|BG-2|SYS SHALL keep core RSS <= 1 GB; budgets TBD-G4.|Shadow peak RSS.|
|NFR-20|BG-7|WHEN an image is referenced, SYS SHALL pin it by digest.|Unpinned tag rejected.|
|NFR-21|BG-7|SYS SHALL healthcheck every container.|Killed postgres: unhealthy.|
|NFR-22|BG-7|SYS SHALL run the primary DB on Dipen's PC 24x7 on UPS, +1 sync standby on Dipen's Win Server 2022 VPS via Tailscale, no new Oracle VM.|Audit: 1 VPS standby; UPS fitted.|
|NFR-23|BG-1|SYS SHALL keep config in files or DB Settings, not env vars.|Config not in env.|
|NFR-24|BG-3|IF a bar is already allocated, SYS SHALL reject a 2nd allocation.|2nd rejected.|

## 5 Coverage (this file; annexes have their own)
BG-1 FR-1,2,4,7,10,38,67..69 NFR-4,6,13,23. BG-2 NFR-2,5,19. BG-3 FR-15..17,39,48,50,51,57,77..81,97,101..105 NFR-8,15,16,18,24. BG-4 FR-18,22,82..87. BG-5 FR-25,26,28,45,47,55,56,58,59,89..91,93,94,99,100. BG-6 FR-30,33,34,95,96. BG-7 FR-41,98 NFR-7,10,11,20..22.

## 6 Open Qs
Open (blocking-questions.md): Fixed WA words (cancel/DO/done/spot): G3. VPS specs (NFR-22) pending.
