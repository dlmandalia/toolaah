# 07 Test plan: toolaah v7.1, 27-11-26
Sushena. In: BRD v0.11, PRD v0.26 + channels, HLD+annexes, rules/, samples. Sign-off: Dipen.
Rulings (Lakshmana; Dipen 07:05/09/50). FR-99: DO edit->-R1/-R2; base never reused. FR-5: any WA member. VPS-only standby

## 1 Approach
- Tests-first: ATs red before code; PR merge if ATs green. Rust (NFR-5); nextest, proptest, fuzz.
- Layers: U|P|E (compose, WA+AI mocked, fake clock)|F|L|O|R. No float (deny `float_arithmetic`). Fuzz: WA text, Path B xlsx, EOD, AI JSON; no panic, typed Err, no write.
- Gate: 100% FR/NFR >=1 AT; cov >=80%, 100% hot (parser, allocator, DO/PF nos, money/tax, EOD, ledger).

## 2 Trace
AT id=`AT-<req_id>-a`=trace.test_id (117 live).

|ID|T|Pass|
|---|---|---|
|FR-1|E|direct DB write (non-core role) refused|
|FR-2|P|1 event/write; hash chain ok; no UPDATE/DELETE|
|FR-4|E|any UI user edits any field; no role check|
|FR-7|E|no party or price->INCOMPLETE in pending (GC-03)|
|FR-10|E|stale expected_version->409, 0 writes|
|FR-15|U|GC-08 tolerance|
|FR-16|U|qty 0 or <0 rejected|
|FR-17|P|delivered+pending=qty both sides; 7/4->3, PART_DELIVERED|
|FR-18|P|FIFO by date, serial tie-break, both sides (GC-04a)|
|FR-22|E|post-DO swap: re-allot 1 txn, vN+1, impact shown|
|FR-25|E|delivery w/o DO fails check|
|FR-26|U|edit->vN+1 SUPERSEDED, vN sha256 same; suffix per FR-99|
|FR-28|E|GC-06|
|FR-30|E|issued-DO rate edit->validate, re-allot, vN+1|
|FR-33|R|dashboard totals=fixture (Q10 UI pending)|
|FR-34|U|unit from commodity table; no unit literal (lint)|
|FR-38|U|g->kg: old rows same; edit opens in saved unit|
|FR-39|P|500 g+0.5 kg=1000 g; 1.0005 kg=1000.5 g|
|FR-41|E|GC-10 5-day shadow, 0 unexplained|
|FR-45|U,P|GC-07; AT-FR-45-b: loader fails any golden whose .50 rounds down|
|FR-47|U,P|GC-05a-d|
|FR-48|E|cancel open qty only, reverse unwind, doc nos kept|
|FR-50|U|fix 4/10->4+6 lines, 1 row|
|FR-51|U|box saved with bar no.; none->rejected|
|FR-55|U|7@R1 del 7.2->0.2@R2; no R2: delivery-day rate|
|FR-56|U|7@R1 del 6.8 final->closed, credit 0.2@R1|
|FR-57|U|same tests pass side=buy and sell|
|FR-58|U|Settings constants; PRD vector 193,514,699|
|FR-59|U|sell 100k SPOT->GST 3000, TDS 100 (0.10% default), TCS 0; buy party 0.05%->TDS 50 (GC-09, 01i)|
|FR-67|E|undo->reversing event; original kept|
|FR-68|E|GC-03a|
|FR-69|E|GC-03b|
|FR-77|U|100 g @70000/10 g=700000; Ag per kg|
|FR-78|U|MCX 70000 + -400=69600|
|FR-79|U|delivery_date=handover, not DO date|
|FR-80|E|DO sent/invoiced != DELIVERED; release->DELIVERED|
|FR-81|E|21:00 IST job flags seeded bar/excess/mirror mismatch|
|FR-82|U|unpriced->0 alloc rows|
|FR-83|P|FIFO first, then min total excess in that booking (GC-04a)|
|FR-84|P|valid pins kept after re-run|
|FR-85|E|same e2e suite green for Ag and Au|
|FR-86|U|ledger per legal co, 4 dp|
|FR-87|U|imported old excess=note, 0 money effect|
|FR-89|E|DO w/o linked invoice no. refused; invoice bars=allotted|
|FR-90|U|unfixed/unlinked/bar or total diff/collector each block; Aadhaar last-4|
|FR-91|U|mixed issuer/co/logistics rejected; multi-rate ok|
|FR-93|E|1 date/file, <=10 MB, sha256 stored|
|FR-94|U|config change after issue: doc unchanged|
|FR-95|E|UI event: source=ui, ts, before/after|
|FR-96|E|WA unit change event: old/new, who, when|
|FR-97|P|every trade row has commodity+unit|
|FR-98|E|GC-10 daily CSV|
|FR-99|U|issued-DO edit: suffix -R1/-R2; base never reused (GC-05e)|
|FR-100|U|default DO no.=linked inv no.; Settings default+custom format (GC-12)|
|FR-101|E|GC-04b|
|FR-102|U|supplier+brand+bar match flagged till decided; zeros kept|
|FR-103|U|DO-only bar not allocatable|
|FR-104|U|every buy type in trade-types.md has sell twin|
|FR-105|U|2 GSTINs, none picked->rejected|
|NFR-2|L|UI save p95<=300 ms, re-allot shown p95<=1.5 s, dashboard p95<=1 s|
|NFR-4|O|same suite Linux+Win CI|
|NFR-5|O|dep audit: core pure Rust; Node only wa-bridge|
|NFR-6|O|secret scan 0; DB not public; AI gets leftover text only|
|NFR-7|R|cost-per-call report generated|
|NFR-8|O|kill after ack->event on VPS/PC; VPS/link down->writes 503 QUORUM_LOST, no degrade; WA holds, reply <=60 s (fake clock/chaos)|
|NFR-10|O|manual promote of VPS <=30 min; no auto-failover|
|NFR-11|O|fresh host: up, restore, healthy|
|NFR-13|O|no secret in image layers or env|
|NFR-15|O|down/up: data intact; named volumes only|
|NFR-16|P|parallel claims on bar/no./serial->exactly 1 winner|
|NFR-18|O|kill -9 mid commit->same doc+no.; sweeper start attempt+1, old id cannot commit|
|NFR-19|L|core RSS <=1 GB at shadow peak|
|NFR-20|O|unpinned tag rejected (compose lint)|
|NFR-21|O|killed postgres->unhealthy|
|NFR-22|O|audit: PC 24x7 UPS + 1 sync Win2022 VPS (Tailscale); no PC #2, no LAN/2nd standby|
|NFR-23|O|no config read from env|
|NFR-24|U|2nd alloc of a bar rejected|
|FR-5|E|0 writes before reply; any member ok; sender audited|
|FR-11|E|holding reply Q-nnn at 45+-2 s|
|FR-13|U|default gpt-6-luna->Haiku->local Qwen->ask group; Settings swap followed; no vendor code in core|
|FR-60|E|LKS Bullion=booking, LKS Delivery=delivery|
|FR-61|E|eyes only on trade/fix/cancel (GC-01g)|
|FR-62|E|"Is it posted?"->row ref|
|FR-63|E|text PDF extracted; scanned p1 (Viraj GC-13, Usha GC-15): crate empty->AI doc_extract; bad weight blocked|
|FR-64|E|edit old msg->vN+1, old kept|
|FR-65|E|digest 21:00 IST in LKS Bullion, all S sections|
|FR-66|E|bot sheet write refused|
|FR-70|U|GC-02|
|FR-71|U|GC-02|
|FR-72|E|no prem 30 min->exactly 1 reminder|
|FR-73|E|confirm to every saved no., buy+sell|
|FR-74|U|2 numbers stored under nickname|
|FR-75|E|no number->group ask; reply saved; sent|
|FR-76|E|core down: queue, hold-reply <=60 s, write once (R2b sweeper)|
|FR-88|E|invoiced swap->accountant note|
|FR-92|E|2 vaults: own method each; no login|
|FR-106|E|sheet user edit denied|
|FR-107|O|rollback drill: 0 lost events|
|FR-108|U|GC-01h|
|FR-109|E|wrong group: 0 writes, answer + @mention|
|FR-110|E|thumbs-up only after commit|
|FR-111|E|file request->file sent|
|FR-112|U|Path B bar: stock, unallotted, tolerance, party/trade, peti|
|FR-113|U|bad bar not saved; each error listed|
|FR-114|E|all pass->pinned, sender audited; re-run keeps|
|FR-115|E|2 parties->2 xlsx, own bars, party-tab cols|
|FR-116|E|no yes->0 sends|
|FR-117|E|yes->file to every saved no.|
|FR-118|U|pack=4 parts; missing part blocks|
|FR-119|U|template per vault+issuer; edit->new version, old kept|
|FR-120|E|AT-FR-120-a..d (fake clock): luna fail->Haiku; Haiku fail->Qwen; Qwen fail->ask group, 0 writes; s1 <=3 s, s2 rest >=1 s|
|FR-121|U|Religo-Logo.svg + letterhead/stamp/sign present; ver pinned on old DOs; image change->new ver|
|FR-122|U|2nd vault DO uses own template+method|
|FR-123|P|per-date file v1,v2,v3; never reused|
|NFR-1|L|cloud p95<=8 s, forced local <=21 s, file 15 s, max <60 s|
|NFR-17|U,E|AT-NFR-17-a..d (R2b); replay->first result|
|NFR-25|E|same party+qty+prem+day, new msg_id->held, ask, 0 writes|

