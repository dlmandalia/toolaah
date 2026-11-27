# Gates — no-excel-bullion
Writer: Lakshmana only. See `/workspace/kitchen/README.md` (Rules: no stage until PASS; GATE-PASS / GATE-FAIL). Record defects in the Notes section below.

Track: L   (S | M | L, picked by Lakshmana at intake; in doubt pick the bigger; up only, see ADR-004 Tracks)

| Gate | Stage | Artifact | Owner | Reviewers / Approver | Status | Evidence | Opened | Closed | Tokens |
|---|---|---|---|---|---|---|---|---|---|
| G1 | BRD | 01-brd.md | Narada | Dipen (via Hanuman) | PASS | t162u 2026-11-27 01:29 IST (Dipen: stick with BRD and PRD); 01-brd.md v0.10 | 2026-11-26 | 2026-11-27 | 0 |
| G2 | PRD + EARS reqs | 02-prd.md + 02-prd-channels.md | Bharata | Dipen (via Hanuman) | PASS | t162u 2026-11-27 01:29 IST; 02-prd.md v0.19 + 02-prd-channels.md (59/18 + 37/3 FR/NFR) | 2026-11-26 | 2026-11-27 | 0 |
| G3 | HLD + ADRs | 03-hld.md + decisions/ | Vishwakarma | Indrajit + Dipen | OPEN | | 2026-11-27 | |  |
| G4 | LLD + perf/memory budgets | 04-lld/ + tasks.md | Nila | Indrajit | BLOCKED (G3) | | | |  |
| G5 | Prototype | 05-prototype/ | Garuda | Dipen demo | N/A by trigger | | | |  |
| G6 | UX | 06-ux/ | Maya | Dipen | BLOCKED (G4). UI: team/client booking editor, buy/sell dashboard, login | | | |  |
| — | Dev ↔ QA | repo PRs + 07-test-plan.md | Shatrughna ↔ Sushena | — | BLOCKED (G6) | | | |  |
| G7 | Audit + perf sign-off | 08-audit/report-<ver>.md | Agastya + Indrajit | Indrajit | BLOCKED | | | |  |
| G8 | Docs + release | 09-release/ | Valmiki | Dipen go (via Hanuman) | BLOCKED (G7) | | | |  |

Support: Vibhishana (licences), Nala (skills), Jambavan (research).
See `/workspace/kitchen/README.md` (Rules: DONE).
See `/workspace/kitchen/README.md` (Rules: stalls).
Targets: Linux + Windows. See `/workspace/kitchen/decisions/ADR-001-java-support.md` (Status / Consequences: native-only, no managed runtimes).

## Notes / defects
- **Track L, picked 2026-11-26 by Lakshmana.** Reason: new product (own DB, core service, harness, UI, documents); replaces the live Bullion workbook. Per ADR-004 the track goes **up only, never down**; to go smaller, close and restart with a one-line reason here. Any doubt means the bigger track.
- Dipen go to start the spec: 2026-11-26 22:39 IST (via Hanuman), on `/workspace/bullion/no-excel-structure.md` v0.4 → v0.5. Answers of 22:39 / 22:40 are decided facts (D0–D12, G1 in structure §8.1); they are not re-asked. The few open blockers are in `open-questions.md`.
- Required section (Dipen 26-11 22:57): 03-hld.md and 04-lld.md MUST each contain a 'Request walkthrough' section for booking via WA and via UI (webhook -> parser/AI -> party match -> validation -> API endpoint + payload -> DB rows + events -> reply + timing), seeded from /workspace/bullion/walkthrough-booking.md. Gate FAIL if missing.
- Required (Dipen 22:58): deploy-anywhere Docker+Compose (NEB ADR-008): HLD names containers postgres(+standbys)/core/wa-bridge/ai-adapter, pinned digests, site.toml + per-site secret files (no env vars, ADR-008), healthchecks, named volumes, one compose for PC/standby/VM; Windows via WSL2.
- G4 trigger: RPO=0 (NEB ADR-006) -> kitchen-model-check required at G4 (stateright =0.31.0, vendored+lockfile; write, replica down, quorum, fence+promote, no async degrade). Indrajit reviews G4; Agastya reruns G7.
- G5 (prototype): runs only for a named risk. Candidate risks, to be named at G3 if still open: auto re-allot engine on real weights; adapting Dipen's UI (waits for him to share it). Until named: N/A by trigger.
- G6 (UX): runs, because a UI is touched (`UI:` tag above). Dipen's existing UI is the base; stack TBD after review. Dependency: Dipen shares the UI build.
- Proposal only so far: nothing built, nothing live changed. The live fast path (`/workspace/kitchen/fast-path-bullion/`) and wa-vm are untouched until the G8 cut-over plan is approved.
- Closed (PASS) rows need Tokens and an Evidence link (`tools/check_gates.py`). G4 PASS needs `tools/check_tasks.py` exit 0. G7 evidence adds `check_doc_drift.py`, `check_defects.py` output and the token ledger.
- Doc caps (ADR-004): BRD 4 KB, PRD 12 KB, HLD 12 KB, each LLD 8 KB, each ADR 8 KB.

