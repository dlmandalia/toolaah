# U1.76 defects

Recorded 2026-11-27 against `origin/main` = `03e04de` (after U0.0, PR #229).
Owner of every fix below: M00 / Lakshmana CR (`04-lld/02-shared-files.md`
section 1). None may be fixed on the U1.76 branch: the files are outside
`owned_paths`.

## (c) `toolaah-ports` / `toolaah-clock` not wired (blocks U1.76)

`toolaah-ai-adapter/Cargo.toml` has only `axum`, `hyper`, `serde`,
`serde_json`, `sha2`, `tokio` (plus dev `async-trait`, `mockall`). Root
`Cargo.toml` still has `exclude = ["ops/model-check", "contracts"]`. Without
these crates the provider cannot return `toolaah_ports::AttemptOutcome`, take
an `Arc<dyn toolaah_clock::Clock>` or test with `FakeClock` (spec Req 3, 5,
8, 10, 13). No `Cargo.toml` or `Cargo.lock` was edited.

Missing lines in `toolaah-ai-adapter/Cargo.toml`:

```toml
[dependencies]
toolaah-ports = { path = "../contracts/ports" }
toolaah-clock = { path = "../contracts/clock" }
```

plus the matching `Cargo.lock` update, and (if the workspace needs it) taking
`contracts/*` out of the root `exclude` / into `members`.

## (a) No TLS-capable HTTP client for a production transport

The crate has `hyper` (client, http1, http2) but no connector and no TLS, so
the real HTTPS transport to `https://api.openai.com/v1/responses` cannot ship.
A change request to M00 would add, for example: `hyper-util` (features
`client-legacy`, `http1`, `http2`, `tokio`), `hyper-rustls` (features
`http1`, `http2`, `ring`, `webpki-roots`), `rustls` and `http-body-util`
(or `reqwest` with `rustls-tls` instead of the hyper stack).

## (b) Chain trait not yet available

`toolaah-ai-adapter/src/chain/mod.rs` on `origin/main` is still the U0.9 stub
("owned by U1.74"). The provider trait (U1.74) is not on main, so
`openai_implements_port_against_mock` cannot drive the provider through it.
Nothing under `src/chain/` was created or edited.
