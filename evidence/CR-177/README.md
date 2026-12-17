# CR-177 (D-657): WA file path live: GOWA media to a sha256 `media_ref`, core upload route, `InboundFlow` file path

## Run
- Commit: `45132e52` on `factory/417-cr-177-d-657` (base `origin/main` `ecdf0215`).
- Host: WSL2 Ubuntu 24.04 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2`), Docker 29.1.3. Started 2026-12-17T15:52:52Z.
- Command: `bash evidence/CR-177/run.sh "$PWD" > /tmp/417/run.log 2>&1`, copied here as `run.log`. The script is modelled on `evidence/CR-176/run.sh`. It:
  - takes `flock /home/dipen/.toolaah-factory/live-u322.lock`;
  - runs `bash tests/stack-secrets.sh` and `bash deploy/images/test/build.sh` (build exit 0);
  - edits `compose.test.yml` for the run only: `name: toolaah-cr177`, and the two lines that publish `127.0.0.1:55432` removed. `ss -ltn | grep -c ':55432 '` printed `0`;
  - runs `docker compose -p toolaah-cr177 -f compose.test.yml --profile full up -d --wait` (exit 0).
- **Wired tests on the quorum Postgres.** `TOOLAAH_REQUIRE_PG=1 cargo test --locked -p toolaah-core-bin --test wire_wa_media --test wire_wa_flow` ran against the scratch `toolaah-postgres` (its `vps` sync standby gives `Db::tx` its quorum), as the superuser, URL masked. Result: `wire_wa_flow` 18 passed, `wire_wa_media` 6 passed, `SKIP db lines: 0`.
- **Logs and teardown.** The core, bridge, ai-adapter and stub logs were captured before `docker compose -p toolaah-cr177 ... down -v` (`down exit: 0`). `git checkout -- compose.test.yml` then ran from the trap, `git status --porcelain -- compose.test.yml` printed nothing, and `docker compose -p toolaah-cr177 ps -a` listed no container.

## Results
**Live run: 220 PDF file messages.** Each one is a `POST /test/webhook` with a `payload` in the real flat GOWA shape, a unique `payload.id` and `document.path` `statics/media/packing_list.pdf`. t0 is the stub's answer `t0`; the reply time is the `received_at` of the `/test/sends` text whose `reply_message_id` is that id.

| Measure | Value |
|---|---|
| n (posted / replied / missing) | 220 / 220 / 0 |
| p50 | 106 ms |
| p95 | 137 ms (target <= 15 000 ms: met) |
| max / min | 144 ms / 59 ms |
| Replies equal to `File read: packing list, 3 bars. Checks passed.` | 220 of 220 |
| Claims | 220 `DONE`, HTTP 200 |

**Each shipped media webhook fixture, once:**

| Fixture | Reply |
|---|---|
| `inbound_document_pdf` | `File read: packing list, 3 bars. Checks passed.` |
| `inbound_image`, `inbound_image_caption` | the VALIDATION note: a photo goes to the AI, and the stack has no `ai.chain.doc_extract` Settings (defects row 4) |
| `inbound_document_xlsx` | the VALIDATION note plus the Path B lines (`bar CR177-0001: not in stock`, `... unknown party Ramesh Jewellers`, ...): nothing saved (defects row 8) |
| `inbound_document_url_only` | the VALIDATION note: `media_ref` `unavailable`, nothing fetched |

**Store and writes after the run.** Three `asset` rows, all `COMPLETE` with the sniffed mime (PDF 761 B, xlsx 2909 B, JPEG 631 B, one chunk each): the 220 PDF uploads are one content-addressed asset. `allocation`, `event`, `receipt` and `doc_version` all hold 0 rows. The bridge logged 0 `media_upload_failed` events, and its local media dir was empty at the end (every uploaded file deleted).

**Stub media route.** `GET /statics/media/packing_list.pdf` → `200 application/pdf`, `allotment.xlsx` → `200` xlsx, `photo.jpeg` → `200 image/jpeg`, `..%2fREADME.md` → `404`.

**U3.02a driver.** `tests/e2e/latency/code_file/real_clock.rs:185` still answers `DriveError::Unsupported(other)` for the file path, so it gives no file n or p95 (defects row 6).

## An earlier run on this branch
The first live run (commit `89cf950c`) answered every bridge upload 500 and every file message with the VALIDATION note. `app.rs` mounts the media router with `route_service` under the same `{sha256}` pattern, so the handler's one-value `Path` extractor saw two captures. The handler now reads `{sha256}` from the URI, `cr177_media_route_checks_as_mounted` covers the mounted route, and this run is on the fixed commit.

## Files
- `run.sh`: the run script.
- `run.log`: the full run output.
- `toolaah-core.log`, `toolaah-wa-bridge.log`, `toolaah-ai-adapter.log` (empty: the ai-adapter logs nothing, as in CR-176), `toolaah-gowa-stub.log`: container logs captured before `down -v`.
- `defects.md`: what is still open, and who owns it.
