# CR-129 defects found (not fixed here: outside the owned paths)

1. **`compose.test.yml` core healthcheck path.** The `toolaah-core` healthcheck curls
   `http://127.0.0.1:8080/readyz`, but the router serves `/v1/readyz` (`/readyz` answers 404).
   So the core container never turns `healthy` even when it is ready, and
   `docker compose -f compose.test.yml --profile full up --wait` cannot succeed on core. The live
   run here started the stack without `--wait` and checked `/v1/readyz` with `curl` instead.
   **Owner:** the test-stack compose owner (CR-124, `compose.test.yml`); fix is the one path in
   the healthcheck `test:` line.
2. **Image build depends on a slow network fetch.** `deploy/images/test/toolaah-core.Dockerfile`
   installs the `rust-toolchain.toml` components (`clippy`, `rustfmt`, `llvm-tools-preview`) and
   fetches every crate inside the build with no cache mount. On this host one attempt stalled at
   `info: downloading 3 components` for 29 minutes and was stopped; the retry took the full
   download again. Not a correctness bug; **owner:** CR-124 (`deploy/images/test/**`), for a
   cache mount or a components-free toolchain in the image.
