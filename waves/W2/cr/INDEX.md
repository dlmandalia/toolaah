# W2 change requests (record)

U2.00 W2 integrator, 2026-12-10. This is a record only. It applies nothing:
no CR batch, no contract, manifest or code change. Each CR below was built
and merged by its own job (or landed directly where the row says so); this
file lists them.

A CR counts as W2 when it carries the `wave:2` label or changed a W2 unit's
files, whatever its merge date. Sources, read at `origin/main` =
`88bcb7bffb87220f0ae71198f828d057c3d0a2da` (`88bcb7bf`):

```
ls -d factory/jobs/*-cr-* factory/jobs/*follow-up*   # main checkout; job.json fields issue, pr, stage
gh issue list --state all --search 'CR- in:title' --json number,title,state,labels
gh pr view <n> --json state,mergeCommit,headRefName,mergedAt
gh pr diff <n> --name-only     # files changed, matched to the owned_paths of the W2 units' meta blocks
```

"W2 unit(s) changed" lists every W2 unit whose `owned_paths` (from its
```` ```meta ```` block) matches a file the PR changed, leaving out root
`Cargo.toml` and `Cargo.lock` (M00, shared). Broad globs count: U2.00q and
U2.00z own `crates/toolaah-core-bin/src/**` and `tests/**`, so any core-bin
change lists them. A `wave:2`-labelled CR that matches no W2 path says so.
Merge commit = GitHub's `mergeCommit`; "off first-parent; carried by `<sha>`"
has the meaning given in `waves/W2/queue.md`.

| CR id | job | PR (or merge-train commit) | merge commit | W2 unit(s) changed | what changed |
|---|---|---|---|---|---|
| CR-037 | 241-cr-037-u2-52 (issue #413) | #427 (fast-forward) | `b65f174f` | U2.52 | U2.52 EXTRA_BILLED event (M14+M38) |
| CR-039 | none (issue #438, label none) | none (landed directly; issue comment "Landed on main as c1fdd67") | `c1fdd673` | U2.01, U2.37 | M00 manifests: core-bin deps (U2.01 D1-D6) + toolaah-notes stub crate (U2.37) |
| CR-040 | 250-cr-040-u1-4 (issue #436) | #440 | `d05d177a` | (label `wave:2`; no W2 unit path) | U1.4 Idem::release_own (A27) on the M03 port + toolaah-idem impl |
| CR-041 | 251-cr-041-u1-21 (issue #437) | #441 | `83ff32d4` | (label `wave:2`; no W2 unit path) | U1.21/U1.22 M11 alloc-engine: public solve + impl AllocEngine, Bump-backed pins/FIFO |
| CR-042 | none (issue #467, label none) | none (landed directly; "Landed on main as 2ea4d76") | `2ea4d765` | U2.02-U2.06 (core-bin `Cargo.toml`, M00 on their behalf) | M00 manifests: core-bin deps for W2 wiring (U2.02-U2.06) |
| CR-043 | 253-cr-043-m38-contract (issue #468) | #486 (merge-train `factory/merge-train-20261204-165408`) | `312ff6ef` | U2.26 | M38 contract leftovers: errors 2009/2010, nullable note.settlement_id, public series seed |
| CR-044 | 254-cr-044-m11-alloc (issue #469) | #480 | `0c38184d` | (label `wave:2`; no W2 unit path) | M11 alloc-engine ceiling 100 -> 128 bars (D3 ruling, U2.17) |
| CR-045 | 255-cr-045-m25-router (issue #470) | #512 | `3a700722` | U2.00q, U2.00z, U2.01 | M25 router mounts all W0 resource routers + api port slots + missing routes |
| CR-046 | none (issue #483, label none) | none (landed directly; "Landed on main as 4ed0ac0") | `4ed0ac04` | U2.02 | allow(dead_code) on core-bin seed::spawn/wire (U2.02 clippy) |
| CR-047 | 256-cr-047-errors-2011 (issue #485) | #495 | `bcf3342c` | U2.00q, U2.00z, U2.46 | errors 2011/2012 (GATE_STILL_CLOSED, APPROVAL_REQUIRED) + core-bin toolaah-settings dep (U2.45) |
| CR-048 | 257-cr-048-m11-least (issue #487) | #521 (merge-train `factory/merge-train-20261204-234654`) | `d6a2165d` (off first-parent; carried by `890fd61c`) | U2.17 | M11 least_excess: exact bitset subset-sum DP (ADR-012-m11) |
| CR-049 | 264-cr-049-ports-routes (issue #497) | #525 | `75d59c04` (off first-parent; carried by `890fd61c`) | (label `wave:2`; no W2 unit path) | ports + routes for PATCH /bars/{id}, GET /allotments/impact, POST /deliveries |
| CR-051 | 272-cr-051-m00-m38 (issue #527) | #552 | `5a68d168` (off first-parent; carried by `f4e7bec4`) | U2.00q, U2.00z, U2.37, U2.46 | M00+M38: core-bin toolaah-notes dep + SQL NoteStore/SettleStore/Cutter (U2.28 D1/D2) |
| CR-052 | 273-cr-052-u2-15 (issue #533) | #550 | `a65405b1` (off first-parent; carried by `f4e7bec4`) | U2.15 | U2.15 G-PC evidence: `evidence/U2.15/gpc.json` + `ops/standby/gpc-probe.py` (G-VPS deferred) |
| CR-053 | 274-cr-053-m29-ai (issue #534) | #565 (merge-train `factory/merge-train-20261205-153629`) | `2b72ffae` | (label `wave:2`; no W2 unit path) | M29 ai-adapter: toolaah-clock dep, GET /healthz, real listener (U2.13 blocker 1) |
| CR-054 | 275-cr-054-m29-ai (issue #535) | #557 | `6f25b3fa` | (label `wave:2`; no W2 unit path) | M29 ai-adapter: ChainProvider for openai/claude/local, chain takes a permit (U2.13 blocker 2) |
| CR-055 | 276-cr-055-holdout-lane (issue #536) | #548 | `0dcea274` (off first-parent; carried by `f4e7bec4`) | (label `wave:2`; no W2 unit path) | holdout lane: widen CR-034 h13 allow-list for U2.56 (tests/e2e/cr_034_settle_stamp/tests.rs) |
| CR-057 | 284-cr-057-m29-ai (issue #573) | #583 (merge-train `factory/merge-train-20261206-042542`) | `a8ba6ddf` | (label `wave:2`; no W2 unit path) | M29 ai-adapter: OpenAI step via Codex CLI on the ChatGPT subscription (no API key) |
| CR-058 | 285-cr-058-m29-ai (issue #574) | #611 (merge-train `factory/merge-train-20261206-113206`) | `08757678` | (label `wave:2`; no W2 unit path) | M29 ai-adapter: Claude invocation that fits the 5.45 s cloud window (U2.13 #152 blocker) |
| CR-059 | 286-cr-059-host-reachable (issue #575) | #579 | `80697a2d` | (label `wave:2`; no W2 unit path) | Host-reachable native Qwen (no Docker, no elevation) (U2.13 #152 blocker) |
| CR-060 | 288-cr-060-m18-rework (issue #584) | #600 (merge-train `factory/merge-train-20261206-042542`) | `1b1ef9d7` | (label `wave:2`; no W2 unit path) | M18: rework CR-034/CR-035 for FR-163 net members (owner U1.41) |
| CR-061 | 289-cr-061-f8-delivery (issue #585) | #601 | `a44803b0` | U2.27, U2.44, U2.46, U2.47, U2.50 | F8: delivery_net slot in lock_order.txt (owner U2.50) |
| CR-062 | 290-cr-062-m26-consume (issue #586) | #640 | `314ed1bb` | U2.00q, U2.00z, U2.54 | M26: consume 0216 net pending term + working line (owner U2.54) |
| CR (U2.56 carry fence) | 310-cr-u2-56-carry (issue #635) (label `none`) | #657 | `f271c19e` | U2.56 | CR: U2.56 carry_settle_ask MSG_CLAIM_FENCE_SQL needs ::bigint cast on attempt_id (follow-up from U2.62 defect b) |
| CR-063 | 291-cr-063-0212-q2 (issue #587) | #644 | `c80de388` | U2.56, U2.62 | 0212 q2 net match + ask-expiry guard net_fix (owner U2.56) |
| CR-064 | 292-cr-064-m14-rework (issue #588) | #610 | `02238517` | U2.00q, U2.00z, U2.52, U2.53 | M14: rework CR-037 for nets; invoice_line.net_id (owner U2.52) |
| CR-064 follow-up | 309-cr-064-follow-up (issue #622) (label `none`) | #630 | `f6644f36` | U2.00q, U2.00z, U2.53 | CR-064 follow-up: wire-level test for refused() 500 mapping of InvoiceError::AmountOverflow / LineTarget (owner U2.53) |
| CR-065 | 293-cr-065-m23-fr (issue #589) | #609 | `3349ee66` | U2.60 | M23: FR-162 parse accepts the combined template (owner U2.60) |
| CR-066 | 294-cr-066-m32-m22 (issue #590) | #621 (merge-train `factory/merge-train-20261206-094404`) | `b78186bf` | (label `wave:2`; no W2 unit path) | M32/M22: render the netted working-line term (owner U2.55) |
| CR-067 | 301-cr-067-m10-receipts (issue #612) | #632 | `ad8cc8ef` | U2.00c | M10: receipts on Postgres (pending-receipt source, bar brand/supplier) + lazy StockService (U2.00c D-1/D-2; #508 follow-up) |
| CR-068 | 302-cr-068-m12-m16 (issue #613) | #626 | `01e9f5b8` | (label `wave:2`; no W2 unit path) | M12/M16: Postgres Ingest, Asks store, DO-to-invoice link (AllocService/DoService wiring; #508 follow-up) |
| CR-069 | 303-cr-069-m18-postgres (issue #614) | #625 (merge-train `factory/merge-train-20261206-113206`) | `08757678` | U2.00i | M18: Postgres ExtraShortStore and CarrySettleAskHook inputs (DeliveryService wiring; #508 follow-up) |
| CR-070 | 304-cr-070-m21-kind (issue #615) | #624 | `90a18638` | U2.00j | M21: kind-scoped outbox claim for the outbox and reallot workers (U2.00j; #508 follow-up, AC6) |
| CR-071 | 305-cr-071-m17-packsender (issue #616) | #631 | `e76f6574` | U2.00p | M17: PackSender impls email/WhatsApp/manual for VaultDelivery (U2.00h b; #508 follow-up) |
| CR-073 | 308-cr-073-pending-delivery (issue #619) (label `wave:3`) | #662 | `6e39dfe5` | U2.00q, U2.00z, U2.01, U2.08, U2.46, U2.54 | pending-delivery report route and WhatsApp wiring in core-bin (U2.54 defects b,c,d; U3.31 / #405; G7 needs the full route) |
| CR-074 | 311-cr-074-m29-native (issue #639) | #641 | `f3080606` | (label `wave:2`; no W2 unit path) | M29: native-host Qwen address in the ai-adapter (LOCAL_ADDR; U2.13a / #576 blocker 4) |
| CR-074 follow-up | 319-follow-up-cr-074 (issue #642) | #665 | `bc2d3d0f` | (label `wave:2`; no W2 unit path) | Follow-up CR-074: ops/qwen/README.md 'Not yet' section is stale |
| CR-075 | 312-cr-075-m10-ui (issue #648) | #652 | `9b777f94` | (label `wave:2`; no W2 unit path) | M10/UI: Receipts screen sends trade_id, brand and declared_weight (CR-067 contract; U1.99 follow-up) |
| CR-076 | 313-cr-076-m18-route (issue #649) | #655 | `a99ef993` | U2.00i, U2.62 | M18: route PgDelivery::handover through the v061 delivery-net flow, behind an off-by-default flag (U2.62 wiring) |
| CR-078 | 315-cr-078-make-postgresql (issue #653) | #661 | `2dd30195` | U2.00j, U2.00q | Make PostgreSQL integration tests opt-in for default CI; add a dedicated Ubuntu postgres:16 job (ruling-2218) |
| CR-079 | 316-cr-079-factory-checks (issue #663) | #666 | `fe59db36` | (label `wave:2`; no W2 unit path) | factory/checks.sh: TOOLAAH_TEST_PG_URL require-mode for pg-tests (CI of record) |
| CR-081 | 320-cr-081-grant-toolaah (issue #645) | #674 | `1acf6b4c` | (label `wave:2`; no W2 unit path) | Grant toolaah_app least-privilege on note (follow-up CR-063 (a); migration 0220) |
| CR-082 | 322-cr-082-do-to (issue #667) | #675 | `fac604f2` | U2.00f, U2.52 | DO-to-invoice link: one DO, one invoice; invoice_bar store; stamp invoice.do_id at pack (CR-068 defect b; migration 0221) |
| CR-083 | 323-cr-083-qwen-local (issue #668) | #673 | `c39706c4` | (label `wave:2`; no W2 unit path) | Qwen (local chain step) off by default for go-live (ADR-025) |
| CR-084 | none (issue #669; branch `factory/cr-084-job-concurrency`, no `factory/jobs/` record) | #670 | `25741301` | (label `wave:2`; no W2 unit path) | `factory/bin/job` concurrency: count only live runners |
| CR-085 | 324-cr-085-m06-units (issue #676) | #679 | `8086dec5` | (label `wave:2`; no W2 unit path) | M06 Units snapshot loader (critical path for U2.00q #617) |
| CR-086 | 325-cr-086-do-collector (issue #677) | #699 | `942db5ec` (off first-parent; carried by `d29aeeef`) | U2.00f | DO collector: per-DO authority letter, store per DO, rule 9 collector_mismatch (ADR-026; migration 0222) |
| CR-087 | 326-cr-087-do-rule (issue #678) | #700 | `2853b2e1` (off first-parent; carried by `107b9200`) | U2.00f | DO rule 8 blocks on bars/weight only; rupee mismatch is a non-blocking WARN (ADR-027; CR-082b) |
| CR-088 | 327-cr-088-stale-cr (issue #680) | #702 | `b2ba49dd` (off first-parent; carried by `107b9200`) | U2.62 | stale CR-063 delivery_net pg test fails on main after CR-081 grants toolaah_app SELECT on note |
| CR-089 | 328-cr-089-pending-delivery (issue #681) | #701 | `4ed1bf29` (off first-parent; carried by `ac7b1ebc`) | (label `wave:2`; no W2 unit path) | pending-delivery read on real PG disagrees with G7 tests (a16, g61_5); core-bin report route returns 500 |
| CR-090 | 329-cr-090-db-guard (issue #682) | #705 (fast-forward) | `709f8075` | (label `wave:2`; no W2 unit path) | DB guard against over-stamp of a net member (G-61-12; U3.32 defect D2) |
| CR-091 | 330-cr-091-toolaah-app (issue #684) | #706 | `5712ef4b` (off first-parent; carried by `107b9200`) | (label `wave:2`; no W2 unit path) | toolaah_app has no privilege on do_number, note_number, settlement (Agastya AC-01, blocker) |
| CR-092 | 348-cr-092-gate-runs (issue #683) | #750 | `1183ca7a` | U2.00a, U2.00b, U2.00c, U2.00d, U2.00e, U2.00f, U2.00g, U2.00h, U2.00i, U2.00q, U2.00z, U2.01, U2.02, U2.04, U2.06, U2.08, U2.09, U2.56, U2.62 | gate runs every postgres-feature suite in require mode (no silent SKIP db); start-after #680 #681 #682 |
| CR-093 | 333-cr-093-source-trust (issue #687) | #714 | `fd85f6e2` | U2.00q, U2.00z, U2.01, U2.45 | source trust and outbound-gate key (ADR-029; Agastya S-02, S-03); start-after #617 |
| CR-094 | 331-cr-094-do-pack (issue #685) | #707 | `ab02d80a` (off first-parent; carried by `107b9200`) | U2.00f | DO pack re-checks under the trade lock and writes audit events (ADR-030; AC-03, AC-15); start-after #677 #678 |
| CR-095 | 332-cr-095-adr-024 (issue #686) | #716 | `99394073` | U2.00f, U2.27, U2.44, U2.46, U2.47, U2.50, U2.52 | ADR-024 conformance: DO replay, error 2019, lock-order lint, DO number from invoice no (ADR-030; AC-05..08); start-after CR-094 |
| CR-096 | 334-cr-096-hidden-gate (issue #688) | #715 | `eff6d668` | (label `wave:2`; no W2 unit path) | hidden-gate CI workflow, fail closed (Sushena T-01) |
| CR-097 | 342-cr-097-tools-test (issue #689) | #728 | `1b79480c` | (label `wave:2`; no W2 unit path) | tools/test-all scripts, coverage gate, nextest ci profile (Sushena T-02); start-after CR-096 |
| CR-099 | 335-cr-099-core-bin (issue #691) | #727 | `2d39a7ca` | U2.00q, U2.00z, U2.18 | core-bin serves /status rss_bytes and hop histograms (Indrajit P2); start-after #617 |
| CR-100 | 344-cr-100-rest-idempotency (issue #692) | #732 | `8047828a` | (label `wave:2`; no W2 unit path) | REST idempotency replay on /dos, /trades, /stock/receipts (ADR-028; AC-04); start-after #617 #677 #678 |
| CR-101 | 336-cr-101-bind-compose (issue #693) | #712 | `3660ad29` | U2.14, U2.15 | bind compose ports to 127.0.0.1; Postgres scram only, no trust (Agastya S-01) |
| CR-102 | 337-cr-102-agastya-security (issue #694) | #713 (merge-train `factory/merge-train-20261208-230228`) | `a99a1a77` | (label `wave:2`; no W2 unit path) | Agastya security minors S-04..S-12 (batch); start-after #617 #677 #678 #684 #687 and CR-101 |
| CR-103 | 338-cr-103-do-series (issue #695) | #733 | `bd4d37db` | U2.00f | DO series per issuing (invoice) company; FY 1 April of the DO date (ADR-031 §1; AC-02); start-after #677 #678 #685 #686 |
| CR-104 | 345-cr-104-block-invoice (issue #696) | #743 | `90b132b6` | U2.47, U2.52 | block invoice replacement until the issued DO is reissued (ADR-031 §2 option A; AC-14); start-after #686 |
| CR-105 | 346-cr-105-payable-equals (issue #697) | #742 | `f4dff799` | U2.42 | payable equals printed invoice grand total; WARN above ₹1, no block (ADR-031 §3); start-after #686 |
| CR-106 | 347-cr-106-allotment-keeps (issue #698) | #734 | `9e3ac15b` | U2.00d | allotment keeps a 128-bar window; narrow-by-lot message; log every cap hit (ADR-031 §4) |
| CR-107 | 339-cr-107-do-screen (issue #708) | #718 | `3e4191f6` | U2.00f | DO screen shows both rule-8 warnings; a missing rate returns a warning (ADR-027 amendment, G7 feeder) |
| CR-108 | 340-cr-108-m03-postgres (issue #709) | #719 | `581a9736` | U2.00q, U2.00z, U2.01, U2.04, U2.08, U2.46 | M03 Postgres ClaimStore (Idem, ADR-028) + TradeService wiring + trade_reader/trade_events seams (U2.00q open items; G7) |
| CR-109 | 341-cr-109-m07-pricing (issue #710) | #717 | `9b66f2e4` | U2.00q, U2.00z, U2.04 | M07 Pricing port implementation and wiring (U2.00q open item; G7) |
| CR-110 | 343-cr-110-port-wire (issue #711) | #729 | `69d04178` | U2.00q, U2.00z, U2.01, U2.05, U2.06 | port wire_stock_alloc and wire_docs tests to the PgConnector boot, un-ignore (U2.00q open items; G7) |
| CR-111 | 353-cr-111-bind-check (issue #735) (label `wave:3`) | #747 | `d7611f65` | U2.14 | bind-check.sh rejects include directives and -c listen_addresses overrides (CR-101 follow-up; start-after #693) |
| CR-112 | 354-cr-112-update-or (issue #736) (label `wave:3`) | #749 | `ffd390e3` | U2.14 | update or retire evidence/U2.14/check.sh (asserts pre-CR-101 bind rules; start-after #693) |
| CR-113 | 355-cr-113-runbook-script (issue #737) (label `wave:3`) | #748 | `8b177183` | U2.15 | runbook + script for host-side tailnet forward of 8080/5432 before the VPS standby (docs/script only; start-after #693) |
| CR-114 | 349-cr-114-wa-idem (issue #738) (label `wave:3`) | #745 | `68d3077c` | U2.00q, U2.00z, U2.08 | WA Idem over msg_claim (U2.00q open row; start-after #709) |
| CR-115 | 350-cr-115-api-seams (issue #739) (label `wave:3`) | #746 | `4d84795c` | U2.00b, U2.00q, U2.00z, U2.01, U2.04 | api seams trade_reader/trade_events over Postgres; un-ignore wire_trades tests (U2.00q open row; start-after #709) |
| CR-116 | 352-cr-116-invoiceapi-impl (issue #740) (label `wave:3`) | #751 | `88bcb7bf` | U2.00q, U2.00z, U2.01, U2.52, U2.53 | InvoiceApi impl over docs::invoice::txn and /v1/invoices mount (U2.00q open row; start-after #696) |
| CR-117 | 351-cr-117-pgdb-writes (issue #741) (label `wave:3`) | #744 (merge-train `factory/merge-train-20261210-124221`) | `e01c26f7` | U2.00q, U2.00z, U2.04, U2.06 | PgDb::writes() accessor; move PartyService/DocStore to the writes pool (U2.00q open row) |

Merged, but the issue stays open with work not delivered:
- CR-100 (#692), PR #732 `8047828a`: library part only (`IdemService::claim_rest`); REST replay on routes (item 2) and item 3 not delivered (merger comment on #692, 2026-12-09).
- CR-102 (#694), PR #713 `a99a1a77`: first slice S-04 only (intake ACCEPT comment, 2026-12-07); the rest is filed as #720-#726.

Not merged:
- CR-098 (#690, `wave:2`), job `356-cr-098-ci-runs`: `stage: build`, `pr: null`. The factory marked it needs-human on 2026-12-10 16:45 UTC (adding a CI job breaks `toolaah-core-bin` `scaffold::at_nfr_4_a`).
- CR-032 (#401, issue `OPEN`, no label), job `232-cr-032-contracts-v1`: `stage: rejected`, `pr: null`. Intake REJECT: its contracts-v1.4 files land through U2.50 (row 67 of `waves/W2/queue.md`).
- Open `wave:2` follow-up issues with no job yet: #703, #704 (CR-088), #720-#726 (CR-102), #730, #731 (CR-099). `waves/W2/close.md` item 1 lists them with owners.

Not W2 (left out of the table):
- W1 CRs, already in `waves/W1/cr/INDEX.md`: CR-031 (#409), CR-033 (#407), CR-034 (#408, #424), CR-035 (#423), CR-036 (#421), CR-038 (#422) and the CR-034 follow-up (#426). Their files match W1 units only (`#426` touches `Cargo.lock`, excluded above).
- `wave:3` CRs whose files match no W2 unit's `owned_paths`: CR-056 (#597 `641d4040`, M26 toolaah-read), CR-072 (#629 `7bab3603`, grants SQL), CR-077 (#656 `cbcab7d0`, U4.01a packaging) and CR-080 (#671 `648d3cb7`, CR-077 follow-up).