- 2026-11-26 23:59 IST: G1+G2 reopened to merge old package (`/workspace/bullion/prev-factory/`, gap `/workspace/bullion/prev-vs-new-gap.md`). Conflicts: ours wins (Dipen via Hanuman). Caps unchanged (BRD 4 KB, PRD 12 KB); no annex workaround — compress. Defaults set by Hanuman are marked DEFAULT for Dipen to override at G2.
- 2026-11-27 01:34 IST: G1 PASS (01-brd.md v0.10) and G2 PASS (02-prd.md v0.19 + 02-prd-channels.md), approver Dipen, evidence t162u 01:29 IST. Tokens 0 (kitchen-bot docs, not metered). Narada is syncing BRD v0.11 (SC-3 hold dropped, AI chain, n vaults, FR-112..123). G3 OPEN, owner Vishwakarma, reviewers Indrajit + Dipen. Build target C:\toolaah (Dipen via Hanuman 01:30); no PC actions tonight.
- 2026-11-27 01:56 IST: G3 HLD Indrajit PASS (R2b, evidence _reviews/indrajit-g3-hld.md, 0 open). Dipen review pending; G3 stays OPEN until Dipen. G4 LLD (Nila) in progress, Indrajit FAIL so far; must adopt HLD F1/F5/F6.
- 2026-11-27 02:04 IST: G4 LLD W0+W1 PASS (Indrajit R2, evidence _reviews/indrajit-g4-lld.md, 0 B/M) with G7 conditions C1-C5 (UI save p99<=300 ms during 10 MB upload; n>=200/1000 samples; burst tests; hooks H-CLI/H-QWEN/H-TS/H-FSYNC/H-WSL). 5 minors to Nila/Vishwakarma. W2/W3 LLD later. Issues U0.1-U0.5 may be finalized; filing still waits G3 Dipen review.
- 2026-11-27 07:05–07:09 IST: Dipen final answers (via Hanuman). M1–M4 answered (M3 150169 = ambiguous, ask group; TDS base pre-GST confirmed; M4 locked OpenAI `gpt-6-luna` → Claude Haiku → local backup). Kitchen/factory human escalation: Dipen only, no deputy. Product FR-5 stays ANY WA-group member (07:09; 07:08 Dipen-only-approver reading withdrawn). PC 24x7+UPS yes; standby = Win Server 2022 VPS (07:07), specs pending. Factory pick confirmed: zazencodes software-factory-claude-code-v2; INSTALL HOLD lifted. Nala owns repo creation. Vault names still open (no `inputs/` yet).
- 2026-11-27 07:43 IST G4 W2+W3 R2: PASS conditional (Indrajit, _reviews/indrajit-g4-lld-w2w3.md). Open: R2-2..R2-5 minors + A27 conditions (Nila). R2-1 superseded: Dipen 07:50 (verified in Indrajit chat): 'Yes, drop PC #2 and use only the VPS.' Sync standby = VPS only; outage policy = block writes when VPS or link is down (RPO=0, 503 QUORUM_LOST, no degrade). LAN items HELD (build-start/_held/).
- 2026-11-27 07:55 IST **PRE-BUILD HARD GATE G-VPS (Dipen 07:50 VPS-only; Indrajit NFR-18/NFR-2):** U2.14 and U2.15 do NOT merge, and the W2 standby path is not enabled, until evidence shows: (1) VPS in the SAME CITY as the PC; (2) `tailscale ping` direct, no DERP; (3) RTT p99 <= 40 ms and VPS `pg_test_fsync` fsync p99 <= 10 ms, both measured UNDER LOAD (paced 10 MB upload + save burst), NFR-18 head-hold p99 <= 60 ms; (4) nested virt confirmed (Docker Engine in WSL2) or a separate Linux host approved by Dipen. Evidence in `evidence/U2.15/gvps.json`. Any miss: stop, Dipen decides (move VPS, or new site). W0/W1 are not blocked.
- 2026-11-27 08:02 IST **G4 W2+W3 = PASS** (Indrajit final 08:01, evidence `_reviews/indrajit-g4-lld-w2w3-r2.md`; R3-1..3 closed; Nila README v0.9). With G4 W0+W1 (02:04) the whole LLD is PASS. G7 conditions C1-C6 and **G-VPS** (above) stand. Issues re-synced to final LLD: 175 (W0 11, W1 111, W2 24, W3 29), check_owned_paths PASS.