Mapped: FR 96/96, NFR 21/21. Tails TBD-G4: NFR-1/2/19.

## 3 Goldens
1 peti=30 kg (core.md). chat=bullion/export/lks-bullion-chat.txt. Samples: inputs/.

|GC|Input|Expected|Source|
|---|---|---|---|
|01a|L30 `2 peti -1100 Chintamani next week`|sell, 60 kg, prem -1100, MCX null, next week, unpriced, 0 bars|chat|
|01b|L68 `1 peti 167769 -400 Shyam bullion c g road`|MCX 167769, net 167369, 30 kg|chat|
|01c|L114 `4 peti moon star -50 and Mcx price is 151982`|120 kg, net 151932|chat|
|01d|L34 `2 peti with GST price 180300 Parekh brothers Rajkot`|GST-incl: prem/MCX null, net=180300/1.03, bill 10,818,000|chat|
|01e|L115-117 `PURCHASE ... JJPL 1 PETI 150169`|0 writes; ask "MCX or final net?"|chat|
|01f|L84-85 `4 peti stop buy limit 171100`|0 trades; pending note|chat|
|01g|L23 wish; L80 `Ok`|0 writes, no eyes|chat|
|01h|L113 bare `149450`|0 writes, 1 ask (MCX or net)|chat|
|01i|L3-19 AMS 3000 GM @14496.5/GM Buy|buy gold 3000 g; party 0.05%; 43,489,500 GST-incl; TDS on value/1.03, round 43,468,389|chat|
|02|open 6 peti: `Total 10` / `10 more` / `Total 6` or `Total 5` / no open + `Total 10`|+4 same / new 10, open stays 6 / 0 writes, reply "already 6" / 0 writes, ask group|booking.md|
|03a|no prior; L44 `7 peti price 169536 Chintamani`|INCOMPLETE awaiting premium, pending, 0 alloc/DO/net, 1 ask|chat|
|03b|L111 `1 peti Jain Jwels -300` + L112 `Mcx price 159320`|complete, net 159020, 30 kg|pending/jain-19nov*|
|04a|Usha L90/L93 1 peti -200 @164479 then 163700; bars 004647 30.0351, 004645 30.0422|FIFO oldest (164279 <- 004647) then min excess; newer <- 004645; excess 0.0351/0.0422|chat|
|04b|L30-32 Chintamani 2@-1100 + 1@-1000 + 1@-1000; L33 `Mcx price 3 peti - 177008 , 1 peti - 176500`|premiums differ->ask group, 0 writes|chat|
|05|PF per issuer/FY (FR-47): (a) seed 77, 31 Mar 27->78 (26-27); 1 Apr no seed->1 (27-28); (b) seed 10->10; (c) RV/XY independent, no dup; (d) cancel 78 burned. (e) DO edit (FR-99): 78->78-R1->78-R2; base never reused|PRD|
|06|Usha 4,934,136.19+4,911,899.70, GST 295,381.08, total 10,141,417; ±1.00/+1.01 line and total; 1 missing/extra/altered|flag line/total > Rs 1 (not at 1); flag missing/extra/altered|FR-28|
|07|mid-step 10.494 / 10.495; final lines 10.49 / 10.50 / 10.51|full mid-step prec.; paise on final line only; whole INR .50 up (10/11/11); 10,141,417 +0.03|FR-45|
|08|Ag 0.0011 kg off; Au 1.1 g, 0.9 g off|block; block; ok|FR-15|
|09|sell 100k SPOT; buy 100k|GST 3000, TDS 100, TCS 0; buy TDS only: default 0.10%=100; party 0.05%=50. Base=pre-GST, .50 up (FR-45)|PRD|
|10|5-day shadow: match / rate differs no logged edit / same with ruling|0 unexplained / 1 unexplained / explained. CSV: id, field, db, sheet, reason|FR-41/98|
|11|CB/26-27/00662, Silver 999, 120.321 kg @ 149,223.30; two copies|taxable 17,954,697 + GST 3% 538,641=18,493,338 (OQ-14); 1 record, 0 dups|inputs/CB-00662*|
|12|DO-Brinks-24-11.pdf|Religo-Logo.svg + letterhead, ver pinned; default DO no.=inv 77; Brinks Ahmedabad, GST/26-27/77, 2 peti 60.2330 kg, Aadhaar last-4 (8904, 3732)|inputs/|
|13|scanned VIRAJ 21-11 WA.pdf (no text; =GST-64)|crate empty->AI doc_extract; GST/26-27/64, VRAJ METALS, 120.3210 kg, taxable 19,505,514.65; GST 3%+TDS, TCS 0|inputs/; FR-63|
|14|IIDIL packing W2011202613 LKS/Brinks 20-11|read-only parse/render ref; no BDR tests (Dipen 07:33)|inputs/*IIDIL*|
|15|Usha GST/26-27/81 25-11, 30.6730 kg @ 143,225; p1 no text, p2 has text (dup PDFs)|taxable 4,393,140.43; GST 3% 131,794.22; printed 4,524,935 (+0.35); GST 3%+TDS, TCS 0; p1 crate empty->AI extract|inputs/*USHA*81*|

Layout (spec; holdout-writer): tests/golden/ GC-01*..15.
old-bbds: 3 ident. pricing-golden-fixtures.json (src/references/; tip/packages/domain/{test-fixtures,test-independent/fixtures}/) .50 DOWN, 2/8 cases (±1000.50→±1000); correct to half-up before reuse.

## 4 Runnability
Windows C:\toolaah:
```
claude -p "cd C:\toolaah; pwsh -File tools\test-all.ps1; report exit + junit fails"
```
test-all.ps1 (Linux: tools/test-all.sh), fail if exit!=0:
```
docker compose -f compose.test.yml up -d --wait
cargo llvm-cov nextest --workspace --profile ci --fail-under-lines 80 --lcov --output-path target/llvm-cov/lcov.info
cargo llvm-cov report --html
tools/cov-hot --lcov target/llvm-cov/lcov.info --min 100
docker compose -f compose.test.yml down -v
```
Out: target/nextest/ci/junit.xml, target/llvm-cov/{lcov.info,html/}.
Prereqs: rust-toolchain.toml, llvm-tools-preview, nextest, llvm-cov, Docker. NFR-4: native cargo on Win; e2e Docker; fuzz Linux/WSL2 only. L/O/R: tools/test-ops.*
G-VPS (pre-build): same city, direct (tailscale ping/hping, no DERP); RTT p99<=40 ms; fio/pg_test_fsync p99<=10 ms under load. Pass: both p99 met.

Holdout: github.com/dlmandalia/toolaah-holdout (CI). After cov: $env:TOOLAAH_HOLDOUT or C:\toolaah-holdout->hidden-gate; JUnit target/holdout/junit.xml. Fail if absent.

## 5 HLD
R2b (03-hld-wa-path §1/§4; fake clock): task_deadline t0+57.85 s (cancel, abort providers, kill CLI; lease_until=now()); lease t0+62.85 s; sweeper 10 s (<=t0+72.85 s). Cancel before lease end. CAS take-over on expiry (attempt+1); 0 rows=dup-in-lease.
- AT-NFR-17-a: finish before 57.85 s->DONE, first result.
- AT-NFR-17-b: at 57.85 s aborted before 62.85 s; no further work.
- AT-NFR-17-c: lease expiry->sweeper reclaims <=10 s (CAS, attempt+1, or FAILED if attempts>=3).
- AT-NFR-17-d: live-lease dup->202, no re-run; 1 CAS winner; old attempt_id cannot commit.
