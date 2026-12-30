# CR-209 evidence: WhatsApp bridge production entry, prod image and sends-off default

Issue #973 (closes #798). FR-41: WhatsApp sends are off (shadow mode) unless `[wa]
outbound_enabled = true`.

## Logs

| File | What it proves |
|---|---|
| `linux.log` | On Linux (WSL2 ext4, node 22): `npm ci && npm test` in `toolaah-wa-bridge` (268 tests, 0 fail), including the `prod_config`, `shadow_store`, `live shadow`, `prod (a/b/c/e)`, prod start-up error and `prod_build` tests; `npm run build:prod && ls dist` (`prod.js`, no `main.js`, no `fake/`) and `grep -c "new FakeClock" dist/prod.js` = `0`; the Dockerfile `build:prod` / `ENTRYPOINT` lines; `bash deploy/site/common/test.sh` (all PASS, with `site_common_wa_table`); `check_site.py` on the four `[wa]` fixtures (exit 0, 6, 7, 8); `cargo test -p toolaah-settings`, `cargo test -p toolaah-core-bin --test config` and `cargo test -p toolaah-api codegen_fixtures` (with `regen_is_clean`); an empty diff for the checked-in site files and `deploy/compose.yaml`; no `process.env` in `toolaah-wa-bridge/src`. |
| `windows.log` | On Windows (node.exe 24 on the same host, from a `git archive` copy on `C:`): `npm ci && npm test` in `toolaah-wa-bridge`, 267 pass, 0 fail, 1 skip (the existing SIGTERM test, skipped on win32). The prod tests stop the process with SIGKILL on win32. |

No log holds a token, a real number or a real JID: the tests use dummy tokens and the
placeholder JIDs `120363000000000000@g.us` and `919800000001@s.whatsapp.net`, and run only
against loopback fakes.

## Cases and tests

| Case | Test (file) |
|---|---|
| (a) ready line, `GET /healthz` 200, 405 / 404 routes, no `new FakeClock` in `prod.js`, no token in the output | `prod (a): …` (`toolaah-wa-bridge/tests/serve/prod.test.ts`) |
| (b) sends off by default: group and DM inbound reach core, 0 GOWA requests, ids in `shadow_suppressed.log`, no ack | `prod (b): …` (same file); `live shadow: outboundEnabled omitted …` (`src/live/live.test.ts`, also the 👀 and the 45 s holding reply) |
| (c) `outbound_enabled = true`: one 👀 reaction, one `/send/message`, the ack | `prod (c): …` (same file) |
| (d) `build:prod` keeps `dist/prod.js` and drops `dist/main.js` and `dist/fake`; the Dockerfile uses `build:prod` and `dist/prod.js` | `build:prod output has no dist/fake …`, `the production Dockerfile builds with build:prod …` (`test/fake/prod_build.test.ts`) |
| (e) rows suppressed in shadow mode are never sent after a restart with sends on; a new row is; `shadow_skipped` | `prod (e): …` (`tests/serve/prod.test.ts`); `live shadow: a logged row is never sent after sends are turned on …` (`src/live/live.test.ts`) |
| (f) start-up errors exit 2 with no socket: no `--config`, a missing `[wa]` key, an unknown `[wa]` key; `outbound_enabled = "true"` stays shadow | `prod: no --config …`, `prod: a [wa] with no core_url …`, `prod: a [wa] with an extra key …`, `prod: outbound_enabled = "true" …` (`tests/serve/prod.test.ts`) |
| `[wa]` config parsing | `prod_config: …` (`test/prod_config.test.ts`) |
| durable shadow log (fsync before resolve, reopen, torn line, failed write) | `shadow_store: …` (`test/live/shadow_store.test.ts`); fail-closed on a failed write: `live shadow: a failed log write …` |
| `[wa]` in the Rust loaders | `site_config_loads_a_full_wa_table`, `site_config_rejects_bad_wa_keys` (`crates/toolaah-settings/tests/site_config/`); `config_validates_wa_and_ignores_it` (`crates/toolaah-core-bin/tests/config.rs`) |
| `[wa]` in `check_site.py` | `site_common_wa_table` (`deploy/site/common/test.sh`) |
