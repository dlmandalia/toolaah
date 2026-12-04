# U2.13 defects (missing providers, images and wiring)

Recorded per ruling 2101 (Lakshmana for Dipen, 04-12 21:01 IST), item 4: when a provider or a
digest-pinned image is missing, record it here and keep the live smoke red; do not stub the chain.
Checked on `origin/main` 75d59c0 (U2.08 merged). The live smoke (AC 4-8) stays red until all
of these are closed.

## 1. No digest-pinned images (U2.14, #154)

`deploy/compose.yaml` pins `toolaah-ai-adapter` and `toolaah-qwen` to
`@sha256:0000000000000000000000000000000000000000000000000000000000000000`. That is not a pin
(ADR-008), and no `toolaah-*` image exists on the PC (`docker images` lists none), so
`docker compose -p toolaah -f deploy/compose.yaml --profile primary up` cannot start them.
`deploy/` belongs to U2.14 and is not edited here; no digest is invented.

## 2. Adapter port not published on the host loopback (U2.14, #154)

`deploy/compose.yaml` publishes no port for `toolaah-ai-adapter`, and `deploy/site/pc/site.toml`
`[ai_adapter] url = "http://toolaah-ai-adapter:8080"` is the in-Compose name. The smoke now runs
on the host and reads its own URL (`ops/smoke/ai-chain.toml` or `--config`, default
`http://localhost:8080`), so it works against Compose once U2.14 publishes the adapter on
`127.0.0.1:8080`, or on another loopback port named in that config file.

## 3. No provider implements the chain's provider trait (U1.73-U1.75 / adapter owners)

`toolaah-ai-adapter/src/chain/mod.rs` runs steps through `trait ChainProvider`, but no type in
`src/**` implements it: `openai::OpenAiProvider`, `claude::ClaudeProvider` and
`local::LocalProvider` each have their own call API, and only the test fakes in
`tests/chain/support.rs` implement `ChainProvider`. A `ChainAdapter` built today has no
`openai:gpt-6-luna`, `claude:haiku` or `local` provider, so every `/v1/extract` gives 422
`unknown provider`. Adding those impls is provider/chain work, which the ruling excludes.

## 4. Permits and the attempt_id fence are not in the chain (U1.75)

`src/permits/mod.rs` has `Permits::acquire` (cloud 2 / local 1, fence by `claim_key`), but
`ChainAdapter` never calls it (`chain/mod.rs:169`: "U1.75: the permit wait goes here"). Cases
(d) `busy`, (e) `local:busy` and (f) `fenced` cannot pass until it is wired.

## 5. The listener exception cannot be done in `lib.rs`/`main.rs` alone

The ruling allows editing `toolaah-ai-adapter/src/lib.rs` and `src/main.rs` only to wire
`http::router` to a listener on the host-reachable URL. Two things stop that inside those files:

- `http::router` needs an `Arc<dyn AiAdapter>`. The only real one is `chain::ChainAdapter`,
  whose `new` needs an `Arc<dyn Clock>`. The real clock is `toolaah_clock::SystemClock`, and
  `toolaah-clock` is only a `[dev-dependencies]` entry of `toolaah-ai-adapter/Cargo.toml`, so the
  binary cannot name it. `toolaah_ports` re-exports the `Clock` trait, not `SystemClock`.
  Changing `Cargo.toml` is outside the ruling and spec Req 1. A clock written in `lib.rs` would
  have to read system time directly, which the root `clippy.toml` time ban forbids.
- `http::router` serves only `POST /v1/extract`. There is no `GET /healthz`, which both the
  smoke's skip rule and `deploy/healthchecks/check-toolaah-ai-adapter.sh` need. Adding it is a
  `src/http/**` change, which the ruling excludes.

Even if both were allowed, defects 3 and 4 would still keep every live case red. So `lib.rs` and
`main.rs` are not changed in this round. To close it, a human decides one of:
(a) allow `toolaah-clock` in the adapter's `[dependencies]` (`Cargo.lock` already lists it for the
crate) and a `/healthz` route, or (b) leave the listener to the adapter owner with defects 3-4.

## 6. Live evidence not produced

Because of 1-5, there is no adapter for the smoke to reach on Linux or Windows. Both re-runs end
in `SKIP U2.13 ai-chain smoke: GET http://localhost:8080/healthz ...`, so `red.log`,
`linux-U2.13.log`, `windows-U2.13.log`, `calls-linux.csv` and `calls-windows.csv` are not
written. No skip run is passed off as live evidence.
