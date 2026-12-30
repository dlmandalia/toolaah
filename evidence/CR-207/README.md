# CR-207 evidence: built UI served from core, Shell with a live Overview

Every log here is captured from a real run (header: command, exit code, timestamp, OS).

## linux.log (WSL2, Linux 6.6.87.2-microsoft-standard-WSL2)

| Command | Result |
| --- | --- |
| `cargo test -p toolaah-api --locked` | exit 0; every target passes, including the new `ui` target (16 tests) and the unchanged `router`, `edge_read`, `source_trust`, `trades` and other targets |
| `cargo build -p toolaah-core-bin --locked` | exit 0; core-bin compiles against the unchanged `router(state)` signature |
| `cd toolaah-ui && npm test` | exit 0; includes `src/App.test.tsx` (Shell nav, live Overview rows with `limit=200` and `X-Source: ui`, 500 alert with Retry) and `tests/dashboard/dashboard_live_loader.test.ts` |
| `cd toolaah-ui && npm run build && cat dist/index.html` | exit 0; `index.html` loads `/assets/index-*.js` and `/assets/index-*.css` |
| `bash deploy/images/test.sh` | exit 0; PASS lines only (AT-NFR-20-a, AT-NFR-5-a, images_*) |
| `grep -rn 'toolaah-ui skeleton' toolaah-ui/src` | no match |
| `grep -niE 'node\|npm\|^\s*(env\|arg)\b\|latest' deploy/images/toolaah-core/Dockerfile` | no match |
| `grep -n 'COPY toolaah-ui/dist /usr/local/share/toolaah-ui' deploy/images/toolaah-core/Dockerfile` | line 23, in the final stage |
| `git diff --name-only origin/main HEAD -- Cargo.toml Cargo.lock crates/toolaah-api/Cargo.toml <existing test targets> toolaah-ui/src/shell crates/toolaah-core-bin` | empty |
| `git diff --name-only origin/main HEAD` | only owned paths |

## docker.log

The UI is built first (`npm ci && npm run build` in `toolaah-ui/`), then
`docker build -f deploy/images/toolaah-core/Dockerfile .` from a clean
`git archive` of the branch. The build passes. The image has
`/usr/local/share/toolaah-ui/{index.html,assets/*}` world-readable (so UID
65532 can read them), `User=65532:65532`, the unchanged entrypoint and no added env.

`curl -i http://localhost:<port>/` against the container was **not run**: the
image needs `--config <site.toml>` and the Postgres/replica stack
(`compose.test.yml --profile full`), and bringing that stack up would clash
with other jobs' stacks on the shared ports. `docker run` with no config exits
with the usage line (logged). The live HTTP check below covers the same router.

## live-router.log

`toolaah_api::router::router_with_ui` served over real HTTP (`axum::serve` on
127.0.0.1:5610) by a throwaway harness outside the repo, over the built
`toolaah-ui/dist`, with a `MockRead` answering one synthetic dashboard row.
`curl` shows: `/` and `/bookings/42` give 200 `text/html` index; HEAD `/` gives
the same headers with no body; the JS and CSS bundles give 200 with
`text/javascript` / `text/css` and `nosniff`; `/assets/missing.js` gives 404;
traversal attempts give 400; POST `/` gives 405 with `Allow: GET, HEAD`;
`/v1/dashboard?limit=200` gives the JSON page; `/v1/login` stays the edge 404
with no `nosniff`; `/healthz` and `/v1/healthz` give 200.

## windows.log (Windows host)

Run from PowerShell 5.1 on the Windows host (Microsoft Windows NT
10.0.26300.0) over a `git archive` of the branch:

| Command | Result |
| --- | --- |
| `npm ci` (in `toolaah-ui/`) | exit 0 |
| `npm test` | exit 0; 46 files, 455 tests pass |
| `npm run build` | exit 0 |
| `cargo +stable-x86_64-pc-windows-gnu test -p toolaah-api --locked` | exit 101: **environment, not code**. The host cannot link Rust: the MSVC toolchain has no `link.exe` (no Visual C++ Build Tools) and the GNU toolchain has no `dlltool.exe`. It fails compiling third-party build scripts (`proc-macro2`, `windows-sys`) before any toolaah crate. The same gap is recorded for the Windows host in `evidence/xos-win/windows.log`. |

So the Rust side has Linux evidence only. The UI side passes on both. When
the toolaah-api tests run on Windows, the `#[cfg(unix)]` symlink test is
skipped; the traversal tests reject a `:` segment, so a drive letter path is
answered with 400.
