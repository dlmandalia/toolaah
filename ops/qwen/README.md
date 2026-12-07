# Native loopback-only Qwen (CR-059)

A user-level llama.cpp `llama-server` running Qwen 3.5 4B Q4 on this PC, bound to
`127.0.0.1` only, so the ai-adapter's local provider (M29, `toolaah-ai-adapter/src/local/`)
has a real server to call.

## Why

U2.13 cases (c) and (e) need a local Qwen the adapter can reach. The `toolaah-qwen` image in
`deploy/compose.yaml` stays a placeholder until U4.01, and this path uses no Docker. So the
server runs natively, as the current user, with no elevation, no service, no PATH or registry
change and no install into system directories.

## Files

| File | What it is |
|---|---|
| `ops/qwen/qwen.toml` | The URL for the scripts and the live test: `[local] url = "http://127.0.0.1:18091"`, `model = "qwen3.5-4b"`. The adapter binary does not read it; its native fallback `127.0.0.1:18091` is a separate constant in `toolaah-ai-adapter/src/local/addr.rs`. If you move the server to another port, also set `TOOLAAH_QWEN_ADDR=127.0.0.1:<port>` for the binary. |
| `ops/qwen/qwen.sh` | Linux / WSL2 script (bash). |
| `ops/qwen/qwen.ps1` | Windows script (Windows PowerShell 5.1 or pwsh 7). |

## Place the binary and the weights (by hand, no admin)

The scripts never download anything. Put the files under your own user data dir:

| | Linux / WSL2 | Windows |
|---|---|---|
| Data dir | `${XDG_DATA_HOME:-$HOME/.local/share}/toolaah/qwen/` | `%LOCALAPPDATA%\toolaah\qwen\` |
| Binary | `bin/llama-server` | `bin\llama-server.exe` |
| Model | `models/qwen3.5-4b-q4_k_m.gguf` | `models\qwen3.5-4b-q4_k_m.gguf` |

1. From the llama.cpp GitHub releases, take release **`b12808`** (the same build as
   `deploy/images/README.md` pins): the x64 CPU build for your OS (Ubuntu for Linux/WSL2, Windows for Windows).
   Unpack the archive into the `bin` folder above, so `llama-server` (or `llama-server.exe`)
   and its libraries sit side by side. On Linux run `chmod +x bin/llama-server`.
2. Get the Qwen 3.5 4B instruct GGUF at **Q4_K_M** and save it as
   `models/qwen3.5-4b-q4_k_m.gguf`.
3. Both folders are in your home profile, so no admin rights are needed. Other paths work too:
   pass `--bin` / `--model` (`-Bin` / `-Model` on Windows).

## Commands

Run from the repo root. Each OS runs its own server on its own loopback; WSL2 and Windows do
not share it.

| | Linux / WSL2 | Windows |
|---|---|---|
| Start | `bash ops/qwen/qwen.sh start` | `powershell -ExecutionPolicy Bypass -File ops\qwen\qwen.ps1 start` |
| Health | `bash ops/qwen/qwen.sh health` | `powershell -ExecutionPolicy Bypass -File ops\qwen\qwen.ps1 health` |
| Stop | `bash ops/qwen/qwen.sh stop` | `powershell -ExecutionPolicy Bypass -File ops\qwen\qwen.ps1 stop` |
| Check | `bash ops/qwen/qwen.sh check` | `powershell -ExecutionPolicy Bypass -File ops\qwen\qwen.ps1 check` |

`-ExecutionPolicy Bypass` applies to that one process only; it changes no system setting.
`pwsh -File ...` works the same.

Flags (same on both; Windows spells them `-Bin`, `-Model`, `-LoadTimeoutS`, `-Log`):

- `--bin PATH`, `--model PATH`: the binary and the GGUF (defaults in the table above).
- `--load-timeout-s N`: how long `start` and `check` wait for `GET /health` = 200 (default 180).
- `--log FILE`: `check`'s log (default `evidence/CR-059/linux.log` or `evidence\CR-059\windows.log`).

What they do:

- `start` launches `llama-server --host 127.0.0.1 --port <port from qwen.toml> -m <model>
  --threads <physical cores - 2, min 1>` in the background and waits for health. The PID file
  and the server log are in `${XDG_STATE_HOME:-$HOME/.local/state}/toolaah/qwen/` (Linux) or
  `%LOCALAPPDATA%\toolaah\qwen\` (Windows). If the server does not come up, `start` stops it.
- `health` sends one `GET <url>/health`.
- `stop` stops only the PID in the PID file, and only if that process is `llama-server`, then
  removes the file. It never kills by process name. With no PID file it does nothing and exits 0.
- `check` (a) attaches to a server already healthy at the URL, or starts one (`BLOCKED` if the
  binary or model file is missing); (b) checks every listener on the port is `127.0.0.1`
  (`ss -ltn` / `Get-NetTCPConnection`); (c) runs the ignored live test
  `cargo test -p toolaah-ai-adapter --lib local::live -- --ignored --nocapture`, one completion
  that must end `Ok` within the 12 s local cap (04-lld/01-budgets-edge row M29; model load time
  is not counted); (d) stops the server only if this run started it; (e) prints the result.

Every command prints one line, `<name>: PASS`, `<name>: FAIL <reason>` or
`<name>: BLOCKED <what is missing>`, where the name is `qwen_start`, `qwen_health`, `qwen_stop`
or `qwen_native_check`.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | PASS |
| 1 | FAIL (no health, non-loopback listener, live test failed, already running) |
| 2 | Usage error, or `qwen.toml` has no `http://127.0.0.1:<port>` url |
| 3 | BLOCKED: the binary or the model file is missing on this host |

