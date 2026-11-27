# ADR-013: Product code in Rust; C++23 rejected; managed runtimes only at the fixed edges
Status: accepted (Lakshmana 27-Nov IST). Reviewers remain Indrajit + Dipen at G3.
Date: 2026-11-27 (IST) · Stage: G3 · Product: toolaah · Decider: Vishwakarma

## Context
Dipen's kitchen prefs: native low-latency code, no managed runtimes in the product (no JVM/.NET/Go/Python; kitchen ADR-001-java-support REJECTED Java), excellent memory management. The HLD brief asks to decide C++23 vs Rust for our own code. Already fixed: NFR-5 "core in native Rust, no managed runtime; Node WA edge only"; ADR-003 Rust (axum + sqlx); ADR-002 PostgreSQL; ADR-008 GOWA stays on wa-vm; FR-13 uses Codex CLI and Claude Code CLI; Dipen's UI is React/Vite.

## Decision
- **Rust (stable, edition 2024) for all product code we write:** core, ai-adapter, parsers (untrusted WA text, PDF/xlsx), alloc engine, renderers (Typst lib, rust_xlsxwriter), ops tools. No `unsafe` outside vetted deps; `#![forbid(unsafe_code)]` per crate.
- **C++23 rejected** for our code: NFR-5 already says Rust; memory safety matters for untrusted-input parsers; one toolchain (cargo) on Linux + Windows; builder sessions are more reliable in Rust; no hot path needs C++ (load is < 5,000 writes/day). C++ stays where it is a dependency (llama.cpp for Qwen).
- **Memory:** fixed-point integers (no floats for money/qty), bounded pools and channels, blocking pool of 2 for render/parse, 10 MB upload cap, streaming bodies, 1 GB container limit for core (NFR-19); RSS measured in shadow.
- **Allowed non-Rust runtimes (tension, accepted):** Node in wa-bridge on wa-vm (NFR-5); Node inside the ai-adapter image only to run Claude Code CLI as a killable subprocess (FR-13); GOWA (Go) on wa-vm (existing, ADR-008); PostgreSQL (C); llama.cpp (C++). Node at UI build time only; the UI ships as static files served by core. Python only in kitchen CI tools, never in an image.

## Consequences
- None of the managed runtimes sits in the core process or on the DB write path; a Node/Go crash cannot corrupt the ledger.
- Tension with Dipen's "no Go/managed runtimes": GOWA (Go) and two Node uses remain. Replacing GOWA with a Rust WA client is possible later; not v1 (session risk). Dipen to confirm.
- CI adds a dependency audit (no JVM/.NET/Python in images; Node only in `toolaah-wa-bridge` and `toolaah-ai-adapter`).
- Rejected: C++23 core; Go or Node for core services; Python for parsing or AI glue.

## Note (Vishwakarma G3 v0.2, 27-Nov IST)
Blocking pool is now 3 permits, 1 reserved for the alloc solver (ADR-017, Indrajit #13). Decision otherwise unchanged.

## Note (Vishwakarma R2c, 27-Nov IST)
PDF text (FR-63, F15): `pdf-extract` or `lopdf` (MIT or Apache-2.0) in the M28 ingest worker. No poppler/pdftotext in any image. Vibhishana to confirm the licence.
