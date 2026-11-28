# U1.76 defects

First recorded 2026-11-27 against `origin/main` = `03e04de` (after U0.0, PR
#229). Re-checked 2026-11-28 against `origin/main` = `052152f` (after CR-002,
PR #246). Owner of every fix below: M00 / Lakshmana CR
(`04-lld/02-shared-files.md` section 1). None may be fixed on the U1.76
branch: the files are outside `owned_paths`. No `Cargo.toml` or `Cargo.lock`
was edited.

## (c) `toolaah-ports` / `toolaah-clock` wiring: resolved by CR-002, one test-only gap left

CR-002 made `contracts/{ports,types,clock}` workspace members and added
`toolaah-ports` and `toolaah-types` to `toolaah-ai-adapter/Cargo.toml`.
`toolaah-ports` re-exports `Clock`, `Mono`, `UtcTime` and `IstDate` from
`toolaah-clock`, so the provider builds against `toolaah_ports::{Clock, Mono,
AttemptOutcome}` (spec Req 3, 5, 8, 10). That unblocked the build.

The remaining gap only affects tests. `toolaah-clock` is not a direct
dependency (or dev-dependency) of `toolaah-ai-adapter`, and `toolaah-ports`
does not re-export `FakeClock`. So `tests/openai/support.rs` has its own
`FakeClock`, which implements `toolaah_ports::Clock` with the same semantics
as `toolaah_clock::FakeClock` (monotonic starts at 0 and moves only on
`advance`, which wakes due sleepers). To switch the tests to the shared fake,
add:

```toml
[dev-dependencies]
toolaah-clock = { workspace = true }
```

to `toolaah-ai-adapter/Cargo.toml` (plus the `Cargo.lock` update), or have
`toolaah-ports` re-export `FakeClock` behind its `mock` feature.

## (a) No TLS-capable HTTP client for a production transport

The crate has `hyper` (client, http1, http2) but no connector and no TLS, so
the real HTTPS transport to `https://api.openai.com/v1/responses` cannot ship.
U1.76 ships only the `Transport` trait; tests supply a fake. A change request
to M00 would add, for example: `hyper-util` (features `client-legacy`,
`http1`, `http2`, `tokio`), `hyper-rustls` (features `http1`, `http2`,
`ring`, `webpki-roots`), `rustls` and `http-body-util` (or `reqwest` with
`rustls-tls` instead of the hyper stack).

## (b) Chain trait not yet available

`toolaah-ai-adapter/src/chain/mod.rs` on `origin/main` (`052152f`) is still
the U0.9 stub ("owned by U1.74"). The provider trait (U1.74) is not on main,
so `openai_implements_port_against_mock` drives `OpenAiProvider::call`
directly instead of going through the trait. Nothing under `src/chain/` was
created or edited. When U1.74 lands, its trait can be implemented on
`OpenAiProvider` as a thin wrapper over `call`, with `kind()` = Cloud.