## Loopback only

- The URL host must be the literal `127.0.0.1`: not `localhost` (it can resolve to `::1` on
  Windows), not `0.0.0.0`, not a LAN or tailnet address. The scripts refuse anything else with
  exit 2, and the adapter's parser (`local::config_from_toml`) refuses it too.
- The scripts always pass `--host 127.0.0.1`, and `check` fails if anything else is listening
  on the port.
- Nothing here opens a firewall rule, a port proxy or a tunnel.

## Pointing the adapter's local provider at it

Today: parse `ops/qwen/qwen.toml` with `toolaah_ai_adapter::local::config_from_toml(&text)`. It
returns the `LocalConfig { addr: "127.0.0.1:18091", model: "qwen3.5-4b" }` that
`LocalProvider::new(cfg, clock)` takes. The live test does exactly this.

The adapter binary (`toolaah-ai-adapter/src/main.rs`, through `local::select_addr` in
`toolaah-ai-adapter/src/local/addr.rs`) picks the local step's address once at start-up, in
this order:

1. `TOOLAAH_QWEN_ADDR`, if set.
2. Else `toolaah-qwen:8080`, if that name resolves (the compose network).
3. Else `127.0.0.1:18091`, the native server this README sets up.

So with the native server running and no compose network, the binary reaches it with no
configuration.

The override is a bare `host:port`, not a URL. It accepts exactly `toolaah-qwen:8080` or
`127.0.0.1:<port>`. Anything else is refused: `localhost`, `0.0.0.0`, a LAN or tailnet
address, a scheme (`http://...`), userinfo, a path, or an empty value. On a refused value the
binary stops at start-up with exit 2 and one stderr line,
`toolaah-ai-adapter: TOOLAAH_QWEN_ADDR: <reason>`. When the override is set, the compose name
lookup is not done. The unit tests in `addr.rs` list every refused case.

Still open: `site.toml` has no key for the local address or model, because
`contracts/schemas/site.schema.json` is unchanged. The model name is still a constant
(`LOCAL_MODEL`) in `main.rs`, and the binary does not read `ops/qwen/qwen.toml`. The schema
follow-up is `evidence/CR-074/defects.md` row (b) and `evidence/CR-059/defects.md`.
