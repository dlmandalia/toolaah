# CR-206b evidence: PC-only image build, digest pin and deploy/compose.pc-only.yaml

Issue #992 (CR-206 follow-up, closes #789). NFR-6, NFR-15, NFR-20. The build host has Docker
29.1.3 with the containerd image store and no buildx, so every image is built with the classic
builder. `deploy/images/toolaah-postgres/Dockerfile` now sets the pg-init mode with `RUN chmod
0755` instead of `COPY --chmod` (Lakshmana ruling, ADR-052 addendum, recorded in #992).

## Logs

| File | Command | What it proves |
|---|---|---|
| `build.log` | `bash ops/pc-deploy/build-images.sh` on Linux (WSL2 Ubuntu), at commit `fe9863e2` | A real run, exit 0, with the classic builder (`Step n/m` lines, `docker buildx version` is `unknown command`): `build` for the UI and the three images, `check toolaah-core: ok`, `check toolaah-wa-bridge: ok`, three `pin` lines with non-zero `sha256:` digests and `build-images: done`. After it: `docker compose -f deploy/compose.pc-only.yaml config --images` gives the three pinned references; `grep -c /v1/test/clock` on the built core binary is `0` (and `5` on the existing `toolaah-core:test` control, so the check is not vacuous); `toolaah-pg-init` is `-rwxr-xr-x` in the postgres image; the image `Id`s equal the pins; `pin-check.sh` exits 0; no all-zero digest; the lock and compose references are equal. |
| `linux.log` | `bash ops/pc-deploy/pin/test.sh` on Linux | All 20 cases PASS (12 fake-docker script cases, 8 static cases on the checked-in compose and lock), `test: all cases passed`, exit 0. |
| `windows.log` | `wsl.exe -d Ubuntu -- bash -lc "cd /home/dipen/toolaah-wt/459-cr-206-follow-up; bash ops/pc-deploy/pin/test.sh"` from Windows | The same 20 PASS and exit 0, run from the Windows host through WSL2. |

The digests mean something only on the host that built them: the images are local-only and
`pull_policy: never` makes `up` fail closed elsewhere until `build-images.sh` has run there.

No log holds a secret value: the build reads no secret file, and the test uses only fakes and
throwaway git sandboxes. No container was started, no port was published and no Compose project
was brought up.
